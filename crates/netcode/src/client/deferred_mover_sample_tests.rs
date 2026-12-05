//! A mover sample that arrives ahead of the predicted tick waits in history.
//! Before an entry's first ack, snapshot arrival jitter can deliver a tick
//! past the clock. The mover keeps stepping on the clock from its older
//! sample, as replay seeds, and the waiting sample takes over once an apply's
//! target, or a live mover tick, reaches its tick: a steady mover draws
//! nothing.

use glam::Vec3;
use postretro_entities::{
    EntityId, EntityRegistry, KinematicMoverComponent, KinematicMoverConfig, KinematicMoverMode,
    Transform,
};
use postretro_net::wire::{
    ComponentPayload, EntityRecord, NetworkId, SnapshotMessage, WireTransform,
};

use super::tests::spawn_loaded_mover;
use super::{ClientReplication, PendingReseed};
use crate::kinematic_mover::advance_mover_phase_one_tick;
use crate::replication::kinematic_mover_state_to_wire;

const MOVER: u32 = 42;
const NET_ID: u32 = 7;
const TICK_DT: f32 = 0.1;
const BASE_TICK: u32 = 100;
const EPSILON: f32 = 1e-5;

/// The host's mover: the spawned loaded mover's path, started at rest on its
/// first segment.
fn host_phase() -> KinematicMoverComponent {
    KinematicMoverComponent::new(
        MOVER,
        KinematicMoverConfig {
            waypoints: vec![Vec3::ZERO, Vec3::X],
            waypoint_names: vec!["start".to_string(), "finish".to_string()],
            speed_mps: 1.0,
            wait_ms: 0.0,
            mode: KinematicMoverMode::PingPong,
            started: true,
            spin_axis: Vec3::Y,
            initial_spin_rate_rad_s: 0.0,
            spin_accel_rad_s2: 0.0,
            carry_yaw: false,
        },
    )
}

/// The host's mover payloads at `tick`: the phase after `tick − BASE_TICK`
/// host ticks, and its Transform anchor.
fn host_payloads_at(tick: u32) -> Vec<ComponentPayload> {
    let mut phase = host_phase();
    let mut transform = Transform::default();
    for _ in 0..tick - BASE_TICK {
        advance_mover_phase_one_tick(&mut phase, &mut transform, TICK_DT);
    }
    vec![
        ComponentPayload::Transform(WireTransform {
            position: transform.position.to_array(),
            rotation: transform.rotation.to_array(),
            scale: transform.scale.to_array(),
        }),
        ComponentPayload::KinematicMoverState(kinematic_mover_state_to_wire(&phase)),
    ]
}

fn host_position_at(tick: u32) -> Vec3 {
    let mut phase = host_phase();
    let mut transform = Transform::default();
    for _ in 0..tick - BASE_TICK {
        advance_mover_phase_one_tick(&mut phase, &mut transform, TICK_DT);
    }
    transform.position
}

fn snapshot(sequence: u32, server_tick: u32, records: Vec<EntityRecord>) -> SnapshotMessage {
    SnapshotMessage {
        sequence,
        server_tick,
        records,
        state_schema_fingerprint: [0u8; 32],
        state_records: Vec::new(),
        faction_sentiment_record: None,
        ghost_audio: None,
        server_script_time: 0.0,
        level_tick: 0,
    }
}

fn baseline(components: Vec<ComponentPayload>) -> EntityRecord {
    EntityRecord::FullBaseline {
        assist_facts: None,
        network_id: NET_ID,
        baseline_id: 1,
        last_processed_client_tick: None,
        local_player: false,
        entity_class: None,
        active_weapon_archetype: None,
        projectile_presentation: None,
        presentation_binding: None,
        components,
    }
}

fn delta(baseline_ref: u32, components: Vec<ComponentPayload>) -> EntityRecord {
    EntityRecord::Delta {
        assist_facts: None,
        network_id: NET_ID,
        baseline_ref,
        new_baseline_id: baseline_ref + 1,
        last_processed_client_tick: None,
        local_player: false,
        entity_class: None,
        active_weapon_archetype: None,
        projectile_presentation: None,
        presentation_binding: None,
        components,
    }
}

/// One client predicted tick of the mover, as `client_predict_loaded_movers_tick`.
fn step_live(registry: &mut EntityRegistry, mover: EntityId, ticks: u32) {
    for _ in 0..ticks {
        let mut phase = registry
            .get_component::<KinematicMoverComponent>(mover)
            .expect("mover phase")
            .clone();
        let mut transform = *registry
            .get_component::<Transform>(mover)
            .expect("mover pose");
        advance_mover_phase_one_tick(&mut phase, &mut transform, TICK_DT);
        registry.set_component(mover, phase).unwrap();
        registry.set_component(mover, transform).unwrap();
    }
}

fn live_position(registry: &EntityRegistry, mover: EntityId) -> Vec3 {
    registry
        .get_component::<Transform>(mover)
        .expect("mover pose")
        .position
}

/// A bound mover whose baseline applied at `BASE_TICK` on the clock.
fn bound_mover() -> (EntityRegistry, EntityId, ClientReplication) {
    let mut registry = EntityRegistry::new();
    let mover = spawn_loaded_mover(&mut registry, MOVER);
    let mut client = ClientReplication::new();
    client.apply_snapshot_with_mover_target_tick(
        &mut registry,
        &snapshot(0, BASE_TICK, vec![baseline(host_payloads_at(BASE_TICK))]),
        BASE_TICK,
        TICK_DT,
    );
    (registry, mover, client)
}

#[test]
fn sample_ahead_of_clock_waits_and_steady_mover_draws_nothing() {
    let (mut registry, mover, mut client) = bound_mover();
    step_live(&mut registry, mover, 2);
    let before = live_position(&registry, mover);

    // A pre-ack snapshot stamped 104 while the clock reads 102.
    let outcome = client.apply_snapshot_with_mover_target_tick(
        &mut registry,
        &snapshot(1, 104, vec![delta(1, host_payloads_at(104))]),
        102,
        TICK_DT,
    );
    assert!(
        outcome.mover_corrections.is_empty(),
        "a waiting sample draws nothing"
    );
    assert_eq!(live_position(&registry, mover), before);
    assert!((before - host_position_at(102)).length() < EPSILON);
    assert_eq!(client.mover_history_sample_count(MOVER), 2);
    assert_eq!(
        client
            .mover_history
            .pending
            .get(&MOVER)
            .map(|p| p.server_tick),
        Some(104)
    );

    // The clock reaches 104; a snapshot with no mover record applies.
    step_live(&mut registry, mover, 2);
    let outcome = client.apply_snapshot_with_mover_target_tick(
        &mut registry,
        &snapshot(2, 104, Vec::new()),
        104,
        TICK_DT,
    );
    let [correction] = outcome.mover_corrections.as_slice() else {
        panic!(
            "the reached sample reseeds once: {:?}",
            outcome.mover_corrections
        );
    };
    assert_eq!(correction.network_id, NetworkId(NET_ID));
    assert!(
        correction.magnitude < EPSILON,
        "a steady mover reseeds onto its own pose: {}",
        correction.magnitude
    );
    assert!((live_position(&registry, mover) - host_position_at(104)).length() < EPSILON);
    assert!(client.mover_history.pending.is_empty());
}

#[test]
fn ordinary_apply_at_or_after_the_waiting_tick_spends_it() {
    let (mut registry, mover, mut client) = bound_mover();
    step_live(&mut registry, mover, 2);
    client.apply_snapshot_with_mover_target_tick(
        &mut registry,
        &snapshot(1, 104, vec![delta(1, host_payloads_at(104))]),
        102,
        TICK_DT,
    );
    step_live(&mut registry, mover, 4);

    // The first ack jumps the clock to 106; the snapshot's own sample is 105.
    let outcome = client.apply_snapshot_with_mover_target_tick(
        &mut registry,
        &snapshot(2, 105, vec![delta(2, host_payloads_at(105))]),
        106,
        TICK_DT,
    );
    assert!(client.mover_history.pending.is_empty());
    let [correction] = outcome.mover_corrections.as_slice() else {
        panic!(
            "only the ordinary apply corrects: {:?}",
            outcome.mover_corrections
        );
    };
    assert!(correction.magnitude < EPSILON);
    assert!((live_position(&registry, mover) - host_position_at(106)).length() < EPSILON);
}

#[test]
fn reseed_takes_the_newest_reached_sample_and_keeps_a_later_one_waiting() {
    let (mut registry, mover, mut client) = bound_mover();
    step_live(&mut registry, mover, 2);
    client.apply_snapshot_with_mover_target_tick(
        &mut registry,
        &snapshot(1, 104, vec![delta(1, host_payloads_at(104))]),
        102,
        TICK_DT,
    );
    step_live(&mut registry, mover, 1);
    client.apply_snapshot_with_mover_target_tick(
        &mut registry,
        &snapshot(2, 106, vec![delta(2, host_payloads_at(106))]),
        103,
        TICK_DT,
    );
    assert_eq!(
        client
            .mover_history
            .pending
            .get(&MOVER)
            .map(|p| p.server_tick),
        Some(104),
        "a mover waits on its lowest tick"
    );

    step_live(&mut registry, mover, 2);
    let outcome = client.apply_snapshot_with_mover_target_tick(
        &mut registry,
        &snapshot(3, 106, Vec::new()),
        105,
        TICK_DT,
    );
    assert_eq!(outcome.mover_corrections.len(), 1);
    assert!(outcome.mover_corrections[0].magnitude < EPSILON);
    assert!((live_position(&registry, mover) - host_position_at(105)).length() < EPSILON);
    assert_eq!(
        client
            .mover_history
            .pending
            .get(&MOVER)
            .map(|p| p.server_tick),
        Some(106),
        "the sample still ahead keeps waiting"
    );
}

/// The host's payloads at `tick` for a mover it stopped on that tick.
fn stopped_payloads_at(tick: u32) -> Vec<ComponentPayload> {
    let mut payloads = host_payloads_at(tick);
    for payload in &mut payloads {
        if let ComponentPayload::KinematicMoverState(state) = payload {
            state.started = false;
            state.velocity = [0.0; 3];
        }
    }
    payloads
}

// AC 3 between applies: live ticks carry the clock past a waiting sample
// before the next apply. The movers reseed from it on the tick that reaches
// it, so a host decision it carries (here a stop) takes effect there.
#[test]
fn live_ticks_reaching_a_waiting_sample_reseed_from_it() {
    let (mut registry, mover, mut client) = bound_mover();
    step_live(&mut registry, mover, 2);
    client.apply_snapshot_with_mover_target_tick(
        &mut registry,
        &snapshot(1, 104, vec![delta(1, stopped_payloads_at(104))]),
        102,
        TICK_DT,
    );
    assert!(!client.mover_history.pending.is_empty());

    step_live(&mut registry, mover, 1);
    assert!(
        client
            .reseed_reached_movers_on_tick(&mut registry, 103, TICK_DT)
            .is_empty(),
        "tick 103 has not reached the sample"
    );
    step_live(&mut registry, mover, 1);
    let corrections = client.reseed_reached_movers_on_tick(&mut registry, 104, TICK_DT);
    assert_eq!(corrections.len(), 1, "the tick reaching 104 reseeds once");
    assert!(client.mover_history.pending.is_empty());
    assert!((live_position(&registry, mover) - host_position_at(104)).length() < EPSILON);

    step_live(&mut registry, mover, 2);
    assert!(
        (live_position(&registry, mover) - host_position_at(104)).length() < EPSILON,
        "the mover steps the stopped sample, not its older moving one: {:?}",
        live_position(&registry, mover)
    );
}

// A sample waiting for an earlier binding of the mover never shadows the
// current binding's, even at a lower tick: its reseed would find the binding
// gone and the current binding's sample would be lost.
#[test]
fn a_rebound_movers_waiting_sample_replaces_the_old_bindings() {
    let (mut registry, mover, mut client) = bound_mover();
    let old = PendingReseed {
        server_tick: 104,
        entity: mover,
        network_id: NetworkId(NET_ID),
    };
    client.mover_history.defer(MOVER, old);
    let rebound = PendingReseed {
        server_tick: 106,
        entity: registry.spawn(Transform::default()),
        network_id: NetworkId(NET_ID + 1),
    };
    client.mover_history.defer(MOVER, rebound);
    assert_eq!(client.mover_history.pending.get(&MOVER), Some(&rebound));

    // One binding keeps its lowest waiting tick.
    client.mover_history.defer(
        MOVER,
        PendingReseed {
            server_tick: 108,
            ..rebound
        },
    );
    assert_eq!(client.mover_history.pending.get(&MOVER), Some(&rebound));
}

// A host tombstone on a mover's identity removes the mover, as the host did;
// demotion only unbinds it and the level keeps it.
#[test]
fn a_tombstone_removes_a_bound_mover_and_demotion_keeps_it() {
    let (mut registry, mover, mut client) = bound_mover();
    client.despawn_all_mapped(&mut registry);
    assert!(registry.exists(mover), "demotion keeps the level's mover");
    assert!(client.entity_for_network_id(NetworkId(NET_ID)).is_none());

    let (mut registry, mover, mut client) = bound_mover();
    client.apply_snapshot_with_mover_target_tick(
        &mut registry,
        &snapshot(
            1,
            BASE_TICK + 1,
            vec![EntityRecord::Despawn {
                network_id: NET_ID,
                tombstone_id: 1,
                reason: 0,
            }],
        ),
        BASE_TICK + 1,
        TICK_DT,
    );
    assert!(!registry.exists(mover), "the host removed the mover");
}

// A level unload and a demotion each end every mover binding, so a sample
// waiting for one must not outlive it.
#[test]
fn level_unload_and_demotion_drop_waiting_samples() {
    for (label, demotion) in [("level unload", false), ("demotion", true)] {
        let (mut registry, mover, mut client) = bound_mover();
        step_live(&mut registry, mover, 2);
        client.apply_snapshot_with_mover_target_tick(
            &mut registry,
            &snapshot(1, 104, vec![delta(1, host_payloads_at(104))]),
            102,
            TICK_DT,
        );
        assert!(
            !client.mover_history.pending.is_empty(),
            "{label}: a sample waits"
        );
        if demotion {
            client.reset_for_demotion();
        } else {
            client.reset_for_level_unload();
        }
        assert!(
            client.mover_history.pending.is_empty(),
            "{label}: the waiting sample is dropped"
        );
        assert_eq!(
            client.mover_history_sample_count(MOVER),
            0,
            "{label}: history is dropped"
        );
    }
}
