// The ledge rule for body spacing: a shove never carries a grounded body over a
// drop taller than its step height, and slides it along the edge instead. Shared
// by the player and agent sweeps.
// See: context/lib/movement.md §6 (Body spacing)

use glam::{Quat, Vec2, Vec3};

use crate::collision::moving::CombinedCollisionWorld;
use crate::collision::{CollisionCapsule, SKIN_DISTANCE};
use crate::movement::substrate::cast_ray_query;
use crate::movement::surface_follow::{self, Face};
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

/// One run of a body's sweep for the tick.
pub(super) struct Swept<T> {
    /// Where the sweep began, mover carry and displacement included.
    pub(super) from: Vec3,
    pub(super) to: Vec3,
    pub(super) outcome: T,
}

/// Sweep a grounded body's tick with as much of `shove`, m/s over a step of
/// `dt`, as leaves it on its floor: the whole, else the most that runs along the
/// edge, else none. `walk` is the body's own velocity.
///
/// Judged where the sweep ends, since a wall can turn a shove toward the drop,
/// or hold it back from one. Without a shove nothing is judged: walking off a
/// ledge stays the body's choice.
///
/// `sweep` runs the tick with a given shove from the same starting state each
/// time. The last run is the one returned.
pub(super) fn sweep_held_at_ledge<T>(
    collision: &CombinedCollisionWorld<'_>,
    capsule: CollisionCapsule,
    step: StepParams,
    walk: Vec3,
    shove: Vec3,
    dt: f32,
    mut sweep: impl FnMut(Vec3) -> Swept<T>,
) -> T {
    let whole = sweep(shove);
    if shove == Vec3::ZERO || ends_on_floor(collision, capsule, &whole, step) {
        return whole.outcome;
    }
    let along = part_along_edge(collision, capsule, whole.from, walk, shove, dt, step);
    if along != Vec3::ZERO && along != shove {
        let slid = sweep(along);
        if ends_on_floor(collision, capsule, &slid, step) {
            return slid.outcome;
        }
    }
    sweep(Vec3::ZERO).outcome
}

/// Whether the floor carries on under the end of a sweep. Looked for from the
/// height it began at, so a drop it already snapped down still counts.
fn ends_on_floor<T>(
    collision: &CombinedCollisionWorld<'_>,
    capsule: CollisionCapsule,
    swept: &Swept<T>,
    step: StepParams,
) -> bool {
    let above = Vec3::new(swept.to.x, swept.to.y.max(swept.from.y), swept.to.z);
    floor_carries_on(collision, capsule, swept.from, above, step)
}

/// The most of `shove` that runs along the edge it would cross, for a body that
/// starts at `from` and moves itself at `walk`. By floor probes alone: a guess
/// the sweep then proves.
fn part_along_edge(
    collision: &CombinedCollisionWorld<'_>,
    capsule: CollisionCapsule,
    from: Vec3,
    walk: Vec3,
    shove: Vec3,
    dt: f32,
    step: StepParams,
) -> Vec3 {
    let supported = |shove: Vec3| {
        let to = from + (walk + shove) * dt;
        floor_carries_on(collision, capsule, from, to, step)
    };
    if supported(shove) {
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

/// Whether a capsule moved from `from` to `to` has walkable floor there no more
/// than a step below the floor it stood on, or than a slope between them falls
/// away. Judged under its centre: a body resting on its rim, centre past the
/// edge, is one gravity then works off.
fn floor_carries_on(
    collision: &CombinedCollisionWorld<'_>,
    capsule: CollisionCapsule,
    from: Vec3,
    to: Vec3,
    step: StepParams,
) -> bool {
    // One skin for the gap a resting body keeps, one for the lift a floor push
    // may have left it at.
    let feet = capsule.half_height + capsule.radius + 2.0 * SKIN_DISTANCE;
    // On a slope the centre rides higher, and its face is what counts, or the
    // floor at the slope's foot once the centre is past it.
    let (leaned_on, stood_up_dot) =
        surface_follow::carrying_slope(collision, capsule, from, step.cos_walkable).map_or(
            (from.y - feet, 1.0),
            |Face { normal, point }| {
                let away = (from - point).with_y(0.0);
                (point.y - normal.dot(away) / normal.y, normal.y)
            },
        );

    let under = cast_ray_query(collision, from, Vec3::NEG_Y, from.y - leaned_on)
        .filter(|hit| hit.normal.y >= step.cos_walkable);
    let stood_on = under.map_or(leaned_on, |hit| from.y - hit.time_of_impact);

    let travel = Vec2::new(to.x - from.x, to.z - from.z).length();
    let falls = |up_dot: f32| travel * (1.0 - up_dot * up_dot).max(0.0).sqrt() / up_dot;
    let deepest = step.step_height.max(falls(step.cos_walkable)) + SKIN_DISTANCE;
    let reach = to.y - stood_on + deepest;
    cast_ray_query(collision, to, Vec3::NEG_Y, reach).is_some_and(|hit| {
        // Allowed by the floors that are there, not by the steepest a body could
        // stand on: a level ledge below is a drop.
        let drop = stood_on - (to.y - hit.time_of_impact);
        let slope = falls(hit.normal.y.min(stood_up_dot));
        hit.normal.y >= step.cos_walkable && drop <= step.step_height.max(slope) + SKIN_DISTANCE
    })
}
