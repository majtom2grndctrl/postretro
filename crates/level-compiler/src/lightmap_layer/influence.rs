// A light's influence bounds: the layer key's geometry slice and range-only chart reach.
// See: context/lib/build_pipeline.md §Build Cache

use glam::{DVec3, Vec3};

use crate::affinity_grid::{AABB_PADDING_METERS, light_aabb};
use crate::chart_raster::{chart_interior_dims, chart_texel_world_position};
use crate::geometry::GeometryResult;
use crate::lightmap_bake::Chart;
use crate::map_data::{LightType, MapLight};

/// Influence AABB used to bound the geometry slice folded into a light's cache
/// key. Point/Spot → `falloff_range + AABB_PADDING_METERS` cube, widened by the
/// larger of `footprint_radius` and the emitter's overhang past that reach;
/// Directional → the whole-world AABB. Delegates to the authoritative
/// `affinity_grid::light_aabb` (the f32-falloff copy).
///
/// A reached texel lies within `falloff_range`, but a footprint sample's ray
/// leaves from up to one texel pitch beside it, and `_lightmap_scale` lets a
/// pitch exceed the padding. `footprint_radius` is the largest footprint
/// radius among the charts the light reaches; zero (floor off) leaves the
/// bound unchanged unless the emitter overhangs.
///
/// Shadow rays end on the emitter sphere, and the embedded-emitter test
/// (`texel_footprint::embedded_emitter_fraction`) traces segments that stay
/// within `light_size` of the origin (each starts `RAY_EPSILON` behind it), so
/// the bound also holds the sphere. Only an emitter larger than
/// `falloff_range + AABB_PADDING_METERS` widens it, so every other light keeps
/// its bound. The test is then a function of the keyed light and the keyed
/// geometry, and the flag needs no key of its own.
pub fn layer_influence_aabb(
    light: &MapLight,
    world_aabb: (DVec3, DVec3),
    footprint_radius: f32,
) -> (DVec3, DVec3) {
    let (min, max) = light_aabb(light, world_aabb);
    match light.light_type {
        // An area light's `light_size` is 0 and its reach sphere already
        // holds its emitter sphere, so only the footprint pads it.
        LightType::Point | LightType::Spot | LightType::Area => {
            let reach = f64::from((light.falloff_range + AABB_PADDING_METERS).max(0.01));
            let emitter_beyond_reach = f64::from(light.light_size) - reach;
            let pad = f64::from(footprint_radius).max(emitter_beyond_reach);
            if pad > 0.0 {
                let pad = DVec3::splat(pad);
                (min - pad, max + pad)
            } else {
                (min, max)
            }
        }
        LightType::Directional => (min, max),
    }
}

/// [`layer_influence_aabb`] rounded outward to `f32`: the box a reach
/// geometry query tests bake-tree primitive boxes against. The lightmap's
/// partitions and the SH patch-direct layers both read their reach geometry
/// through it.
pub(crate) fn influence_box_f32(
    light: &MapLight,
    world_aabb: (DVec3, DVec3),
    footprint_radius: f32,
) -> ([f32; 3], [f32; 3]) {
    let (min, max) = layer_influence_aabb(light, world_aabb, footprint_radius);
    outward_f32_box(min, max)
}

/// `[min, max]` rounded outward to `f32`, so the `f32` box holds the `f64`
/// one.
pub(crate) fn outward_f32_box(min: DVec3, max: DVec3) -> ([f32; 3], [f32; 3]) {
    let down = |c: f64| {
        let n = c as f32;
        if f64::from(n) > c { n.next_down() } else { n }
    };
    let up = |c: f64| {
        let n = c as f32;
        if f64::from(n) < c { n.next_up() } else { n }
    };
    (
        [down(min.x), down(min.y), down(min.z)],
        [up(max.x), up(max.y), up(max.z)],
    )
}

/// World bounds of a chart's texel centres, padded by
/// `AABB_PADDING_METERS` to absorb `f32` rounding in the texel walk. The pad
/// (0.5 m, borrowed from `affinity_grid`) is deliberately generous and only
/// makes a reach test more conservative; a smaller pad would cull more, and
/// must still exceed the `f32` rounding error of the texel positions.
pub(crate) fn chart_texel_bounds(chart: &Chart) -> Option<(Vec3, Vec3)> {
    if chart.uv_extent[0] <= 0.0 || chart.uv_extent[1] <= 0.0 {
        return None;
    }
    // Texel centres are affine in (tx, ty), so the corner texels bound them.
    let (width, height) = chart_interior_dims(chart);
    let corners = [
        (0, 0),
        (width - 1, 0),
        (0, height - 1),
        (width - 1, height - 1),
    ]
    .map(|(tx, ty)| chart_texel_world_position(chart, tx, ty));
    let pad = Vec3::splat(AABB_PADDING_METERS);
    let min = corners
        .iter()
        .copied()
        .fold(Vec3::splat(f32::INFINITY), Vec3::min);
    let max = corners
        .iter()
        .copied()
        .fold(Vec3::splat(f32::NEG_INFINITY), Vec3::max);
    Some((min - pad, max + pad))
}

/// Whether any texel inside `bounds` may receive a direct term from `light`.
/// Every falloff model is zero beyond `falloff_range`, so a point or spot
/// light reaches no texel farther than that; a directional light reaches all.
/// A chart with no texels is never reached.
///
/// It stays range-only on purpose. The layer key's footprint padding reads
/// it, so a tighter test would move cache keys; the texel-step detector and
/// the shadowmask cut-face estimate read it too, and tightening them saves
/// nothing, so neither output moves. The static bake's partition planning
/// adds [`chart_may_cover`] on top of it.
pub(crate) fn light_may_reach(light: &MapLight, bounds: Option<(Vec3, Vec3)>) -> bool {
    let Some((min, max)) = bounds else {
        return false;
    };
    match light.light_type {
        LightType::Directional => true,
        LightType::Point | LightType::Spot => {
            let origin = light.origin.as_vec3();
            let nearest = origin.clamp(min, max);
            origin.distance(nearest) <= light.falloff_range.max(1.0e-4)
        }
        LightType::Area => {
            let (centre, radius) = light.reach_sphere();
            let nearest = centre.clamp(min.as_dvec3(), max.as_dvec3());
            centre.distance(nearest) <= radius.max(1.0e-4)
        }
    }
}

/// Whole-world AABB over the geometry's vertices, used as the directional-light
/// influence bound. Mirrors `affinity_grid`'s world-AABB computation in f64 so
/// the directional layer's influence matches the authoritative `light_aabb`.
pub fn geometry_world_aabb(geometry: &GeometryResult) -> (DVec3, DVec3) {
    let mut min = DVec3::splat(f64::INFINITY);
    let mut max = DVec3::splat(f64::NEG_INFINITY);
    for v in &geometry.geometry.vertices {
        let p = DVec3::new(
            v.position[0] as f64,
            v.position[1] as f64,
            v.position[2] as f64,
        );
        min = min.min(p);
        max = max.max(p);
    }
    (min, max)
}

/// Padding applied by the per-light cache key's influence bound.
pub const LAYER_AABB_PADDING_METERS: f32 = AABB_PADDING_METERS;
