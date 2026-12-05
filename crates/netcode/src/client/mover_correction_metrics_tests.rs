// AC 15 (E17--client-mover-clock-alignment): a mover correction reports its
// rotation error beside its position error, and both in ticks of the mover's
// own motion, through the production host serialize and client apply path.

use std::collections::HashSet;

use super::*;
use postretro_entities::KinematicMoverConfig;
use postretro_net::replication::ServerReplication;
use postretro_net::wire;

use crate::command_queue::{HostCommandQueues, MovementOwners};
use crate::kinematic_mover::{MoverTickStateTable, run_kinematic_mover_tick};
use crate::replication::{ReplicableSet, host_register_loaded_movers, produce_owned_snapshots};

const CLIENT: u64 = 7;
const MOVER_ID: u32 = 3;
const DT: f32 = 1.0 / 60.0;

/// A mover at `origin` turning about its own origin at `spin_rate_rad_s`;
/// with a non-zero `speed_mps` it also travels a +X ping-pong path.
fn spawn_mover(
    registry: &mut EntityRegistry,
    origin: Vec3,
    speed_mps: f32,
    spin_rate_rad_s: f32,
) -> EntityId {
    let id = registry.spawn(Transform {
        position: origin,
        ..Transform::default()
    });
    let (waypoints, waypoint_names, mode) = if speed_mps > 0.0 {
        (
            vec![origin, origin + Vec3::new(20.0, 0.0, 0.0)],
            vec!["start".to_string(), "finish".to_string()],
            KinematicMoverMode::PingPong,
        )
    } else {
        (
            vec![origin],
            vec!["center".to_string()],
            KinematicMoverMode::Once,
        )
    };
    let mover = KinematicMoverComponent::new(
        MOVER_ID,
        KinematicMoverConfig {
            waypoints,
            waypoint_names,
            speed_mps,
            wait_ms: 0.0,
            mode,
            started: true,
            spin_axis: Vec3::Y,
            initial_spin_rate_rad_s: spin_rate_rad_s,
            spin_accel_rad_s2: 0.0,
            carry_yaw: false,
        },
    );
    registry.set_component(id, mover).unwrap();
    id
}

/// One host mover serialized through production snapshot production, and a
/// client that applies each snapshot without predicting between them.
struct Peers {
    host: EntityRegistry,
    host_movers: MoverTickStateTable,
    replicable: ReplicableSet,
    allocator: crate::NetworkIdAllocator,
    producer: ServerReplication,
    client: EntityRegistry,
    replication: ClientReplication,
    sequence: u32,
}

impl Peers {
    fn new(speed_mps: f32, spin_rate_rad_s: f32) -> Self {
        let origin = Vec3::new(2.0, 0.0, -3.0);
        let mut host = EntityRegistry::new();
        let host_mover = spawn_mover(&mut host, origin, speed_mps, spin_rate_rad_s);
        let mut client = EntityRegistry::new();
        spawn_mover(&mut client, origin, speed_mps, spin_rate_rad_s);
        let mut replicable = ReplicableSet::new();
        let mut allocator = crate::NetworkIdAllocator::new();
        host_register_loaded_movers(&host, &mut allocator, &mut replicable, &mut HashSet::new());
        allocator.stamp(host_mover);
        let mut producer = ServerReplication::new();
        producer.register_client(CLIENT);
        Self {
            host,
            host_movers: MoverTickStateTable::default(),
            replicable,
            allocator,
            producer,
            client,
            replication: ClientReplication::new(),
            sequence: 0,
        }
    }

    fn host_ticks(&mut self, ticks: u32) {
        for _ in 0..ticks {
            run_kinematic_mover_tick(&mut self.host, &mut self.host_movers, DT);
        }
    }

    /// The host mover's state at `tick` (a first baseline, then a resend
    /// while unacked), applied by the client with no mover fast-forward.
    /// Returns the mover's correction.
    fn apply_at(&mut self, tick: u32) -> MoverCorrection {
        let snapshots = produce_owned_snapshots(
            &self.host,
            &self.replicable,
            &mut self.allocator,
            &MovementOwners::new(),
            &HostCommandQueues::new(),
        );
        self.producer.ingest_tick(snapshots);
        let mut raw = self.producer.encode_for_client(CLIENT, tick).unwrap();
        self.sequence += 1;
        raw.sequence = self.sequence;
        let snapshot = crate::decode_snapshot(&wire::encode(&raw)).expect("valid snapshot");
        let outcome = self.replication.apply_snapshot_with_presentation(
            &mut self.client,
            &snapshot,
            tick,
            DT,
            &mut NoPresentationBindings,
            0.0,
        );
        assert_eq!(outcome.mover_corrections.len(), 1, "one bound mover");
        outcome.mover_corrections[0]
    }
}

#[test]
fn mover_correction_reports_turn_about_origin_as_angle_in_ticks_of_spin() {
    const SPIN_RAD_S: f32 = 0.6;
    const BEHIND_TICKS: u32 = 7;
    let mut peers = Peers::new(0.0, SPIN_RAD_S);
    peers.host_ticks(3);
    let bind = peers.apply_at(100);
    assert!(bind.magnitude < 1.0e-6);

    // The host turns BEHIND_TICKS more; the client predicted none of them.
    peers.host_ticks(BEHIND_TICKS);
    let correction = peers.apply_at(100 + BEHIND_TICKS);

    let expected_angle = SPIN_RAD_S * DT * BEHIND_TICKS as f32;
    assert!(
        (correction.angle - expected_angle).abs() < 1.0e-4,
        "a turn about the origin reports its angle: {} rad, expected {expected_angle}",
        correction.angle
    );
    assert!(
        correction.magnitude < 1.0e-5,
        "a turn about the origin moves no position: {} m",
        correction.magnitude
    );
    let angle_ticks = correction
        .angle_ticks
        .expect("a spinning mover counts its angle in ticks of spin");
    assert!(
        (angle_ticks - BEHIND_TICKS as f32).abs() < 1.0e-2,
        "angle error in ticks of spin: {angle_ticks}"
    );
    assert_eq!(
        correction.position_ticks, None,
        "a mover with no linear motion has no ticks of travel"
    );
}

#[test]
fn mover_correction_reports_travel_and_spin_each_in_ticks_of_own_motion() {
    const SPEED_MPS: f32 = 0.6;
    const SPIN_RAD_S: f32 = 1.2;
    const BEHIND_TICKS: u32 = 4;
    let mut peers = Peers::new(SPEED_MPS, SPIN_RAD_S);
    peers.host_ticks(3);
    peers.apply_at(100);
    peers.host_ticks(BEHIND_TICKS);
    let correction = peers.apply_at(100 + BEHIND_TICKS);

    let position_ticks = correction.position_ticks.expect("translating mover");
    let angle_ticks = correction.angle_ticks.expect("spinning mover");
    assert!(
        (correction.magnitude - SPEED_MPS * DT * BEHIND_TICKS as f32).abs() < 1.0e-4,
        "position error {} m",
        correction.magnitude
    );
    assert!(
        (position_ticks - BEHIND_TICKS as f32).abs() < 1.0e-2,
        "position error in ticks of travel: {position_ticks}"
    );
    assert!(
        (angle_ticks - BEHIND_TICKS as f32).abs() < 1.0e-2,
        "angle error in ticks of spin: {angle_ticks}"
    );
}
