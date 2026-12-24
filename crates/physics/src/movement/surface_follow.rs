//! Following the surface: grounded motion runs tangent to the face that carries
//! the body, at full horizontal speed, for players and agents alike.
//! See: context/lib/movement.md §2

use glam::Vec3;

use crate::collision::moving::{CombinedCollisionWorld, cast_ray_combined_parry};
use crate::collision::{COS_WALKABLE, CollisionCapsule, SKIN_DISTANCE};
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

/// How far inside an edge its face is looked for.
const EDGE_INSET: f32 = 0.01;

/// How far above and below an edge its face is looked for: more than the
/// steepest footing rises over the inset.
const EDGE_BAND: f32 = 0.06;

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
/// face, as at the foot of a steep ramp, or hang off a ramp's open side
/// ([`leaned_on`]). It reads the pose alone, so reconcile replay recomputes it
/// and nothing crosses the wire.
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

/// The face a capsule rests its side on, or the one ending at the edge it rests
/// on.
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
    let cap = position - Vec3::Y * (capsule.half_height + touch.time_of_impact.max(0.0));
    let contact = cap - touch.normal * (capsule.radius + SKIN_DISTANCE);
    let face = touched_face(collision, capsule, position, touch.normal)
        .or_else(|| face_ending_at(collision, contact, touch.normal))?;
    // Away from the edge, if this is one: a face's height cannot be probed along
    // its own edge.
    let outward = touch.normal - face.normal * touch.normal.dot(face.normal);
    Some(Face {
        point: face.point - outward.normalize_or_zero() * EDGE_INSET,
        ..face
    })
}

/// The face a capsule at `position` touches with contact normal `touch`. `None`
/// for an edge, whose contact normal belongs to neither face it joins.
pub(super) fn touched_face(
    collision: &CombinedCollisionWorld<'_>,
    capsule: CollisionCapsule,
    position: Vec3,
    touch: Vec3,
) -> Option<Face> {
    let cap = position - Vec3::Y * capsule.half_height;
    let hit = cast_ray_combined_parry(
        collision.static_world,
        collision.movers,
        collision.poses,
        cap,
        -touch,
        capsule.radius + CARRY_GAP,
    )?;
    is_same_face(hit.normal, touch).then_some(Face {
        normal: hit.normal,
        point: cap - touch * hit.time_of_impact,
    })
}

/// The face that ends at `edge`, touched with normal `touch` by a body beside
/// it. `None` for a face the body has crested: going on takes it off the face,
/// not up it.
///
/// The contact normal says little about which side the face is on where it
/// nearly matches the face's own, so both sides are tried as well.
fn face_ending_at(collision: &CombinedCollisionWorld<'_>, edge: Vec3, touch: Vec3) -> Option<Face> {
    let inward = Vec3::new(-touch.x, 0.0, -touch.z).normalize_or_zero();
    let side = Vec3::new(-inward.z, 0.0, inward.x);
    [inward, inward + side, inward - side]
        .into_iter()
        .find_map(|inset| {
            let above = edge + inset * EDGE_INSET + Vec3::Y * EDGE_BAND;
            let hit = cast_ray_combined_parry(
                collision.static_world,
                collision.movers,
                collision.poses,
                above,
                Vec3::NEG_Y,
                2.0 * EDGE_BAND,
            )?;
            let below_the_crest = hit.normal.x * touch.x + hit.normal.z * touch.z > 0.0;
            below_the_crest.then_some(Face {
                normal: hit.normal,
                point: above - Vec3::Y * hit.time_of_impact,
            })
        })
}

/// Whether a capsule at `position` that meets `normal` has met floor. A body
/// `rising` off the ground goes on past a steep edge its foot grazes, or jumping
/// at a ledge would end the jump against it.
pub(super) fn meets_floor(
    collision: &CombinedCollisionWorld<'_>,
    capsule: CollisionCapsule,
    position: Vec3,
    normal: Vec3,
    cos_walkable: f32,
    rising: bool,
) -> bool {
    normal.y >= cos_walkable
        && !(rising
            && normal.y < COS_WALKABLE
            && touched_face(collision, capsule, position, normal).is_none())
}

/// `velocity` turned to run along the face with `normal`: its horizontal part
/// kept whole, its vertical part whatever stays on the face.
pub(super) fn along(velocity: Vec3, normal: Vec3) -> Vec3 {
    let rise = -(normal.x * velocity.x + normal.z * velocity.z) / normal.y;
    Vec3::new(velocity.x, rise, velocity.z)
}

/// The face still followed after a `contact` that is not floor. Overhead, only a
/// face the body lies against counts: an edge under it, as on the way up a step,
/// ends there instead.
pub(super) fn after_contact(
    collision: &CombinedCollisionWorld<'_>,
    capsule: CollisionCapsule,
    position: Vec3,
    followed: Option<Vec3>,
    contact: Vec3,
) -> Option<Vec3> {
    followed.filter(|&face| {
        !is_overhead(contact) || touched_face(collision, capsule, position, face).is_some()
    })
}

/// `velocity`, on a body following `face`, turned by a `contact` that is not
/// floor. Something overhead leaves only the crease between the two: turned by
/// the contact alone, the body would press up into it every tick, standing
/// still at full speed.
pub(super) fn turned_by_contact(velocity: Vec3, face: Option<Vec3>, contact: Vec3) -> Vec3 {
    let Some(face) = face.filter(|_| is_overhead(contact)) else {
        return velocity - contact * velocity.dot(contact);
    };
    let climbing = along(velocity, face);
    if climbing.dot(contact) >= 0.0 {
        return velocity;
    }
    let crease = face.cross(contact).normalize_or_zero();
    crease * climbing.dot(crease)
}

/// Whether a contact is something overhead rather than a wall.
pub(super) fn is_overhead(contact: Vec3) -> bool {
    contact.y <= OVERHEAD_UP_DOT
}

/// Whether a contact's normal is the face's own.
pub(super) fn is_same_face(face: Vec3, contact: Vec3) -> bool {
    face.dot(contact) > FACE_CONTACT_DOT
}

/// Whether `normal` belongs to a slope rather than level ground.
pub(super) fn is_sloped(normal: Vec3) -> bool {
    normal.y <= LEVEL_UP_DOT
}
