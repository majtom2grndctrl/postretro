//! Observer weapon cue tick, projectile and damaged-pawn identity at every host producer.
//! See: context/lib/networking.md §Presentation events vs. replicated state

use std::net::{Ipv4Addr, UdpSocket};
use std::time::Duration;

use glam::Vec3;
use postretro_combat_model::{AuthorizedShot, MAX_OPEN_SHOT_AGE_TICKS, ShotId};
use postretro_entities::components::health::Hitbox;
use postretro_entities::components::projectile::ProjectileComponent;
use postretro_entities::{EntityId, EntityRegistry, Transform};
use postretro_foundation::{
    ActivationLane, ProjectileBodyVisual, ProjectileDescriptor, ProjectileVisual, SplashDescriptor,
};
use postretro_net::replication::ServerReplication;
use postretro_net::wire::{
    self, HitDeclaration, HitRecord, NetworkId, ServerMessage, WeaponCue, WeaponCueKind,
};

use super::{CLIENT_ID, HostSimulation, TICK_DT, health, movement};
use crate::collision::moving::CombinedCollisionWorld;
use crate::collision::{CollisionWorld, MovingBody};
use crate::emission::WeaponEmission;
use crate::sim::{EnemyProjectilePresentationSpawn, RemoteProjectilePresentationLaunch};
use crate::{
    ClientReplication, HostCommandQueues, HostProjectilePresentations, MovementOwners, NetClient,
    NetServer, NetworkIdAllocator, OpenAuthorizedShots, PendingHitDeclarations, ReplicableSet,
    observer_cue_tick,
};

const OBSERVER: u64 = 42;

#[test]
fn weapon_cue_damaged_pawn_bound_equals_session_seat_capacity() {
    assert_eq!(
        wire::MAX_WEAPON_CUE_DAMAGED_PAWNS,
        postretro_foundation::seat::SESSION_PLAYER_CAPACITY
    );
}

/// `world` with no mover in it.
fn still(world: &CollisionWorld) -> CombinedCollisionWorld<'_> {
    CombinedCollisionWorld::static_only(world, MovingBody::Nobody)
}

/// A host with one participating observer, which receives every cue.
fn observed_server() -> (NetServer, NetClient) {
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let addr = socket.local_addr().unwrap();
    let mut server = NetServer::new(socket, addr, 8, Duration::from_secs(1), None).unwrap();
    server.set_mod_identity("test".into(), "1".into());
    server.set_mod_digest(Some([7; 32]));
    server.set_level_parity(Some(("map".into(), [9; 32])));
    let observer = crate::weapon_cues::tests::connect_observer(&mut server, addr, OBSERVER);
    (server, observer)
}

fn received_cues(server: &mut NetServer, observer: &mut NetClient) -> Vec<WeaponCue> {
    for packet in server.packets_to_send(OBSERVER) {
        observer.process_packet(&packet);
    }
    let cues = observer
        .drain_input()
        .into_iter()
        .filter_map(|bytes| match wire::decode(&bytes) {
            Ok(ServerMessage::WeaponCues(message)) => Some(message.cues),
            _ => None,
        })
        .flatten()
        .collect();
    observer.update_connections(Duration::from_millis(16));
    for packet in observer.packets_to_send() {
        server.process_packet_from(&packet, OBSERVER);
    }
    cues
}

fn player(registry: &mut EntityRegistry, position: Vec3) -> EntityId {
    let pawn = registry.spawn(Transform {
        position,
        ..Transform::default()
    });
    registry.set_component(pawn, movement()).unwrap();
    registry
        .set_component(
            pawn,
            health(Some(Hitbox {
                half_extents: Vec3::splat(0.5),
                offset: Vec3::ZERO,
            })),
        )
        .unwrap();
    pawn
}

fn bolt() -> ProjectileDescriptor {
    ProjectileDescriptor {
        ghost: false,
        speed: 60.0,
        radius: 0.0,
        lifetime_ms: 5_000.0,
        visual: ProjectileVisual {
            body: ProjectileBodyVisual::Sprite {
                sprite: "sprites/projectiles/test.png".into(),
                size: 0.25,
                opacity: 1.0,
                rotation: 0.0,
                tint: [1.0; 3],
                emissive: 0.0,
                frame_duration_ms: None,
            },
            trail: None,
            light: None,
            impact_light: None,
        },
    }
}

/// A connected client's authorized shot from `pawn`, fired along +X from the
/// origin on `fire_tick`.
fn client_shot(
    shot_id: ShotId,
    pawn: EntityId,
    weapon: EntityId,
    fire_tick: u32,
    projectile: bool,
    splash: Option<SplashDescriptor>,
) -> AuthorizedShot {
    AuthorizedShot {
        sounds: None,
        action: None,
        source_weapon: None,
        knockback: None,
        shot_id,
        pawn,
        pawn_life: 0,
        pawn_faction: None,
        weapon,
        fire_tick,
        damage: 40.0,
        range: 20.0,
        pellet_count: 1,
        credit_source: "weapon.test.cue".to_string(),
        splash,
        projectile_radius: projectile.then_some(0.0),
        projectile_direction: projectile.then_some(Vec3::X),
        projectile_speed: projectile.then_some(60.0),
        projectile_lifetime_seconds: projectile.then_some(5.0),
        projectile_tick_seconds: projectile.then_some(TICK_DT),
        splash_on_path_tolerance: projectile.then_some(0.5),
        is_projectile: projectile,
        fire_origin: Vec3::ZERO,
        facing_yaw: 0.0,
        timeout_budget_ticks: MAX_OPEN_SHOT_AGE_TICKS,
        melee: None,
        damage_type: None,
    }
}

/// The client-shot host: its pawn, weapon and an open shot under `CLIENT_ID`.
struct ClientShotHost {
    registry: EntityRegistry,
    allocator: NetworkIdAllocator,
    owners: MovementOwners,
    open: OpenAuthorizedShots,
    presentations: HostProjectilePresentations,
    replicable: ReplicableSet,
    replication: ServerReplication,
    shot_id: ShotId,
}

impl ClientShotHost {
    fn new(fire_tick: u32, projectile: bool, splash: Option<SplashDescriptor>) -> Self {
        let mut registry = EntityRegistry::new();
        let shooter = registry.spawn(Transform::default());
        registry.set_component(shooter, movement()).unwrap();
        let weapon = registry.spawn(Transform::default());
        let mut allocator = NetworkIdAllocator::new();
        let shot_id = ShotId::from_parts(
            allocator.stamp(shooter).0,
            fire_tick,
            ActivationLane::Primary,
            0,
        );
        let mut owners = MovementOwners::new();
        owners.set(shooter, CLIENT_ID);
        let mut open = OpenAuthorizedShots::new();
        open.record(
            client_shot(shot_id, shooter, weapon, fire_tick, projectile, splash),
            CLIENT_ID,
        );
        let mut replication = ServerReplication::new();
        replication.register_client(OBSERVER);
        Self {
            registry,
            allocator,
            owners,
            open,
            presentations: HostProjectilePresentations::default(),
            replicable: ReplicableSet::new(),
            replication,
            shot_id,
        }
    }

    /// The observer flight FIRE spawns for a projectile shot; its network id.
    fn spawn_flight(&mut self, fire_tick: u32) -> NetworkId {
        self.presentations.spawn_remote(
            &mut self.registry,
            &mut self.allocator,
            &mut self.replicable,
            &mut self.replication,
            &RemoteProjectilePresentationLaunch {
                action: None,
                model_scale: 1.0,
                owner_client_id: CLIENT_ID,
                shot_id: self.shot_id,
                origin: Vec3::ZERO,
                direction: Vec3::X,
                range: 20.0,
                descriptor_class: "test_bolt".into(),
                projectile: bolt(),
            },
            fire_tick,
        );
        let flight = self.replicable.iter().next().expect("FIRE spawns a flight");
        self.allocator.network_id_for_entity(flight).unwrap()
    }

    fn declaration(&self, point: Vec3, target: u32) -> HitDeclaration {
        HitDeclaration {
            shot_id: crate::wire_convert::shot_id_to_wire(self.shot_id),
            records: vec![HitRecord {
                normal: [-1.0, 0.0, 0.0],
                target,
                point: point.to_array(),
                zone: None,
            }],
            client_tick: 0,
        }
    }

    /// Ingest `declaration` on the host tick whose counter reads `tick`; the
    /// `impact` emissions it hands the frame.
    fn ingest_at(
        &mut self,
        server: &mut NetServer,
        declaration: HitDeclaration,
        tick: u32,
    ) -> Vec<WeaponEmission> {
        self.ingest_in(&CollisionWorld::new(), server, declaration, tick)
    }

    fn ingest_in(
        &mut self,
        world: &CollisionWorld,
        server: &mut NetServer,
        declaration: HitDeclaration,
        tick: u32,
    ) -> Vec<WeaponEmission> {
        let mut pending = PendingHitDeclarations::new();
        assert!(pending.push_at(CLIENT_ID, declaration, tick));
        let ready = crate::host_take_ready_hit_declarations(
            &HostCommandQueues::new(),
            &mut self.open,
            &mut pending,
            tick,
        );
        assert_eq!(ready.len(), 1);
        let presentations = &mut self.presentations;
        let mut impacts = Vec::new();
        crate::host_ingest_ready_hit_declarations(
            server,
            &mut self.registry,
            postretro_entities::LiveFriendlyFire::engine_defaults(),
            &still(world),
            &self.allocator,
            &self.owners,
            &mut self.open,
            ready,
            tick,
            |_| {},
            |registry, shot, point| presentations.note_contact(registry, shot, point, TICK_DT),
            |impact| impacts.push(impact),
        );
        impacts
    }

    /// The rest of the host tick whose counter reads `tick`, as the frame loop
    /// runs it: flights advance, `impacts` are held or released by their
    /// flight's arrival, and the snapshot serialized after the tick (stamped
    /// [`observer_cue_tick`] of it) goes out.
    fn finish_tick(
        &mut self,
        tick: u32,
        impacts: &mut Vec<WeaponEmission>,
    ) -> wire::SnapshotMessage {
        self.presentations.advance(
            &mut self.registry,
            &mut self.allocator,
            &mut self.replicable,
            &mut self.replication,
            &self.open,
            TICK_DT,
        );
        self.presentations.present_impacts_on_arrival(
            &mut self.registry,
            &still(&CollisionWorld::new()),
            impacts,
        );
        self.replication
            .ingest_tick(crate::replication::produce_owned_snapshots(
                &self.registry,
                &self.replicable,
                &mut self.allocator,
                &MovementOwners::new(),
                &HostCommandQueues::new(),
            ));
        self.presentations.mark_current_poses_ingested();
        let sequence = self.replication.begin_batch();
        self.replication
            .encode_in_batch(OBSERVER, observer_cue_tick(tick), sequence)
            .unwrap()
            .validate()
            .unwrap()
    }

    /// Host impact bursts raised since the last call, at their contact points.
    fn bursts(&mut self) -> Vec<Vec3> {
        let mut requests = Vec::new();
        self.registry
            .drain_impact_particle_requests_into(&mut requests);
        requests.into_iter().map(|request| request.point).collect()
    }
}

#[test]
fn client_fire_activate_cue_names_its_fire_tick_and_neither_projectile_nor_pawns() {
    for fire_tick in [60, 61] {
        let registry = std::rc::Rc::new(std::cell::RefCell::new(EntityRegistry::new()));
        let (pawn, weapon) = {
            let mut r = registry.borrow_mut();
            let pawn = player(&mut r, Vec3::ZERO);
            let weapon = r.spawn(Transform::default());
            r.set_component(weapon, super::projectile_weapon("weapon.test.cue"))
                .unwrap();
            (pawn, weapon)
        };
        let mut allocator = NetworkIdAllocator::new();
        let shot_id = ShotId::from_parts(allocator.stamp(pawn).0, 9, ActivationLane::Primary, 0);
        let mut owners = MovementOwners::new();
        owners.set(pawn, CLIENT_ID);
        let mut sim = HostSimulation::new(registry, CollisionWorld::new(), Vec::new());
        let events = sim.tick(&[super::remote_fire(pawn, weapon, shot_id)], |_, _| {});

        let cues = crate::weapon_cues::host_tick_cues(
            &mut allocator,
            &owners,
            &HostProjectilePresentations::default(),
            fire_tick,
            &events,
        );

        let [(cue, owner)] = cues.as_slice() else {
            panic!("one activate cue, got {cues:?}");
        };
        assert_eq!(cue.kind, WeaponCueKind::Activate);
        assert_eq!(*owner, Some(CLIENT_ID), "routed around its firing client");
        assert_eq!(cue.tick, observer_cue_tick(fire_tick));
        assert_eq!(cue.projectile, None);
        assert!(cue.damaged_pawns.is_empty());
    }
}

// O35: a client's hitscan HIT reaching the host late presents after the drawn
// fire by its lateness, never at the fire tick.
#[test]
fn client_hitscan_cue_names_its_late_hit_ingestion_tick_and_damaged_player() {
    let (mut server, mut observer) = observed_server();
    let mut host = ClientShotHost::new(20, false, None);
    let victim = player(&mut host.registry, Vec3::new(3.0, 0.5, 0.0));
    let victim_id = host.allocator.stamp(victim);
    let declaration = host.declaration(Vec3::new(2.5, 0.5, 0.0), victim_id.0);

    host.ingest_at(&mut server, declaration, 27);

    let [cue] = received_cues(&mut server, &mut observer)
        .try_into()
        .unwrap();
    assert_eq!(cue.kind, WeaponCueKind::Impact);
    assert_eq!(cue.tick, observer_cue_tick(27));
    assert_ne!(cue.tick, observer_cue_tick(20), "not the fire tick");
    assert_eq!(cue.projectile, None, "a hitscan names no projectile");
    assert_eq!(cue.damaged_pawns, [victim_id]);
}

// O17 / AC 56: a client direct projectile's HIT reaches the host while its
// flight still trails the contact by the input buffer. The cue names the
// flight and the tick the flight reaches the contact, on even and odd intake
// ticks: snapshots stamped before it carry poses short of the contact, the
// first stamped at or after it carries the contact pose, and the host's burst
// and `impact` emission (impact sound, named events) present on that tick,
// never at intake.
#[test]
fn client_projectile_cue_names_its_flight_and_arrival_tick_on_even_and_odd_ticks() {
    for intake_tick in [30, 31] {
        let (mut server, mut observer) = observed_server();
        let mut host = ClientShotHost::new(24, true, None);
        let flight = host.spawn_flight(24);
        // The flight stands at the origin and flies 1 m a tick along +X: it
        // reaches x = 3.5 on the fourth advance, three ticks after intake.
        let contact = Vec3::new(3.5, 0.0, 0.0);
        let arrival_tick = intake_tick + 3;
        let declaration = host.declaration(contact, crate::PRESENTATION_CONTACT_TARGET);

        let mut impacts = host.ingest_at(&mut server, declaration, intake_tick);

        let [cue] = received_cues(&mut server, &mut observer)
            .try_into()
            .unwrap();
        assert_eq!(cue.kind, WeaponCueKind::Impact);
        assert_eq!(
            cue.tick,
            observer_cue_tick(arrival_tick),
            "the arrival tick"
        );
        assert_eq!(cue.projectile, Some(flight));
        assert!(
            cue.damaged_pawns.is_empty(),
            "a wall contact damages no pawn"
        );
        assert_eq!(impacts.len(), 1, "the HIT's one impact");
        assert!(host.bursts().is_empty(), "no host burst at intake");

        let mut observer_registry = EntityRegistry::new();
        let mut observer_replication = ClientReplication::new();
        for tick in intake_tick..=arrival_tick {
            let snapshot = host.finish_tick(tick, &mut impacts);
            observer_replication.apply_snapshot(&mut observer_registry, &snapshot);
            let entity = observer_replication.entity_for_network_id(flight).unwrap();
            let pose = observer_registry
                .get_component::<Transform>(entity)
                .unwrap()
                .position;
            let bursts = host.bursts();
            if tick < arrival_tick {
                assert!(snapshot.server_tick < cue.tick, "tick {tick}");
                assert!(pose.x < contact.x - 0.25, "short of the contact: {pose}");
                assert!(impacts.is_empty(), "the impact waits for the arrival");
                assert!(bursts.is_empty(), "the burst waits for the arrival");
            } else {
                assert_eq!(snapshot.server_tick, cue.tick, "the first at or after it");
                assert!(pose.distance(contact) < 1.0e-3, "the contact pose: {pose}");
                assert_eq!(impacts.len(), 1, "the impact presents on the arrival");
                assert_eq!(impacts[0].shot_id, Some(host.shot_id));
                assert_eq!(bursts.len(), 1, "one host burst on the arrival");
                assert!(bursts[0].distance(contact) < 1.0e-3);
            }
        }
    }
}

// No cue reaches an observer and nothing reaches the host's own frame. How the
// flight itself ends is in `projectile_presentation/host_seat_tests.rs`.
#[test]
fn a_client_projectile_that_ends_on_sky_sends_no_cue_and_no_impact() {
    use crate::collision::test_surfaces::{SurfacedLevel, TextureSurface};
    for (surface, sent) in [(TextureSurface::Opaque, 1), (TextureSurface::Sky, 0)] {
        let (mut server, mut observer) = observed_server();
        let mut host = ClientShotHost::new(24, true, None);
        host.spawn_flight(24);
        let contact = Vec3::new(3.5, 0.0, 0.0);
        let declaration = host.declaration(contact, crate::PRESENTATION_CONTACT_TARGET);
        let world = SurfacedLevel::default()
            .with_pane(Vec3::X, 3.5, 0.1, surface)
            .build();

        let mut impacts = host.ingest_in(&world, &mut server, declaration, 30);

        assert_eq!(received_cues(&mut server, &mut observer).len(), sent);
        let mut presented = 0;
        let mut bursts = 0;
        for tick in 30..=36 {
            host.finish_tick(tick, &mut impacts);
            presented += std::mem::take(&mut impacts).len();
            bursts += host.bursts().len();
        }
        assert_eq!((presented, bursts), (sent, sent), "{surface:?}");
    }
}

// O17/O23: the march finds its wall on one tick and the declaration binds
// ticks later; the cue names the tick the flight ended at the blast, and the
// pawn beside the blast that it damaged.
#[test]
fn marched_splash_cue_names_its_march_resolution_tick_when_the_declaration_binds_later() {
    let (mut server, mut observer) = observed_server();
    let splash = SplashDescriptor {
        knockback: None,
        radius: 4.0,
        min_fraction: 0.5,
        self_damage: false,
    };
    let mut host = ClientShotHost::new(9, true, Some(splash));
    let flight = host.spawn_flight(9);
    let victim = player(&mut host.registry, Vec3::new(2.0, 0.0, 1.5));
    let victim_id = host.allocator.stamp(victim);
    let wall = CollisionWorld::from_triangles_for_test(
        vec![
            Vec3::new(2.5, -2.0, -2.0),
            Vec3::new(2.5, 2.0, -2.0),
            Vec3::new(2.5, 2.0, 2.0),
            Vec3::new(2.5, -2.0, 2.0),
        ],
        vec![[0, 1, 2], [0, 2, 3]],
    );
    let world = crate::collision::moving::CombinedCollisionWorld::static_only(
        &wall,
        crate::collision::MovingBody::Nobody,
    );
    let hit_zones = crate::scripting_systems::hit_zones::HitZoneStore::new();
    let step = |host: &mut ClientShotHost, server: &mut NetServer, tick: u32| {
        let presentations = &mut host.presentations;
        crate::host_step_splash_marches(
            server,
            &mut host.registry,
            postretro_entities::LiveFriendlyFire::engine_defaults(),
            &world,
            &hit_zones,
            0.0,
            &host.allocator,
            &mut host.open,
            tick,
            |_| {},
            |shot, release| {
                presentations.note_march_release(shot, release);
                presentations.presentation_for_shot(shot)
            },
            |_| {},
        )
    };
    let mut resolved_on = None;
    for tick in 10..=14 {
        assert!(!step(&mut host, &mut server, tick), "no declaration yet");
        if resolved_on.is_none() && host.open.march(host.shot_id).unwrap().resolved() {
            resolved_on = Some(tick);
        }
    }
    let resolved_on = resolved_on.expect("the march reaches the wall before the HIT");
    assert!(received_cues(&mut server, &mut observer).is_empty());

    let declaration =
        host.declaration(Vec3::new(2.5, 0.0, 0.0), crate::PRESENTATION_CONTACT_TARGET);
    host.ingest_at(&mut server, declaration, 15);
    assert!(step(&mut host, &mut server, 15), "the bound march releases");

    let [cue] = received_cues(&mut server, &mut observer)
        .try_into()
        .unwrap();
    assert_eq!(cue.tick, observer_cue_tick(resolved_on));
    assert!(resolved_on < 15);
    assert_eq!(cue.projectile, Some(flight));
    assert_eq!(
        cue.damaged_pawns,
        [victim_id],
        "a splash on a player is a hit"
    );
}

/// A host-authoritative gameplay projectile in flight along +X, with its shot id.
fn gameplay_projectile(
    registry: &mut EntityRegistry,
    owner: EntityId,
    attackerless: bool,
    origin: Vec3,
) -> EntityId {
    let projectile = registry.spawn(Transform {
        position: origin,
        ..Transform::default()
    });
    registry
        .set_component(
            projectile,
            ProjectileComponent {
                source_sounds: None,
                predicted_visible: true,
                source_action: None,
                source_shot: Some(ShotId::from_parts(
                    owner.to_raw(),
                    5,
                    ActivationLane::Primary,
                    0,
                )),
                knockback_impulse: [0.0; 3],
                direction: Vec3::X.to_array(),
                speed: 60.0,
                radius: 0.0,
                remaining_range: 20.0,
                remaining_lifetime: 5.0,
                damage: 10.0,
                credit_source: "test.bolt".to_string(),
                owner_pawn: owner,
                owner_life: 0,
                owner_faction: None,
                owner_weapon: owner,
                attackerless,
                spawned: false,
                predicted_shot_id: None,
                elapsed_flight_age: 0.0,
                flipbook_active: false,
                impact_light: None,
                splash: None,
                source_weapon: None,
                source_mode: None,
                activation: None,
                damage_type: None,
            },
        )
        .unwrap();
    projectile
}

/// One host fixed tick as the frame loop runs it: the sim, contact noting,
/// the mirror flights, then this tick's cues, and the counter advance.
struct GameplayHost {
    sim: HostSimulation,
    allocator: NetworkIdAllocator,
    replicable: ReplicableSet,
    replication: ServerReplication,
    presentations: HostProjectilePresentations,
    tick: u32,
}

impl GameplayHost {
    fn new(registry: std::rc::Rc<std::cell::RefCell<EntityRegistry>>, tick: u32) -> Self {
        let mut replication = ServerReplication::new();
        replication.register_client(OBSERVER);
        Self {
            sim: HostSimulation::new(registry, CollisionWorld::new(), Vec::new()),
            allocator: NetworkIdAllocator::new(),
            replicable: ReplicableSet::new(),
            replication,
            presentations: HostProjectilePresentations::default(),
            tick,
        }
    }

    /// Mirror `projectile` for the observer; its flight's network id.
    fn mirror(&mut self, projectile: EntityId) -> NetworkId {
        self.presentations.mirror_enemy_gameplay_projectiles(
            &mut self.sim.registry.borrow_mut(),
            &mut self.allocator,
            &mut self.replicable,
            &self.replication,
            &[EnemyProjectilePresentationSpawn {
                projectile,
                descriptor_class: "test_bolt".into(),
            }],
            self.tick,
        );
        let flight = self.replicable.iter().next().expect("one mirror flight");
        self.allocator.network_id_for_entity(flight).unwrap()
    }

    fn fixed_tick(&mut self) -> Vec<WeaponCue> {
        let events = self.sim.tick(&[], |_, _| {});
        for contact in &events.local_projectile_contacts {
            self.presentations
                .note_gameplay_contact(contact.projectile, contact.point);
        }
        self.presentations.advance(
            &mut self.sim.registry.borrow_mut(),
            &mut self.allocator,
            &mut self.replicable,
            &mut self.replication,
            &OpenAuthorizedShots::new(),
            TICK_DT,
        );
        let cues = crate::weapon_cues::host_tick_cues(
            &mut self.allocator,
            &MovementOwners::new(),
            &self.presentations,
            self.tick,
            &events,
        );
        crate::complete_host_fixed_tick(&mut self.tick, &mut false);
        cues.into_iter().map(|(cue, _)| cue).collect()
    }

    /// The snapshot the frame loop serializes after this frame's ticks.
    fn snapshot(&mut self) -> wire::SnapshotMessage {
        self.replication
            .ingest_tick(crate::replication::produce_owned_snapshots(
                &self.sim.registry.borrow(),
                &self.replicable,
                &mut self.allocator,
                &MovementOwners::new(),
                &HostCommandQueues::new(),
            ));
        self.presentations.mark_current_poses_ingested();
        let sequence = self.replication.begin_batch();
        self.replication
            .encode_in_batch(OBSERVER, self.tick.wrapping_add(1), sequence)
            .unwrap()
            .validate()
            .unwrap()
    }
}

// Host, enemy and trap gameplay projectiles share one producer: each impact
// names its contact tick, its mirror flight and the player it struck.
#[test]
fn gameplay_projectile_impact_cue_names_contact_tick_flight_and_struck_player() {
    for (shooter, contact_tick) in [("host", 40), ("enemy", 41), ("trap", 40), ("host", 41)] {
        let registry = std::rc::Rc::new(std::cell::RefCell::new(EntityRegistry::new()));
        let mut host = GameplayHost::new(registry.clone(), contact_tick);
        let (victim, projectile) = {
            let mut r = registry.borrow_mut();
            let victim = player(&mut r, Vec3::new(1.0, 0.0, 0.0));
            let owner = if shooter == "host" {
                player(&mut r, Vec3::new(-6.0, 0.0, 0.0))
            } else {
                r.spawn(Transform::default())
            };
            let projectile =
                gameplay_projectile(&mut r, owner, shooter == "trap", Vec3::new(0.2, 0.0, 0.0));
            (victim, projectile)
        };
        let victim_id = host.allocator.stamp(victim);
        let flight = host.mirror(projectile);

        let cues = host.fixed_tick();

        let [cue] = cues.as_slice() else {
            panic!("{shooter}: one impact cue, got {cues:?}");
        };
        assert_eq!(cue.kind, WeaponCueKind::Impact);
        assert_eq!(cue.tick, observer_cue_tick(contact_tick), "{shooter}");
        assert_eq!(cue.projectile, Some(flight), "{shooter}");
        assert_eq!(cue.damaged_pawns, [victim_id], "{shooter}");
    }
}

// O17: contact on the first tick of a frame that runs two ticks. Its cue
// names that tick's stamp; the snapshot before it carries a pre-contact pose,
// and the first one stamped at or after it carries the contact pose.
#[test]
fn first_snapshot_at_or_after_a_projectile_cue_tick_carries_the_contact_pose() {
    let registry = std::rc::Rc::new(std::cell::RefCell::new(EntityRegistry::new()));
    let mut host = GameplayHost::new(registry.clone(), 50);
    let (victim, projectile) = {
        let mut r = registry.borrow_mut();
        let victim = player(&mut r, Vec3::new(1.0, 0.0, 0.0));
        let owner = r.spawn(Transform::default());
        let origin = Vec3::new(0.2, 0.0, 0.0);
        (victim, gameplay_projectile(&mut r, owner, false, origin))
    };
    host.allocator.stamp(victim);
    let flight = host.mirror(projectile);
    let mut observer_registry = EntityRegistry::new();
    let mut observer = ClientReplication::new();
    let mut drawn_at = |snapshot: &wire::SnapshotMessage| {
        observer.apply_snapshot(&mut observer_registry, snapshot);
        let entity = observer.entity_for_network_id(flight).unwrap();
        observer_registry
            .get_component::<Transform>(entity)
            .unwrap()
            .position
    };
    // The snapshot the previous frame serialized, after tick 49.
    host.tick = 50;
    let before = host.snapshot();
    assert_eq!(before.server_tick, 51);
    assert!(drawn_at(&before).distance(Vec3::new(0.2, 0.0, 0.0)) < 1.0e-5);

    let mut cues = host.fixed_tick();
    cues.extend(host.fixed_tick());
    let after = host.snapshot();

    let [cue] = cues.as_slice() else {
        panic!("one impact cue across the frame, got {cues:?}");
    };
    assert_eq!(cue.tick, observer_cue_tick(50), "the first tick's stamp");
    assert!(
        before.server_tick < cue.tick,
        "the pre-contact pose precedes it"
    );
    assert_eq!(
        after.server_tick, 53,
        "the frame's one snapshot follows both ticks"
    );
    assert!(after.server_tick >= cue.tick);
    let contact = Vec3::new(0.5, 0.0, 0.0);
    assert!(
        drawn_at(&after).distance(contact) < 1.0e-3,
        "the first snapshot at or after the cue carries the contact pose"
    );
}

#[test]
fn presentation_for_shot_answers_after_its_flight_retires_while_the_shot_stays_open() {
    let mut host = ClientShotHost::new(24, true, None);
    let flight = host.spawn_flight(24);
    let entity = host.replicable.iter().next().unwrap();
    // A flight whose id the allocator dropped retires on its next advance.
    host.allocator.forget(entity);
    let advance = |host: &mut ClientShotHost| {
        host.presentations.advance(
            &mut host.registry,
            &mut host.allocator,
            &mut host.replicable,
            &mut host.replication,
            &host.open,
            TICK_DT,
        );
    };
    advance(&mut host);
    assert!(!host.registry.exists(entity));
    assert_eq!(
        host.presentations.presentation_for_shot(host.shot_id),
        Some(flight)
    );
    advance(&mut host);
    assert_eq!(
        host.presentations.presentation_for_shot(host.shot_id),
        Some(flight),
        "kept while the shot's authorization stays open"
    );
    host.open.retire(host.shot_id);
    advance(&mut host);
    assert_eq!(host.presentations.presentation_for_shot(host.shot_id), None);
}

// A swing lands ticks after it started, when no start cue of that tick can lend
// its impact an identity: the host player's shots name pawn 0, an enemy's name
// its own entity.
#[test]
fn a_swing_landing_after_its_start_tick_names_its_wielder_as_its_start_did() {
    let mut registry = EntityRegistry::new();
    let mut allocator = NetworkIdAllocator::new();
    for _ in 0..3 {
        allocator.stamp(registry.spawn(Transform::default()));
    }
    // Never replicated, so entity and network ids part ways.
    registry.spawn(Transform::default());
    let host = registry.spawn(Transform::default());
    let enemy = registry.spawn(Transform::default());
    for (wielder, raw_pawn) in [(host, 0), (enemy, enemy.to_raw())] {
        let shot = ShotId::from_parts(raw_pawn, 9, ActivationLane::Primary, 0);
        let cue =
            |address, shooter| WeaponEmission {
                sounds: None,
                action: None,
                shot_id: Some(shot),
                address,
                emitter: match shooter {
                    None => crate::emission::entity_emitter(&registry, wielder),
                    Some(_) => crate::emission::Emitter::Contacts(vec![
                        crate::emission::ImpactContact::new(Vec3::ONE, Vec3::Y, None),
                    ]),
                },
                weapon: None,
                shooter,
                damage_type: None,
                origin: None,
            };
        let mut heard = Vec::new();
        for (emission, tick) in [
            (cue("activate", None), 9),
            (cue("impact", Some(wielder)), 14),
        ] {
            let events = crate::sim::TickEvents {
                weapon: vec![emission],
                ..Default::default()
            };
            heard.extend(crate::weapon_cues::host_tick_cues(
                &mut allocator,
                &MovementOwners::new(),
                &HostProjectilePresentations::default(),
                tick,
                &events,
            ));
        }
        let network_pawn = allocator.network_id_for_entity(wielder).unwrap();
        assert_ne!(network_pawn.0, raw_pawn);
        let pawns: Vec<_> = heard.iter().map(|(cue, _)| cue.shot_id.pawn).collect();
        assert_eq!(pawns, [network_pawn.0; 2]);
    }
}
