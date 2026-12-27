//! Shot and sight queries over static geometry plus kinematic movers at a pose.
//!
//! A mover contact is a world contact: callers resolve shots, splash and sight
//! the same way whichever surface stopped them. [`CombinedCastHit::source`]
//! is public for consumers that need the surface itself, such as cover.
// See: context/lib/networking.md §Combat authority · context/lib/entity_model.md §Components (Splash), §7c

use glam::Vec3;
use parry3d::math::Pose;
use parry3d::query::{RayCast, ShapeCastOptions, cast_shapes};
use parry3d::shape::Ball;

use super::moving::{
    CollisionSource, CombinedCastHit, CombinedCollisionWorld, MoverCollider, choose_nearest,
    mover_bound_may_reach_segment, mover_shape_hit, point_inside_posed_mover, static_shape_hit,
    transform_pose, triangles_enclose_point,
};
use super::{
    CollisionWorld, StopRule, cast_sphere_exact_parry, inclusive_query_limit, within_limit,
};

/// Whether the exact segment from `eye` to `aim` is clear of the surfaces
/// `rule` names, static or on a mover at its pose. Damage paths ask for
/// [`StopRule::Shots`], perception for [`StopRule::Sight`]. The static part is
/// [`super::line_of_sight`] exactly: a hit at the aim point counts as clear,
/// and a degenerate segment as blocked.
pub fn line_of_sight_combined(
    eye: Vec3,
    aim: Vec3,
    world: &CombinedCollisionWorld<'_>,
    rule: StopRule,
) -> bool {
    let to_aim = aim - eye;
    let distance = to_aim.length();
    if !distance.is_finite() || distance <= 1.0e-5 {
        return false;
    }

    let direction = to_aim / distance;
    let hit = super::moving::cast_ray_combined(
        world.static_world,
        world.movers,
        world.poses,
        eye,
        direction,
        distance,
        rule,
    );
    !matches!(hit, Some(hit) if hit.time_of_impact < distance - 1.0e-4)
}

/// Sweep a sphere of its exact authored radius against the surfaces `rule`
/// names, static or on a mover at its pose; the nearest contact wins. The
/// static part is [`super::cast_sphere_exact`] exactly. A zero radius sweeps a
/// point, so it returns the combined ray's hit from any origin off a surface;
/// from an origin on a surface it passes that surface, as the static sweep
/// does.
///
/// A sphere that starts overlapping a mover's surface and moving into it hits
/// at 0; one moving along or away from it flies on, as against a static wall.
/// A sphere whose centre starts inside a mover's brush reports the first face
/// `rule` stops at on the way out: ask [`mover_enclosing_point`] first where
/// an enclosed start must stop the sweep.
pub fn cast_sphere_exact_combined(
    world: &CombinedCollisionWorld<'_>,
    pos: Vec3,
    radius: f32,
    dir: Vec3,
    max_toi: f32,
    rule: StopRule,
) -> Option<CombinedCastHit> {
    let mut nearest = cast_sphere_exact_parry(world.static_world, pos, radius, dir, max_toi, rule)
        .map(|hit| static_shape_hit(hit, CollisionSource::Static));
    let ball = Ball::new(radius);
    let options = ShapeCastOptions {
        max_time_of_impact: inclusive_query_limit(max_toi),
        target_distance: 0.0,
        stop_at_penetration: false,
        ..Default::default()
    };
    let sphere_pose = Pose::from_translation(pos);
    for mover in world.movers {
        let Some(pose) = world.poses.pose(mover.mover_id) else {
            continue;
        };
        let mover_pose = transform_pose(pose.transform);
        if !mover_bound_may_reach_segment(mover, &mover_pose, pos, dir * max_toi, radius) {
            continue;
        }
        let mesh = &mover.local_mesh;
        let hit = match mover.passes.stopping_mesh(mesh, rule) {
            Some(stopping) => stopping.cast_ball(&mover_pose, pos, &ball, dir, options),
            None => cast_shapes(
                &sphere_pose,
                dir,
                &ball,
                &mover_pose,
                Vec3::ZERO,
                mesh,
                options,
            )
            .ok()
            .flatten(),
        };
        let hit = hit
            .filter(|hit| within_limit(hit.time_of_impact, max_toi))
            .map(|hit| mover_shape_hit(hit, &mover_pose, mover.mover_id, pose));
        choose_nearest(&mut nearest, hit);
    }
    nearest
}

/// How far off a contact the sky query starts, along its normal.
const SKY_PROBE: f32 = 1.0e-2;
/// How far past a contact the sky query looks: a contact carries float error
/// from its flight, and one a client declared carries its own.
const SKY_REACH: f32 = 1.0e-3;

/// Whether a shot of `radius`, 0 for a hitscan ray, that ended at `point`
/// against a surface facing `normal` ended on a sky face. Such a shot stops
/// there and leaves no impact on any peer. One that meets sky and brick at
/// their shared edge ended on the brick.
pub fn contact_is_sky(world: &CollisionWorld, point: Vec3, radius: f32, normal: Vec3) -> bool {
    let Some(rest) = world.surfaces.shot_mesh_without_sky(&world.mesh) else {
        return false;
    };
    let Some(normal) = normal.try_normalize() else {
        return false;
    };
    let (origin, dir, reach) = (point + normal * SKY_PROBE, -normal, SKY_PROBE + SKY_REACH);
    if radius > 0.0 {
        let options = ShapeCastOptions {
            max_time_of_impact: reach,
            target_distance: 0.0,
            stop_at_penetration: false,
            ..Default::default()
        };
        cast_sphere_exact_parry(world, origin, radius, dir, reach, StopRule::Shots).is_some()
            && rest
                .cast_ball(&Pose::IDENTITY, origin, &Ball::new(radius), dir, options)
                .is_none()
    } else {
        super::cast_ray_parry(world, origin, dir, reach, StopRule::Shots).is_some()
            && rest
                .cast_ray(
                    &Pose::IDENTITY,
                    &parry3d::query::Ray::new(origin, dir),
                    reach,
                )
                .is_none()
    }
}

/// The first mover, in collider order, with a brush that strictly encloses
/// `point` and stops shots on every side. A projectile whose centre is enclosed
/// at the start of its step is struck where it is: a sweep from inside the
/// brush would report the far face. A brush with any side shots pass encloses
/// nothing, as a static fence does not: the sweep meets its faces from within.
/// A sphere that only overlaps a surface is not enclosed; the sweep handles it.
/// A point on a surface may read either way.
pub fn mover_enclosing_point(world: &CombinedCollisionWorld<'_>, point: Vec3) -> Option<u32> {
    if !point.is_finite() {
        return None;
    }
    world.movers.iter().find_map(|mover| {
        let pose = world.poses.pose(mover.mover_id)?;
        shot_stopping_brush_encloses(mover, &transform_pose(pose.transform), point)
            .then_some(mover.mover_id)
    })
}

/// Movers whose bound cannot reach the point are skipped.
fn shot_stopping_brush_encloses(mover: &MoverCollider, mover_pose: &Pose, point: Vec3) -> bool {
    match mover.passes.shot_stopping_brushes(&mover.local_mesh) {
        Some(brushes) => triangles_enclose_point(mover, mover_pose, brushes.indices(), point),
        None => point_inside_posed_mover(mover, mover_pose, point),
    }
}

/// Distance along `dir` from `origin`, within `max_toi`, to the first surface
/// of mover `mover_id` that bounds a brush [`mover_enclosing_point`] counts.
/// From inside such a brush this is where the ray leaves it, or meets another;
/// from a point on the surface heading inward it is 0. The sides of a brush
/// shots pass are no way out of anything, so the ray ignores them, the ones
/// that stop shots too.
pub fn mover_surface_distance(
    world: &CombinedCollisionWorld<'_>,
    mover_id: u32,
    origin: Vec3,
    dir: Vec3,
    max_toi: f32,
) -> Option<f32> {
    let mover = world
        .movers
        .iter()
        .find(|mover| mover.mover_id == mover_id)?;
    let pose = world.poses.pose(mover_id)?;
    let mover_pose = transform_pose(pose.transform);
    let ray = parry3d::query::Ray::new(origin, dir);
    let limit = inclusive_query_limit(max_toi);
    let mesh = &mover.local_mesh;
    let distance = match mover.passes.shot_stopping_brushes(mesh) {
        Some(brushes) => brushes
            .cast_ray(&mover_pose, &ray, limit)
            .map(|hit| hit.time_of_impact),
        None => mesh.cast_ray(&mover_pose, &ray, limit, true),
    };
    distance.filter(|toi| within_limit(*toi, max_toi))
}

#[cfg(test)]
#[path = "shot_queries_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "mover_enclosure_tests.rs"]
mod enclosure_tests;
