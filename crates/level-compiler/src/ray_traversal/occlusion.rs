// Bake occlusion segments over the compiler BVH, with the lightmap's remembered occluder.
// See: context/lib/build_pipeline.md §Ray traversal

use std::cell::Cell;

use bvh::aabb::{Aabb, IntersectsAabb};
use bvh::bounding_hierarchy::BHShape;
use bvh::bvh::Bvh;
use glam::Vec3;

use super::pad::leaf_box;
use super::sky::{AtSky, end_at_sky, lift_query, sky_in_lift, start_at_sky};
#[cfg(test)]
use super::sky::{just_past, just_short_of};
use super::{BoundedRay, TraceRay, primitive_triangles, triangle_points};
use crate::bvh_build::BvhPrimitive;
use crate::geometry::GeometryResult;

/// Shadow ray self-intersection offset: a segment's trace starts this far
/// along it and tests to its end. The lightmap and animated
/// weight-map bakers share it; they must agree or chunk boundaries show seams.
pub(crate) const RAY_EPSILON: f32 = 1.0e-3;

/// Whether nothing blocks the segment `from → to`, either face of a triangle
/// counting: [`ShadowSegment`] over the tree's triangles. `from` is the
/// receiver, which `at_sky` counts from.
pub(crate) fn segment_clear(
    bvh: &Bvh<f32, 3>,
    primitives: &[BvhPrimitive],
    geometry: &GeometryResult,
    from: Vec3,
    to: Vec3,
    at_sky: AtSky,
) -> bool {
    let forgotten = Cell::new(None);
    segment_clear_remembering(bvh, primitives, geometry, from, to, at_sky, &forgotten)
}

/// A remembered occluder: the triangle that last blocked a segment, by its
/// first index-buffer offset, and the box the tree stores for the leaf that
/// holds it, copied when it is remembered so the gate reads no tree nodes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Occluder {
    leaf_box: Aabb<f32, 3>,
    triangle: u32,
}

impl Occluder {
    /// Triangle `triangle` of `prim`, a primitive of `bvh`.
    pub(crate) fn new(
        bvh: &Bvh<f32, 3>,
        primitives: &[BvhPrimitive],
        prim: &BvhPrimitive,
        triangle: usize,
    ) -> Self {
        Self {
            leaf_box: leaf_box(bvh, primitives, prim.bh_node_index()),
            triangle: triangle as u32,
        }
    }
}

/// [`segment_clear`] that tests `last_occluder` first and records the
/// triangle that blocks this segment. Neighbouring texels lit by one light
/// are mostly blocked by the same triangle, so a sequential walk over one
/// `(light, chart)` skips most traversals in shadow.
///
/// The remembered triangle is tested only when its leaf box passes the
/// traversal's own query, the box the iterator tests before yielding that
/// leaf. A leaf box that passes has ancestors that pass (each stored box
/// holds the ones below it, and the predicate is monotone in containment),
/// so the triangle is one of the traversal's own candidates: the cache
/// reorders the traversal's work and never changes the answer. A segment that
/// ends at the sky ends before either test, so a remembered triangle beyond it
/// blocks nothing.
pub(crate) fn segment_clear_remembering(
    bvh: &Bvh<f32, 3>,
    primitives: &[BvhPrimitive],
    geometry: &GeometryResult,
    from: Vec3,
    to: Vec3,
    at_sky: AtSky,
    last_occluder: &Cell<Option<Occluder>>,
) -> bool {
    #[cfg(test)]
    {
        crate::bake_counters::bump(|counts| counts.shadow_rays += 1);
        crate::bake_counters::begin_ray(crate::bake_counters::RayKind::Shadow);
    }
    let Some(segment) = ShadowSegment::traced(geometry, from, to, at_sky) else {
        return true;
    };
    let blocks = |tri: usize| segment.meets(triangle_points(geometry, tri));
    let query = segment.ray.query(segment.max_distance);
    if let Some(occluder) = last_occluder.get()
        && (cache_gate_off() || query.intersects_aabb(&occluder.leaf_box))
        && blocks(occluder.triangle as usize)
    {
        return false;
    }
    for prim in bvh.traverse_iterator(&query, primitives) {
        #[cfg(test)]
        crate::bake_counters::bump_trace(|trace| trace.leaf_visits += 1);
        if let Some(tri) = primitive_triangles(prim).find(|&tri| blocks(tri)) {
            last_occluder.set(Some(Occluder::new(bvh, primitives, prim, tri)));
            return false;
        }
    }
    true
}

/// A shadow ray traced from the light toward its receiver, the reverse of a
/// [`ShadowSegment`].
pub(crate) struct LightRay {
    pub(crate) ray: TraceRay,
    /// How far along the ray to look for the sky that lights the receiver:
    /// where it stands, or just past it for a tracer that must err toward lit.
    pub(crate) receiver: f32,
    /// Crossings from here on are the receiving surface, not occluders.
    pub(crate) max_distance: f32,
}

impl LightRay {
    /// The ray's near bound. A sun's light starts at the sky face nearest the
    /// receiver, the last one the ray crosses.
    fn min_distance(&self, geometry: &GeometryResult, at_sky: AtSky) -> f32 {
        match at_sky {
            AtSky::Lit => start_at_sky(geometry, &self.ray, self.receiver).unwrap_or(0.0),
            AtSky::Blocked => 0.0,
        }
    }
}

/// Whether no triangle crosses `light_ray` between its bounds, either face
/// counting: the occlusion walk behind the one tracer whose segment runs from
/// the light.
pub(crate) fn light_ray_clear(
    bvh: &Bvh<f32, 3>,
    primitives: &[BvhPrimitive],
    geometry: &GeometryResult,
    light_ray: &LightRay,
    at_sky: AtSky,
) -> bool {
    let min_distance = light_ray.min_distance(geometry, at_sky);
    let &LightRay {
        ref ray,
        max_distance,
        ..
    } = light_ray;
    let query = ray.query(max_distance);
    !bvh.traverse_iterator(&query, primitives).any(|prim| {
        #[cfg(test)]
        crate::bake_counters::bump_trace(|trace| trace.leaf_visits += 1);
        primitive_triangles(prim).any(|tri| {
            ray.hit(triangle_points(geometry, tri), min_distance, max_distance)
                .is_some()
        })
    })
}

#[cfg(not(test))]
#[inline(always)]
fn cache_gate_off() -> bool {
    false
}

#[cfg(test)]
thread_local! {
    static CACHE_GATE_OFF: Cell<bool> = const { Cell::new(false) };
}

#[cfg(test)]
fn cache_gate_off() -> bool {
    CACHE_GATE_OFF.with(Cell::get)
}

/// Run `work` with the remembered occluder tested before its leaf box: the
/// cache as it was before the gate, for tests that show what the gate fixes.
#[cfg(test)]
pub(crate) fn without_cache_gate<R>(work: impl FnOnce() -> R) -> R {
    let previous = CACHE_GATE_OFF.with(|cell| cell.replace(true));
    let result = work();
    CACHE_GATE_OFF.with(|cell| cell.set(previous));
    result
}

/// One shadow segment `from → to` as every bake shadow test meets a
/// triangle: the ray starts [`RAY_EPSILON`] along the segment and tests to
/// its end, or to the sky a sun's meets first, through the watertight hit
/// test with τ, either face counting. [`segment_clear`] runs it over the
/// tree's triangles; a posed mover's sides run it over their own
/// (`mover_probe_channel::posed_solid`), so a posed brush blocks exactly the
/// segments the same brush placed statically would.
pub(crate) struct ShadowSegment {
    ray: TraceRay,
    max_distance: f32,
}

impl ShadowSegment {
    /// The segment as a shadow test traces it from the receiver `from` over
    /// the static world `geometry`: [`Self::whole`], but one that the sky
    /// lights ends at the nearest sky face. `None` too when that face stands
    /// before the lifted start: nothing is left to block.
    #[inline]
    pub(crate) fn traced(
        geometry: &GeometryResult,
        from: Vec3,
        to: Vec3,
        at_sky: AtSky,
    ) -> Option<Self> {
        let mut segment = Self::whole(from, to)?;
        if at_sky == AtSky::Lit {
            if sky_in_lift(geometry, &segment.ray) {
                return None;
            }
            if let Some(end) = end_at_sky(geometry, &segment.ray, segment.max_distance) {
                segment.max_distance = end;
            }
        }
        Some(segment)
    }

    /// Whether `offers` accepts a box query that a trace of this whole segment
    /// may walk: what a warm diff asks of its changed triangles. A sun's trace
    /// also looks for a sky across its lift.
    pub(crate) fn any_query(&self, at_sky: AtSky, offers: impl Fn(&BoundedRay) -> bool) -> bool {
        offers(&self.ray.query(self.max_distance))
            || (at_sky == AtSky::Lit && offers(&lift_query(&self.ray)))
    }

    /// The segment to its own end, whatever sky it crosses: what a warm diff
    /// tests, since a sky an edit moved may have ended it anywhere. A tracer
    /// takes [`Self::traced`]. `None` for a segment too short to hold a ray,
    /// which nothing blocks.
    #[inline]
    pub(crate) fn whole(from: Vec3, to: Vec3) -> Option<Self> {
        let delta = to - from;
        let length = delta.length();
        if length < RAY_EPSILON {
            return None;
        }
        let dir = delta / length;
        Some(Self {
            ray: TraceRay::new(from + dir * RAY_EPSILON, dir),
            max_distance: length - RAY_EPSILON,
        })
    }

    /// The lifted ray the hit test reads.
    pub(crate) fn ray(&self) -> &TraceRay {
        &self.ray
    }

    /// The ray's far bound: the segment's end, or the sky it ends at.
    pub(crate) fn max_distance(&self) -> f32 {
        self.max_distance
    }

    /// Whether triangle `corners` blocks the segment: a crossing strictly
    /// between the lifted start and the end, within τ of the triangle.
    #[inline(always)]
    pub(crate) fn meets(&self, corners: [Vec3; 3]) -> bool {
        self.ray.hit(corners, 0.0, self.max_distance).is_some()
    }
}

/// The brute-force reference: [`segment_clear`]'s answer with every triangle
/// of `geometry` tested by the shipped hit test, no BVH, no box test and no
/// sky tree. A sun's segment is judged by the rule itself: it is lit when no
/// other triangle's crossing comes before its first sky crossing. A wall in
/// the sky's own plane, at a seam, counts as level with it.
#[cfg(test)]
pub(crate) fn segment_clear_brute_force(
    geometry: &GeometryResult,
    from: Vec3,
    to: Vec3,
    at_sky: AtSky,
) -> bool {
    let Some(segment) = ShadowSegment::whole(from, to) else {
        return true;
    };
    if at_sky == AtSky::Blocked {
        return ray_clear_brute_force(geometry, &segment.ray, 0.0, segment.max_distance);
    }
    let first = |sky: bool| {
        // Only a sky counts across the lift.
        let t_min = if sky { -RAY_EPSILON } else { 0.0 };
        every_triangle(geometry)
            .filter(|&tri| geometry.shows_sky(geometry.face_of_triangle(tri as u32)) == sky)
            .filter_map(|tri| {
                segment
                    .ray
                    .hit(triangle_points(geometry, tri), t_min, segment.max_distance)
            })
            .map(|hit| hit.t)
            .fold(f64::INFINITY, f64::min)
    };
    let wall = first(false);
    wall == f64::INFINITY || f64::from(just_short_of(first(true))) <= wall
}

/// [`light_ray_clear`]'s brute-force reference: a sun's ray is lit when no
/// other triangle's crossing comes after its last sky crossing.
#[cfg(test)]
pub(crate) fn light_ray_clear_brute_force(
    geometry: &GeometryResult,
    light_ray: &LightRay,
    at_sky: AtSky,
) -> bool {
    let &LightRay {
        ref ray,
        receiver,
        max_distance,
    } = light_ray;
    if at_sky == AtSky::Blocked {
        return ray_clear_brute_force(geometry, ray, 0.0, max_distance);
    }
    let last = |sky: bool, bound: f32| {
        every_triangle(geometry)
            .filter(|&tri| geometry.shows_sky(geometry.face_of_triangle(tri as u32)) == sky)
            .filter_map(|tri| ray.hit(triangle_points(geometry, tri), 0.0, bound))
            .map(|hit| hit.t)
            .fold(f64::NEG_INFINITY, f64::max)
    };
    let wall = last(false, max_distance);
    wall == f64::NEG_INFINITY || f64::from(just_past(last(true, receiver))) >= wall
}

/// Whether nothing crosses `ray` strictly between `t_min` and `max_distance`,
/// every triangle a wall.
#[cfg(test)]
fn ray_clear_brute_force(
    geometry: &GeometryResult,
    ray: &TraceRay,
    t_min: f32,
    max_distance: f32,
) -> bool {
    !every_triangle(geometry).any(|tri| {
        ray.hit(triangle_points(geometry, tri), t_min, max_distance)
            .is_some()
    })
}

/// Every triangle of `geometry`'s faces that block light, by first
/// index-buffer offset, in index order: the set the BVH holds.
#[cfg(test)]
pub(crate) fn every_triangle(geometry: &GeometryResult) -> impl Iterator<Item = usize> + '_ {
    geometry.occluding_faces().flat_map(|(_, range)| {
        let start = range.index_offset as usize;
        let end = start + range.index_count as usize;
        (start..end)
            .step_by(3)
            .take_while(move |&tri| tri + 3 <= end)
    })
}
