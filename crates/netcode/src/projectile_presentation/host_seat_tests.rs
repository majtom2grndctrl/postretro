// Host seat watching a connected client's shot: the flight flies on to a
// contact its HIT named early, stops drawing there, presents its impact on
// that frame and replicates until acknowledged, a shot retired with no
// contact flies to its nominal end, and a client splash flashes once at its
// blast on the host and on observers.
// See: context/lib/networking.md §Wire/codec invariants (A remote projectile
// retires where it is drawn), §Combat authority (Observers) · research O23

use glam::Vec3;
use postretro_combat_model::{AuthorizedShot, ShotId};
use postretro_entities::components::light::LightComponent;
use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
use postretro_entities::{ComponentKind, EntityId, EntityRegistry, Transform};
use postretro_foundation::{
    ProjectileImpactLight, ProjectileLight, ProjectileTrailVisual, SplashDescriptor,
};
use postretro_net::replication::ServerReplication;
use postretro_net::wire::{
    AckMessage, EntityRecord, HitDeclaration, HitRecord, NetworkId, WeaponCue, WeaponCueAnchor,
    WeaponCueContact, WeaponCueKind,
};

use super::HostProjectilePresentations;
use super::PresentationFlight;
use super::tests::{FIRING_CLIENT, OBSERVING_CLIENT, descriptor};
use crate::collision::CollisionWorld;
use crate::collision::MovingBody;
use crate::collision::moving::CombinedCollisionWorld;
use crate::collision::test_surfaces::{SurfacedLevel, TextureSurface};
use crate::emission::{Emitter, ImpactContact, WeaponEmission};
use crate::netcode::replication::produce_owned_snapshots;
use crate::netcode::{ClientReplication, HostCommandQueues, MovementOwners};
use crate::sim::RemoteProjectilePresentationLaunch;
use crate::splash_march::Released;
use crate::{
    NetworkIdAllocator, OpenAuthorizedShots, PROJECTILE_CONTACT_DESPAWN_REASON, ProjectileContact,
    ReplicableSet,
};

#[path = "host_seat_emergence_tests.rs"]
mod emergence;

const TICK_DT: f32 = 1.0 / 60.0;
/// One host tick of the straight-line bolt's travel: 4 m/s.
const STRAIGHT_STEP: f32 = 4.0 * TICK_DT;
const FIRE_TICK: u32 = 1;
const EPSILON: f32 = 1.0e-3;

fn impact_light() -> ProjectileImpactLight {
    ProjectileImpactLight {
        color: [1.0, 0.5, 0.2],
        intensity: 6.0,
        radius: 7.0,
        peak_radius: None,
        fade_ms: 240.0,
    }
}

/// An observing client applying every snapshot the host sends it, sampling its
/// remotes a few ticks behind, and collecting the contact flashes it fires.
struct Observer {
    registry: EntityRegistry,
    client: ClientReplication,
    flashes: Vec<Vec3>,
    /// Acknowledgements held back while the observer withholds them, sent in
    /// order once it acknowledges again: delayed, never lost.
    withheld_acks: Vec<AckMessage>,
}

impl Observer {
    /// How far the observer's render tick trails the newest snapshot.
    const RENDER_DELAY_TICKS: f64 = 3.0;

    fn new() -> Self {
        Self {
            registry: EntityRegistry::new(),
            client: ClientReplication::new(),
            flashes: Vec::new(),
            withheld_acks: Vec::new(),
        }
    }

    /// Apply this tick's snapshot; acknowledge it, and any withheld before,
    /// when `ack`. Returns the
    /// flight's despawn reason when the snapshot carries its tombstone.
    fn receive(
        &mut self,
        replication: &mut ServerReplication,
        tick: u32,
        flight: u32,
        ack: bool,
    ) -> Option<u8> {
        let sequence = replication.begin_batch();
        let snapshot = replication
            .encode_in_batch(OBSERVING_CLIENT, tick, sequence)
            .expect("the observer is registered")
            .validate()
            .expect("the snapshot validates");
        let outcome = self.client.apply_snapshot(&mut self.registry, &snapshot);
        // No presentation bindings run here: give the mapped flight the
        // provenance materialization would, so its contact flash can fire.
        if let Some(id) = self.client.entity_for_network_id(NetworkId(flight))
            && self
                .registry
                .get_component::<DescriptorProvenance>(id)
                .is_err()
        {
            self.registry
                .set_component(
                    id,
                    DescriptorProvenance {
                        canonical_name: "test_remote_projectile".into(),
                        owned_components: Default::default(),
                        map_overrides: Default::default(),
                        spawn_path: DescriptorSpawnPath::ProjectilePresentation,
                    },
                )
                .unwrap();
        }
        self.withheld_acks.extend(outcome.ack);
        if ack {
            for ack in self.withheld_acks.drain(..) {
                replication.apply_ack(
                    OBSERVING_CLIENT,
                    ack.latest_snapshot_sequence,
                    &ack.entity_baselines,
                    &ack.despawn_tombstones,
                );
            }
        }
        snapshot.records.iter().find_map(|record| match record {
            EntityRecord::Despawn {
                network_id, reason, ..
            } if *network_id == flight => Some(*reason),
            _ => None,
        })
    }

    /// One presentation frame at `render_tick`: sample, release cues, and
    /// collect the contact flashes due.
    fn frame(&mut self, render_tick: f64) {
        self.client
            .sample_into_registry(&mut self.registry, render_tick, 0.0, 1.0);
        let mut presented = Vec::new();
        self.client.release_observer_weapon_cues(
            &mut self.registry,
            Some(render_tick),
            &mut presented,
        );
        self.flashes.extend(
            self.client
                .take_projectile_flashes()
                .into_iter()
                .map(|flash| flash.transform.position),
        );
    }

    fn maps(&self, flight: u32) -> bool {
        self.client
            .entity_for_network_id(NetworkId(flight))
            .is_some()
    }
}

/// A connected client's shot, its host presentation flight and one observer.
struct HostSeatRig {
    registry: EntityRegistry,
    open_shots: OpenAuthorizedShots,
    presentations: HostProjectilePresentations,
    allocator: NetworkIdAllocator,
    replicable: ReplicableSet,
    replication: ServerReplication,
    observer: Observer,
    shot_id: ShotId,
    visual: EntityId,
    network_id: u32,
    tick: u32,
    /// Whether the observer acknowledges what it receives.
    acking: bool,
    /// The flight's tombstone reason, once the observer received it.
    tombstone: Option<u8>,
}

impl HostSeatRig {
    fn new(shot: AuthorizedShot, launch: RemoteProjectilePresentationLaunch) -> Self {
        let mut registry = EntityRegistry::new();
        let shot = AuthorizedShot {
            pawn: registry.spawn(Transform::default()),
            weapon: registry.spawn(Transform::default()),
            ..shot
        };
        let shot_id = shot.shot_id;
        let mut open_shots = OpenAuthorizedShots::new();
        open_shots.record(shot, FIRING_CLIENT);
        let mut allocator = NetworkIdAllocator::new();
        let mut replicable = ReplicableSet::new();
        let mut replication = ServerReplication::new();
        replication.register_client(OBSERVING_CLIENT);
        let mut presentations = HostProjectilePresentations::default();
        presentations.spawn_remote(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut replication,
            &launch,
            FIRE_TICK,
        );
        let visual = *presentations.flights.keys().next().expect("one flight");
        let network_id = allocator.network_id_for_entity(visual).unwrap().0;
        let mut rig = Self {
            registry,
            open_shots,
            presentations,
            allocator,
            replicable,
            replication,
            observer: Observer::new(),
            shot_id,
            visual,
            network_id,
            tick: FIRE_TICK,
            acking: true,
            tombstone: None,
        };
        rig.advance_and_publish();
        rig
    }

    /// A straight-line bolt fired -Z from the origin at 4 m/s with a 1 s
    /// lifetime and 12 m range, so its nominal end is z = -4; it carries a
    /// trail, a follow light and an impact light.
    fn straight() -> Self {
        let shot_id = ShotId::from_parts(4, 42, postretro_foundation::ActivationLane::Primary, 0);
        let mut projectile = descriptor();
        projectile.visual.trail = Some(ProjectileTrailVisual {
            sprite: "sprites/projectiles/trail.png".to_string(),
            rate: 20.0,
            lifetime: 0.3,
            burst: None,
            spread: 0.0,
            velocity: [0.0; 3],
            buoyancy: 0.0,
            drag: 0.0,
            size_over_lifetime: vec![0.2, 0.0],
            opacity_over_lifetime: vec![1.0, 0.0],
            color: [1.0; 3],
            spin_rate: 0.0,
            spin_animation: None,
        });
        projectile.visual.light = Some(ProjectileLight {
            color: [0.2, 0.7, 1.0],
            intensity: 2.5,
            falloff_range: 6.0,
            falloff_model: postretro_foundation::FalloffKind::InverseSquared,
            follow_glow: false,
        });
        projectile.visual.impact_light = Some(impact_light());
        Self::new(
            shot(shot_id, 12.0, None),
            RemoteProjectilePresentationLaunch {
                action: None,
                model_scale: 1.0,
                owner_client_id: FIRING_CLIENT,
                shot_id,
                origin: Vec3::ZERO,
                direction: Vec3::NEG_Z,
                range: 12.0,
                descriptor_class: "test_remote_projectile".to_string(),
                projectile,
            },
        )
    }

    /// A client splash shot fired +X from the origin at one metre a host
    /// tick, with its marched flight.
    fn marched(range: f32) -> Self {
        let shot_id = ShotId::from_parts(4, 42, postretro_foundation::ActivationLane::Primary, 0);
        let mut projectile = descriptor();
        projectile.speed = 60.0;
        projectile.lifetime_ms = 10_000.0;
        projectile.visual.impact_light = Some(impact_light());
        Self::new(
            shot(
                shot_id,
                range,
                Some(SplashDescriptor {
                    knockback: None,
                    radius: 2.0,
                    min_fraction: 0.0,
                    self_damage: true,
                }),
            ),
            RemoteProjectilePresentationLaunch {
                action: None,
                model_scale: 1.0,
                owner_client_id: FIRING_CLIENT,
                shot_id,
                origin: Vec3::ZERO,
                direction: Vec3::X,
                range,
                descriptor_class: "test_remote_projectile".to_string(),
                projectile,
            },
        )
    }

    fn advance_and_publish(&mut self) {
        self.presentations.advance(
            &mut self.registry,
            &mut self.allocator,
            &mut self.replicable,
            &mut self.replication,
            &self.open_shots,
            TICK_DT,
        );
        self.replication.ingest_tick(produce_owned_snapshots(
            &self.registry,
            &self.replicable,
            &mut self.allocator,
            &MovementOwners::new(),
            &HostCommandQueues::new(),
        ));
        self.presentations.mark_current_poses_ingested();
        if let Some(reason) = self.observer.receive(
            &mut self.replication,
            self.tick,
            self.network_id,
            self.acking,
        ) {
            self.tombstone = Some(reason);
        }
    }

    /// One host tick with no march: the flight advances, then the observer
    /// receives this tick's snapshot.
    fn tick(&mut self) {
        self.tick += 1;
        self.advance_and_publish();
    }

    /// One host tick: open marches step against `world` and may release,
    /// then the flight advances and the observer receives the snapshot.
    fn march_tick(&mut self, world: &CombinedCollisionWorld<'_>) -> Vec<Released> {
        self.tick += 1;
        let released = crate::splash_march::step_and_release(
            &mut self.registry,
            postretro_entities::LiveFriendlyFire::engine_defaults(),
            world,
            &crate::scripting_systems::hit_zones::HitZoneStore::new(),
            0.0,
            &self.allocator,
            &mut self.open_shots,
            self.tick,
            &mut |_| {},
        );
        for released in &released {
            self.presentations
                .note_march_release(released.shot_id, released.march_release());
        }
        self.advance_and_publish();
        released
    }

    fn declare(&mut self, records: Vec<HitRecord>) {
        assert!(self.open_shots.bind_splash_declaration(
            self.shot_id,
            &HitDeclaration {
                shot_id: crate::wire_convert::shot_id_to_wire(self.shot_id),
                records,
                client_tick: 0,
            },
        ));
    }

    fn position(&self) -> Vec3 {
        self.registry
            .get_component::<Transform>(self.visual)
            .expect("the flight stays until acknowledged")
            .position
    }

    fn draws(&self) -> bool {
        self.registry.presentation().draws(self.visual)
    }

    /// The flight's published end: its despawn reason, once it began.
    fn end_reason(&self) -> Option<u8> {
        match self.presentations.flights.get(&self.visual) {
            Some(PresentationFlight::StraightLine {
                endpoint: Some(endpoint),
                ..
            }) => Some(endpoint.reason),
            _ => None,
        }
    }

    /// Host impact flashes: lights that are not the flight's follow light.
    fn host_flashes(&self) -> Vec<Vec3> {
        self.registry
            .iter_with_kind(ComponentKind::Light)
            .filter(|(id, _)| *id != self.visual)
            .map(|(id, _)| {
                let light = self.registry.get_component::<LightComponent>(id).unwrap();
                assert!(!light.follow_transform, "an impact flash stays put");
                Vec3::from_array(light.origin)
            })
            .collect()
    }

    /// Run host ticks until the flight retires and the observer's render tick
    /// has passed its last sample; `frame` runs the observer each tick.
    fn run_to_retirement(&mut self, world: &CombinedCollisionWorld<'_>) {
        for _ in 0..30 {
            if !self.registry.exists(self.visual)
                && !self.observer.maps(self.network_id)
                && self.tombstone.is_some()
            {
                break;
            }
            let _ = self.march_tick(world);
            self.observer_frame();
        }
        assert!(
            !self.registry.exists(self.visual),
            "the host flight retired"
        );
        assert!(
            !self.observer.maps(self.network_id),
            "the observer flight retired"
        );
    }

    fn observer_frame(&mut self) {
        self.observer
            .frame(f64::from(self.tick) - Observer::RENDER_DELAY_TICKS);
    }

    /// The impact cue the host publishes for a released march
    /// (`finish_hit_declaration`): its blast, its deciding tick, and the
    /// flight it names.
    fn impact_cue(&self, released: &Released) -> WeaponCue {
        let blast = released.result.projectile_contact.expect("a blast");
        WeaponCue {
            shot_id: crate::wire_convert::shot_id_to_wire(released.shot_id),
            kind: WeaponCueKind::Impact,
            sound: Some("impact".into()),
            additional_sound: None,
            alias: None,
            anchor: WeaponCueAnchor::Contacts(vec![WeaponCueContact {
                point: blast.to_array(),
                normal: [-1.0, 0.0, 0.0],
                target: None,
            }]),
            tick: crate::observer_cue_tick(released.deciding_tick),
            projectile: self.presentations.presentation_for_shot(released.shot_id),
            damaged_pawns: Vec::new(),
        }
    }
}

fn shot(shot_id: ShotId, range: f32, splash: Option<SplashDescriptor>) -> AuthorizedShot {
    let marched = splash.is_some();
    AuthorizedShot {
        sounds: None,
        action: None,
        source_weapon: None,
        knockback: None,
        shot_id,
        pawn: EntityId::from_raw(0),
        pawn_life: 0,
        pawn_faction: None,
        weapon: EntityId::from_raw(0),
        fire_tick: FIRE_TICK,
        damage: 10.0,
        range,
        pellet_count: 1,
        credit_source: "weapon.test.remote".to_string(),
        splash,
        projectile_radius: marched.then_some(0.0),
        projectile_direction: marched.then_some(Vec3::X),
        projectile_speed: marched.then_some(60.0),
        projectile_lifetime_seconds: marched.then_some(10.0),
        projectile_tick_seconds: marched.then_some(TICK_DT),
        splash_on_path_tolerance: marched.then_some(0.25),
        is_projectile: true,
        fire_origin: Vec3::ZERO,
        facing_yaw: 0.0,
        timeout_budget_ticks: 180,
        melee: None,
        damage_type: None,
    }
}

fn wall_at_x(x: f32) -> CollisionWorld {
    CollisionWorld::from_triangles_for_test(
        vec![
            Vec3::new(x, -2.0, -2.0),
            Vec3::new(x, 2.0, -2.0),
            Vec3::new(x, 2.0, 2.0),
            Vec3::new(x, -2.0, 2.0),
        ],
        vec![[0, 1, 2], [0, 2, 3]],
    )
}

fn world_point(x: f32) -> HitRecord {
    HitRecord {
        normal: [-1.0, 0.0, 0.0],
        target: crate::PRESENTATION_CONTACT_TARGET,
        point: [x, 0.0, 0.0],
        zone: None,
    }
}

fn near(a: Vec3, b: Vec3) -> bool {
    a.distance(b) <= EPSILON
}

// AC 56: a client's HIT reaches the host ahead of the shot's flight, which
// trails the client by the input buffer. The host draws the flight flying on
// at its speed, never jumping to the contact, and stops drawing it (body,
// trail and follow light, read through the presentation surface) on the frame
// it reaches the contact, flashing there once, while the entity keeps
// replicating its contact pose until the observer acknowledges it; only then
// does its contact tombstone publish.
#[test]
fn host_stops_drawing_a_client_shot_on_its_contact_frame_and_replicates_it_until_acked() {
    let mut rig = HostSeatRig::straight();
    for _ in 0..10 {
        rig.tick();
    }
    let surface = rig.registry.presentation();
    assert!(surface.draws(rig.visual), "the flight draws in flight");
    for kind in [
        ComponentKind::SpriteVisual,
        ComponentKind::BillboardEmitter,
        ComponentKind::Light,
    ] {
        assert!(
            surface.iter_with_kind(kind).any(|(id, _)| id == rig.visual),
            "{kind:?} draws in flight"
        );
    }

    // The HIT reaches the host while its flight trails the contact by about
    // the input buffer: two and a half ticks of travel.
    let contact = rig.position() + Vec3::NEG_Z * (2.5 * STRAIGHT_STEP);
    rig.acking = false;
    let presentation = rig
        .presentations
        .note_contact(&rig.registry, rig.shot_id, contact, TICK_DT)
        .expect("the HIT names the flight");
    assert_eq!(presentation.network_id, NetworkId(rig.network_id));
    assert_eq!(presentation.arrival_ticks, 2, "two ticks of flight to go");
    assert!(presentation.presents_on_arrival);
    rig.open_shots.retire(rig.shot_id);

    // It flies on at its speed, drawn and unflashed, never jumping.
    let mut previous = rig.position();
    for _ in 0..presentation.arrival_ticks {
        rig.tick();
        let position = rig.position();
        assert!(
            (previous.z - position.z - STRAIGHT_STEP).abs() <= EPSILON,
            "one ordinary step: {previous} -> {position}"
        );
        assert!(rig.draws(), "drawn short of the contact");
        assert!(
            rig.host_flashes().is_empty(),
            "no flash short of the contact"
        );
        assert_eq!(rig.end_reason(), None, "no end short of the contact");
        previous = position;
    }
    rig.tick();

    // The arrival frame: at the contact within one step, undrawn on every
    // draw path, flashed once there.
    assert!(rig.registry.exists(rig.visual), "still live and replicated");
    assert!(near(rig.position(), contact), "its end pose is the contact");
    assert!(
        previous.distance(contact) <= STRAIGHT_STEP + EPSILON,
        "the last step is at most one tick of travel"
    );
    assert_eq!(rig.end_reason(), Some(PROJECTILE_CONTACT_DESPAWN_REASON));
    let surface = rig.registry.presentation();
    assert!(!surface.draws(rig.visual));
    for kind in [
        ComponentKind::SpriteVisual,
        ComponentKind::BillboardEmitter,
        ComponentKind::Light,
    ] {
        assert!(
            surface.iter_with_kind(kind).all(|(id, _)| id != rig.visual),
            "{kind:?} stops drawing on the contact frame"
        );
    }
    let flashes = rig.host_flashes();
    assert_eq!(flashes.len(), 1, "one host flash");
    assert!(near(flashes[0], contact), "flashed at the contact");
    let observed = rig
        .observer
        .client
        .entity_for_network_id(NetworkId(rig.network_id))
        .expect("the observer maps the flight");
    assert!(
        near(
            rig.observer
                .registry
                .get_component::<Transform>(observed)
                .unwrap()
                .position,
            contact
        ),
        "the contact pose replicated"
    );

    // Unacknowledged, the flight stays live and undrawn.
    for _ in 0..3 {
        rig.tick();
        assert!(rig.registry.exists(rig.visual));
        assert!(rig.replicable.contains(rig.visual));
        assert!(!rig.draws());
        assert_eq!(rig.tombstone, None);
    }
    rig.acking = true;
    for _ in 0..3 {
        rig.tick();
    }
    assert!(!rig.registry.exists(rig.visual));
    assert_eq!(rig.tombstone, Some(PROJECTILE_CONTACT_DESPAWN_REASON));
    assert_eq!(rig.host_flashes().len(), 1, "no second host flash");
}

// A contact a whole number of steps ahead, where measuring the distance again
// each tick could round onto either side of a step boundary: the flight
// arrives on exactly the tick its impact cue names (intake plus
// `arrival_ticks`), never one early or late, and no step exceeds one tick of
// travel.
#[test]
fn contact_a_whole_number_of_steps_ahead_arrives_on_the_tick_its_cue_names() {
    let mut rig = HostSeatRig::straight();
    for _ in 0..10 {
        rig.tick();
    }
    let contact = rig.position() + Vec3::NEG_Z * (2.0 * STRAIGHT_STEP);
    let presentation = rig
        .presentations
        .note_contact(&rig.registry, rig.shot_id, contact, TICK_DT)
        .expect("the HIT names the flight");
    assert!(
        (1..=2).contains(&presentation.arrival_ticks),
        "one or two ticks short of the contact: {}",
        presentation.arrival_ticks
    );
    rig.open_shots.retire(rig.shot_id);
    let intake_tick = rig.tick + 1;
    let mut previous = rig.position();
    let mut arrived_on = None;
    for _ in 0..=presentation.arrival_ticks + 2 {
        rig.tick();
        if !rig.registry.exists(rig.visual) {
            break;
        }
        let position = rig.position();
        assert!(
            previous.distance(position) <= STRAIGHT_STEP + EPSILON,
            "at most one tick of travel: {previous} -> {position}"
        );
        if arrived_on.is_none() && rig.end_reason().is_some() {
            arrived_on = Some(rig.tick);
            assert!(near(position, contact), "it arrives at the contact");
            assert!(!rig.draws());
        }
        previous = position;
    }
    assert_eq!(
        arrived_on,
        Some(intake_tick + presentation.arrival_ticks),
        "the arrival tick is the one the cue names"
    );
    assert_eq!(rig.host_flashes().len(), 1, "one host flash");
}

// A HIT reaching the host after its flight flew past the contact (a lost and
// resent HIT) ends the flight on the intake tick, stepped back to the contact,
// flashed there once.
#[test]
fn late_hit_behind_its_flight_ends_it_at_the_contact_on_the_intake_tick_once() {
    let mut rig = HostSeatRig::straight();
    for _ in 0..10 {
        rig.tick();
    }
    let contact = rig.position() + Vec3::Z * (1.5 * STRAIGHT_STEP);
    let presentation = rig
        .presentations
        .note_contact(&rig.registry, rig.shot_id, contact, TICK_DT)
        .expect("the HIT names the flight");
    assert_eq!(
        presentation.arrival_ticks, 0,
        "it arrives on the intake tick"
    );
    rig.open_shots.retire(rig.shot_id);
    rig.tick();

    assert!(near(rig.position(), contact), "stepped back to the contact");
    assert!(!rig.draws());
    assert_eq!(rig.end_reason(), Some(PROJECTILE_CONTACT_DESPAWN_REASON));
    let flashes = rig.host_flashes();
    assert_eq!(flashes.len(), 1, "one host flash");
    assert!(near(flashes[0], contact), "flashed at the contact");
    for _ in 0..4 {
        rig.tick();
    }
    assert!(
        !rig.registry.exists(rig.visual),
        "retired once acknowledged"
    );
    assert_eq!(rig.tombstone, Some(PROJECTILE_CONTACT_DESPAWN_REASON));
    assert_eq!(rig.host_flashes().len(), 1, "no second host flash");
}

/// A client direct shot's `impact` emission on `contact`, as HIT ingestion
/// hands it to the frame.
fn impact_emission(shot_id: ShotId, contact: Vec3) -> WeaponEmission {
    WeaponEmission {
        sounds: None,
        action: None,
        shot_id: Some(shot_id),
        address: "impact",
        emitter: Emitter::Contacts(vec![ImpactContact::new(contact, Vec3::Z, None)]),
        weapon: None,
        shooter: None,
    }
}

// AC 56: the host's burst, impact sound and named events (its `impact`
// emission) present with the flash on the frame the flight reaches the
// contact, never at HIT intake; an impact with no flight to wait on (a
// hitscan's) passes through on its own frame.
#[test]
fn host_holds_a_client_shot_impact_until_its_flight_reaches_the_contact() {
    let mut rig = HostSeatRig::straight();
    for _ in 0..10 {
        rig.tick();
    }
    let contact = rig.position() + Vec3::NEG_Z * (2.5 * STRAIGHT_STEP);
    let presentation = rig
        .presentations
        .note_contact(&rig.registry, rig.shot_id, contact, TICK_DT)
        .expect("the HIT names the flight");
    assert!(presentation.presents_on_arrival);
    rig.open_shots.retire(rig.shot_id);
    let hitscan_shot = ShotId::from_parts(5, 43, postretro_foundation::ActivationLane::Primary, 0);
    let hitscan = impact_emission(hitscan_shot, Vec3::new(9.0, 0.0, 0.0));
    let mut impacts = vec![impact_emission(rig.shot_id, contact), hitscan.clone()];
    let mut bursts = Vec::new();

    for tick in 0..=presentation.arrival_ticks + 1 {
        rig.tick();
        rig.presentations
            .present_impacts_on_arrival(&mut rig.registry, &mut impacts);
        rig.registry
            .drain_impact_particle_requests_into(&mut bursts);
        let flashes = rig.host_flashes();
        match tick {
            0 => {
                assert_eq!(
                    impacts,
                    std::slice::from_ref(&hitscan),
                    "only the hitscan presents"
                );
                assert!(bursts.is_empty(), "no burst at intake");
                assert!(flashes.is_empty());
            }
            tick if tick < presentation.arrival_ticks => {
                assert!(impacts.is_empty(), "held short of the contact");
                assert!(bursts.is_empty());
                assert!(flashes.is_empty());
            }
            tick if tick == presentation.arrival_ticks => {
                assert_eq!(impacts, [impact_emission(rig.shot_id, contact)]);
                let [burst] = bursts.as_slice() else {
                    panic!("one burst on the arrival frame, got {bursts:?}");
                };
                assert!(near(burst.point, contact), "burst at the contact");
                assert_eq!(flashes.len(), 1, "flashed on the same frame");
                assert!(!rig.draws());
            }
            _ => {
                assert!(impacts.is_empty(), "released once");
                assert!(bursts.is_empty(), "burst once");
            }
        }
        impacts.clear();
    }
}

/// AC 57: a shot retired with no contact after `retire_after` ticks of flight
/// keeps flying to its nominal end (z = -4), publishes that end unflashed with
/// the default reason, and stays drawn while it flies.
fn no_contact_flight_reaches_its_nominal_end(retire_after: u32) {
    let mut rig = HostSeatRig::straight();
    for _ in 0..retire_after {
        rig.tick();
    }
    rig.open_shots.retire(rig.shot_id);
    let mut previous = rig.position();
    let mut ended_at = None;
    for _ in 0..120 {
        rig.tick();
        if !rig.registry.exists(rig.visual) {
            break;
        }
        let position = rig.position();
        match rig.end_reason() {
            None => {
                assert!(position.z < previous.z, "still flying: {position}");
                assert!(rig.draws(), "drawn while it flies");
            }
            Some(reason) => {
                assert_eq!(reason, 0, "no contact");
                ended_at.get_or_insert(position);
            }
        }
        previous = position;
    }
    let end = ended_at.expect("the endpoint published");
    assert!(near(end, Vec3::new(0.0, 0.0, -4.0)), "nominal end: {end}");
    assert!(
        !rig.registry.exists(rig.visual),
        "retired once acknowledged"
    );
    assert_eq!(rig.tombstone, Some(0));
    assert!(rig.host_flashes().is_empty(), "expiry never flashes");
}

// The client's empty declaration retires the open shot a few ticks before the
// host flight reaches its end.
#[test]
fn shot_retired_by_an_early_empty_declaration_flies_to_its_nominal_end_before_publishing() {
    no_contact_flight_reaches_its_nominal_end(55);
}

// A FIRE admitted late flies on the host behind the client by its lateness, so
// the empty declaration retires the shot almost at once.
#[test]
fn late_admitted_fire_retired_at_once_flies_to_its_nominal_end_before_publishing() {
    no_contact_flight_reaches_its_nominal_end(1);
}

// AC 52 (host): a blast at the march's cursor flashes once at the blast on its
// release, stops drawing the flight there, and publishes the contact reason so
// an observer without the cue also flashes there: on the tick the march
// reaches the wall, or once the declaration binds to a march that already
// stood at the wall (O23).
#[test]
fn marched_flight_ending_at_its_blast_flashes_once_there_with_the_contact_reason() {
    let wall = wall_at_x(8.0);
    let world = CombinedCollisionWorld::static_only(&wall, MovingBody::Nobody);
    let blast = Vec3::new(8.0, 0.0, 0.0);

    let mut rig = HostSeatRig::marched(30.0);
    rig.acking = false;
    rig.declare(vec![world_point(8.0)]);
    while rig.march_tick(&world).is_empty() {
        assert!(rig.draws(), "drawn while it flies");
        assert!(rig.host_flashes().is_empty());
    }
    assert!(near(rig.position(), blast));
    assert!(!rig.draws(), "stops drawing on the release frame");
    assert_eq!(rig.end_reason(), Some(PROJECTILE_CONTACT_DESPAWN_REASON));
    assert_eq!(rig.host_flashes(), [blast]);

    // The march reaches the wall before the declaration binds.
    let mut rig = HostSeatRig::marched(30.0);
    rig.acking = false;
    let mut resolved = false;
    for _ in 0..12 {
        assert!(rig.march_tick(&world).is_empty(), "no declaration yet");
        resolved |= rig
            .open_shots
            .march(rig.shot_id)
            .is_some_and(|march| march.resolved());
        if resolved {
            assert!(near(rig.position(), blast), "stands at the wall");
            assert!(!rig.draws(), "stops drawing at the wall contact");
        }
        assert_eq!(rig.end_reason(), None, "its end waits for the release");
        assert!(rig.host_flashes().is_empty(), "no flash before the blast");
    }
    assert!(resolved, "the march reached the wall");
    rig.declare(vec![world_point(8.0)]);
    assert!(!rig.march_tick(&world).is_empty());
    assert!(near(rig.position(), blast));
    assert_eq!(rig.end_reason(), Some(PROJECTILE_CONTACT_DESPAWN_REASON));
    assert_eq!(rig.host_flashes(), [blast], "one flash, on the release");
    rig.acking = true;
    rig.run_to_retirement(&world);
    assert_eq!(rig.tombstone, Some(PROJECTILE_CONTACT_DESPAWN_REASON));
    assert_eq!(rig.host_flashes().len(), 1, "never twice");
}

// AC 52 (host): a declared point the march passed before its declaration bound
// lands behind the flight. The flight ends where it stands, never snapping
// back; the host flashes once at the blast, never at the end pose, and the end
// publishes without the contact reason, so no observer flashes there.
#[test]
fn marched_flight_standing_past_its_blast_flashes_once_at_the_blast_never_at_its_end() {
    let wall = wall_at_x(8.0);
    let world = CombinedCollisionWorld::static_only(&wall, MovingBody::Nobody);
    let mut rig = HostSeatRig::marched(30.0);
    rig.acking = false;
    for _ in 0..5 {
        assert!(rig.march_tick(&world).is_empty());
    }
    let stands = rig.position();
    assert!(near(stands, Vec3::new(5.0, 0.0, 0.0)));
    rig.declare(vec![world_point(4.0)]);
    assert!(!rig.march_tick(&world).is_empty(), "the march passed 4 m");
    assert!(near(rig.position(), stands), "no snap back");
    assert!(!rig.draws(), "stops drawing on the blast's frame");
    assert_eq!(rig.end_reason(), Some(0));
    assert_eq!(rig.host_flashes(), [Vec3::new(4.0, 0.0, 0.0)]);
}

// A refused shot sets off no blast: the flight ends at the march's last
// cursor, here the end of its range, drawn and with no flash. One whose march
// struck the wall before an empty declaration stopped drawing there and ends
// there, unflashed.
#[test]
fn marched_flight_of_a_refused_shot_ends_at_the_last_cursor_unflashed() {
    let wall = wall_at_x(8.0);
    let world = CombinedCollisionWorld::static_only(&wall, MovingBody::Nobody);
    let mut rig = HostSeatRig::marched(5.5);
    rig.acking = false;
    // Off the host's path: only the host's own contact could count, and the
    // range ends before the wall.
    rig.declare(vec![HitRecord {
        point: [4.0, 0.0, 2.0],
        ..world_point(4.0)
    }]);
    for _ in 0..60 {
        if !rig.march_tick(&world).is_empty() {
            break;
        }
    }
    assert!(near(rig.position(), Vec3::new(5.5, 0.0, 0.0)));
    assert!(rig.draws(), "no contact: drawn at its end");
    assert_eq!(rig.end_reason(), Some(0));
    assert!(rig.host_flashes().is_empty());

    let mut rig = HostSeatRig::marched(30.0);
    rig.acking = false;
    for _ in 0..10 {
        assert!(rig.march_tick(&world).is_empty());
    }
    rig.declare(Vec::new());
    assert!(!rig.march_tick(&world).is_empty(), "refused on binding");
    assert!(near(rig.position(), Vec3::new(8.0, 0.0, 0.0)));
    assert!(!rig.draws());
    assert_eq!(rig.end_reason(), Some(0));
    assert!(rig.host_flashes().is_empty());
}

// P32 / O23: a client splash rocket's flight steps with the host march, never
// passes the wall, and stops drawing at the march's wall contact. The door
// closing behind it takes the blast once the declaration binds: the host
// flashes once at the door, and the flight's end stays at the wall without the
// contact reason.
#[test]
fn client_splash_flight_follows_the_march_and_flashes_once_at_a_blast_behind_it() {
    use crate::collision::test_movers::{DoorPoses, door_slab};

    let mut rig = HostSeatRig::marched(30.0);
    let wall = wall_at_x(8.0);
    let movers = [door_slab(3, 0.1, 4.0, 3.0)];
    let mut poses = DoorPoses::default();
    let mut flight_end = None;
    let mut released_on = None;
    for _ in 0..12 {
        if rig.tick + 1 == FIRE_TICK + 7 {
            poses.set(3, Vec3::new(5.0, -2.0, 0.0), glam::Quat::IDENTITY);
        }
        if rig.tick + 1 == FIRE_TICK + 10 {
            // The client saw the door close in front of it (P20); its
            // declaration arrives after the march reached the wall.
            rig.declare(vec![world_point(4.9)]);
        }
        let world = CombinedCollisionWorld::new(&wall, &movers, &poses, MovingBody::Nobody);
        let released = rig.march_tick(&world);
        if let [released] = released.as_slice() {
            let blast = released.result.projectile_contact.expect("a blast");
            assert!(near(blast, Vec3::new(4.9, 0.0, 0.0)));
            released_on = Some(rig.tick);
            assert_eq!(rig.host_flashes(), [blast], "flashed at the door");
        } else {
            assert!(rig.host_flashes().is_empty(), "no flash before release");
        }
        if !rig.registry.exists(rig.visual) {
            break;
        }
        let position = rig.position();
        assert!(
            position.x <= 8.0 + 1.0e-4,
            "never past the wall: {position}"
        );
        if let Some(march) = rig.open_shots.march(rig.shot_id) {
            assert!(
                near(position, march.cursor()),
                "the flight stands at the march cursor"
            );
            if march.resolved() {
                flight_end.get_or_insert(position);
                assert!(!rig.draws(), "stops drawing at the wall");
            } else {
                assert!(rig.draws());
            }
        }
    }
    assert_eq!(released_on, Some(FIRE_TICK + 10), "released on binding");
    let end = flight_end.expect("the march reached the wall");
    assert!(near(end, Vec3::new(8.0, 0.0, 0.0)), "{end}");
    let world = CombinedCollisionWorld::new(&wall, &movers, &poses, MovingBody::Nobody);
    rig.run_to_retirement(&world);
    assert_eq!(rig.tombstone, Some(0), "its end is not the blast");
    assert_eq!(rig.host_flashes().len(), 1, "never twice");
}

/// Run a client splash shot to retirement with one observer: the declaration
/// binds before the march (or after it stood `bind_after` ticks), and its
/// impact cue reaches the observer when `deliver_cue`. Returns the observer's
/// flashes and the blast.
fn observed_splash(
    bind_after: u32,
    declared: f32,
    deliver_cue: bool,
) -> (Vec<Vec3>, Vec3, Option<u8>) {
    let wall = wall_at_x(8.0);
    let world = CombinedCollisionWorld::static_only(&wall, MovingBody::Nobody);
    let mut rig = HostSeatRig::marched(30.0);
    let mut blast = None;
    for step in 0..40 {
        if step == bind_after {
            rig.declare(vec![world_point(declared)]);
        }
        let released = rig.march_tick(&world);
        if let [released] = released.as_slice() {
            blast = released.result.projectile_contact;
            if deliver_cue {
                let cue = rig.impact_cue(released);
                assert_eq!(cue.projectile, Some(NetworkId(rig.network_id)));
                rig.observer.client.hold_observer_weapon_cues([cue]);
            }
        }
        rig.observer_frame();
        if blast.is_some() && rig.tombstone.is_some() && !rig.observer.maps(rig.network_id) {
            break;
        }
    }
    assert!(
        !rig.observer.maps(rig.network_id),
        "the observer retired it"
    );
    assert_eq!(rig.host_flashes().len(), 1, "the host flashed once");
    (rig.observer.flashes, blast.expect("a blast"), rig.tombstone)
}

// AC 52 (observers, O23): a client splash flashes once at its blast on an
// observing client, through its matched impact cue or, without one, through
// the contact tombstone of a flight ending at the blast; also when the march
// resolves before the declaration binds.
#[test]
fn observer_flashes_a_client_splash_once_at_its_blast() {
    for (bind_after, label) in [(0, "bound before the march"), (12, "march resolved first")] {
        for deliver_cue in [true, false] {
            let (flashes, blast, tombstone) = observed_splash(bind_after, 8.0, deliver_cue);
            assert_eq!(
                tombstone,
                Some(PROJECTILE_CONTACT_DESPAWN_REASON),
                "{label}"
            );
            assert_eq!(flashes.len(), 1, "{label}, cue {deliver_cue}: {flashes:?}");
            assert!(near(flashes[0], blast), "{label}: at the blast");
        }
    }
}

// AC 52 (observers, O23): a flight standing past its blast at release flashes
// once at the blast through its matched cue, and never at its end pose: its
// tombstone carries no contact reason.
#[test]
fn observer_never_flashes_a_client_splash_at_an_end_pose_past_its_blast() {
    let (flashes, blast, tombstone) = observed_splash(5, 4.0, true);
    assert!(near(blast, Vec3::new(4.0, 0.0, 0.0)));
    assert_eq!(tombstone, Some(0));
    assert_eq!(flashes.len(), 1, "{flashes:?}");
    assert!(near(flashes[0], blast), "at the blast: {flashes:?}");

    let (flashes, _, _) = observed_splash(5, 4.0, false);
    assert!(
        flashes.is_empty(),
        "no flash at the end pose without the cue: {flashes:?}"
    );
}

// A shot that ends on a sky face leaves no impact on any peer: its flight stops
// there, not at its nominal end beyond, and no one flashes.
#[test]
fn a_flight_that_ends_on_sky_stops_there_unflashed_for_host_and_observer() {
    let empty = CollisionWorld::new();
    let nothing = CombinedCollisionWorld::static_only(&empty, MovingBody::Nobody);
    let mut rig = HostSeatRig::straight();
    let contact = Vec3::NEG_Z * (4.5 * STRAIGHT_STEP);
    let on_sky = ProjectileContact {
        point: contact,
        on_sky: true,
    };
    rig.presentations
        .note_contact(&rig.registry, rig.shot_id, on_sky, TICK_DT)
        .expect("the HIT names the flight");
    rig.open_shots.retire(rig.shot_id);
    while rig.end_reason().is_none() {
        rig.tick();
        rig.observer_frame();
        assert!(rig.position().z >= contact.z - EPSILON);
    }
    assert!(near(rig.position(), contact));
    assert!(!rig.draws(), "it stops drawing at the sky");
    rig.run_to_retirement(&nothing);
    assert_eq!(rig.tombstone, Some(0), "no contact reason to flash from");
    assert!(rig.host_flashes().is_empty());
    assert!(rig.observer.flashes.is_empty());

    let sky = SurfacedLevel::default()
        .with_pane(Vec3::X, 8.0, 0.1, TextureSurface::Sky)
        .build();
    let world = CombinedCollisionWorld::static_only(&sky, MovingBody::Nobody);
    let mut rig = HostSeatRig::marched(30.0);
    rig.declare(vec![world_point(8.0)]);
    while rig.march_tick(&world).is_empty() {
        rig.observer_frame();
    }
    assert!(near(rig.position(), Vec3::X * 8.0));
    assert!(!rig.draws());
    rig.run_to_retirement(&world);
    assert_eq!(rig.tombstone, Some(0));
    assert!(rig.host_flashes().is_empty());
    assert!(rig.observer.flashes.is_empty());
}
