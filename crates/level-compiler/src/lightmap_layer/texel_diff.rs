// The warm diff of one (light, chart) pair: which texels an edit can reach, by their
// segments and their shaft tiles' cull verdicts.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use glam::{DVec3, Vec3};

use super::chart_records::{ChartRecords, TILE_UNTESTED};
use super::shaft_cull::{EMITTER_SLACK, SHAFT_TILE_TEXELS, ShaftCull};
use crate::chart_raster::{chart_interior_dims, chart_texel_seed, chart_texel_world_position};
use crate::lightmap_bake::{
    Chart, DIRECTIONAL_LIGHT_RAY_LENGTH_METERS, RAY_EPSILON, directional_light_direction,
    light_texel_reached,
};
use crate::map_data::{LightType, MapLight};
use crate::ray_traversal::AtSky;
use crate::reach_geometry::{ChangedShare, ChangedTriangles};
use crate::texel_footprint::{SegmentKind, TexelFrame, TexelSampler, TexelSite};

/// A chart's baseline in a warm diff: the records an earlier build stored
/// for this light and chart, whose frame matches, and the light's changed
/// triangles between that build's reach geometry and this one's.
#[derive(Clone, Copy)]
pub(crate) struct ChartBaseline<'a> {
    pub(crate) records: &'a ChartRecords,
    pub(crate) changed: &'a ChangedTriangles,
}

/// One bit per chart-interior texel: set where the texel re-traces.
pub(super) struct DirtyTexels {
    bits: Vec<u64>,
    width: i32,
    height: i32,
}

impl DirtyTexels {
    pub(super) fn new(width: i32, height: i32) -> Self {
        let texels = (width.max(0) * height.max(0)) as usize;
        Self {
            bits: vec![0; texels.div_ceil(64)],
            width,
            height,
        }
    }

    pub(super) fn mark(&mut self, tx: i32, ty: i32) {
        let bit = (ty * self.width + tx) as usize;
        self.bits[bit / 64] |= 1 << (bit % 64);
    }

    pub(super) fn get(&self, tx: i32, ty: i32) -> bool {
        let bit = (ty * self.width + tx) as usize;
        self.bits[bit / 64] & (1 << (bit % 64)) != 0
    }

    pub(super) fn mark_tile(&mut self, tile_x: i32, tile_y: i32) {
        let edge = SHAFT_TILE_TEXELS;
        for ty in tile_y * edge..((tile_y + 1) * edge).min(self.height) {
            for tx in tile_x * edge..((tile_x + 1) * edge).min(self.width) {
                self.mark(tx, ty);
            }
        }
    }
}

/// A conservative tapered capsule around every segment a set of texels can
/// trace toward `light`: from a ball holding every segment start to a ball
/// holding every target. A point on a segment from the first ball to the
/// second lies within the linearly interpolated radius of the axis, so a
/// box the capsule misses meets no segment.
pub(crate) struct SegmentCapsule {
    start: DVec3,
    start_radius: f64,
    end: DVec3,
    end_radius: f64,
}

impl SegmentCapsule {
    /// The capsule for texel starts within `start_radius` of `start`.
    pub(crate) fn new(light: &MapLight, start: DVec3, start_radius: f64) -> Self {
        let (end, end_radius) = match light.light_type {
            LightType::Point | LightType::Spot => (
                light.origin.as_vec3().as_dvec3(),
                f64::from(light.light_size.max(0.0)) + EMITTER_SLACK,
            ),
            LightType::Area => {
                let (centre, radius) = light.emitter_sphere();
                (centre, radius + EMITTER_SLACK)
            }
            LightType::Directional => {
                // Targets lie `DIRECTIONAL_LIGHT_RAY_LENGTH_METERS` from their
                // sample point, within the cone's half-angle of the axis.
                let length = f64::from(DIRECTIONAL_LIGHT_RAY_LENGTH_METERS);
                let half = f64::from(light.angular_diameter.max(0.0)).to_radians() * 0.5;
                (
                    start + directional_light_direction(light).as_dvec3() * length,
                    start_radius + length * (half * 1.01 + 1.0e-6),
                )
            }
        };
        Self {
            start,
            start_radius,
            end,
            end_radius,
        }
    }

    /// Whether the box `[min, max]` may meet a segment inside the capsule,
    /// with slack for the box query's own reach past a segment: its far-slab
    /// scale, its prune slack of 1 cm plus 0.01% of the bound, and `f32`
    /// rounding of the segment ends.
    pub(crate) fn may_meet(&self, min: [f32; 3], max: [f32; 3]) -> bool {
        let lo = Vec3::from(min).as_dvec3();
        let hi = Vec3::from(max).as_dvec3();
        let centre = (lo + hi) * 0.5;
        let box_radius = (hi - lo).length() * 0.5;
        let axis = self.end - self.start;
        let length = axis.length();
        let slack = 0.02
            + 2.0e-4 * (length + self.end_radius)
            + 1.0e-5 * (self.start.length() + self.end.length());
        let reach = box_radius + slack;
        let w = centre - self.start;
        if length.is_nan() || length <= 1.0e-9 {
            return w.length() <= reach + self.start_radius.max(self.end_radius);
        }
        let dir = axis / length;
        let x = w.dot(dir);
        let h = (w - dir * x).length();
        let kappa = (self.end_radius - self.start_radius) / length;
        if kappa.is_nan() || kappa.abs() >= 1.0 || !(h.is_finite() && x.is_finite()) {
            return true;
        }
        // g(s) = |w − s·axis| − r(s) is convex on [0, 1]; its stationary
        // point, clamped, is its minimum there.
        let s = ((x + kappa * h / (1.0 - kappa * kappa).sqrt()) / length).clamp(0.0, 1.0);
        let along = s * length - x;
        let g = (along * along + h * h).sqrt()
            - (self.start_radius + s * (self.end_radius - self.start_radius));
        g <= reach
    }

    /// A box holding every segment inside the capsule, grown by the box
    /// query's own reach past a segment: a bake-tree box outside it is never
    /// offered to one. Rounded outward to `f32`.
    pub(crate) fn query_box(&self) -> bvh::aabb::Aabb<f32, 3> {
        let length = (self.end - self.start).length();
        let slack = 0.02
            + 2.0e-4 * (length + self.end_radius)
            + 1.0e-5 * (self.start.length() + self.end.length());
        let lo = (self.start - DVec3::splat(self.start_radius))
            .min(self.end - DVec3::splat(self.end_radius))
            - DVec3::splat(slack);
        let hi = (self.start + DVec3::splat(self.start_radius))
            .max(self.end + DVec3::splat(self.end_radius))
            + DVec3::splat(slack);
        let down = |c: f64| {
            let n = c as f32;
            if f64::from(n) > c { n.next_down() } else { n }
        };
        let up = |c: f64| {
            let n = c as f32;
            if f64::from(n) < c { n.next_up() } else { n }
        };
        bvh::aabb::Aabb::with_bounds(
            nalgebra::Point3::new(down(lo.x), down(lo.y), down(lo.z)),
            nalgebra::Point3::new(up(hi.x), up(hi.y), up(hi.z)),
        )
    }

    fn may_meet_any(&self, changed: &ChangedTriangles) -> bool {
        changed
            .padded_boxes()
            .any(|(min, max)| self.may_meet(min, max))
    }
}

/// The radius past its texel centre within which a texel's segments start:
/// the footprint radius, and the clip and lead-in reach of a few
/// `RAY_EPSILON`s, plus rounding.
pub(crate) fn start_reach(frame: &TexelFrame, centre: Vec3) -> f64 {
    f64::from(frame.radius()) + 5.0 * f64::from(RAY_EPSILON) + 1.0e-6 * f64::from(centre.length())
}

/// Whether any segment `sampler` could trace at `site` meets a changed
/// triangle's padded box through its own tracer query.
pub(crate) fn texel_crosses(
    light: &MapLight,
    site: &TexelSite,
    sampler: &TexelSampler,
    changed: &ChangedTriangles,
) -> bool {
    let at_sky = AtSky::for_light(light);
    let mut crosses = false;
    sampler.for_each_segment(light, site, |kind, from, to| {
        if crosses {
            return;
        }
        crosses = match kind {
            SegmentKind::Shadow => changed.crosses_segment(from, to, at_sky),
            SegmentKind::Clip => changed.crosses_segment(from, to, AtSky::Blocked),
            SegmentKind::LeadIn => changed.crosses_front_segment(from, to),
        };
    });
    crosses
}

/// The capsule around every segment the texels of `chart` from `(tx0, ty0)`
/// to `(tx1, ty1)` can trace toward `light`: the diff's tile test.
fn tile_capsule(
    light: &MapLight,
    chart: &Chart,
    frame: &TexelFrame,
    (tx0, ty0): (i32, i32),
    (tx1, ty1): (i32, i32),
) -> SegmentCapsule {
    let corners = [(tx0, ty0), (tx1, ty0), (tx0, ty1), (tx1, ty1)]
        .map(|(tx, ty)| chart_texel_world_position(chart, tx, ty).as_dvec3());
    let centre = corners.iter().copied().sum::<DVec3>() * 0.25;
    let spread = corners
        .iter()
        .map(|corner| corner.distance(centre))
        .fold(0.0, f64::max);
    SegmentCapsule::new(light, centre, spread + start_reach(frame, centre.as_vec3()))
}

/// The dense-change signal of a lightmap light: of the shaft-cull tiles of
/// `charts` (its kept charts), those whose tile capsule may meet a changed
/// triangle, as the warm diff's own first test finds them. The diff tests every texel of
/// such a tile segment by segment, so this share predicts its cost before
/// it runs. Reads only the charts, the light and the changed set: the same
/// inputs give the same share.
pub(crate) fn flagged_tile_share<'c>(
    light: &MapLight,
    charts: impl IntoIterator<Item = &'c Chart>,
    changed: &ChangedTriangles,
) -> ChangedShare {
    let edge = SHAFT_TILE_TEXELS;
    let mut share = ChangedShare::default();
    for chart in charts {
        let (width, height) = chart_interior_dims(chart);
        if width <= 0 || height <= 0 {
            continue;
        }
        let frame = TexelFrame::for_chart(chart);
        for tile_y in 0..(height + edge - 1) / edge {
            for tile_x in 0..(width + edge - 1) / edge {
                let (tx0, ty0) = (tile_x * edge, tile_y * edge);
                let last = (
                    ((tile_x + 1) * edge).min(width) - 1,
                    ((tile_y + 1) * edge).min(height) - 1,
                );
                share.reach += 1;
                if tile_capsule(light, chart, &frame, (tx0, ty0), last).may_meet_any(changed) {
                    share.changed += 1;
                }
            }
        }
    }
    share
}

/// Mark every reached texel of `chart` one of whose segments can meet a
/// changed triangle. Tiles and then texels whose capsule misses every
/// changed box skip the per-segment test.
pub(super) fn mark_crossing_texels(
    light: &MapLight,
    chart: &Chart,
    sampler: &TexelSampler,
    frame: &TexelFrame,
    changed: &ChangedTriangles,
    dirty: &mut DirtyTexels,
) {
    let (width, height) = chart_interior_dims(chart);
    let edge = SHAFT_TILE_TEXELS;
    for tile_y in 0..(height + edge - 1) / edge {
        for tile_x in 0..(width + edge - 1) / edge {
            let (tx0, ty0) = (tile_x * edge, tile_y * edge);
            let (tx1, ty1) = (
                ((tile_x + 1) * edge).min(width) - 1,
                ((tile_y + 1) * edge).min(height) - 1,
            );
            let tile_capsule = tile_capsule(light, chart, frame, (tx0, ty0), (tx1, ty1));
            if !tile_capsule.may_meet_any(changed) {
                continue;
            }
            for ty in ty0..=ty1 {
                for tx in tx0..=tx1 {
                    if dirty.get(tx, ty) {
                        continue;
                    }
                    let world_p = chart_texel_world_position(chart, tx, ty);
                    if !light_texel_reached(light, world_p, chart.normal) {
                        continue;
                    }
                    let capsule =
                        SegmentCapsule::new(light, world_p.as_dvec3(), start_reach(frame, world_p));
                    if !capsule.may_meet_any(changed) {
                        continue;
                    }
                    let site = TexelSite {
                        world_p,
                        normal: chart.normal,
                        seed: chart_texel_seed(chart, tx, ty),
                        frame: *frame,
                        may_clip: true,
                    };
                    if texel_crosses(light, &site, sampler, changed) {
                        dirty.mark(tx, ty);
                    }
                }
            }
        }
    }
}

/// Apply the tile rule: a tile whose baseline verdict was tested, whose
/// cull query now holds a changed triangle, and whose verdict this build
/// differs re-traces whole. Each verdict this tests lands in `verdicts`, the
/// walk's own lazily filled table, so the walk reads it rather than testing
/// again. `force_clear` is the tests' hook that clears every tested tile.
pub(super) fn mark_verdict_tiles(
    shaft: &ShaftCull<'_>,
    baseline: &ChartRecords,
    changed: &ChangedTriangles,
    tiles_wide: i32,
    verdicts: &mut [Option<bool>],
    dirty: &mut DirtyTexels,
    force_clear: bool,
) {
    if baseline.tiles.len() != verdicts.len() {
        return;
    }
    for (tile, &stored) in baseline.tiles.iter().enumerate() {
        if stored == TILE_UNTESTED {
            continue;
        }
        let (tile_x, tile_y) = (tile as i32 % tiles_wide, tile as i32 / tiles_wide);
        let Some(query) = shaft.tile_query(tile_x, tile_y) else {
            continue;
        };
        if !changed.meets_box(&query) {
            continue;
        }
        let clear =
            *verdicts[tile].get_or_insert_with(|| force_clear || shaft.tile_clear(tile_x, tile_y));
        if clear != (stored == super::chart_records::TILE_CLEAR) {
            dirty.mark_tile(tile_x, tile_y);
        }
    }
}
