// What an observer's cue says its contacts struck: live, removed and unknown
// bodies, the way the shot flew, and a mover posed at the cue's tick.
// See: context/lib/networking.md §Presentation events vs. replicated state

use glam::Quat;
use postretro_entities::reactions::emitter::{ContactHit, Emitter, ImpactContact};
use postretro_entities::{KinematicMoverConfig, KinematicMoverMode};
use postretro_foundation::{ImpactParticleRequest, ImpactTarget};
use postretro_net::wire::{
    WeaponCue, WeaponCueAnchor, WeaponCueContact, WeaponCueKind, WireShotId,
};

use super::*;
use crate::collision::CollisionWorld;
use crate::collision::test_movers::{DoorPoses, door_slab};
use crate::netcode::weapon_cues::{
    ObserverScene, materialize_observer_weapon_cue, spawn_observer_impact_bursts,
};
use crate::removed_bodies::MAX_REMOVED_BODIES;

const GRUNT: u32 = 30;
const DT: f32 = 1.0 / 60.0;

fn body(network_id: u32, class: &str) -> EntitySnapshot {
    let mut snapshot = entity(network_id, 0.0);
    snapshot.entity_class = Some(class.into());
    snapshot
}

struct Observer {
    registry: EntityRegistry,
    client: ClientReplication,
    sequence: u32,
}

impl Observer {
    fn new() -> Self {
        Self {
            registry: EntityRegistry::new(),
            client: ClientReplication::new(),
            sequence: 0,
        }
    }

    fn spawn(&mut self, network_id: u32, class: &str) {
        self.sequence += 1;
        receive(
            &mut self.client,
            &mut self.registry,
            &packet(self.sequence, vec![body(network_id, class)]),
            &mut NoPresentationBindings,
        );
        // As materializing its presentation does.
        self.client
            .cache_remote_entity_class(NetworkId(network_id), class);
    }

    fn remove(&mut self, network_id: u32) {
        self.sequence += 1;
        let mut raw = packet(self.sequence, vec![]);
        raw.records.push(tombstone(network_id));
        receive(
            &mut self.client,
            &mut self.registry,
            &raw,
            &mut NoPresentationBindings,
        );
    }

    fn deliver(
        &mut self,
        cue: WeaponCue,
    ) -> crate::netcode::weapon_cues::ObserverWeaponCueDelivery {
        materialize_observer_weapon_cue(cue, &self.client, &mut self.registry, &[])
            .expect("a valid cue")
    }

    fn contact_on(&mut self, target: Option<u32>) -> ImpactContact {
        let delivery = self.deliver(cue(vec![([0.0, 0.0, -4.0], target)]));
        let Emitter::Contacts(mut contacts) = delivery.emitter else {
            panic!("a contact cue");
        };
        contacts.remove(0)
    }
}

/// A hitscan's impact cue of tick 40, fired from the origin.
fn cue(contacts: Vec<([f32; 3], Option<u32>)>) -> WeaponCue {
    WeaponCue {
        shot_id: WireShotId {
            pawn: 5,
            start_tick: 1,
            lane: 0,
            ordinal: 0,
        },
        kind: WeaponCueKind::Impact,
        sound: None,
        additional_sound: None,
        alias: None,
        anchor: WeaponCueAnchor::Contacts(
            contacts
                .into_iter()
                .map(|(point, target)| WeaponCueContact {
                    point,
                    normal: [0.0, 0.0, 1.0],
                    target: target.map(NetworkId),
                })
                .collect(),
        ),
        tick: 40,
        projectile: None,
        damaged_pawns: Vec::new(),
        weapon: Some("rifle".into()),
        damage_type: Some("kinetic".into()),
        origin: Some([0.0; 3]),
    }
}

#[test]
fn a_cue_names_what_a_removed_body_was_and_tells_an_unknown_body_from_the_world() {
    let mut observer = Observer::new();
    observer.spawn(GRUNT, "descriptor:grunt");
    let live = observer.contact_on(Some(GRUNT));
    assert!(matches!(live.hit, ContactHit::Entity(_)));
    assert_eq!(live.body.as_deref(), Some("grunt"));

    observer.remove(GRUNT);
    let removed = observer.contact_on(Some(GRUNT));
    assert_eq!(removed.hit, ContactHit::AbsentBody(GRUNT));
    assert_eq!(removed.body.as_deref(), Some("grunt"));

    let unknown = observer.contact_on(Some(999));
    assert_eq!(unknown.hit, ContactHit::AbsentBody(999));
    assert_eq!(unknown.body, None);

    let world = observer.contact_on(None);
    assert_eq!(world.hit, ContactHit::World);
    assert_eq!(world.body, None);
}

#[test]
fn a_projectile_presentation_is_never_remembered_as_a_body() {
    let mut observer = Observer::new();
    observer.spawn(GRUNT, "projectile:bolt");
    observer.client.despawn_all_mapped(&mut observer.registry);
    assert_eq!(observer.client.removed_body_count(), 0);
}

#[test]
fn removed_bodies_stay_bounded_and_none_outlive_an_unload_or_a_demotion() {
    let mut observer = Observer::new();
    for id in 100..100 + 2 * MAX_REMOVED_BODIES as u32 {
        observer.spawn(id, "descriptor:grunt");
        observer.remove(id);
        assert!(observer.client.removed_body_count() <= MAX_REMOVED_BODIES);
    }
    assert_eq!(observer.client.removed_body_count(), MAX_REMOVED_BODIES);
    let _ = observer.client.reset_for_level_unload();
    assert_eq!(observer.client.removed_body_count(), 0);

    // The demotion's own despawns are the last to retire a body.
    let mut observer = Observer::new();
    observer.spawn(GRUNT, "descriptor:grunt");
    observer.client.despawn_all_mapped(&mut observer.registry);
    observer.client.reset_for_demotion();
    assert_eq!(observer.client.removed_body_count(), 0);
    assert_eq!(observer.contact_on(Some(GRUNT)).body, None);
}

/// The bursts `cue` asks for on a frame drawing host tick `drawn`, with door 4
/// standing `live_x` along X now.
fn bursts(
    observer: &mut Observer,
    cue: WeaponCue,
    drawn: Option<f64>,
    live_x: f32,
) -> Vec<ImpactParticleRequest> {
    let delivery = observer.deliver(cue);
    let level = CollisionWorld::new();
    let doors = [door_slab(4, 0.25, 2.0, 1.0)];
    let live = DoorPoses::default().place(4, Vec3::X * live_x, Quat::IDENTITY);
    spawn_observer_impact_bursts(
        &mut observer.registry,
        &[delivery],
        &mut observer.client,
        &ObserverScene {
            level: &level,
            movers: &doors,
            poses: &live,
            render_server_tick: drawn,
            tick_dt: DT,
        },
    );
    let mut requests = Vec::new();
    observer
        .registry
        .drain_impact_particle_requests_into(&mut requests);
    requests
}

#[test]
fn a_late_cue_keeps_each_pellets_way_its_shot_and_how_late_it_is() {
    let mut observer = Observer::new();
    observer.registry.set_hit_age_secs(-0.02);
    let two_pellets = cue(vec![
        ([0.0, 0.0, -4.0], None),
        ([3.0, 0.0, -4.0], Some(999)),
    ]);

    let requests = bursts(&mut observer, two_pellets.clone(), Some(46.0), 50.0);

    let [first, second] = requests.as_slice() else {
        panic!("one burst a pellet, got {}", requests.len());
    };
    assert!(first.direction.abs_diff_eq(Vec3::NEG_Z, 1.0e-5));
    assert!(
        second
            .direction
            .abs_diff_eq(Vec3::new(0.6, 0.0, -0.8), 1.0e-5)
    );
    assert_eq!(first.target, ImpactTarget::World);
    assert_eq!(second.target, ImpactTarget::UnknownBody);
    for request in &requests {
        assert_eq!(request.shot.weapon.as_deref(), Some("rifle"));
        assert_eq!(request.shot.damage_type.as_deref(), Some("kinetic"));
        assert!((request.age_secs - (6.0 * DT - 0.02)).abs() < 1.0e-5);
    }
    assert_ne!(first.order, second.order);

    // A cue shown before the clock names a tick is as old as its frame, and one
    // with no origin leaves the way unknown.
    let mut no_origin = two_pellets;
    no_origin.origin = None;
    let requests = bursts(&mut observer, no_origin, None, 50.0);
    assert!((requests[0].age_secs + 0.02).abs() < 1.0e-5);
    assert_eq!(requests[0].direction, Vec3::ZERO);
}

#[test]
fn a_cue_on_a_door_finds_it_where_the_cues_own_tick_had_it() {
    let mut observer = Observer::new();
    for (server_tick, x) in [(40, 5.0), (46, 9.0)] {
        observer
            .client
            .mover_history
            .record(4, door_sample(server_tick, x));
    }
    // The door's near face at tick 40; it has since moved on.
    let mut on_the_door = cue(vec![([4.75, 1.0, 0.0], None)]);
    let WeaponCueAnchor::Contacts(contacts) = &mut on_the_door.anchor else {
        unreachable!("a contact cue");
    };
    contacts[0].normal = [-1.0, 0.0, 0.0];

    let requests = bursts(&mut observer, on_the_door.clone(), Some(46.0), 9.0);
    let struck = requests[0].mover.expect("the door is struck");
    assert_eq!(struck.mover_id, 4);
    assert!(struck.point.abs_diff_eq(Vec3::new(-0.25, 1.0, 0.0), 1.0e-4));

    on_the_door.tick = 46;
    let requests = bursts(&mut observer, on_the_door, Some(46.0), 9.0);
    assert_eq!(requests[0].mover, None, "the door stands elsewhere by then");
}

fn door_sample(server_tick: u32, x: f32) -> MoverHistorySample {
    MoverHistorySample {
        server_tick,
        pose: MoverPose {
            transform: Transform {
                position: Vec3::X * x,
                ..Transform::default()
            },
            linear_velocity: Vec3::ZERO,
            tick_delta: Vec3::ZERO,
            angular_velocity: Vec3::ZERO,
            tick_rotation_delta: Quat::IDENTITY,
            carry_yaw: false,
            tick_dt: DT,
        },
        phase: KinematicMoverComponent::new(
            4,
            KinematicMoverConfig {
                waypoints: vec![Vec3::ZERO],
                waypoint_names: vec!["a".into()],
                speed_mps: 0.0,
                wait_ms: 0.0,
                mode: KinematicMoverMode::Once,
                started: false,
                spin_axis: Vec3::ZERO,
                initial_spin_rate_rad_s: 0.0,
                spin_accel_rad_s2: 0.0,
                carry_yaw: false,
            },
        ),
    }
}
