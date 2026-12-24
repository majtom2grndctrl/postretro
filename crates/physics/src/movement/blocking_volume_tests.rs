// Blocking volumes hold a player as drawn walls do, whatever the movement state.
// See: context/lib/entity_model.md §7 (Blocking Volumes) · context/lib/movement.md §1

use glam::{Vec2, Vec3};
use postretro_collision::EnvironmentView;
use postretro_foundation::{MovementStateKind, PlayerMovementComponent, PlayerMovementDescriptor};
use postretro_level_format::blocking_volumes::{BlockedBodies, BlockingVolumeRecord};

use super::environment_tests::idle_input;
use super::overlap_tests::{Geometry, settled};
use super::vault_tests::{REACH, ground_auto, vault_descriptor, with_crouch_slide_dash};
use super::{MovementInput, tick_with_immersion};
use crate::collision::test_volumes::volume_box;
use crate::collision::{CollisionCapsule, CollisionWorld, MovingBody, OVERLAP_TOLERANCE};

const DT: f32 = 1.0 / 60.0;
const ENV: EnvironmentView<'static> = EnvironmentView::level_only(-20.0);
const RADIUS: f32 = 0.4;
/// The boundary's inner faces sit this far from the origin on every side.
const HALF: f32 = 5.0;
const THICK: f32 = 0.05;

fn body() -> PlayerMovementDescriptor {
    let mut desc = with_crouch_slide_dash(vault_descriptor(ground_auto()));
    desc.air.jumps = 1;
    desc
}

/// Thin volumes round an open floor. The east side is two that meet at z = 0,
/// and neighbouring sides meet at the corners.
fn boundary() -> Vec<BlockingVolumeRecord> {
    let (low, high, out) = (-1.0, 8.0, HALF + THICK);
    [
        (Vec3::new(HALF, low, -out), Vec3::new(out, high, 0.0)),
        (Vec3::new(HALF, low, 0.0), Vec3::new(out, high, out)),
        (Vec3::new(-out, low, -out), Vec3::new(-HALF, high, out)),
        (Vec3::new(-HALF, low, HALF), Vec3::new(HALF, high, out)),
        (Vec3::new(-HALF, low, -out), Vec3::new(HALF, high, -HALF)),
    ]
    .map(|(min, max)| volume_box(BlockedBodies::EVERYONE, min, max))
    .to_vec()
}

fn open_floor() -> CollisionWorld {
    Geometry::default().floor((-50.0, 50.0), 0.0).build()
}

/// A drawn block across the way east, low enough to vault onto, its top
/// running on past the boundary.
fn vault_block() -> CollisionWorld {
    Geometry::default()
        .floor((-50.0, 2.5), 0.0)
        .wall_x(2.5, (0.0, 1.0), Vec3::NEG_X)
        .floor((2.5, 50.0), 1.0)
        .build()
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Approach {
    Run,
    Dash,
    Jump,
    Slide,
    Vault,
    Knocked,
}

/// Drive a pawn from `start` along `heading` for two seconds. Returns how far
/// past a boundary face its capsule ever reached, its furthest distance out,
/// and the states it passed through.
fn drive(
    world: &CollisionWorld,
    approach: Approach,
    start: Vec2,
    heading: Vec2,
) -> (f32, f32, Vec<MovementStateKind>) {
    let start = Vec3::new(start.x, REACH + 0.05, start.y);
    let (mut component, mut position) = settled(&body(), world, start);
    let (mut past, mut furthest) = (f32::MIN, f32::MIN);
    let mut states = Vec::new();
    for tick in 0..120 {
        let every_half_second = tick % 30 == 5;
        let input = MovementInput {
            // At yaw 0 right is world +X and forward is world -Z.
            wish_dir: Vec2::new(heading.x, -heading.y),
            running: true,
            jump_pressed: approach == Approach::Jump && every_half_second,
            dash_pressed: approach == Approach::Dash && every_half_second,
            crouch_intent: approach == Approach::Slide && tick >= 20,
            ..idle_input()
        };
        if approach == Approach::Knocked && every_half_second {
            assert!(component.add_knockback(Vec3::new(heading.x * 30.0, 4.0, heading.y * 30.0)));
        }
        position = tick_with_immersion(&mut component, &input, world, ENV, DT, position).0;
        states.push(component.movement_state.kind());
        let reach = position.x.abs().max(position.z.abs()) + RADIUS;
        past = past.max(reach - HALF);
        furthest = furthest.max(reach);
        let depth = overlap_depth(world, &component, position);
        assert!(
            depth <= OVERLAP_TOLERANCE,
            "{approach:?} toward {heading}, tick {tick}: {depth} m deep at {position}"
        );
    }
    (past, furthest, states)
}

fn overlap_depth(
    world: &CollisionWorld,
    component: &PlayerMovementComponent,
    position: Vec3,
) -> f32 {
    world.walls(MovingBody::Player).overlap_depth_for_test(
        position,
        CollisionCapsule::new(component.capsule.radius, component.capsule.half_height),
    )
}

#[test]
fn a_boundary_holds_a_player_however_it_arrives() {
    let ways = [
        // Square on to each side, the east one off its join.
        (Vec2::new(0.0, 2.0), Vec2::X),
        (Vec2::ZERO, Vec2::NEG_X),
        (Vec2::ZERO, Vec2::Y),
        (Vec2::ZERO, Vec2::NEG_Y),
        // Straight at the join, and sliding along the side across it.
        (Vec2::ZERO, Vec2::X),
        (Vec2::new(0.0, -3.0), Vec2::new(1.0, 0.6)),
        // Into corners, square and glancing.
        (Vec2::ZERO, Vec2::new(1.0, 1.0)),
        (Vec2::ZERO, Vec2::new(-1.0, 1.0)),
        (Vec2::ZERO, Vec2::new(1.0, -0.8)),
    ];
    for approach in [
        Approach::Run,
        Approach::Dash,
        Approach::Jump,
        Approach::Slide,
        Approach::Vault,
        Approach::Knocked,
    ] {
        let open = || match approach {
            Approach::Vault => vault_block(),
            _ => open_floor(),
        };
        let bounded = open().with_blocking_volumes_for_test(&boundary());
        for (start, heading) in ways {
            // Only the block lies east.
            if approach == Approach::Vault && heading.x <= 0.0 {
                continue;
            }
            let heading = heading.normalize();
            let what = format!("{approach:?} from {start} toward {heading}");
            let (past, _, states) = drive(&bounded, approach, start, heading);
            assert!(past <= OVERLAP_TOLERANCE, "{what}: {past} m past the face");
            assert!(past > -0.1, "{what}: never reached the boundary, {past} m");
            let expected = match approach {
                Approach::Dash => Some(MovementStateKind::Dash),
                Approach::Slide => Some(MovementStateKind::Slide),
                Approach::Vault => Some(MovementStateKind::Vault),
                _ => None,
            };
            if let Some(expected) = expected {
                assert!(states.contains(&expected), "{what}: only {states:?}");
            }
            let (_, furthest, _) = drive(&open(), approach, start, heading);
            assert!(
                furthest > HALF + 2.0,
                "{what}: control stopped at {furthest}"
            );
        }
    }
}
