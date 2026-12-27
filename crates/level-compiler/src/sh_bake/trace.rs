// SH bake ray generation and BVH traversal: closest hit and segment occlusion.
// See: context/lib/build_pipeline.md §Compiler pipeline

use glam::Vec3;

use super::{RAY_EPSILON, RaytracingCtx, SKY_COLOR};
use crate::bake_math;
use crate::bvh_build::BvhPrimitive;
use crate::ray_traversal::{AtSky, TraceRay, TriangleHit, primitive_triangles, triangle_points};

/// Fibonacci-sphere directions: evenly-spaced, no RNG, identical input → identical output.
pub(super) fn sphere_directions(count: u32, seed: u64) -> Vec<Vec3> {
    let mut out = Vec::with_capacity(count as usize);
    let phi = std::f32::consts::PI * (3.0 - (5.0_f32).sqrt()); // golden angle
    let seed_offset = ((seed & 0xFFFF_FFFF) as f32) / (u32::MAX as f32);
    for i in 0..count {
        let t = (i as f32 + 0.5) / count as f32;
        let y = 1.0 - 2.0 * t;
        let radius = (1.0 - y * y).max(0.0).sqrt();
        let theta = phi * i as f32 + seed_offset * std::f32::consts::TAU;
        let x = bake_math::cos(theta) * radius;
        let z = bake_math::sin(theta) * radius;
        out.push(Vec3::new(x, y, z).normalize());
    }
    out
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Hit {
    pub(crate) texture_index: u32,
    pub(crate) point: Vec3,
    /// The triangle's geometric normal, flipped toward the ray.
    pub(crate) normal: Vec3,
    pub(crate) distance: f32,
    /// Index-buffer offset of the hit triangle's first index: names the
    /// pre-cut face through `GeometryResult::face_index_ranges`, and its
    /// stable identity through `GeometryResult::triangle_id`.
    pub(crate) triangle: u32,
}

/// Test one leaf's triangles against the ray; keeps the nearest hit in
/// `best`. Of hits at exactly the same `f32` distance, the one with the
/// smaller stable triangle id wins ([`wins_tie`]), so the answer depends on
/// neither BVH visit order nor the primitive sort key. Returns whether
/// `best` changed.
fn closest_hit_in_leaf(
    ctx: &RaytracingCtx<'_>,
    prim: &BvhPrimitive,
    ray: &TraceRay,
    max_distance: f32,
    best: &mut Option<Hit>,
) -> bool {
    let mut changed = false;
    for tri in primitive_triangles(prim) {
        let points = triangle_points(ctx.geometry, tri);
        let Some(hit) = ray.hit(points, RAY_EPSILON, max_distance) else {
            continue;
        };
        let dist = hit.t as f32;
        let keeps = match best.as_ref() {
            None => true,
            Some(b) => {
                dist < b.distance || (dist == b.distance && wins_tie(ctx, tri as u32, b.triangle))
            }
        };
        if keeps {
            *best = Some(kept_hit(
                prim.material_bucket_id,
                ray,
                points,
                hit,
                tri as u32,
            ));
            changed = true;
        }
    }
    changed
}

/// The [`Hit`] a closest-hit loop keeps for `triangle`'s accepted crossing
/// `hit` along `ray`: its texture, the point at the `f32` distance, and the
/// normal flipped toward the ray. Every loop and the ray-record re-evaluation
/// ([`rehit`]) build their hit here, so the two agree bit for bit.
#[inline]
fn kept_hit(
    texture_index: u32,
    ray: &TraceRay,
    points: [Vec3; 3],
    hit: TriangleHit,
    triangle: u32,
) -> Hit {
    let dist = hit.t as f32;
    Hit {
        texture_index,
        point: hit_point(ray.origin(), ray.direction(), dist),
        normal: facing_normal(points, hit.front),
        distance: dist,
        triangle,
    }
}

/// The point `distance` along `direction` from a traced ray's (lifted)
/// `origin`: every kept hit's point, and the resolved form's
/// (`surface_radiance::ray_record::ResolvedRay`), so the two agree bit for bit.
#[inline]
pub(crate) fn hit_point(origin: Vec3, direction: Vec3, distance: f32) -> Vec3 {
    origin + direction * distance
}

/// Whether triangle `challenger` beats `holder` at an equal hit distance:
/// the smaller stable triangle id wins. Looked up only on a tie. The prune
/// never drops a tied candidate: its padded box enters no later than the
/// kept distance, and `BoundedRay` keeps every box entering within the
/// bound plus its slack.
fn wins_tie(ctx: &RaytracingCtx<'_>, challenger: u32, holder: u32) -> bool {
    ctx.geometry.triangle_id(challenger) < ctx.geometry.triangle_id(holder)
}

/// Whether `challenger` is kept over `holder` for one ray: nearer, or at the
/// same `f32` distance with the smaller stable triangle id, as every
/// closest-hit loop keeps its hit. A ray record resolving to several
/// candidate triangles keeps the nearest by this rule.
pub(crate) fn kept_over(ctx: &RaytracingCtx<'_>, challenger: &Hit, holder: &Hit) -> bool {
    challenger.distance < holder.distance
        || (challenger.distance == holder.distance
            && wins_tie(ctx, challenger.triangle, holder.triangle))
}

/// The triangle's geometric normal, flipped toward a ray that meets its
/// `front` or back, so indirect illumination does not vanish at back-facing
/// walls.
fn facing_normal([a, b, c]: [Vec3; 3], front: bool) -> Vec3 {
    let normal = (b - a).cross(c - a).normalize_or_zero();
    if front { normal } else { -normal }
}

/// A probe gather ray's hit: the nearest surface along `dir` from `origin`,
/// stepped `RAY_EPSILON` off the origin. Every gather source reads its hit
/// here, so the distance the depth moments take is the same whatever the
/// hit's radiance comes from.
pub(crate) fn gather_hit(ctx: &RaytracingCtx<'_>, origin: Vec3, dir: Vec3) -> Option<Hit> {
    #[cfg(test)]
    crate::bake_counters::bump(|counts| counts.gather_rays += 1);
    closest_hit(ctx, lifted_origin(origin, dir), dir, f32::INFINITY)
}

/// A later-bounce gather ray's hit (`surface_radiance::bounce`): the nearest
/// surface along `dir` from a patch centroid, stepped `RAY_EPSILON` off the
/// origin as [`gather_hit`] steps a probe's. Counted apart from probe
/// gather rays, so the probe-side cost counters do not move with the
/// patch count.
pub(crate) fn bounce_hit(ctx: &RaytracingCtx<'_>, origin: Vec3, dir: Vec3) -> Option<Hit> {
    #[cfg(test)]
    crate::bake_counters::bump(|counts| counts.bounce_rays += 1);
    closest_hit(ctx, lifted_origin(origin, dir), dir, f32::INFINITY)
}

/// The origin a gather or later-bounce ray is traced from: `origin` stepped
/// `RAY_EPSILON` along `dir`, clear of the surface or probe it leaves.
#[inline]
pub(crate) fn lifted_origin(origin: Vec3, dir: Vec3) -> Vec3 {
    origin + dir * RAY_EPSILON
}

/// The hit [`gather_hit`] or [`bounce_hit`] reports from `origin` along `dir`
/// when the triangle at index offset `triangle` is the nearest: the shipped
/// hit test on that one triangle, from the same lifted origin, kept as
/// [`closest_hit`] keeps it. `None` when the ray does not meet it. A ray
/// record re-evaluates through this, so a record never carries a distance.
pub(crate) fn rehit(
    ctx: &RaytracingCtx<'_>,
    origin: Vec3,
    dir: Vec3,
    triangle: u32,
) -> Option<Hit> {
    let ray = TraceRay::new(lifted_origin(origin, dir), dir);
    let points = triangle_points(ctx.geometry, triangle as usize);
    let hit = ray.hit(points, RAY_EPSILON, f32::INFINITY)?;
    // The BVH primitive's material bucket is its face's texture index
    // (`bvh_build::collect_primitives`), so the face names it here.
    let face = ctx.geometry.face_of_triangle(triangle);
    let texture_index = ctx.geometry.geometry.faces[face].texture_index;
    Some(kept_hit(texture_index, &ray, points, hit, triangle))
        .filter(|h| h.distance < f32::INFINITY)
}

pub(super) fn closest_hit(
    ctx: &RaytracingCtx<'_>,
    ray_origin: Vec3,
    ray_dir: Vec3,
    max_distance: f32,
) -> Option<Hit> {
    #[cfg(test)]
    crate::bake_counters::begin_ray(crate::bake_counters::RayKind::Gather);
    let ray = TraceRay::new(ray_origin, ray_dir);
    let query = ray.query(max_distance);
    let mut best: Option<Hit> = None;
    for prim in ctx.bvh.traverse_iterator(&query, ctx.primitives) {
        #[cfg(test)]
        crate::bake_counters::bump_trace(|trace| trace.leaf_visits += 1);
        if closest_hit_in_leaf(ctx, prim, &ray, max_distance, &mut best)
            && let Some(hit) = &best
        {
            query.shrink_to(hit.distance);
        }
    }
    best.filter(|h| h.distance < max_distance)
}

/// What a ray that ends on `hit` brings when that face shows a sky:
/// [`SKY_COLOR`], as past every surface. Nothing lights the face, whose PNG
/// only marks it. `None` for a surface that reflects.
pub(super) fn sky_radiance(ctx: &RaytracingCtx<'_>, hit: &Hit) -> Option<Vec3> {
    let geometry = ctx.geometry;
    (!geometry.sky.is_empty() && geometry.shows_sky(geometry.face_of_triangle(hit.triangle)))
        .then_some(Vec3::from_array(SKY_COLOR))
}

/// Whether nothing blocks `from → to`: the lightmap tracer's segment test
/// over the SH context's tree.
pub(crate) fn segment_clear(ctx: &RaytracingCtx<'_>, from: Vec3, to: Vec3, at_sky: AtSky) -> bool {
    crate::ray_traversal::segment_clear(ctx.bvh, ctx.primitives, ctx.geometry, from, to, at_sky)
}

/// The brute-force reference: [`closest_hit`]'s answer with every triangle
/// tested by the shipped hit test, no BVH and no box test. It breaks
/// distance ties by stable triangle id as the traversal does, so the two
/// name the same triangle.
#[cfg(test)]
pub(super) fn closest_hit_brute_force(
    ctx: &RaytracingCtx<'_>,
    ray_origin: Vec3,
    ray_dir: Vec3,
    max_distance: f32,
) -> Option<Hit> {
    let ray = TraceRay::new(ray_origin, ray_dir);
    let mut best: Option<Hit> = None;
    for prim in ctx.primitives {
        closest_hit_in_leaf(ctx, prim, &ray, max_distance, &mut best);
    }
    best.filter(|h| h.distance < max_distance)
}

/// The brute-force reference for [`segment_clear`].
#[cfg(test)]
pub(super) fn segment_clear_brute_force(ctx: &RaytracingCtx<'_>, from: Vec3, to: Vec3) -> bool {
    crate::ray_traversal::segment_clear_brute_force(ctx.geometry, from, to, AtSky::Blocked)
}
