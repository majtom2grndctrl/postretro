// Movement on grates and fences: a body stands on, rests against and vaults what shots pass.
// See: context/lib/movement.md §1, §4

use glam::Vec3;
use postretro_collision::EnvironmentView;
use postretro_foundation::{MovementStateKind, PlayerMovementComponent};

use super::environment_tests::descriptor;
use super::swept::floor_below;
use super::vault_tests::{
    REACH, RISER_X, forward, ground_auto, grounded_at_riser, vault_descriptor,
};
use super::{MovementInput, tick_with_immersion};
use crate::collision::moving::CombinedCollisionWorld;
use crate::collision::test_surfaces::{SurfacedLevel, TextureSurface, fence};
use crate::collision::{COS_WALKABLE, CollisionCapsule, CollisionWorld, MovingBody, SKIN_DISTANCE};

const DT: f32 = 1.0 / 60.0;
const ENV: EnvironmentView<'static> = EnvironmentView::level_only(-20.0);
/// The face of the wall or ledge beside the catwalk.
const WALL_X: f32 = 1.0;

/// A grate catwalk at y = 0, a metre over a solid floor, along a wall that
/// rises to `wall_top`.
fn catwalk(wall_top: f32) -> CollisionWorld {
    SurfacedLevel::default()
        .with_box(
            Vec3::new(-20.0, -0.1, -20.0),
            Vec3::new(WALL_X, 0.0, 20.0),
            fence(),
        )
        .with_box(
            Vec3::new(-20.0, -1.1, -20.0),
            Vec3::new(20.0, -1.0, 20.0),
            TextureSurface::Opaque,
        )
        .with_box(
            Vec3::new(WALL_X, -1.0, -20.0),
            Vec3::new(WALL_X + 0.5, wall_top, 20.0),
            TextureSurface::Opaque,
        )
        .build()
}

fn step(
    component: &mut PlayerMovementComponent,
    world: &CollisionWorld,
    input: &MovementInput,
    position: Vec3,
) -> Vec3 {
    tick_with_immersion(component, input, world, ENV, DT, position).0
}

#[test]
fn player_pressed_against_a_wall_on_a_grate_catwalk_stays_grounded() {
    let world = catwalk(4.0);
    let desc = descriptor();
    let mut component = PlayerMovementComponent::from_descriptor(&desc);
    let mut position = Vec3::new(0.0, REACH + 0.05, 0.0);
    // `forward` walks +X into the wall and keeps pressing.
    for tick in 0..90 {
        position = step(&mut component, &world, &forward(), position);
        if tick >= 30 {
            assert!(component.is_grounded(), "tick {tick} at {position:?}");
        }
    }
    let feet = position.y - REACH;
    assert!(
        feet.abs() < 2.0 * SKIN_DISTANCE,
        "stands on the grate at {feet}"
    );
    assert!(
        position.x > WALL_X - desc.capsule.radius - 2.0 * SKIN_DISTANCE,
        "pressed to the wall at {}",
        position.x
    );
}

// Beside a ledge the downward sweep meets its edge at a steep normal, and a
// centre ray looks for the floor instead: that ray must stop at the grate too.
#[test]
fn floor_probe_past_a_ledge_edge_finds_the_grate_not_the_floor_beneath() {
    let world = catwalk(0.3);
    let capsule = CollisionCapsule::new(0.4, 0.8);
    let gap = 0.3;
    let position = Vec3::new(WALL_X - 0.35, REACH + gap, 0.0);
    let sweep = world
        .walls(MovingBody::Player)
        .cast_capsule(position, &capsule.parry(), Vec3::NEG_Y, 2.0)
        .expect("the sweep meets something");
    assert!(
        sweep.normal.y < COS_WALKABLE,
        "the sweep meets the ledge's edge: {sweep:?}"
    );

    let floor = floor_below(
        &CombinedCollisionWorld::static_only(&world, MovingBody::Player),
        capsule,
        position,
        2.0,
        COS_WALKABLE,
    )
    .expect("a floor below");
    assert!(
        (floor.drop - (gap - SKIN_DISTANCE)).abs() < 1.0e-4,
        "{floor:?}"
    );
}

/// Solid floor up to the riser and a block of `surface` beyond, `top` high.
fn block_world(top: f32, surface: TextureSurface) -> CollisionWorld {
    SurfacedLevel::default()
        .with_box(
            Vec3::new(-20.0, -0.1, -20.0),
            Vec3::new(RISER_X, 0.0, 20.0),
            TextureSurface::Opaque,
        )
        .with_box(
            Vec3::new(RISER_X, 0.0, -20.0),
            Vec3::new(RISER_X + 20.0, top, 20.0),
            surface,
        )
        .build()
}

#[test]
fn vault_finds_the_top_of_a_fence_as_it_does_an_opaque_block() {
    const TOP: f32 = 1.2;
    let desc = vault_descriptor(ground_auto());
    let vault_onto = |surface| {
        let world = block_world(TOP, surface);
        let (mut component, mut position) = grounded_at_riser(&desc, &world, 0.05);
        position = step(&mut component, &world, &forward(), position);
        assert_eq!(
            component.movement_state.kind(),
            MovementStateKind::Vault,
            "{surface:?}"
        );
        for _ in 0..60 {
            position = step(&mut component, &world, &forward(), position);
        }
        assert!(component.is_grounded(), "{surface:?}");
        position
    };
    let on_fence = vault_onto(fence());
    assert!(
        (on_fence.y - REACH - TOP).abs() < 2.0 * SKIN_DISTANCE,
        "stands on the fence's top at {on_fence:?}"
    );
    assert!(on_fence.x > RISER_X);
    assert_eq!(on_fence, vault_onto(TextureSurface::Opaque));
    assert_eq!(on_fence, vault_onto(TextureSurface::Sky));
}
