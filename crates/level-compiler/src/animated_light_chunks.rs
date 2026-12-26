// Animated-light chunks builder.
// See: context/plans/in-progress/animated-light-chunks/index.md

use std::collections::HashMap;

use glam::Vec3;
use postretro_level_format::animated_light_chunks::{
    AnimatedLightChunk, AnimatedLightChunksSection, MAX_ANIMATED_LIGHTS_PER_CHUNK,
};
use postretro_level_format::bvh::BvhSection;

use crate::chart_raster::ChartPlacement;
use crate::geometry::FaceIndexRange;
use crate::light_namespaces::AnimatedBakedLights;
use crate::lightmap_bake::Chart;
use crate::lightmap_layer::chart_may_cover;
use crate::map_data::{LightType, MapLight};
use crate::ray_traversal::AtSky;

/// How many overflow events to log individually before falling back to a
/// single summary log line. Keeps the compile log readable on pathological
/// inputs while preserving the first few diagnostic lines.
const MAX_OVERFLOW_LOG_LINES: u64 = 8;

/// [`build_animated_light_chunks`] for charts atlas preparation may have left
/// unplaced. Each chunk is baked into a weight map at its chart's placement,
/// so without placements there is nowhere to bake one: the map gets no chunks.
///
/// Without static light, id 22 has no blocks and the runtime cannot compose
/// animated lightmaps, so atlas preparation supplies no placements.
pub fn build_placed_animated_light_chunks(
    bvh_section: &BvhSection,
    animated_lights: &AnimatedBakedLights<'_>,
    face_charts: &[Chart],
    face_placements: &[ChartPlacement],
    face_index_ranges: &[FaceIndexRange],
    lightmap_texel_density: f32,
    sky_shows: bool,
) -> (AnimatedLightChunksSection, Vec<(u32, u32)>) {
    if face_placements.len() != face_charts.len() {
        if !animated_lights.is_empty() {
            log::info!(
                "[AnimatedLightChunks] no static lightmap placements; baking no animated-light weight maps"
            );
        }
        return (
            AnimatedLightChunksSection::empty(),
            vec![(0, 0); bvh_section.leaves.len()],
        );
    }
    build_animated_light_chunks(
        bvh_section,
        animated_lights,
        face_charts,
        face_index_ranges,
        lightmap_texel_density,
        sky_shows,
    )
}

/// Build the `AnimatedLightChunksSection` and a parallel per-leaf
/// `(chunk_range_start, chunk_range_count)` table.
///
/// The returned `Vec<(u32, u32)>` is indexed by BVH leaf slot (parallel to
/// `bvh_section.leaves`). The pack stage applies it to the on-disk `BvhLeaf`
/// records during serialization — making the dependency from "this stage
/// must run before BVH serialization" explicit at the call site rather than
/// hidden behind a side-effect on a shared struct.
///
/// `sky_shows`: whether a face of the level shows a sky. Only then does a sun
/// get chunks, on the faces turned toward it: with no sky it lights nothing in a
/// sealed level, and its chunks would take slots from lights that do.
pub fn build_animated_light_chunks(
    bvh_section: &BvhSection,
    animated_lights: &AnimatedBakedLights<'_>,
    face_charts: &[Chart],
    face_index_ranges: &[FaceIndexRange],
    lightmap_texel_density: f32,
    sky_shows: bool,
) -> (AnimatedLightChunksSection, Vec<(u32, u32)>) {
    debug_assert_eq!(
        face_charts.len(),
        face_index_ranges.len(),
        "face_charts and face_index_ranges must be parallel per-face slices",
    );

    // Global floor: one lightmap texel in meters. Used as the minimum
    // per-chart UV-per-texel pitch so a chart with `lightmap_texel_density`
    // (or coarser) resolution never produces sub-texel chunks. Per-chart
    // pitches are derived inside the leaf loop below so the floor matches the
    // chart's actual atlas resolution rather than the global target — a
    // coarser-than-target chart (small UV extent, padded `width_texels`) has
    // a UV-per-texel pitch larger than `lightmap_texel_density`, and
    // subdividing below its own pitch produces chunks whose UV range contains
    // zero texel centers. Under `chunk_atlas_rect`'s center-based ownership,
    // those chunks fall back to identical 1x1 atlas rects and trip
    // `assert_no_overlapping_rects_per_face`.
    let global_min_uv_extent = lightmap_texel_density.max(1.0e-4);

    let animated: Vec<AnimatedLight<'_>> = animated_lights
        .entries()
        .iter()
        .enumerate()
        .filter_map(|(slot, e)| {
            let infl = &e.influence;
            // Without a sky a sun gets no chunks even where the level lets one
            // in, an unsealed map's open side. That gap is older than skies,
            // and closing it would change levels that show none.
            let sun = (sky_shows
                && e.light.light_type == LightType::Directional
                && AtSky::for_light(e.light) == AtSky::Lit)
                .then_some(e.light);
            let bounded = infl.radius != f32::MAX && infl.radius > 0.0;
            (sun.is_some() || bounded).then(|| AnimatedLight {
                filtered_index: slot as u32,
                center: Vec3::from(infl.center),
                radius: infl.radius,
                sun,
            })
        })
        .collect();

    let mut chunks: Vec<AnimatedLightChunk> = Vec::new();
    let mut light_indices: Vec<u32> = Vec::new();
    let mut leaf_chunk_ranges: Vec<(u32, u32)> = vec![(0, 0); bvh_section.leaves.len()];

    if animated.is_empty() {
        log::info!("[AnimatedLightChunks] no animated light has a place to bake; section empty",);
        return (
            AnimatedLightChunksSection {
                chunks,
                light_indices,
            },
            leaf_chunk_ranges,
        );
    }

    // One primitive per face, one face per leaf — `index_offset` is a unique key.
    // Generalizing to a leaf spanning multiple face ranges requires a different
    // mapping structure (e.g. an offset→(face, len) interval tree) — do not
    // re-introduce a linear scan here.
    let mut face_by_offset: HashMap<u32, u32> = HashMap::with_capacity(face_index_ranges.len());
    for (face_index, range) in face_index_ranges.iter().enumerate() {
        if range.index_count == 0 {
            continue;
        }
        let prev = face_by_offset.insert(range.index_offset, face_index as u32);
        debug_assert!(
            prev.is_none(),
            "duplicate FaceIndexRange.index_offset {}: faces {:?} and {} collide",
            range.index_offset,
            prev,
            face_index,
        );
    }

    let mut overflow_chunks: u64 = 0;
    let mut overflow_drops: u64 = 0;
    let mut overflow_log_count: u64 = 0;

    for (leaf_idx, leaf) in bvh_section.leaves.iter().enumerate() {
        let range_start = chunks.len() as u32;

        let leaf_offset = leaf.index_offset;

        debug_assert!(
            face_by_offset.contains_key(&leaf_offset) || leaf.index_count == 0,
            "non-empty leaf at offset {} has no matching face — BVH/geometry contract violation",
            leaf_offset,
        );
        if let Some(&face_index) = face_by_offset.get(&leaf_offset) {
            let face_index_usize = face_index as usize;
            let face_range = &face_index_ranges[face_index_usize];
            debug_assert_eq!(
                face_range.index_count, leaf.index_count,
                "leaf at offset {} spans {} indices but face {} owns {} — \
                 leaves spanning multiple faces require a different mapping \
                 structure (see face_by_offset construction)",
                leaf_offset, leaf.index_count, face_index, face_range.index_count,
            );

            let chart = &face_charts[face_index_usize];

            let face_aabb = project_uv_to_world_aabb(chart, chart.uv_min, chart_uv_max(chart));
            let candidates: Vec<u32> = animated
                .iter()
                .enumerate()
                .filter_map(|(i, al)| {
                    let reaches = match al.sun {
                        Some(sun) => chart_may_cover(sun, chart),
                        None => {
                            sphere_overlaps_aabb(al.center, al.radius, face_aabb.0, face_aabb.1)
                        }
                    };
                    reaches.then_some(i as u32)
                })
                .collect();
            if !candidates.is_empty() {
                // Per-axis UV-per-texel pitch for this chart. The chart's
                // interior resolution is what `chunk_atlas_rect` rounds against,
                // so the floor must match that (not the global target density).
                let (interior_w, interior_h) = crate::chart_raster::chart_interior_dims(chart);
                let chart_u_pitch = if interior_w > 0 {
                    chart.uv_extent[0] / interior_w as f32
                } else {
                    chart.uv_extent[0]
                };
                let chart_v_pitch = if interior_h > 0 {
                    chart.uv_extent[1] / interior_h as f32
                } else {
                    chart.uv_extent[1]
                };
                // Per-axis floor: never subdivide below the chart's own
                // UV-per-texel pitch (otherwise the resulting chunk's UV range
                // contains zero texel centers). Take the max with the global
                // floor so a degenerate chart still bottoms out reasonably.
                let min_u_extent = chart_u_pitch.max(global_min_uv_extent);
                let min_v_extent = chart_v_pitch.max(global_min_uv_extent);
                let grid = TexelGrid {
                    interior: [interior_w as u32, interior_h as u32],
                    pitch: [chart_u_pitch, chart_v_pitch],
                };
                recurse(
                    face_index,
                    chart,
                    &grid,
                    [0, 0],
                    grid.interior,
                    &candidates,
                    &animated,
                    min_u_extent,
                    min_v_extent,
                    &mut chunks,
                    &mut light_indices,
                    &mut overflow_chunks,
                    &mut overflow_drops,
                    &mut overflow_log_count,
                );
            }
        }

        let range_count = chunks.len() as u32 - range_start;
        leaf_chunk_ranges[leaf_idx] = (range_start, range_count);
    }

    let max_per_chunk = chunks.iter().map(|c| c.index_count).max().unwrap_or(0);
    let mean_per_chunk = if chunks.is_empty() {
        0.0
    } else {
        light_indices.len() as f64 / chunks.len() as f64
    };
    log::info!(
        "[AnimatedLightChunks] {} chunks, {} animated lights, max {} / chunk, mean {:.2} / chunk, \
         {} chunks bottomed out at min-extent floor",
        chunks.len(),
        animated.len(),
        max_per_chunk,
        mean_per_chunk,
        overflow_chunks,
    );
    if overflow_chunks > 0 {
        log::warn!(
            "[AnimatedLightChunks] {overflow_chunks} chunks exceeded cap \
             {MAX_ANIMATED_LIGHTS_PER_CHUNK} at the min-extent floor; \
             {overflow_drops} extra light entries retained beyond the cap"
        );
    }

    (
        AnimatedLightChunksSection {
            chunks,
            light_indices,
        },
        leaf_chunk_ranges,
    )
}

#[derive(Debug, Clone, Copy)]
struct AnimatedLight<'a> {
    filtered_index: u32,
    center: Vec3,
    radius: f32,
    /// `Some` for a sun, which reaches the whole of every face turned toward
    /// it whatever its influence says.
    sun: Option<&'a MapLight>,
}

/// A chart's interior texel grid, which chunks split along.
struct TexelGrid {
    interior: [u32; 2],
    pitch: [f32; 2],
}

impl TexelGrid {
    /// UV of texel edge `t` on `axis`. The chart's own edges are its exact
    /// UV bounds, so an unsplit chunk spans the chart bit for bit.
    fn edge_uv(&self, chart: &Chart, axis: usize, t: u32) -> f32 {
        if t == 0 {
            chart.uv_min[axis]
        } else if t == self.interior[axis] {
            chart_uv_max(chart)[axis]
        } else {
            chart.uv_min[axis] + t as f32 * self.pitch[axis]
        }
    }
}

fn chart_uv_max(chart: &Chart) -> [f32; 2] {
    [
        chart.uv_min[0] + chart.uv_extent[0],
        chart.uv_min[1] + chart.uv_extent[1],
    ]
}

/// Subdivide the chunk covering interior texels `lo..hi` until each holds at
/// most the per-chunk light cap. Chunks split on whole texels, so a chunk's UV
/// edge sits on a texel edge — half a texel from every texel center — and
/// `chunk_atlas_rect`'s center-ownership rounding never flips, however large
/// the chart's UVs (a cut face's sub-chart can sit tens of meters from its
/// frame's origin).
#[allow(clippy::too_many_arguments)]
fn recurse(
    face_index: u32,
    chart: &Chart,
    grid: &TexelGrid,
    lo: [u32; 2],
    hi: [u32; 2],
    candidate_indices: &[u32],
    animated: &[AnimatedLight<'_>],
    min_u_extent: f32,
    min_v_extent: f32,
    chunks: &mut Vec<AnimatedLightChunk>,
    light_indices: &mut Vec<u32>,
    overflow_chunks: &mut u64,
    overflow_drops: &mut u64,
    overflow_log_count: &mut u64,
) {
    let uv_min = [grid.edge_uv(chart, 0, lo[0]), grid.edge_uv(chart, 1, lo[1])];
    let uv_max = [grid.edge_uv(chart, 0, hi[0]), grid.edge_uv(chart, 1, hi[1])];
    let (aabb_min, aabb_max) = project_uv_to_world_aabb(chart, uv_min, uv_max);

    let mut hits: Vec<u32> = candidate_indices
        .iter()
        .copied()
        .filter(|&i| {
            let al = &animated[i as usize];
            al.sun.is_some() || sphere_overlaps_aabb(al.center, al.radius, aabb_min, aabb_max)
        })
        .collect();

    if hits.is_empty() {
        return;
    }

    // Termination floor: an axis is "splittable" if halving its texels leaves
    // each half at least one texel and at least the per-axis UV floor (the
    // face's (u_axis, v_axis) basis is orthonormal, so texels times pitch is
    // extent along the face). Use a small epsilon so the floor doesn't flake
    // at exactly 2x pitch.
    let split_eps = 1.0e-5;
    let len = [hi[0] - lo[0], hi[1] - lo[1]];
    // The floor tests half the chunk's extent, as the UV-midpoint split did,
    // so the split decisions match it; `len >= 2` keeps each half a texel.
    let half_uv = |axis: usize| len[axis] as f32 * grid.pitch[axis] * 0.5;
    let u_splittable = len[0] >= 2 && half_uv(0) >= min_u_extent - split_eps;
    let v_splittable = len[1] >= 2 && half_uv(1) >= min_v_extent - split_eps;
    let at_min_extent = !u_splittable && !v_splittable;

    if hits.len() <= MAX_ANIMATED_LIGHTS_PER_CHUNK || at_min_extent {
        if hits.len() > MAX_ANIMATED_LIGHTS_PER_CHUNK {
            *overflow_chunks += 1;
            let dropped = hits.len() - MAX_ANIMATED_LIGHTS_PER_CHUNK;
            *overflow_drops += dropped as u64;
            if *overflow_log_count < MAX_OVERFLOW_LOG_LINES {
                *overflow_log_count += 1;
                log::warn!(
                    "[AnimatedLightChunks] face {face_index} chunk bottomed out at min-extent \
                     with {} animated lights (cap {}); retaining all overlapping lights",
                    hits.len(),
                    MAX_ANIMATED_LIGHTS_PER_CHUNK,
                );
            }
        }
        // Sort for stable on-disk pool ordering independent of candidate iteration order.
        hits.sort_by_key(|&i| animated[i as usize].filtered_index);

        let index_offset = light_indices.len() as u32;
        for &i in &hits {
            light_indices.push(animated[i as usize].filtered_index);
        }
        chunks.push(AnimatedLightChunk {
            aabb_min: aabb_min.to_array(),
            face_index,
            aabb_max: aabb_max.to_array(),
            index_offset,
            uv_min,
            uv_max,
            index_count: hits.len() as u32,
            _padding: 0,
        });
        return;
    }

    // Prefer the bigger axis (tie-break → U for determinism), but fall back
    // to the other when the preferred axis can no longer be split below its
    // chart-pitch floor. `at_min_extent` above guarantees at least one axis
    // is splittable here.
    let prefer_u = uv_max[0] - uv_min[0] >= uv_max[1] - uv_min[1];
    let split_u = match (u_splittable, v_splittable) {
        (true, true) => prefer_u,
        (true, false) => true,
        (false, true) => false,
        (false, false) => unreachable!("at_min_extent guard above"),
    };
    let axis = if split_u { 0 } else { 1 };
    let mid = lo[axis] + len[axis] / 2;
    let (mut left_hi, mut right_lo) = (hi, lo);
    left_hi[axis] = mid;
    right_lo[axis] = mid;

    recurse(
        face_index,
        chart,
        grid,
        lo,
        left_hi,
        &hits,
        animated,
        min_u_extent,
        min_v_extent,
        chunks,
        light_indices,
        overflow_chunks,
        overflow_drops,
        overflow_log_count,
    );
    recurse(
        face_index,
        chart,
        grid,
        right_lo,
        hi,
        &hits,
        animated,
        min_u_extent,
        min_v_extent,
        chunks,
        light_indices,
        overflow_chunks,
        overflow_drops,
        overflow_log_count,
    );
}

/// Project a face-local UV rectangle (in world-meter units) to its world-space
/// AABB via the chart's (origin, u_axis, v_axis) basis. The four UV corners
/// project to four world points; the AABB is their component-wise extent.
fn project_uv_to_world_aabb(chart: &Chart, uv_min: [f32; 2], uv_max: [f32; 2]) -> (Vec3, Vec3) {
    let [u0, v0] = uv_min;
    let [u1, v1] = uv_max;
    let corner = |u: f32, v: f32| chart.origin + chart.u_axis * u + chart.v_axis * v;
    let p00 = corner(u0, v0);
    let p10 = corner(u1, v0);
    let p01 = corner(u0, v1);
    let p11 = corner(u1, v1);
    let mn = p00.min(p10).min(p01).min(p11);
    let mx = p00.max(p10).max(p01).max(p11);
    (mn, mx)
}

/// Faces with geometry whose chart overlaps an animated light's influence,
/// by the same test the chunk builder applies: an upper bound, known at
/// atlas preparation, on the animated blocks those lights can emit (each
/// animated face is one block, and the unlit-chunk cull only drops faces).
/// A sun is left out: every face turned toward it would count, however few
/// the sky lights, and the cap is checked again on the blocks the bake keeps.
pub fn animated_candidate_face_count(
    animated_lights: &AnimatedBakedLights<'_>,
    face_charts: &[Chart],
    face_index_ranges: &[FaceIndexRange],
) -> usize {
    let spheres: Vec<(Vec3, f32)> = animated_lights
        .entries()
        .iter()
        .map(|e| &e.influence)
        .filter(|infl| infl.radius != f32::MAX && infl.radius > 0.0)
        .map(|infl| (Vec3::from(infl.center), infl.radius))
        .collect();
    if spheres.is_empty() {
        return 0;
    }
    debug_assert_eq!(face_charts.len(), face_index_ranges.len());
    face_charts
        .iter()
        .zip(face_index_ranges)
        .filter(|(_, range)| range.index_count > 0)
        .filter(|(chart, _)| {
            let (aabb_min, aabb_max) =
                project_uv_to_world_aabb(chart, chart.uv_min, chart_uv_max(chart));
            spheres
                .iter()
                .any(|&(center, radius)| sphere_overlaps_aabb(center, radius, aabb_min, aabb_max))
        })
        .count()
}

/// Sphere-vs-AABB overlap by closest-point distance.
fn sphere_overlaps_aabb(center: Vec3, radius: f32, aabb_min: Vec3, aabb_max: Vec3) -> bool {
    let closest = center.clamp(aabb_min, aabb_max);
    let d = closest - center;
    d.length_squared() <= radius * radius
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_data::MapLight;
    use postretro_level_format::bvh::{BvhLeaf, BvhSection};
    use postretro_level_format::light_influence::InfluenceRecord;

    fn chart_xz_plane() -> Chart {
        // 1m × 1m face on XZ at y=0, +Y normal. uv_extent = (1, 1).
        Chart {
            origin: Vec3::ZERO,
            u_axis: Vec3::X,
            v_axis: Vec3::Z,
            uv_min: [0.0, 0.0],
            uv_extent: [1.0, 1.0],
            normal: Vec3::Y,
            width_texels: 32,
            height_texels: 32,
            leaf_index: 0,
            window: None,
        }
    }

    /// Non-axis-aligned (u,v) basis; exercises skewed UV→world projection.
    fn chart_tilted(origin: Vec3) -> Chart {
        Chart {
            origin,
            u_axis: Vec3::new(1.0, 0.5, 0.0),
            v_axis: Vec3::new(0.0, 0.5, 1.0),
            uv_min: [0.0, 0.0],
            uv_extent: [1.0, 1.0],
            normal: Vec3::new(0.5, -1.0, 0.5).normalize(),
            width_texels: 32,
            height_texels: 32,
            leaf_index: 0,
            window: None,
        }
    }

    fn tilted_world_point(origin: Vec3, u: f32, v: f32) -> Vec3 {
        origin + Vec3::new(1.0, 0.5, 0.0) * u + Vec3::new(0.0, 0.5, 1.0) * v
    }

    fn make_bvh_with_one_leaf() -> BvhSection {
        BvhSection {
            nodes: Vec::new(),
            leaves: vec![BvhLeaf {
                aabb_min: [0.0, 0.0, 0.0],
                material_bucket_id: 0,
                aabb_max: [1.0, 0.0, 1.0],
                index_offset: 0,
                index_count: 6,
                cell_id: 0,
                // Populated by pack-time stamping from the per-leaf range table.
                chunk_range_start: 0,
                chunk_range_count: 0,
            }],
            root_node_index: 0,
        }
    }

    fn make_bvh_with_n_leaves(n: usize) -> BvhSection {
        let leaves = (0..n)
            .map(|i| BvhLeaf {
                aabb_min: [0.0, 0.0, 0.0],
                material_bucket_id: 0,
                aabb_max: [1.0, 0.0, 1.0],
                index_offset: (i * 6) as u32,
                index_count: 6,
                cell_id: 0,
                chunk_range_start: 0,
                chunk_range_count: 0,
            })
            .collect();
        BvhSection {
            nodes: Vec::new(),
            leaves,
            root_node_index: 0,
        }
    }

    fn one_face_range() -> Vec<FaceIndexRange> {
        vec![FaceIndexRange {
            index_offset: 0,
            index_count: 6,
        }]
    }

    fn n_face_ranges(n: usize) -> Vec<FaceIndexRange> {
        (0..n)
            .map(|i| FaceIndexRange {
                index_offset: (i * 6) as u32,
                index_count: 6,
            })
            .collect()
    }

    fn mk_animated_light() -> MapLight {
        use crate::map_data::{FalloffModel, LightAnimation, LightType};
        use glam::DVec3;
        MapLight {
            origin: DVec3::new(0.5, 0.0, 0.5),
            carrier: String::new(),
            light_type: LightType::Point,
            intensity: 1.0,
            color: [1.0, 1.0, 1.0],
            falloff_model: FalloffModel::Linear,
            falloff_range: 5.0,
            light_size: 0.0,
            angular_diameter: 0.0,
            cone_angle_inner: None,
            cone_angle_outer: None,
            cone_direction: None,
            animation: Some(LightAnimation {
                period: 1.0,
                phase: 0.0,
                brightness: Some(vec![1.0, 0.5]),
                color: None,
                direction: None,
                start_active: true,
            }),
            bake_only: false,
            is_dynamic: false,
            is_animated: false,
            casts_entity_shadows: false,
            tags: vec![],
            shadow_type: crate::map_data::ShadowType::StaticLightMap,
            area: None,
        }
    }

    fn mk_bake_only_light() -> MapLight {
        let mut l = mk_animated_light();
        l.bake_only = true;
        l
    }

    fn mk_dynamic_light() -> MapLight {
        let mut l = mk_animated_light();
        // Dynamic-tier lights are selected by classname → `is_dynamic`; the
        // namespace filter keys on this position axis, excluding them from the
        // animated bake set.
        l.is_dynamic = true;
        l
    }

    fn mk_inf(cx: f32, cz: f32, r: f32) -> InfluenceRecord {
        InfluenceRecord {
            center: [cx, 0.0, cz],
            radius: r,
        }
    }

    fn animated_point_light() -> MapLight {
        mk_animated_light()
    }

    #[test]
    fn no_animated_lights_emits_empty_section_and_zero_ranges() {
        let bvh = make_bvh_with_one_leaf();
        let envelope = AnimatedBakedLights::from_parallel_slices(&[], &[]);
        let (section, ranges) = build_animated_light_chunks(
            &bvh,
            &envelope,
            &[chart_xz_plane()],
            &one_face_range(),
            0.04,
            false,
        );
        assert!(section.chunks.is_empty());
        assert!(section.light_indices.is_empty());
        assert_eq!(ranges[0], (0, 0));
    }

    #[test]
    fn directional_animated_light_skipped() {
        let bvh = make_bvh_with_one_leaf();
        let lights = vec![animated_point_light()];
        let influence = vec![InfluenceRecord {
            center: [0.0, 0.0, 0.0],
            radius: f32::MAX,
        }];
        let envelope = AnimatedBakedLights::from_parallel_slices(&lights, &influence);
        let (section, ranges) = build_animated_light_chunks(
            &bvh,
            &envelope,
            &[chart_xz_plane()],
            &one_face_range(),
            0.04,
            false,
        );
        assert!(section.chunks.is_empty());
        assert_eq!(ranges[0].1, 0);
    }

    // A sun a sky lets in takes chunks on the faces turned toward it, and on
    // no others. In a level with no sky it still takes none.
    #[test]
    fn a_sun_gets_chunks_on_the_faces_turned_toward_it_when_a_sky_shows() {
        let bvh = make_bvh_with_one_leaf();
        let mut sun = mk_animated_light();
        sun.light_type = LightType::Directional;
        sun.cone_direction = Some([0.0, -1.0, 0.0]);
        let mut turned_away = chart_xz_plane();
        turned_away.normal = Vec3::NEG_Y;
        let mut traced_in_play = sun.clone();
        traced_in_play.shadow_type = crate::map_data::ShadowType::Sdf;
        for (light, chart, sky_shows, chunks) in [
            (&sun, chart_xz_plane(), true, 1),
            (&sun, turned_away, true, 0),
            (&sun, chart_xz_plane(), false, 0),
            (&traced_in_play, chart_xz_plane(), true, 0),
        ] {
            let lights = std::slice::from_ref(light);
            let envelope = AnimatedBakedLights::from_lights(lights);
            let (section, _) = build_animated_light_chunks(
                &bvh,
                &envelope,
                &[chart],
                &one_face_range(),
                0.04,
                sky_shows,
            );
            assert_eq!(section.chunks.len(), chunks, "sky {sky_shows}");
        }
    }

    #[test]
    fn one_overlapping_animated_light_emits_one_chunk() {
        let bvh = make_bvh_with_one_leaf();
        let lights = vec![animated_point_light()];
        let influence = vec![InfluenceRecord {
            center: [0.5, 0.0, 0.5],
            radius: 5.0,
        }];
        let envelope = AnimatedBakedLights::from_parallel_slices(&lights, &influence);
        let (section, ranges) = build_animated_light_chunks(
            &bvh,
            &envelope,
            &[chart_xz_plane()],
            &one_face_range(),
            0.04,
            false,
        );
        assert_eq!(section.chunks.len(), 1);
        assert_eq!(section.light_indices, vec![0]);
        assert_eq!(ranges[0], (0, 1));
    }

    /// Charts left unplaced without static light plan no chunks, so the weight-map bake never
    /// indexes a missing placement; placed charts plan as before.
    #[test]
    fn unplaced_charts_plan_no_animated_chunks() {
        let bvh = make_bvh_with_one_leaf();
        let lights = vec![animated_point_light()];
        let influence = vec![InfluenceRecord {
            center: [0.5, 0.0, 0.5],
            radius: 5.0,
        }];
        let envelope = AnimatedBakedLights::from_parallel_slices(&lights, &influence);
        let charts = [chart_xz_plane()];

        let (section, ranges) = build_placed_animated_light_chunks(
            &bvh,
            &envelope,
            &charts,
            &[],
            &one_face_range(),
            0.04,
            false,
        );
        assert!(section.chunks.is_empty());
        assert!(section.light_indices.is_empty());
        assert_eq!(ranges, vec![(0, 0)]);

        let placed = [ChartPlacement {
            x: 0,
            y: 0,
            layer: 0,
            transposed: false,
        }];
        let (section, ranges) = build_placed_animated_light_chunks(
            &bvh,
            &envelope,
            &charts,
            &placed,
            &one_face_range(),
            0.04,
            false,
        );
        assert_eq!(section.chunks.len(), 1);
        assert_eq!(ranges[0], (0, 1));
    }

    /// Scope case 2: N ≤ cap overlapping animated lights → exactly one chunk
    /// containing all N indices.
    #[test]
    fn n_le_cap_animated_lights_emits_single_chunk() {
        // Four lights (= cap), all covering the face.
        let n = MAX_ANIMATED_LIGHTS_PER_CHUNK;
        let lights: Vec<_> = (0..n).map(|_| mk_animated_light()).collect();
        let influence: Vec<_> = (0..n).map(|_| mk_inf(0.5, 0.5, 5.0)).collect();

        let bvh = make_bvh_with_one_leaf();
        let envelope = AnimatedBakedLights::from_parallel_slices(&lights, &influence);
        let (section, ranges) = build_animated_light_chunks(
            &bvh,
            &envelope,
            &[chart_xz_plane()],
            &one_face_range(),
            0.04,
            false,
        );

        assert_eq!(section.chunks.len(), 1);
        assert_eq!(section.chunks[0].index_count as usize, n);
        assert_eq!(section.light_indices.len(), n);
        let mut got = section.light_indices.clone();
        got.sort();
        let expected: Vec<u32> = (0..n as u32).collect();
        assert_eq!(got, expected);
        assert_eq!(ranges[0].1, 1);
    }

    /// Scope case 3: > cap overlapping animated lights → subdivision produces
    /// multiple chunks, none exceeding the cap.
    #[test]
    fn over_cap_overlapping_animated_lights_subdivide() {
        let uv_centers = [
            (0.1, 0.1),
            (0.9, 0.1),
            (0.1, 0.9),
            (0.9, 0.9),
            (0.5, 0.1),
            (0.5, 0.9),
        ];
        let origin = Vec3::ZERO;
        let lights: Vec<_> = uv_centers.iter().map(|_| mk_animated_light()).collect();
        let influence: Vec<_> = uv_centers
            .iter()
            .map(|&(u, v)| {
                let p = tilted_world_point(origin, u, v);
                InfluenceRecord {
                    center: [p.x, p.y, p.z],
                    radius: 0.2,
                }
            })
            .collect();

        let bvh = make_bvh_with_one_leaf();
        let envelope = AnimatedBakedLights::from_parallel_slices(&lights, &influence);
        let (section, ranges) = build_animated_light_chunks(
            &bvh,
            &envelope,
            &[chart_tilted(origin)],
            &one_face_range(),
            0.01,
            false,
        );

        assert!(
            section.chunks.len() > 1,
            "expected subdivision, got {} chunk(s)",
            section.chunks.len()
        );
        for c in &section.chunks {
            assert!(
                (c.index_count as usize) <= MAX_ANIMATED_LIGHTS_PER_CHUNK,
                "chunk {:?} exceeds cap",
                c
            );
        }
        assert_eq!(ranges[0].1 as usize, section.chunks.len());
    }

    /// Regression: earlier the builder applied a world-AABB min-extent floor that
    /// tripped on the zero-thickness dimension of axis-aligned planar faces and
    /// defeated subdivision entirely.
    #[test]
    fn axis_aligned_planar_face_subdivides() {
        let uv_centers = [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)];
        let lights: Vec<_> = uv_centers.iter().map(|_| mk_animated_light()).collect();
        let influence: Vec<_> = uv_centers
            .iter()
            .map(|&(u, v)| InfluenceRecord {
                center: [u, 0.0, v],
                radius: 0.2,
            })
            .collect();
        let mut all_lights = lights.clone();
        let mut all_influence = influence.clone();
        all_lights.push(mk_animated_light());
        all_influence.push(InfluenceRecord {
            center: [0.5, 0.0, 0.5],
            radius: 1.0,
        });

        let bvh = make_bvh_with_one_leaf();
        let envelope = AnimatedBakedLights::from_parallel_slices(&all_lights, &all_influence);
        let (section, _ranges) = build_animated_light_chunks(
            &bvh,
            &envelope,
            &[chart_xz_plane()],
            &one_face_range(),
            0.01,
            false,
        );

        assert!(
            section.chunks.len() > 1,
            "planar face must subdivide; got {} chunk(s)",
            section.chunks.len()
        );
        for c in &section.chunks {
            assert!((c.index_count as usize) <= MAX_ANIMATED_LIGHTS_PER_CHUNK);
        }
    }

    /// Regression: when a chart's UV-per-texel pitch is coarser than the
    /// global `lightmap_texel_density` (small `width_texels` / `height_texels`
    /// relative to `uv_extent`), the chunk subdivider must floor at the
    /// chart's own pitch — not the global target. Otherwise sibling chunks
    /// can end up with UV ranges narrower than one chart-texel, contain zero
    /// texel centers, and collapse to identical 1x1 atlas rects under
    /// `chunk_atlas_rect`'s center-based ownership rule (tripping
    /// `assert_no_overlapping_rects_per_face` in the weight-map baker).
    #[test]
    fn coarse_chart_chunks_stay_wider_than_one_chart_texel() {
        // 1m x 1m chart but only 4 interior texels per side (8 - 2*padding).
        // UV-per-texel pitch = 0.25, far coarser than min_uv_extent = 0.01.
        let chart = Chart {
            origin: Vec3::ZERO,
            u_axis: Vec3::X,
            v_axis: Vec3::Z,
            uv_min: [0.0, 0.0],
            uv_extent: [1.0, 1.0],
            normal: Vec3::Y,
            width_texels: 8,
            height_texels: 8,
            leaf_index: 0,
            window: None,
        };
        // Eight lights spread across the face → forces subdivision below cap.
        let uv_centers = [
            (0.1, 0.1),
            (0.3, 0.1),
            (0.5, 0.1),
            (0.7, 0.1),
            (0.9, 0.1),
            (0.1, 0.9),
            (0.5, 0.9),
            (0.9, 0.9),
        ];
        let lights: Vec<_> = uv_centers.iter().map(|_| mk_animated_light()).collect();
        let influence: Vec<_> = uv_centers
            .iter()
            .map(|&(u, v)| InfluenceRecord {
                center: [u, 0.0, v],
                radius: 0.1,
            })
            .collect();
        let bvh = make_bvh_with_one_leaf();
        let envelope = AnimatedBakedLights::from_parallel_slices(&lights, &influence);
        let (section, _ranges) = build_animated_light_chunks(
            &bvh,
            &envelope,
            &[chart],
            &one_face_range(),
            // Far finer than the chart's pitch — the per-chart floor must
            // still hold.
            0.001,
            false,
        );

        let chart_pitch_u = 1.0_f32 / 4.0;
        let chart_pitch_v = 1.0_f32 / 4.0;
        for c in &section.chunks {
            let w = c.uv_max[0] - c.uv_min[0];
            let h = c.uv_max[1] - c.uv_min[1];
            assert!(
                w + 1.0e-5 >= chart_pitch_u && h + 1.0e-5 >= chart_pitch_v,
                "chunk uv extent ({w} x {h}) narrower than chart pitch \
                 ({chart_pitch_u} x {chart_pitch_v})",
            );
        }

        // And: no two chunks on the same face share the same UV rect (which
        // is what the old packer collapse looked like upstream).
        for i in 0..section.chunks.len() {
            for j in (i + 1)..section.chunks.len() {
                let a = &section.chunks[i];
                let b = &section.chunks[j];
                let same = a.uv_min == b.uv_min && a.uv_max == b.uv_max;
                assert!(!same, "chunks {i} and {j} share the same UV rect");
            }
        }
    }

    /// Scope case 4: min-extent floor forces a single chunk to exceed the cap
    /// rather than infinite-loop.
    #[test]
    fn min_extent_floor_emits_single_overfull_chunk() {
        let n_lights = MAX_ANIMATED_LIGHTS_PER_CHUNK + 3;
        let lights: Vec<_> = (0..n_lights).map(|_| mk_animated_light()).collect();
        let influence: Vec<_> = (0..n_lights).map(|_| mk_inf(0.5, 0.5, 5.0)).collect();

        let bvh = make_bvh_with_one_leaf();
        // texel density = 1.0 m/texel → min_uv_extent >= uv_extent on the root rect.
        let envelope = AnimatedBakedLights::from_parallel_slices(&lights, &influence);
        let (section, _ranges) = build_animated_light_chunks(
            &bvh,
            &envelope,
            &[chart_xz_plane()],
            &one_face_range(),
            1.0,
            false,
        );

        assert_eq!(section.chunks.len(), 1);
        assert_eq!(section.chunks[0].index_count as usize, n_lights);
        assert_eq!(section.light_indices.len(), n_lights);
    }

    /// `bake_only` animated lights participate in weight-map compose at runtime,
    /// so the builder MUST emit chunks for them.
    #[test]
    fn bake_only_animated_light_produces_a_chunk() {
        let lights = vec![mk_bake_only_light()];
        let influence = vec![mk_inf(0.5, 0.5, 5.0)];
        let bvh = make_bvh_with_one_leaf();
        let envelope = AnimatedBakedLights::from_parallel_slices(&lights, &influence);
        let (section, ranges) = build_animated_light_chunks(
            &bvh,
            &envelope,
            &[chart_xz_plane()],
            &one_face_range(),
            0.04,
            false,
        );
        assert_eq!(
            section.chunks.len(),
            1,
            "bake_only animated light must participate in weight-map compose",
        );
        assert_eq!(section.light_indices, vec![0]);
        assert_eq!(ranges[0].1, 1);
    }

    /// Scope case 7: `is_dynamic` lights must not enter the chunk section.
    #[test]
    fn dynamic_animated_light_is_skipped() {
        let lights = vec![mk_dynamic_light()];
        let bvh = make_bvh_with_one_leaf();
        let envelope = AnimatedBakedLights::from_lights(&lights);
        assert!(
            envelope.is_empty(),
            "is_dynamic light must not enter the envelope"
        );
        let (section, ranges) = build_animated_light_chunks(
            &bvh,
            &envelope,
            &[chart_xz_plane()],
            &one_face_range(),
            0.04,
            false,
        );
        assert!(section.chunks.is_empty());
        assert_eq!(ranges[0].1, 0);
    }

    /// Scope case 8: emitted indices reference envelope slot positions;
    /// `is_dynamic` entries are never assigned a slot.
    #[test]
    fn index_namespace_matches_envelope_slot_positions() {
        // [animated, dynamic, animated, dynamic, animated] → envelope slots 0, 1, 2.
        let lights = vec![
            mk_animated_light(),
            mk_dynamic_light(),
            mk_animated_light(),
            mk_dynamic_light(),
            mk_animated_light(),
        ];

        let bvh = make_bvh_with_one_leaf();
        let envelope = AnimatedBakedLights::from_lights(&lights);
        assert_eq!(envelope.len(), 3);
        let (section, _ranges) = build_animated_light_chunks(
            &bvh,
            &envelope,
            &[chart_xz_plane()],
            &one_face_range(),
            0.04,
            false,
        );

        assert!(!section.light_indices.is_empty());
        for &idx in &section.light_indices {
            assert!(
                matches!(idx, 0..=2),
                "emitted index {idx} outside envelope slot positions {{0, 1, 2}}"
            );
        }
        let mut seen: Vec<u32> = section.light_indices.clone();
        seen.sort();
        seen.dedup();
        assert_eq!(seen, vec![0, 1, 2]);
    }

    /// Scope case 9: two builds on identical input produce byte-identical output.
    #[test]
    fn determinism_two_builds_byte_identical() {
        let uv_centers = [(0.2, 0.2), (0.8, 0.2), (0.2, 0.8), (0.8, 0.8), (0.5, 0.5)];
        let origin = Vec3::ZERO;
        let lights: Vec<_> = uv_centers.iter().map(|_| mk_animated_light()).collect();
        let influence: Vec<_> = uv_centers
            .iter()
            .map(|&(u, v)| {
                let p = tilted_world_point(origin, u, v);
                InfluenceRecord {
                    center: [p.x, p.y, p.z],
                    radius: 0.25,
                }
            })
            .collect();
        let chart = chart_tilted(origin);
        let face_ranges = one_face_range();

        let envelope_a = AnimatedBakedLights::from_parallel_slices(&lights, &influence);
        let bvh_a = make_bvh_with_one_leaf();
        let (section_a, ranges_a) = build_animated_light_chunks(
            &bvh_a,
            &envelope_a,
            std::slice::from_ref(&chart),
            &face_ranges,
            0.01,
            false,
        );

        let envelope_b = AnimatedBakedLights::from_parallel_slices(&lights, &influence);
        let bvh_b = make_bvh_with_one_leaf();
        let (section_b, ranges_b) = build_animated_light_chunks(
            &bvh_b,
            &envelope_b,
            std::slice::from_ref(&chart),
            &face_ranges,
            0.01,
            false,
        );

        assert_eq!(section_a.to_bytes(), section_b.to_bytes());
        assert_eq!(ranges_a, ranges_b);
    }

    /// Every leaf owns a contiguous range into the chunk array; sum of per-leaf
    /// counts equals total chunk count.
    #[test]
    fn bvh_leaf_chunk_ranges_are_contiguous_and_cover_all_chunks() {
        // Face 0: one chunk. Face 1: zero. Face 2: subdivided (multiple chunks). Face 3: zero.
        // Tilted charts keep projected world AABBs non-degenerate so the min-extent floor
        // does not short-circuit subdivision on face 2.
        let origins = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(10.0, 0.0, 0.0),
            Vec3::new(20.0, 0.0, 0.0),
            Vec3::new(30.0, 0.0, 0.0),
        ];
        let charts: Vec<Chart> = origins.iter().map(|&o| chart_tilted(o)).collect();

        let lights: Vec<_> = (0..6).map(|_| mk_animated_light()).collect();
        let p0 = tilted_world_point(origins[0], 0.5, 0.5);
        let p2a = tilted_world_point(origins[2], 0.1, 0.1);
        let p2b = tilted_world_point(origins[2], 0.9, 0.1);
        let p2c = tilted_world_point(origins[2], 0.1, 0.9);
        let p2d = tilted_world_point(origins[2], 0.9, 0.9);
        let p2e = tilted_world_point(origins[2], 0.5, 0.5);
        let influence = vec![
            InfluenceRecord {
                center: [p0.x, p0.y, p0.z],
                radius: 1.5,
            },
            InfluenceRecord {
                center: [p2a.x, p2a.y, p2a.z],
                radius: 0.2,
            },
            InfluenceRecord {
                center: [p2b.x, p2b.y, p2b.z],
                radius: 0.2,
            },
            InfluenceRecord {
                center: [p2c.x, p2c.y, p2c.z],
                radius: 0.2,
            },
            InfluenceRecord {
                center: [p2d.x, p2d.y, p2d.z],
                radius: 0.2,
            },
            InfluenceRecord {
                center: [p2e.x, p2e.y, p2e.z],
                radius: 0.2,
            },
        ];

        let face_ranges = n_face_ranges(4);
        let bvh = make_bvh_with_n_leaves(4);

        let envelope = AnimatedBakedLights::from_parallel_slices(&lights, &influence);
        let (section, ranges) =
            build_animated_light_chunks(&bvh, &envelope, &charts, &face_ranges, 0.01, false);

        let sum: u32 = ranges.iter().map(|r| r.1).sum();
        assert_eq!(sum as usize, section.chunks.len());

        // Zero-count leaves carry a chunk_range_start equal to the next emit-point.
        let mut expected_next: u32 = 0;
        for &(start, count) in &ranges {
            assert_eq!(
                start, expected_next,
                "leaf chunk_range_start {start} does not abut previous end {expected_next}",
            );
            expected_next = start + count;
        }
        assert_eq!(expected_next as usize, section.chunks.len());

        assert_eq!(ranges[0].1, 1);
        assert_eq!(ranges[1].1, 0);
        assert!(
            ranges[2].1 > 1,
            "expected face-2 leaf to have subdivided chunks, got {}",
            ranges[2].1
        );
        assert_eq!(ranges[3].1, 0);
    }
}
