//! Following the surface: grounded motion runs tangent to the face that carries
//! the body, at full horizontal speed, for players and agents alike.
//! See: context/lib/movement.md §2

use glam::Vec3;

use crate::collision::moving::{CombinedCollisionWorld, cast_ray_combined_parry};
use crate::collision::{CollisionCapsule, SKIN_DISTANCE};
use crate::movement::substrate::cast_capsule_query;

/// How far off a face, along its normal, a capsule may stand and still be
/// carried by it: the skin it rests at, plus the floor push and rounding. A
/// body perched on a curb's edge stands further than this above the floor
/// beside the curb, so that floor does not steer it.
const CARRY_GAP: f32 = 2.0 * SKIN_DISTANCE;

/// A contact facing further down than this is overhead, not a wall.
const OVERHEAD_UP_DOT: f32 = -0.05;

/// A face this level needs no vertical speed worth setting. It keeps motion on
/// flat ground exactly what it is without following.
const LEVEL_UP_DOT: f32 = 0.999_99;

/// A contact normal this close to a face's own is the face, not its edge.
const FACE_CONTACT_DOT: f32 = 0.999;

/// A sloped face carrying a body: its normal, and a point on it by the body.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Face {
    pub(super) normal: Vec3,
    pub(super) point: Vec3,
}

/// The walkable, sloped face carrying a capsule at `position`. `None` on level
/// ground or off the ground.
///
/// A ray under the centre, not the contact normal: a capsule touching a curb's
/// edge reports a steep one, and following it would launch the body. Where the
/// floor under the centre is out of reach, the body may still rest its side on a
/// face, as at the foot of a steep ramp ([`leaned_on`]). It reads the tick-start pose alone, so reconcile replay recomputes it and nothing
/// crosses the wire.
pub(super) fn carrying_slope(
    collision: &CombinedCollisionWorld<'_>,
    capsule: CollisionCapsule,
    position: Vec3,
    cos_walkable: f32,
) -> Option<Face> {
    // On a slope the round cap touches uphill of the centre, so the ray reaches
    // the face `radius / n.y` below the cap's centre.
    let reach = capsule.half_height + (capsule.radius + CARRY_GAP) / cos_walkable.max(0.1);
    let under = cast_ray_combined_parry(
        collision.static_world,
        collision.movers,
        collision.poses,
        position,
        Vec3::NEG_Y,
        reach,
    )
    .filter(|hit| hit.normal.y >= cos_walkable)
    .filter(|hit| {
        let gap = (hit.time_of_impact - capsule.half_height) * hit.normal.y - capsule.radius;
        gap <= CARRY_GAP
    });
    let face = match under {
        Some(hit) => Face {
            normal: hit.normal,
            point: position - Vec3::Y * hit.time_of_impact,
        },
        None => leaned_on(collision, capsule, position, cos_walkable)?,
    };
    (face.normal.y >= cos_walkable && is_sloped(face.normal)).then_some(face)
}

/// The face a capsule rests its side on. `None` for an edge, whose contact
/// normal belongs to neither face it joins.
fn leaned_on(
    collision: &CombinedCollisionWorld<'_>,
    capsule: CollisionCapsule,
    position: Vec3,
    cos_walkable: f32,
) -> Option<Face> {
    let touch = cast_capsule_query(
        collision,
        position,
        &capsule.parry(),
        Vec3::NEG_Y,
        CARRY_GAP / cos_walkable.max(0.1),
    )?;
    let cap = position - Vec3::Y * capsule.half_height;
    let hit = cast_ray_combined_parry(
        collision.static_world,
        collision.movers,
        collision.poses,
        cap,
        -touch.normal,
        capsule.radius + CARRY_GAP,
    )?;
    is_same_face(hit.normal, touch.normal).then_some(Face {
        normal: hit.normal,
        point: cap - touch.normal * hit.time_of_impact,
    })
}

/// `velocity` turned to run along the face with `normal`: its horizontal part
/// kept whole, its vertical part whatever stays on the face.
pub(super) fn along(velocity: Vec3, normal: Vec3) -> Vec3 {
    let rise = -(normal.x * velocity.x + normal.z * velocity.z) / normal.y;
    Vec3::new(velocity.x, rise, velocity.z)
}

/// The face still followed after a contact that is not floor: a wall turns the
/// body along the slope, but something overhead ends the climb, or the body
/// would press up into it and stall.
pub(super) fn after_wall(followed: Option<Vec3>, contact: Vec3) -> Option<Vec3> {
    followed.filter(|_| contact.y > OVERHEAD_UP_DOT)
}

/// Whether a contact's normal is the face's own.
pub(super) fn is_same_face(face: Vec3, contact: Vec3) -> bool {
    face.dot(contact) > FACE_CONTACT_DOT
}

/// Whether `normal` belongs to a slope rather than level ground.
pub(super) fn is_sloped(normal: Vec3) -> bool {
    normal.y <= LEVEL_UP_DOT
}
