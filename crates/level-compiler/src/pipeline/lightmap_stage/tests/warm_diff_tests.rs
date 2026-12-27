//! The lightmap's per-sample warm diff through the fused stage: a light whose
//! reach excludes an edit hits every partition, a tint or intensity edit
//! re-traces nothing, and an edit re-traces exactly the texels on changed
//! charts, the texels whose segments meet a changed triangle, and the
//! texels of tiles whose cull verdict changed with a changed triangle in
//! their query. Every warm build equals its cold build.
//! See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use std::collections::BTreeSet;

use bvh::aabb::IntersectsAabb;
use nalgebra::Point3;

use super::*;
use crate::chart_raster::{chart_interior_dims, chart_texel_seed, chart_texel_world_position};
use crate::geometry::StableFaceId;
use crate::lightmap_bake::{Chart, light_texel_reached};
use crate::lightmap_layer::{SHAFT_TILE_TEXELS, ShaftCull, ShaftScene, chart_frame_digest};
use crate::ray_traversal::{AtSky, ShadowSegment, TraceRay, box_pad, pad_box, triangle_points};
use crate::texel_footprint::{
    PENUMBRA_FLOOR_DEFAULT, SegmentKind, TexelFrame, TexelSampler, TexelSite,
};

/// The fixture's density and soft-sample count, as `config` and `test_args`.
const DENSITY: f32 = 0.25;

/// One face of a fixture: its four corners in fan order, its normal and cell.
#[derive(Clone, Copy, Debug)]
pub(super) struct Quad {
    pub(super) corners: [[f32; 3]; 4],
    pub(super) normal: [f32; 3],
    pub(super) leaf: u32,
}

/// A horizontal quad facing +Y at height `y`.
pub(super) fn floor(x: f32, z: f32, size_x: f32, size_z: f32, y: f32, leaf: u32) -> Quad {
    Quad {
        corners: [
            [x, y, z],
            [x + size_x, y, z],
            [x + size_x, y, z + size_z],
            [x, y, z + size_z],
        ],
        normal: [0.0, 1.0, 0.0],
        leaf,
    }
}

/// Hand geometry from `quads`, with each face's stable id derived from its
/// corners, as extraction derives it from the fragment: an edit changes
/// only the edited face's id, and renumbering changes none.
pub(super) fn geometry_of(quads: &[Quad]) -> GeometryResult {
    let mut geometry = quad_geometry();
    geometry.geometry.vertices.clear();
    geometry.geometry.indices.clear();
    geometry.geometry.faces.clear();
    geometry.face_index_ranges.clear();
    for quad in quads {
        let base = geometry.geometry.vertices.len() as u32;
        let tangent = if quad.normal[1].abs() > 0.5 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        for (corner, uv) in
            quad.corners
                .iter()
                .zip([[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]])
        {
            geometry.geometry.vertices.push(Vertex::new(
                *corner,
                uv,
                quad.normal,
                tangent,
                true,
                [0.0, 0.0],
                0,
            ));
        }
        let index_offset = geometry.geometry.indices.len() as u32;
        geometry
            .geometry
            .indices
            .extend([0, 1, 2, 0, 2, 3].map(|i| base + i));
        geometry.geometry.faces.push(FaceMeta {
            leaf_index: quad.leaf,
            texture_index: 0,
        });
        geometry.face_index_ranges.push(FaceIndexRange {
            index_offset,
            index_count: 6,
        });
        let mut hasher = blake3::Hasher::new();
        for corner in quad.corners {
            for c in corner {
                hasher.update(&c.to_le_bytes());
            }
        }
        geometry.face_ids.push(StableFaceId {
            geometry: u128::from_le_bytes(hasher.finalize().as_bytes()[..16].try_into().unwrap()),
            variant: 0,
        });
    }
    geometry
}

/// One fused bake's outputs and what its warm diff did.
struct Baked {
    lightmap: Vec<u8>,
    shadowmask: Vec<u8>,
    locality: LightmapLocality,
    /// (light source index, chart face index, chart-interior texel) walked.
    retraced: BTreeSet<(usize, usize, u32)>,
    placements: Vec<crate::chart_raster::ChartPlacement>,
}

impl Baked {
    fn light(&self, source: usize) -> LightLocality {
        *self
            .locality
            .lights
            .iter()
            .find(|light| light.source_index == source)
            .expect("the light bakes")
    }

    /// Texels light `source` walked, as (chart face, texel).
    fn retraced_by(&self, source: usize) -> BTreeSet<(usize, u32)> {
        self.retraced
            .iter()
            .filter(|(light, _, _)| *light == source)
            .map(|&(_, chart, texel)| (chart, texel))
            .collect()
    }

    fn assert_equals(&self, cold: &Baked, case: &str) {
        assert!(
            self.lightmap == cold.lightmap,
            "{case}: the warm lightmap differs from the cold build"
        );
        assert!(
            self.shadowmask == cold.shadowmask,
            "{case}: the warm ShadowmaskAtlas differs from the cold build"
        );
    }
}

/// The fused stage over `quads` and `lights`, through `cache` when given.
fn bake(quads: &[Quad], lights: &[MapLight], cache: Option<&StageCache>) -> Baked {
    let mut geometry = geometry_of(quads);
    let (bvh, primitives, _) = build_bvh(&geometry).expect("fixture BVH must build");
    let static_lights = StaticBakedLights::from_lights(lights);
    let alpha_lights = AlphaLightsNs::from_lights(lights);
    let config = config(false);
    let prepared =
        lightmap_bake::prepare_atlas(&mut geometry, &static_lights, config.lightmap_density, &[])
            .expect("fixture atlas must prepare");
    let probe = RetraceProbe::default();
    let window = PartitionWindow {
        retrace_probe: Some(probe.clone()),
        ..PartitionWindow::default()
    };
    let selection = EntityShadowLightsSection {
        light_indices: (0..lights.len() as u32).collect(),
    };
    let output = bake_fused_windowed(
        &test_args(),
        cache,
        &BakeControl::unrestricted(),
        &BakeControl::unrestricted(),
        &geometry,
        &static_lights,
        &alpha_lights,
        Some(&selection),
        &[],
        &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
        &bvh,
        &primitives,
        &config,
        prepared,
        None,
        &window,
    )
    .expect("fused fixture bake must succeed");
    Baked {
        lightmap: output.lightmap.section.to_bytes(),
        shadowmask: output.shadowmask.map(|s| s.to_bytes()).unwrap_or_default(),
        locality: output.locality,
        retraced: probe.texels().into_iter().collect(),
        placements: output.lightmap.placements,
    }
}

/// A soft point light at `origin` reaching `range` metres.
fn soft_light(origin: [f64; 3], range: f32, color: [f32; 3]) -> MapLight {
    let mut light = point_light(DVec3::from_array(origin), color);
    light.falloff_range = range;
    light.light_size = 0.3;
    light
}

/// Room A: a 6 m floor under a 1 m crate top, lit by light 0; room B: a
/// 6 m floor 30 m east, lit by light 1. Neither light's reach holds the
/// other room.
pub(super) fn two_rooms(crate_top: Quad, prefix: &[Quad]) -> Vec<Quad> {
    let mut quads = prefix.to_vec();
    quads.extend([
        floor(0.0, 0.0, 6.0, 6.0, 0.0, 0),
        crate_top,
        floor(30.0, 0.0, 6.0, 6.0, 0.0, 1),
    ]);
    quads
}

pub(super) fn two_room_lights() -> Vec<MapLight> {
    vec![
        soft_light([3.5, 3.0, 3.5], 6.0, [1.0, 0.8, 0.6]),
        soft_light([33.0, 3.0, 3.0], 6.0, [0.6, 0.8, 1.0]),
    ]
}

// ---------------------------------------------------------------------
// The independent oracle: every changed triangle by brute force, every
// reached texel's every segment against every changed box with no tree and
// no prefilter, and every tile's verdict in both geometries.

/// A triangle's (face id, ordinal) and exact box.
type TriangleEntry = ((StableFaceId, u32), ([f32; 3], [f32; 3]));

/// A tile, its verdict before and after, and whether its query box moved.
type TileRow = ((i32, i32), Option<bool>, Option<bool>, bool);

/// The fixture's geometry and bake tree, prepared as the stage prepares it.
struct Scene {
    geometry: GeometryResult,
    bvh: bvh::bvh::Bvh<f32, 3>,
    primitives: Vec<crate::bvh_build::BvhPrimitive>,
    charts: Vec<Chart>,
}

impl Scene {
    fn new(quads: &[Quad], lights: &[MapLight]) -> Self {
        let mut geometry = geometry_of(quads);
        let (bvh, primitives, _) = build_bvh(&geometry).expect("fixture BVH must build");
        let static_lights = StaticBakedLights::from_lights(lights);
        let prepared = lightmap_bake::prepare_atlas(&mut geometry, &static_lights, DENSITY, &[])
            .expect("fixture atlas must prepare");
        Self {
            geometry,
            bvh,
            primitives,
            charts: prepared.charts,
        }
    }

    /// Every triangle's stable id and exact box.
    fn triangles(&self) -> Vec<TriangleEntry> {
        let mut out = Vec::new();
        for (face, range) in self.geometry.face_index_ranges.iter().enumerate() {
            for (ordinal, tri) in (range.index_offset..range.index_offset + range.index_count)
                .step_by(3)
                .enumerate()
            {
                let p = triangle_points(&self.geometry, tri as usize);
                let min = p[0].min(p[1]).min(p[2]).to_array();
                let max = p[0].max(p[1]).max(p[2]).to_array();
                out.push(((self.geometry.face_id(face), ordinal as u32), (min, max)));
            }
        }
        out
    }

    /// The tile's shaft verdict in this geometry, or `None` without a shaft.
    fn verdict(&self, light: &MapLight, face: usize, tile: (i32, i32)) -> Option<bool> {
        let chart = &self.charts[face];
        let sampler = TexelSampler::new(light, 4, PENUMBRA_FLOOR_DEFAULT, false);
        let frame = TexelFrame::for_chart(chart);
        let scene = ShaftScene::new(&self.primitives, &self.geometry);
        let shaft = ShaftCull::new(
            light,
            chart,
            &sampler,
            &frame,
            &scene,
            &self.bvh,
            &self.primitives,
            &self.geometry,
        )?;
        Some(shaft.tile_clear(tile.0, tile.1))
    }

    /// The tile's cull query box in this geometry.
    fn tile_query(
        &self,
        light: &MapLight,
        face: usize,
        tile: (i32, i32),
    ) -> Option<bvh::aabb::Aabb<f32, 3>> {
        let chart = &self.charts[face];
        let sampler = TexelSampler::new(light, 4, PENUMBRA_FLOOR_DEFAULT, false);
        let frame = TexelFrame::for_chart(chart);
        let scene = ShaftScene::new(&self.primitives, &self.geometry);
        let shaft = ShaftCull::new(
            light,
            chart,
            &sampler,
            &frame,
            &scene,
            &self.bvh,
            &self.primitives,
            &self.geometry,
        )?;
        shaft.tile_query(tile.0, tile.1)
    }
}

/// Whether a box `[min, max]` overlaps another.
fn boxes_overlap(a: &([f32; 3], [f32; 3]), b: &bvh::aabb::Aabb<f32, 3>) -> bool {
    (0..3).all(|axis| a.0[axis] <= b.max[axis] && a.1[axis] >= b.min[axis])
}

/// The query a segment of `kind` toward `light` runs, against one padded box.
fn segment_meets(
    light: &MapLight,
    kind: SegmentKind,
    (from, to): (Vec3, Vec3),
    padded: &([f32; 3], [f32; 3]),
) -> bool {
    let aabb = bvh::aabb::Aabb::with_bounds(
        Point3::new(padded.0[0], padded.0[1], padded.0[2]),
        Point3::new(padded.1[0], padded.1[1], padded.1[2]),
    );
    let meets = |at_sky| {
        ShadowSegment::whole(from, to)
            .is_some_and(|s| s.any_query(at_sky, |query| query.intersects_aabb(&aabb)))
    };
    match kind {
        SegmentKind::Shadow => meets(AtSky::for_light(light)),
        SegmentKind::Clip => meets(AtSky::Blocked),
        SegmentKind::LeadIn => {
            let delta = to - from;
            let length = delta.length();
            length > 0.0
                && TraceRay::new(from, delta / length)
                    .query(length)
                    .intersects_aabb(&aabb)
        }
    }
}

/// What the oracle finds for one light between two geometries.
struct Oracle {
    /// Every texel the diff must re-trace: (chart face in `after`, texel).
    expected: BTreeSet<(usize, u32)>,
    /// Texels named by a segment meeting a changed triangle, by kind met.
    by_segment: BTreeSet<(usize, u32)>,
    /// Of those, the texels whose shadow segments meet none.
    clip_or_lead_in_only: BTreeSet<(usize, u32)>,
    /// Tiles whose verdict changed with a changed triangle in their query:
    /// (chart face, tile x, tile y).
    flipped_tiles: BTreeSet<(usize, i32, i32)>,
    changed_triangles: usize,
}

/// Brute force over every reached texel of every chart `light` reaches in
/// `after`, against `before`.
fn oracle(before: &Scene, after: &Scene, light: &MapLight) -> Oracle {
    let old = before.triangles();
    let new = after.triangles();
    let old_ids: BTreeSet<_> = old.iter().map(|t| t.0).collect();
    let new_ids: BTreeSet<_> = new.iter().map(|t| t.0).collect();
    let changed_exact: Vec<([f32; 3], [f32; 3])> = old
        .iter()
        .filter(|t| !new_ids.contains(&t.0))
        .chain(new.iter().filter(|t| !old_ids.contains(&t.0)))
        .map(|t| t.1)
        .collect();
    // τ plus the rounding of the largest coordinate in play: the changed
    // triangles' own, which the stage's reach-extent pad never undercuts
    // by more than an ulp of the room.
    let extent = changed_exact
        .iter()
        .flat_map(|(min, max)| min.iter().chain(max))
        .fold(0.0f32, |e, c| e.max(c.abs()));
    let pad = box_pad(extent);
    let changed: Vec<([f32; 3], [f32; 3])> = changed_exact
        .iter()
        .map(|&(min, max)| pad_box(min, max, pad))
        .collect();
    let old_charts: Vec<(StableFaceId, usize)> = (0..before.charts.len())
        .map(|face| (before.geometry.face_id(face), face))
        .collect();
    let sampler = TexelSampler::new(light, 4, PENUMBRA_FLOOR_DEFAULT, false);
    let mut out = Oracle {
        expected: BTreeSet::new(),
        by_segment: BTreeSet::new(),
        clip_or_lead_in_only: BTreeSet::new(),
        flipped_tiles: BTreeSet::new(),
        changed_triangles: changed.len(),
    };
    for (face, chart) in after.charts.iter().enumerate() {
        if !crate::lightmap_layer::light_may_reach(
            light,
            crate::lightmap_layer::chart_texel_bounds(chart),
        ) {
            continue;
        }
        let id = after.geometry.face_id(face);
        let before_face = old_charts
            .iter()
            .find(|(old, f)| {
                *old == id && chart_frame_digest(&before.charts[*f]) == chart_frame_digest(chart)
            })
            .map(|&(_, f)| f);
        let (width, height) = chart_interior_dims(chart);
        let frame = TexelFrame::for_chart(chart);
        let reached = |tx: i32, ty: i32| {
            light_texel_reached(
                light,
                chart_texel_world_position(chart, tx, ty),
                chart.normal,
            )
        };
        for ty in 0..height {
            for tx in 0..width {
                if !reached(tx, ty) {
                    continue;
                }
                let local = (ty * width + tx) as u32;
                let Some(_) = before_face else {
                    out.expected.insert((face, local));
                    continue;
                };
                let site = TexelSite {
                    world_p: chart_texel_world_position(chart, tx, ty),
                    normal: chart.normal,
                    seed: chart_texel_seed(chart, tx, ty),
                    frame,
                    may_clip: true,
                };
                let (mut shadow, mut other) = (false, false);
                sampler.for_each_segment(light, &site, |kind, from, to| {
                    for padded in &changed {
                        if segment_meets(light, kind, (from, to), padded) {
                            match kind {
                                SegmentKind::Shadow => shadow = true,
                                _ => other = true,
                            }
                        }
                    }
                });
                if shadow || other {
                    out.by_segment.insert((face, local));
                    out.expected.insert((face, local));
                }
                if other && !shadow {
                    out.clip_or_lead_in_only.insert((face, local));
                }
            }
        }
        // Tiles: a tile with a reached texel was tested in the baseline.
        let Some(before_face) = before_face else {
            continue;
        };
        let edge = SHAFT_TILE_TEXELS;
        for tile_y in 0..(height + edge - 1) / edge {
            for tile_x in 0..(width + edge - 1) / edge {
                let texels: Vec<(i32, i32)> = (tile_y * edge..((tile_y + 1) * edge).min(height))
                    .flat_map(|ty| {
                        (tile_x * edge..((tile_x + 1) * edge).min(width)).map(move |tx| (tx, ty))
                    })
                    .filter(|&(tx, ty)| reached(tx, ty))
                    .collect();
                if texels.is_empty() {
                    continue;
                }
                let Some(query) = after.tile_query(light, face, (tile_x, tile_y)) else {
                    continue;
                };
                if !changed.iter().any(|padded| boxes_overlap(padded, &query)) {
                    continue;
                }
                let old = before.verdict(light, before_face, (tile_x, tile_y));
                let new = after.verdict(light, face, (tile_x, tile_y));
                if old != new {
                    out.flipped_tiles.insert((face, tile_x, tile_y));
                    for (tx, ty) in texels {
                        out.expected.insert((face, (ty * width + tx) as u32));
                    }
                }
            }
        }
    }
    out
}

// ---------------------------------------------------------------------

/// Room A's crate top: 1 m square at `x`, 1 m up.
pub(super) fn crate_at(x: f32) -> Quad {
    floor(x, 2.0, 1.0, 1.0, 1.0, 0)
}

// L1, first case, and L14. A brush edit in room A that renumbers every face
// (a quad prepended far from both rooms) and grows and moves the crate, so
// charts move in the atlas: room B's light, whose reach excludes the edit,
// hits every partition it had and walks no texel; room A's light re-traces
// exactly the texels the independent oracle names, and reports the count.
// Warm equals cold.
#[test]
fn a_far_light_hits_every_partition_and_a_near_light_retraces_only_the_named_texels() {
    let lights = two_room_lights();
    let before = two_rooms(crate_at(2.0), &[]);
    let far = floor(100.0, 100.0, 4.0, 4.0, 0.0, 1);
    let mut grown = crate_at(2.25);
    grown.corners[1][0] += 0.5;
    grown.corners[2][0] += 0.5;
    let after = two_rooms(grown, &[far]);

    let dir = fresh_cache_dir("warm_diff_far_light");
    // The grown crate's changed set reaches 7 of room A's 9 tiles, past the
    // dense-change threshold; pin the diff this test proves (the backstop
    // has its own: `reach_geometry::dense::pipeline_tests`).
    let cache = StageCache::new(&dir)
        .expect("create warm diff cache")
        .with_dense_change_threshold(1.0);
    let base = bake(&before, &lights, Some(&cache));
    cache.clear_test_accesses();
    let warm = bake(&after, &lights, Some(&cache));
    let cold = bake(&after, &lights, None);
    warm.assert_equals(&cold, "crate edit");

    // Room B's floor moved in the atlas, and its light hit every partition.
    let room_b = |baked: &Baked, offset: usize| baked.placements[2 + offset];
    let (b_before, b_after) = (room_b(&base, 0), room_b(&warm, 1));
    assert_ne!(
        (b_before.x, b_before.y),
        (b_after.x, b_after.y),
        "the edit must move room B's chart in the atlas"
    );
    assert_eq!(b_before.layer, b_after.layer, "on one bake layer");
    let far_light = warm.light(1);
    assert!(far_light.hits > 0, "{far_light:?}");
    assert_eq!(
        (
            far_light.retraced,
            far_light.copied_partitions,
            far_light.walked_partitions
        ),
        (0, 0, 0),
        "room B's light must hit every partition it had: {far_light:?}"
    );
    assert!(!far_light.diffed);

    // Room A's light re-traced exactly the oracle's texels.
    let near = warm.light(0);
    assert!(near.diffed && near.changed_triangles > 0, "{near:?}");
    let expected = oracle(
        &Scene::new(&before, &lights),
        &Scene::new(&after, &lights),
        &lights[0],
    );
    // The light's reach holds the crate's two old and two new triangles,
    // not the far quad's; the oracle counts every changed triangle.
    assert_eq!(near.changed_triangles, 4, "{near:?}");
    assert_eq!(expected.changed_triangles, 6);
    let retraced = warm.retraced_by(0);
    assert!(
        !expected.by_segment.is_empty(),
        "the edit must shade the floor"
    );
    assert_eq!(
        retraced, expected.expected,
        "the re-traced texels must be exactly the oracle's"
    );
    assert_eq!(
        near.retraced,
        retraced.len() as u64,
        "the build reports the count"
    );
    assert!(near.copied > 0, "most of the floor copies");
    let reported = format!("{:?}", warm.locality);
    assert!(reported.contains("retraced"));
    drop(cache);
    let _ = std::fs::remove_dir_all(&dir);
}

// L5: a tint, an intensity change, a dim to zero and its restore re-trace
// no lightmap visibility: intensity and colour reach a partition only
// through record presence at remap, so every partition hits. Each warm build
// equals its cold build.
#[test]
fn tint_and_intensity_edits_retrace_no_lightmap_visibility() {
    let quads = two_rooms(crate_at(2.0), &[]);
    let lights = two_room_lights();
    let dir = fresh_cache_dir("warm_diff_tint");
    let cache = StageCache::new(&dir).expect("create tint cache");
    bake(&quads, &lights, Some(&cache));

    let mut tinted = lights.clone();
    tinted[0].color = [0.2, 1.0, 0.4];
    let mut dimmer = tinted.clone();
    dimmer[1].intensity = 0.3;
    let mut dark = dimmer.clone();
    dark[0].intensity = 0.0;
    let restored = dimmer.clone();
    for (case, lights) in [
        ("tint", &tinted),
        ("intensity", &dimmer),
        ("dimmed to zero", &dark),
        ("restored", &restored),
    ] {
        cache.clear_test_accesses();
        let warm = bake(&quads, lights, Some(&cache));
        warm.assert_equals(&bake(&quads, lights, None), case);
        assert_eq!(warm.locality.retraced(), 0, "{case}: {:?}", warm.locality);
        assert!(warm.retraced.is_empty(), "{case}");
        let layers = cache.test_access("lightmap_layer");
        assert_eq!(
            layers.read_attempts - layers.read_hits,
            0,
            "{case}: no partition misses"
        );
        assert_eq!(layers.writes, 0, "{case}: no partition is rewritten");
    }
    drop(cache);
    let _ = std::fs::remove_dir_all(&dir);
}

// L7: a decal laid 0.6 mm over room A's floor meets only the clip segments
// and lead-ins of the floor texels under it, never their shadow segments,
// which rise away from it. Those texels re-trace, and the warm build equals
// cold.
#[test]
fn an_edit_meeting_only_clip_segments_or_lead_ins_retraces_the_texel() {
    let lights = two_room_lights();
    let before = two_rooms(crate_at(2.0), &[]);
    let mut after = before.clone();
    after.push(floor(4.6, 4.6, 0.3, 0.3, 0.0006, 0));

    let dir = fresh_cache_dir("warm_diff_clip");
    let cache = StageCache::new(&dir).expect("create clip cache");
    bake(&before, &lights, Some(&cache));
    let warm = bake(&after, &lights, Some(&cache));
    warm.assert_equals(&bake(&after, &lights, None), "decal");

    let expected = oracle(
        &Scene::new(&before, &lights),
        &Scene::new(&after, &lights),
        &lights[0],
    );
    assert!(
        !expected.clip_or_lead_in_only.is_empty(),
        "the decal must meet some texel's clip segment or lead-in alone"
    );
    let retraced = warm.retraced_by(0);
    assert!(
        expected.clip_or_lead_in_only.is_subset(&retraced),
        "every texel the decal reaches only through a clip or lead-in re-traces"
    );
    assert_eq!(retraced, expected.expected);
    drop(cache);
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------
// Fixtures.

/// The layer light's second floor Y (leaf 0), a far quad F `far` metres square
/// (leaf 1), its first floor X (leaf 2), and a big far quad Z
/// (leaf 3) that sizes the atlas layer.
pub(super) fn layer_move_scene(far: f32) -> Vec<Quad> {
    vec![
        floor(37.0, 0.0, 4.0, 4.0, 0.0, 0),
        floor(100.0, 100.0, far, far, 0.0, 1),
        floor(30.0, 0.0, 5.0, 5.0, 0.0, 2),
        floor(200.0, 0.0, 14.0, 14.0, 0.0, 3),
    ]
}

/// A vertical quad facing +X at `x`, spanning `size` in Y and Z from `z0`.
fn wall_facing_out(x: f32, y0: f32, z0: f32, size: f32, leaf: u32) -> Quad {
    Quad {
        corners: [
            [x, y0, z0],
            [x, y0 + size, z0],
            [x, y0 + size, z0 + size],
            [x, y0, z0 + size],
        ],
        normal: [1.0, 0.0, 0.0],
        leaf,
    }
}

/// Every tile of chart `face` that holds a reached texel: (tile, verdict
/// before, verdict after, query box changed).
fn tile_report(before: &Scene, after: &Scene, light: &MapLight, face: usize) -> Vec<TileRow> {
    let chart = &after.charts[face];
    let (width, height) = chart_interior_dims(chart);
    let edge = SHAFT_TILE_TEXELS;
    let mut out = Vec::new();
    for tile_y in 0..(height + edge - 1) / edge {
        for tile_x in 0..(width + edge - 1) / edge {
            let tile = (tile_x, tile_y);
            let queries = (
                before.tile_query(light, face, tile),
                after.tile_query(light, face, tile),
            );
            let moved = match queries {
                (Some(a), Some(b)) => a.min != b.min || a.max != b.max,
                (a, b) => a.is_some() != b.is_some(),
            };
            out.push((
                tile,
                before.verdict(light, face, tile),
                after.verdict(light, face, tile),
                moved,
            ));
        }
    }
    out
}

// ---------------------------------------------------------------------
// Layer membership.

/// The far quad's side before and after the far edit that moves X.
const FAR_SMALL: f32 = 1.0;
pub(super) const FAR_LARGE: f32 = 10.0;

pub(super) fn layer_light() -> MapLight {
    soft_light([35.5, 3.0, 2.5], 6.0, [1.0, 0.9, 0.7])
}

/// The bake layer of chart `face` in a scene's atlas.
fn layer_of(baked: &Baked, face: usize) -> u32 {
    baked.placements[face].layer
}

/// The stage's partition key for the layer light on `layer` of `quads`.
fn partition_key(quads: &[Quad], light: &MapLight, layer: u32) -> Option<crate::cache::CacheKey> {
    let mut geometry = geometry_of(quads);
    let (_, primitives, _) = build_bvh(&geometry).expect("fixture BVH must build");
    let static_lights = StaticBakedLights::from_lights(std::slice::from_ref(light));
    let prepared = lightmap_bake::prepare_atlas(&mut geometry, &static_lights, DENSITY, &[])
        .expect("fixture atlas must prepare");
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };
    let config = config(false);
    lightmap_layer::test_partition_key(
        light,
        &shared,
        &primitives,
        &geometry,
        config.lightmap_density,
        test_args().soft_shadow_samples,
        config.penumbra_floor,
        layer,
    )
}

/// Every reached interior texel of chart `face`.
fn reached_texels(quads: &[Quad], light: &MapLight, face: usize) -> BTreeSet<(usize, u32)> {
    let scene = Scene::new(quads, std::slice::from_ref(light));
    let chart = &scene.charts[face];
    let (width, height) = chart_interior_dims(chart);
    let mut out = BTreeSet::new();
    for ty in 0..height {
        for tx in 0..width {
            if light_texel_reached(
                light,
                chart_texel_world_position(chart, tx, ty),
                chart.normal,
            ) {
                out.insert((face, (ty * width + tx) as u32));
            }
        }
    }
    out
}

// L1, second case: a far edit grows a quad packed before X, so X moves to
// another bake layer while Y stays. No texel re-traces: only the two
// affected layers' partitions miss and are rewritten, both by copy, and
// the light reports them copied. Warm equals cold.
#[test]
fn a_far_edit_moving_a_chart_to_another_layer_rewrites_two_partitions_by_copy() {
    let lights = vec![layer_light()];
    let before = layer_move_scene(FAR_SMALL);
    let after = layer_move_scene(FAR_LARGE);
    let dir = fresh_cache_dir("warm_diff_layer_move");
    let cache = StageCache::new(&dir).expect("create layer move cache");
    let base = bake(&before, &lights, Some(&cache));
    cache.clear_test_accesses();
    let warm = bake(&after, &lights, Some(&cache));
    warm.assert_equals(&bake(&after, &lights, None), "layer move");

    let (y, x) = (0, 2);
    assert_eq!(layer_of(&base, y), layer_of(&warm, y), "Y keeps its layer");
    assert_ne!(layer_of(&base, x), layer_of(&warm, x), "X moves layers");
    assert_eq!(layer_of(&base, x), layer_of(&base, y), "X began beside Y");

    let light = warm.light(0);
    assert!(warm.retraced.is_empty(), "{light:?}");
    assert_eq!(
        (
            light.retraced,
            light.copied_partitions,
            light.walked_partitions
        ),
        (0, 2, 0),
        "two partitions rebuilt by copy: {light:?}"
    );
    assert!(light.copied > 0);
    let layers = cache.test_access("lightmap_layer");
    assert_eq!(layers.read_attempts - layers.read_hits, 2, "{layers:?}");
    assert_eq!(
        layers.writes, 2,
        "only the two affected partitions are rewritten"
    );
    drop(cache);
    let _ = std::fs::remove_dir_all(&dir);
}

// A directory that names a corrupt partition re-traces exactly that
// partition's charts and copies the rest. After the layer move the light
// keeps Y and X in two partitions; X's is corrupted, and the far edit is
// reverted, which brings X back beside Y under a new partition key.
#[test]
fn a_corrupt_baseline_partition_retraces_exactly_its_charts() {
    let light = layer_light();
    let lights = vec![light.clone()];
    let moved = layer_move_scene(FAR_LARGE);
    let reverted = layer_move_scene(FAR_SMALL);
    let dir = fresh_cache_dir("warm_diff_corrupt");
    let cache = StageCache::new(&dir).expect("create corrupt partition cache");
    let base = bake(&moved, &lights, Some(&cache));
    let x = 2;
    let key = partition_key(&moved, &light, layer_of(&base, x)).expect("X's partition");
    let path = dir.join(key.as_filename());
    let mut bytes = std::fs::read(&path).expect("X's partition was written");
    let last = bytes.len() - 1;
    bytes[last] ^= 0x5a;
    std::fs::write(&path, bytes).expect("corrupt X's partition");

    let warm = bake(&reverted, &lights, Some(&cache));
    warm.assert_equals(&bake(&reverted, &lights, None), "corrupt baseline");
    let walked = warm.light(0);
    assert!(walked.diffed, "{walked:?}");
    assert_eq!(
        warm.retraced_by(0),
        reached_texels(&reverted, &light, x),
        "X re-traces whole, Y copies"
    );
    assert!(walked.copied > 0, "Y copies: {walked:?}");
    drop(cache);
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------
// Tile verdicts.

/// A 6 m floor under a soft light reaching 40 m.
pub(super) fn open_floor() -> (Vec<Quad>, MapLight) {
    (
        vec![floor(0.0, 0.0, 6.0, 6.0, 0.0, 0)],
        soft_light([3.0, 3.0, 3.0], 40.0, [1.0; 3]),
    )
}

/// How high above the light's centre L16's cap sits: past every emitter
/// sample (the 0.3 m sphere) yet inside the hull's 1 mm emitter slack.
const CAP_LIFT: f32 = 0.3005;
/// L15's wall side: its edge raises the scene's longest-edge bound.
const WALL_SIZE: f32 = 30.0;

// L15: a wall 27 m from the floor, inside the light's reach and facing
// away from it, raises the scene-wide shaft bound, so every floor tile's
// cull query grows. No floor texel re-traces: the wall lies in no tile's
// query and meets no segment. Warm equals cold.
#[test]
fn a_far_scene_wide_shaft_bound_change_retraces_nothing_local() {
    let (floor_quads, light) = open_floor();
    let lights = vec![light.clone()];
    let mut walled = floor_quads.clone();
    walled.push(wall_facing_out(
        30.0,
        -WALL_SIZE / 2.0,
        -WALL_SIZE / 2.0,
        WALL_SIZE,
        1,
    ));

    let before = Scene::new(&floor_quads, &lights);
    let after = Scene::new(&walled, &lights);
    let report = tile_report(&before, &after, &light, 0);
    assert!(
        report.iter().all(|tile| tile.3),
        "the wall must grow every floor tile's cull query"
    );
    let expected = oracle(&before, &after, &light);
    assert!(expected.expected.is_empty(), "nothing local is named");

    let dir = fresh_cache_dir("warm_diff_scene_bound");
    let cache = StageCache::new(&dir).expect("create scene bound cache");
    bake(&floor_quads, &lights, Some(&cache));
    let warm = bake(&walled, &lights, Some(&cache));
    warm.assert_equals(&bake(&walled, &lights, None), "far wall");
    let report = warm.light(0);
    assert!(report.diffed && report.changed_triangles == 2, "{report:?}");
    assert_eq!(report.retraced, 0, "{report:?}");
    assert!(warm.retraced.is_empty());
    drop(cache);
    let _ = std::fs::remove_dir_all(&dir);
}

// L16: a small cap just above the light's emitter meets no texel segment
// but enters the floor tiles' shaft margin, so their cull verdict flips
// from clear to blocked. Exactly those tiles re-trace, as the oracle names
// them. Warm equals cold.
#[test]
fn a_triangle_entering_a_culled_tiles_shaft_margin_retraces_the_tile() {
    let (floor_quads, light) = open_floor();
    let lights = vec![light.clone()];
    let mut capped = floor_quads.clone();
    capped.push(floor(2.9, 2.9, 0.2, 0.2, 3.0 + CAP_LIFT, 0));

    let before = Scene::new(&floor_quads, &lights);
    let after = Scene::new(&capped, &lights);
    let expected = oracle(&before, &after, &light);
    assert!(expected.by_segment.is_empty(), "the cap meets no segment");
    assert!(
        !expected.flipped_tiles.is_empty(),
        "the cap flips a culled tile"
    );
    for &(_, tile_x, tile_y) in &expected.flipped_tiles {
        assert_eq!(
            before.verdict(&light, 0, (tile_x, tile_y)),
            Some(true),
            "the flipped tile was culled"
        );
    }

    let dir = fresh_cache_dir("warm_diff_margin");
    let cache = StageCache::new(&dir).expect("create margin cache");
    bake(&floor_quads, &lights, Some(&cache));
    let warm = bake(&capped, &lights, Some(&cache));
    warm.assert_equals(&bake(&capped, &lights, None), "cap");
    assert_eq!(warm.retraced_by(0), expected.expected);
    assert_eq!(warm.light(0).retraced, expected.expected.len() as u64);
    drop(cache);
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------
// Embedded emitters.

// A slab laid through the light's emitter sphere flips its embedded-emitter
// flag: the light re-bakes whole, with no baseline diff, and says so.
// Warm equals cold.
#[test]
fn an_embedded_emitter_flip_rebakes_the_light_whole() {
    let (floor_quads, light) = open_floor();
    let lights = vec![light.clone()];
    let mut embedded = floor_quads.clone();
    // Two plates 2 cm either side of the light's centre, each wound so its
    // front faces the light: the embedded test counts the directions that
    // enter a face through its front (the hit test's winding, not the
    // vertex normal). The lower plate shades the floor.
    let mut plate = floor(2.0, 2.0, 2.0, 2.0, 2.98, 0);
    plate.corners.swap(1, 3);
    embedded.push(plate);
    let mut lid = floor(2.0, 2.0, 2.0, 2.0, 3.02, 0);
    lid.normal = [0.0, -1.0, 0.0];
    embedded.push(lid);

    let dir = fresh_cache_dir("warm_diff_embedded");
    let cache = StageCache::new(&dir).expect("create embedded cache");
    bake(&floor_quads, &lights, Some(&cache));
    // The stage flags the light (its warning runs on this thread; the
    // flip's own line runs on the worker that resolves the baseline).
    let logs = LogCapture::start();
    let warm = bake(&embedded, &lights, Some(&cache));
    logs.assert_logged_once(
        Level::Warn,
        "[Lightmap] emitter inside geometry: static light #0",
    );
    drop(logs);
    warm.assert_equals(&bake(&embedded, &lights, None), "embedded flip");
    // A baseline directory exists under the light's identity, yet the
    // light did not diff: the flip discarded it.
    let report = warm.light(0);
    assert!(!report.diffed, "{report:?}");
    assert_eq!(report.copied, 0, "{report:?}");
    let reached: BTreeSet<_> = (0..3)
        .flat_map(|face| reached_texels(&embedded, &light, face))
        .collect();
    assert_eq!(
        warm.retraced_by(0),
        reached,
        "every reached texel re-traces"
    );
    drop(cache);
    let _ = std::fs::remove_dir_all(&dir);
}
