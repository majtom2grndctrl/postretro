// The ledge rule for body spacing: a shove never carries a grounded body over a
// drop taller than its step height, and slides it along the edge instead.
// See: context/lib/movement.md §6 (Body spacing)

use glam::{Quat, Vec3};

use crate::collision::moving::CombinedCollisionWorld;
use crate::collision::{CollisionCapsule, SKIN_DISTANCE};
use crate::movement::substrate::cast_ray_query;
use crate::movement::swept::StepParams;

/// Turns tried on each side of a refused shove, evenly up to a right angle.
const SIDE_TURNS: u32 = 4;

/// Halvings that then close in on the edge's own direction: within about 1.5
/// degrees.
const SIDE_REFINEMENTS: u32 = 4;

/// Two sides this close in angle, in radians, make the shove square on to the
/// edge, within about 3 degrees. It then goes neither way, or a body held at an
/// edge would creep sideways and let whoever presses it slip past.
const SQUARE_ON: f32 = 0.1;

/// The part of `shove`, m/s over a step of `dt`, that keeps a grounded body on
/// its floor. `walk` is where the body's own velocity takes it in that step,
/// which the rule never judges: walking off a ledge stays the body's choice.
///
/// Whole when the floor carries on. Else the most of it that runs along the
/// edge, or nothing.
pub(super) fn hold_shove_at_ledge(
    collision: &CombinedCollisionWorld<'_>,
    capsule: CollisionCapsule,
    position: Vec3,
    walk: Vec3,
    shove: Vec3,
    dt: f32,
    step: StepParams,
) -> Vec3 {
    let from = position + walk * dt;
    let supported = |shove: Vec3| floor_carries_on(collision, capsule, from + shove * dt, step);
    if shove == Vec3::ZERO || supported(shove) {
        return shove;
    }
    let turned = |angle: f32| {
        let direction = Quat::from_rotation_y(angle) * shove.normalize_or_zero();
        direction * shove.dot(direction)
    };
    let turn = std::f32::consts::FRAC_PI_2 / SIDE_TURNS as f32;
    let along_edge = |side: f32| {
        // The last turn is a right angle, which leaves none of the shove.
        let first = (1..SIDE_TURNS).find(|&n| supported(turned(side * turn * n as f32)))?;
        let mut refused = turn * (first - 1) as f32;
        let mut kept = turn * first as f32;
        for _ in 0..SIDE_REFINEMENTS {
            let middle = 0.5 * (refused + kept);
            if supported(turned(side * middle)) {
                kept = middle;
            } else {
                refused = middle;
            }
        }
        Some((kept, turned(side * kept)))
    };
    match (along_edge(1.0), along_edge(-1.0)) {
        (Some((left, toward_left)), Some((right, toward_right)))
            if (left - right).abs() <= SQUARE_ON =>
        {
            // Only the part the two share, up to the edge and no further.
            let ahead = (toward_left + toward_right) * 0.5;
            if supported(ahead) { ahead } else { Vec3::ZERO }
        }
        (Some((left, shove)), Some((right, _))) if left < right => shove,
        (_, Some((_, shove))) | (Some((_, shove)), None) => shove,
        (None, None) => Vec3::ZERO,
    }
}

/// Whether a capsule centred at `position` has walkable floor within a step
/// below its feet. Judged under its centre: a body resting on its rim, centre
/// past the edge, is one gravity then works off.
fn floor_carries_on(
    collision: &CombinedCollisionWorld<'_>,
    capsule: CollisionCapsule,
    position: Vec3,
    step: StepParams,
) -> bool {
    // On a slope the centre rides this much higher than on flat floor.
    let slope_rise = capsule.radius * (1.0 / step.cos_walkable - 1.0);
    // One skin for the gap a resting body keeps, one for the lift a floor push
    // may have left it at.
    let drop = step.step_height.max(slope_rise) + 2.0 * SKIN_DISTANCE;
    cast_ray_query(
        collision,
        position,
        Vec3::NEG_Y,
        capsule.half_height + capsule.radius + drop,
    )
    .is_some_and(|hit| hit.normal.y >= step.cos_walkable)
}
