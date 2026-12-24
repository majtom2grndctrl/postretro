//! A movement reload reaches a player at any world height, and a capsule that
//! changes size keeps its feet where they were.
//! See: context/lib/entity_model.md §7b

use super::tests::{movement_descriptor_with_capsule, provenance};
use super::*;
use glam::Vec3;
use postretro_foundation::{CrouchParams, GroundRef};

const RADIUS: f32 = 0.35;
const HALF_HEIGHT: f32 = 0.9;
const CROUCHED: f32 = 0.4;

fn player(jumps: u32, radius: f32, half_height: f32, crouched: f32) -> Vec<EntityTypeDescriptor> {
    let mut descriptor =
        movement_descriptor_with_capsule("player", jumps, radius, half_height, 0.4);
    descriptor.movement.as_mut().unwrap().crouch = Some(CrouchParams {
        half_height: crouched,
        eye_height: 0.3,
        transition_rate: 8.0,
    });
    vec![descriptor]
}

fn feet(registry: &EntityRegistry, pawn: EntityId) -> f32 {
    let capsule = &registry
        .get_component::<PlayerMovementComponent>(pawn)
        .unwrap()
        .capsule;
    registry
        .get_component::<Transform>(pawn)
        .unwrap()
        .position
        .y
        - capsule.half_height
        - capsule.radius
}

/// A pawn of the base descriptor.
fn live_pawn(old: &[EntityTypeDescriptor]) -> PlayerMovementComponent {
    PlayerMovementComponent::from_descriptor(old[0].movement.as_ref().unwrap())
}

/// Stand (or crouch) a pawn on a floor at `floor`, reload it from the base
/// descriptor to `new`, and return its component and where its feet end up.
fn reload_on_floor(
    floor: f32,
    crouched: bool,
    new: &[EntityTypeDescriptor],
) -> (PlayerMovementComponent, f32) {
    let old = player(0, RADIUS, HALF_HEIGHT, CROUCHED);
    let mut live = live_pawn(&old);
    if crouched {
        live.capsule.half_height = CROUCHED;
        live.movement_state = MovementState::Crouching { eye_current: 0.3 };
    }
    let position = Vec3::new(3.0, floor + live.capsule.half_height + RADIUS, -2.0);
    let (registry, pawn) = reload(&old, new, live, position);
    let component = registry
        .get_component::<PlayerMovementComponent>(pawn)
        .unwrap()
        .clone();
    (component, feet(&registry, pawn))
}

/// Reload the pawn `live` at `position` from `old` to `new`.
fn reload(
    old: &[EntityTypeDescriptor],
    new: &[EntityTypeDescriptor],
    live: PlayerMovementComponent,
    position: Vec3,
) -> (EntityRegistry, EntityId) {
    let mut registry = EntityRegistry::new();
    let pawn = registry.spawn(Transform {
        position,
        ..Transform::default()
    });
    registry.set_component(pawn, live).unwrap();
    registry
        .set_component(
            pawn,
            provenance("player", &[DescriptorComponentKind::Movement]),
        )
        .unwrap();

    let plan = plan_descriptor_refresh(old, new, &registry);
    assert!(plan.diagnostics.is_empty(), "{:?}", plan.diagnostics);
    let summary = apply_descriptor_refresh_plan(&plan, &mut registry).unwrap();
    assert_eq!(summary.changed_movement_entities, [pawn]);
    (registry, pawn)
}

// Regression: the refresh was refused for any pawn whose capsule would reach
// below world height 0, as if every floor lay there, so an edit never arrived on
// a lower floor; and above it a taller capsule sank into the ground.
#[test]
fn a_reload_reaches_a_player_at_any_height_and_keeps_its_feet_in_place() {
    let reloads = [
        ("same size", RADIUS, HALF_HEIGHT, CROUCHED),
        ("taller", RADIUS, 1.5, 0.6),
        ("shorter", RADIUS, 0.6, 0.2),
        ("wider", 0.5, HALF_HEIGHT, CROUCHED),
        ("narrower", 0.2, HALF_HEIGHT, CROUCHED),
    ];
    for floor in [5.0, 0.0, -5.0] {
        for crouched in [false, true] {
            for (what, radius, half_height, crouch) in reloads {
                let case = format!("{what}, floor {floor}, crouched {crouched}");
                let new = player(2, radius, half_height, crouch);
                let (component, feet) = reload_on_floor(floor, crouched, &new);
                assert_eq!(component.air.jumps, 2, "{case}: the edit arrives");
                assert_eq!(component.capsule.radius, radius, "{case}");
                let expected = if crouched {
                    CROUCHED.min(crouch)
                } else {
                    half_height
                };
                assert_eq!(component.capsule.half_height, expected, "{case}");
                assert!((feet - floor).abs() < 1.0e-5, "{case}: feet at {feet}");
            }
        }
    }
}

// Regression: a pawn on a slope was raised by the change in radius alone, so a
// wider capsule sank into the face it stood on and a narrower one hung over it.
#[test]
fn a_reload_that_changes_the_radius_keeps_a_player_resting_on_a_slope() {
    let old = player(0, RADIUS, HALF_HEIGHT, CROUCHED);
    for degrees in [30.0_f32, 60.0] {
        let (sin, cos) = degrees.to_radians().sin_cos();
        // A face through the origin.
        let normal = Vec3::new(-sin, cos, 0.0);
        for (radius, half_height) in [(0.55, HALF_HEIGHT), (0.2, HALF_HEIGHT), (0.55, 1.5)] {
            let case = format!("{degrees} degrees, radius {radius}, half height {half_height}");
            let mut live = live_pawn(&old);
            live.ground = GroundRef::World;
            live.last_floor_normal = Some(normal);
            let position = normal * RADIUS + Vec3::Y * HALF_HEIGHT;
            let new = player(0, radius, half_height, CROUCHED);
            let (registry, pawn) = reload(&old, &new, live, position);

            let centre = registry.get_component::<Transform>(pawn).unwrap().position;
            let gap = (centre - Vec3::Y * half_height).dot(normal) - radius;
            assert!(gap.abs() < 1.0e-5, "{case}: {gap} off the face");
        }
    }
}
