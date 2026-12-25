// Co-op parity against blocking volumes: a client that predicts its way into, along and onto them agrees with the host.
// See: context/lib/networking.md · context/lib/entity_model.md §7 (Blocking Volumes)

#![cfg(test)]

use glam::{Vec2, Vec3};
use postretro_entities::{EntityId, EntityRegistry, Transform};
use postretro_foundation::{
    GroundRef, MovementStateKind, PlayerMovementComponent, VaultEntry, VaultTrigger,
};
use postretro_level_format::blocking_volumes::{BlockedBodies, BlockingVolumeRecord};
use postretro_net::harness::LinkConfig;

use super::command_queue::ResolutionSource;
use super::predict_reconcile_harness_test_fixtures::{
    HostTickTrace, LoopbackHarness, NO_CORRECTION_M, START, box_triangles, floor_world,
    forward_command, idle_command, light_link, mandated_link, production_snapshot_stamp,
};
use super::predict_reconcile_harness_vault::vault;
use crate::collision::test_drawn::drawn_boxes;
use crate::collision::test_volumes::volume_box;
use crate::collision::{CollisionWorld, OVERLAP_TOLERANCE, SKIN_DISTANCE};
use crate::sim::SimCommand;

/// The near face of what stands in the way faces +Z at this z;
/// `forward_command` runs the pawn along -Z from z = 0.
const FACE_Z: f32 = -6.0;
/// The fixture capsule's radius, and its reach from center to feet.
const RADIUS: f32 = 0.4;
const REACH: f32 = 1.2;
/// A capsule this near a face is against it: the skin distance and some slack.
const CONTACT_GAP_M: f32 = 0.05;
/// Steps a scenario drives its input for, then idle steps for both pawns to
/// come to rest.
const DRIVEN_STEPS: u32 = 150;
const SETTLE_STEPS: u32 = 120;
/// Fewer reconciles or compared ticks than this prove nothing about a run.
const MIN_COMPARED: usize = 20;

#[derive(Debug, Clone, Copy)]
struct Pose {
    position: Vec3,
    state: MovementStateKind,
    ground: GroundRef,
}

fn pose_of(registry: &EntityRegistry, pawn: EntityId) -> Pose {
    let movement = registry
        .get_component::<PlayerMovementComponent>(pawn)
        .expect("pawn movement");
    Pose {
        position: registry
            .get_component::<Transform>(pawn)
            .expect("pawn transform")
            .position,
        state: movement.movement_state.kind(),
        ground: movement.ground,
    }
}

/// One predicted client tick, before any reconcile saw it.
struct PredictedTick {
    client_tick: u32,
    /// The stamp of the last snapshot the client had reconciled against.
    baseline: u32,
    pose: Pose,
}

struct Correction {
    metres: f32,
    /// The host ran each of the client's commands since the reconcile before
    /// this one, so nothing but a disagreement about the world can move the pawn.
    same_input: bool,
}

struct Run {
    corrections: Vec<Correction>,
    predicted: Vec<PredictedTick>,
    host: Vec<Pose>,
    trace: Vec<HostTickTrace>,
    settled_error: f32,
}

/// The stamp of the first snapshot that carries this host tick's result.
fn stamp_of(tick: &HostTickTrace) -> u32 {
    production_snapshot_stamp(tick.server_tick + 1)
}

/// Whether the host ticks after snapshot `after`, up to snapshot `through`, each
/// ran the client's next command for real: none held, none made up, none skipped.
fn host_ran_every_command(trace: &[HostTickTrace], after: u32, through: u32) -> bool {
    trace
        .windows(2)
        .filter(|pair| (after + 1..=through).contains(&stamp_of(&pair[1])))
        .all(|pair| match (&pair[0].resolved, &pair[1].resolved) {
            (Some(before), Some(now)) => {
                now.source == ResolutionSource::Real
                    && now.client_tick.wrapping_sub(before.client_tick) <= 1
            }
            _ => false,
        })
}

impl Run {
    /// Join, come to rest, drive `steps` commands chosen from the client's
    /// predicted position, then idle.
    fn drive(mut h: LoopbackHarness, steps: u32, command_at: impl Fn(Vec3) -> SimCommand) -> Self {
        let idle = idle_command();
        h.step_until_predicting(&idle);
        for _ in 0..SETTLE_STEPS {
            h.step(&idle);
        }
        let pawn = h.client_pawn.expect("the client is armed");
        let mut baseline = h.client_acked_server_tick;
        let (mut corrections, mut predicted, mut host) = (Vec::new(), Vec::new(), Vec::new());
        for step in 0..steps + SETTLE_STEPS {
            let command = if step < steps {
                command_at(h.client_position().expect("the client is armed"))
            } else {
                idle.clone()
            };
            // `LoopbackHarness::step`, stopped between prediction and reconcile.
            h.client_predict_and_send(&command);
            predicted.push(PredictedTick {
                client_tick: h.last_sent_client_tick.expect("sent this step"),
                baseline,
                pose: pose_of(&h.client_registry, pawn),
            });
            h.advance_clock();
            h.host_tick();
            host.push(pose_of(&h.host_registry, h.host_pawn));
            h.client_receive();
            if !h.latest_reconcile_windows.is_empty() {
                let through = h.client_acked_server_tick;
                let same_input = host_ran_every_command(&h.host_trace, baseline, through);
                corrections.extend(
                    h.latest_local_corrections
                        .iter()
                        .map(|&metres| Correction { metres, same_input }),
                );
                baseline = through;
            }
        }
        Self {
            corrections,
            predicted,
            host,
            settled_error: h.position_error(),
            trace: h.host_trace,
        }
    }

    fn client_poses(&self) -> Vec<Pose> {
        self.predicted.iter().map(|tick| tick.pose).collect()
    }

    fn sides(&self) -> [(&'static str, Vec<Pose>); 2] {
        [("client", self.client_poses()), ("host", self.host.clone())]
    }

    /// The largest correction among the reconciles that had the same input on
    /// both peers, and how many there were.
    fn worst_own_correction(&self) -> (f32, usize) {
        let own = self.corrections.iter().filter(|c| c.same_input);
        own.fold((0.0, 0), |(worst, count), correction| {
            (correction.metres.max(worst), count + 1)
        })
    }

    /// The largest distance between the client's predicted pose at a tick and
    /// the host's pose after it ran that tick, and how many ticks compared: those
    /// whose every command since the client's baseline the host ran for real.
    fn worst_tick_error(&self) -> (f32, usize) {
        let errors = self.predicted.iter().filter_map(|tick| {
            let host = self.trace.iter().find(|host| {
                host.resolved.as_ref().is_some_and(|resolved| {
                    resolved.client_tick == tick.client_tick
                        && resolved.source == ResolutionSource::Real
                })
            })?;
            host_ran_every_command(&self.trace, tick.baseline, stamp_of(host))
                .then(|| host.position.distance(tick.pose.position))
        });
        errors.fold((0.0, 0), |(worst, count), error| {
            (error.max(worst), count + 1)
        })
    }
}

/// The two peers' own copies of one level.
fn peers(link: LinkConfig, level: impl Fn() -> CollisionWorld) -> LoopbackHarness {
    let mut h = LoopbackHarness::new(link);
    h.world = level();
    h.client_world = Some(level());
    h
}

/// The clean link the no-correction scenarios use, and the lossy dev profile.
fn links() -> [(&'static str, LinkConfig); 2] {
    [
        ("light link", light_link()),
        ("dev profile", mandated_link()),
    ]
}

/// The peers agree at every tick both ran with the same input. The lossless
/// link must give every reconcile the same input; the lossy one corrects where
/// the host stood in for a lost command, whatever the level holds.
fn assert_agrees(run: &Run, link: LinkConfig, what: &str) {
    if link.loss_probability == 0.0 {
        assert!(
            run.corrections.iter().all(|c| c.same_input),
            "{what}: fixture: the host must run every command on a lossless link"
        );
    }
    let (worst, reconciles) = run.worst_own_correction();
    assert!(
        reconciles >= MIN_COMPARED,
        "{what}: reconciles must run throughout; saw {reconciles}"
    );
    assert!(
        worst <= NO_CORRECTION_M,
        "{what}: every correction must be at most {NO_CORRECTION_M} m; worst {worst}"
    );
    let (worst, ticks) = run.worst_tick_error();
    assert!(ticks >= MIN_COMPARED, "{what}: compared only {ticks} ticks");
    assert!(
        worst <= NO_CORRECTION_M,
        "{what}: client and host must agree at every tick; {worst} m apart"
    );
    assert!(
        run.settled_error <= NO_CORRECTION_M,
        "{what}: {} m apart at rest",
        run.settled_error
    );
}

/// Both pawns spend at least `ticks` ticks against the face `gap` measures the
/// capsule's distance from, and neither ever passes it.
fn assert_held(run: &Run, ticks: usize, gap: impl Fn(Vec3) -> f32, what: &str) {
    for (side, poses) in run.sides() {
        let gaps: Vec<f32> = poses.iter().map(|pose| gap(pose.position)).collect();
        let nearest = gaps.iter().copied().fold(f32::INFINITY, f32::min);
        assert!(
            nearest >= -OVERLAP_TOLERANCE,
            "{what}: the {side} went {} m past the face",
            -nearest
        );
        let touching = gaps.iter().filter(|gap| **gap <= CONTACT_GAP_M).count();
        assert!(
            touching >= ticks,
            "{what}: the {side} was against the face for {touching} ticks; nearest {nearest} m"
        );
    }
}

fn front_gap(position: Vec3) -> f32 {
    position.z - RADIUS - FACE_Z
}

/// Run toward `right` and `forward`, at full speed.
fn run_toward(right: f32, forward: f32) -> SimCommand {
    let mut command = forward_command(false);
    command.movement.wish_dir = Vec2::new(right, forward).normalize();
    command
}

/// A barrier across the way, 1 m thick and far taller than a jump.
fn barrier(blocks: BlockedBodies) -> BlockingVolumeRecord {
    volume_box(
        blocks,
        Vec3::new(-200.0, 0.0, FACE_Z - 1.0),
        Vec3::new(200.0, 10.0, FACE_Z),
    )
}

fn level(volumes: &[BlockingVolumeRecord]) -> CollisionWorld {
    floor_world().with_blocking_volumes_for_test(volumes)
}

#[test]
fn running_straight_into_a_volume_and_pushing_on_predicts_with_no_correction() {
    for blocks in [BlockedBodies::PLAYERS, BlockedBodies::EVERYONE] {
        for (name, link) in links() {
            let what = format!("{blocks:?} on the {name}");
            let h = peers(link, || level(&[barrier(blocks)]));
            let run = Run::drive(h, DRIVEN_STEPS, |_| forward_command(false));
            assert_agrees(&run, link, &what);
            assert_held(&run, 60, front_gap, &what);
        }
    }
}

#[test]
fn running_along_flush_volumes_predicts_with_no_correction_and_no_catch_at_the_joins() {
    let (x0, tiles, width) = (-3.0, 24, 2.0);
    let slab = |from: f32, to: f32| {
        volume_box(
            BlockedBodies::PLAYERS,
            Vec3::new(from, 0.0, FACE_Z - 1.0),
            Vec3::new(to, 3.0, FACE_Z),
        )
    };
    let single = [slab(x0, x0 + tiles as f32 * width)];
    let tiled: Vec<BlockingVolumeRecord> = (0..tiles)
        .map(|tile| x0 + tile as f32 * width)
        .map(|from| slab(from, from + width))
        .collect();
    for (name, link) in links() {
        let along = |volumes: &[BlockingVolumeRecord], what: &str| {
            let run = Run::drive(peers(link, || level(volumes)), DRIVEN_STEPS, |_| {
                run_toward(0.6, 1.0)
            });
            assert_agrees(&run, link, what);
            assert_held(&run, 60, front_gap, what);
            let end = run.host.last().expect("the host ticked").position.x;
            // Past several joins, and short of the last tile's far end.
            assert!((8.0..40.0).contains(&end), "{what}: ends at x = {end}");
            end
        };
        let one = along(&single, &format!("one volume on the {name}"));
        let many = along(&tiled, &format!("flush volumes on the {name}"));
        // A join that stopped the pawn would cost it more while it regained speed.
        assert!(
            (one - many).abs() < 0.1,
            "{name}: {many} m along the joins, {one} m along one face"
        );
    }
}

#[test]
fn running_into_a_corner_of_two_volumes_predicts_with_no_correction() {
    let side_x = 4.0;
    let corner = [
        volume_box(
            BlockedBodies::PLAYERS,
            Vec3::new(-20.0, 0.0, FACE_Z - 1.0),
            Vec3::new(side_x + 1.0, 3.0, FACE_Z),
        ),
        volume_box(
            BlockedBodies::PLAYERS,
            Vec3::new(side_x, 0.0, FACE_Z),
            Vec3::new(side_x + 1.0, 3.0, 20.0),
        ),
    ];
    for (name, link) in links() {
        let h = peers(link, || level(&corner));
        let run = Run::drive(h, DRIVEN_STEPS, |_| run_toward(1.0, 1.0));
        assert_agrees(&run, link, name);
        assert_held(&run, 60, front_gap, &format!("front, {name}"));
        let side_gap = |position: Vec3| side_x - RADIUS - position.x;
        assert_held(&run, 60, side_gap, &format!("side, {name}"));
    }
}

/// Give both peers' shared player descriptor one air dash and rematerialize the
/// host pawn from it.
fn with_an_air_dash(mut h: LoopbackHarness) -> LoopbackHarness {
    let movement = h.descriptors[0]
        .movement
        .as_mut()
        .expect("the shared player descriptor has movement");
    movement
        .dash
        .as_mut()
        .expect("the shared player can dash")
        .air_dashes = 1;
    let component = PlayerMovementComponent::from_descriptor(movement);
    h.host_registry
        .set_component(h.host_pawn, component)
        .expect("rematerialize the host pawn");
    h
}

#[test]
fn jumping_and_dashing_into_a_volume_and_sliding_along_it_predicts_with_no_correction() {
    for (name, link) in links() {
        // The dash comes mid-jump; the held jump then hops along the face.
        let command_at = |position: Vec3| {
            let mut command = run_toward(0.5, 1.0);
            command.movement.jump_pressed = position.z < FACE_Z + 4.5;
            command.movement.dash_pressed = (FACE_Z + 2.4..FACE_Z + 3.0).contains(&position.z);
            command
        };
        let volume = || level(&[barrier(BlockedBodies::PLAYERS)]);
        let run = Run::drive(
            with_an_air_dash(peers(link, volume)),
            DRIVEN_STEPS,
            command_at,
        );
        assert_agrees(&run, link, name);
        // The dash leaves the pawn too fast for air control to hold it there
        // longer, as it does at the same wall drawn.
        assert_held(&run, 6, front_gap, name);
        let wall = || {
            drawn_boxes(&[
                (
                    Vec3::new(-200.0, -1.0, -200.0),
                    Vec3::new(200.0, 0.0, 200.0),
                ),
                (
                    Vec3::new(-200.0, 0.0, FACE_Z - 1.0),
                    Vec3::new(200.0, 10.0, FACE_Z),
                ),
            ])
        };
        let drawn = Run::drive(
            with_an_air_dash(peers(link, wall)),
            DRIVEN_STEPS,
            command_at,
        );
        for (tick, (volume, wall)) in run.host.iter().zip(&drawn.host).enumerate() {
            let apart = volume.position.distance(wall.position);
            assert!(
                apart <= 1.0e-2,
                "{name}, tick {tick}: {apart} m from the path at the same wall drawn"
            );
        }
        for (side, poses) in run.sides() {
            let airborne = |pose: &&Pose| pose.ground == GroundRef::Airborne;
            assert!(
                poses
                    .iter()
                    .filter(airborne)
                    .any(|pose| pose.state == MovementStateKind::Dash),
                "{name}: the {side} dashes in the air"
            );
            let sliding: Vec<f32> = poses
                .iter()
                .filter(airborne)
                .filter(|pose| front_gap(pose.position) <= CONTACT_GAP_M)
                .map(|pose| pose.position.x)
                .collect();
            let travelled = sliding
                .last()
                .zip(sliding.first())
                .map(|(to, from)| to - from);
            assert!(
                sliding.len() >= 6 && travelled.is_some_and(|metres| metres > 0.8),
                "{name}: the {side} slides along it in the air for {} ticks, {travelled:?} m",
                sliding.len()
            );
        }
    }
}

#[test]
fn landing_on_a_volumes_top_and_walking_off_its_edge_predicts_with_no_correction() {
    // Above a step and below a jump.
    let top_y = 0.5;
    let far_z = FACE_Z - 10.0;
    let block = volume_box(
        BlockedBodies::PLAYERS,
        Vec3::new(-20.0, 0.0, far_z),
        Vec3::new(20.0, top_y, FACE_Z),
    );
    let standing_y = |surface: f32| surface + REACH + SKIN_DISTANCE;
    for (name, link) in links() {
        let h = peers(link, || level(std::slice::from_ref(&block)));
        let run = Run::drive(h, DRIVEN_STEPS + 50, |position| {
            let mut command = forward_command(false);
            command.movement.jump_pressed = (FACE_Z..FACE_Z + 2.8).contains(&position.z);
            command
        });
        assert_agrees(&run, link, name);
        for (side, poses) in run.sides() {
            let on_top = poses
                .iter()
                .filter(|pose| {
                    pose.ground == GroundRef::World
                        && (pose.position.y - standing_y(top_y)).abs() < 1.0e-2
                })
                .count();
            assert!(
                on_top >= 10,
                "{name}: the {side} walks {on_top} ticks on it"
            );
            let end = poses.last().expect("the run has ticks");
            assert!(
                end.ground == GroundRef::World
                    && end.position.z < far_z
                    && (end.position.y - standing_y(0.0)).abs() < 1.0e-2,
                "{name}: the {side} ends on the floor beyond it, at {}",
                end.position
            );
        }
    }
}

#[test]
fn neither_peer_vaults_a_volume_where_both_vault_the_drawn_block_beside_it() {
    // The block fills x < -4 and the volume x > -4, alike in height and depth.
    let (split_x, top_y, far_z) = (-4.0, 1.2, FACE_Z - 10.0);
    let volume = volume_box(
        BlockedBodies::PLAYERS,
        Vec3::new(split_x, 0.0, far_z),
        Vec3::new(20.0, top_y, FACE_Z),
    );
    let level = || {
        let (mut points, mut tris) = (Vec::new(), Vec::new());
        box_triangles(
            &mut points,
            &mut tris,
            Vec3::new(-20.0, 0.0, far_z),
            Vec3::new(split_x, top_y, FACE_Z),
        );
        // The floor: a slab, its top at y = 0.
        box_triangles(
            &mut points,
            &mut tris,
            Vec3::new(-100.0, -1.0, -100.0),
            Vec3::new(100.0, 0.0, 100.0),
        );
        CollisionWorld::from_triangles_for_test(points, tris)
            .with_blocking_volumes_for_test(std::slice::from_ref(&volume))
    };
    let from = VaultEntry {
        ground: Some(VaultTrigger::Auto),
        ..VaultEntry::default()
    };
    for (name, link) in links() {
        for jumping in [false, true] {
            let toward = |x: f32| {
                let mut h = peers(link, level).with_player_vault(vault(from));
                let start = Transform {
                    position: START + Vec3::X * x,
                    ..Transform::default()
                };
                h.host_registry
                    .set_component(h.host_pawn, start)
                    .expect("place the host pawn");
                Run::drive(h, DRIVEN_STEPS, |position| {
                    let mut command = forward_command(false);
                    command.movement.jump_pressed = jumping && position.z < FACE_Z + 2.5;
                    command
                })
            };
            let what = format!("jumping {jumping} on the {name}");
            let vaults = |run: &Run| {
                run.sides().map(|(_, poses)| {
                    poses
                        .iter()
                        .any(|pose| pose.state == MovementStateKind::Vault)
                })
            };

            let at_volume = toward(0.0);
            assert_agrees(&at_volume, link, &format!("volume, {what}"));
            assert_held(&at_volume, 60, front_gap, &what);
            assert_eq!(vaults(&at_volume), [false; 2], "onto a volume, {what}");

            let at_block = toward(-12.0);
            assert_agrees(&at_block, link, &format!("block, {what}"));
            assert_eq!(vaults(&at_block), [true; 2], "onto a drawn block, {what}");
        }
    }
}

#[test]
fn both_peers_run_through_a_volume_that_stops_only_npcs() {
    for (name, link) in links() {
        let forward = |volumes: &[BlockingVolumeRecord]| {
            Run::drive(peers(link, || level(volumes)), DRIVEN_STEPS, |_| {
                forward_command(false)
            })
        };
        let through = forward(&[barrier(BlockedBodies::NPCS)]);
        assert_agrees(&through, link, name);
        for (side, poses) in through.sides() {
            let end = poses.last().expect("the run has ticks").position;
            assert!(end.z < FACE_Z - 2.0, "{name}: the {side} stopped at {end}");
        }
        let open = forward(&[]);
        for (tick, (with, without)) in through.host.iter().zip(&open.host).enumerate() {
            let apart = with.position.distance(without.position);
            assert!(
                apart <= NO_CORRECTION_M,
                "{name}, tick {tick}: the volume moved the pawn {apart} m"
            );
        }
    }
}

// The parity digest refuses such a pair at join; this shows that the assertions
// above would see the disagreement if it did not.
#[test]
fn a_volume_only_one_peer_holds_is_corrected_on_the_client() {
    let walled = || level(&[barrier(BlockedBodies::PLAYERS)]);
    for (holder, host, client) in [
        ("client", floor_world(), walled()),
        ("host", walled(), floor_world()),
    ] {
        let mut h = LoopbackHarness::new(light_link());
        h.world = host;
        h.client_world = Some(client);
        let run = Run::drive(h, DRIVEN_STEPS, |_| forward_command(false));
        for (measure, worst) in [
            ("correction", run.worst_own_correction().0),
            ("tick error", run.worst_tick_error().0),
        ] {
            assert!(
                worst > 100.0 * NO_CORRECTION_M,
                "only the {holder} holds it: worst {measure} {worst} m"
            );
        }
    }
}
