//! Pickup-volume overlap geometry between item spheres and upright player capsules.

use glam::Vec3;

use crate::trigger_system::range_distance;

/// Squared distance from the sphere centre to the closest point of an upright
/// capsule's axis segment. Capsule radius is deliberately not included here;
/// callers add it when testing overlap.
pub(crate) fn sphere_capsule_distance_squared(
    sphere_center: Vec3,
    capsule_center: Vec3,
    capsule_half_height: f32,
) -> f32 {
    let axis_min_y = capsule_center.y - capsule_half_height.max(0.0);
    let axis_max_y = capsule_center.y + capsule_half_height.max(0.0);
    let horizontal_x = sphere_center.x - capsule_center.x;
    let horizontal_z = sphere_center.z - capsule_center.z;
    let vertical = range_distance(sphere_center.y, axis_min_y, axis_max_y);
    horizontal_x * horizontal_x + vertical * vertical + horizontal_z * horizontal_z
}

/// Exact overlap test for a fixed-radius item sphere and an upright player
/// capsule. This is the canonical pickup-volume geometry used by both touch
/// edges and contender ranking.
pub(crate) fn sphere_overlaps_capsule(
    sphere_center: Vec3,
    sphere_radius: f32,
    capsule_center: Vec3,
    capsule_radius: f32,
    capsule_half_height: f32,
) -> bool {
    if !sphere_center.is_finite()
        || !capsule_center.is_finite()
        || !sphere_radius.is_finite()
        || !capsule_radius.is_finite()
        || !capsule_half_height.is_finite()
        || sphere_radius < 0.0
        || capsule_radius < 0.0
    {
        return false;
    }
    let combined_radius = sphere_radius + capsule_radius;
    sphere_capsule_distance_squared(sphere_center, capsule_center, capsule_half_height)
        <= combined_radius * combined_radius
}
