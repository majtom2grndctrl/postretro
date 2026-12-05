//! Per-layer encode and ShadowmaskAtlas memos through the fused stage: a layer
//! whose own inputs an edit leaves alone hits both memos and replays its
//! texel-step scans; a layer-size change misses every layer; a cut face's
//! estimate or a light's id-40 membership re-bakes exactly the ShadowmaskAtlas
//! layers that hold it. Every warm build equals its cold build.
//! See: context/lib/build_pipeline.md §Build Cache (Lightmap — encoded layers)

use std::collections::BTreeSet;

use super::warm_diff_tests::{Quad, floor, geometry_of};
use super::*;
use crate::chart_raster::ChartPlacement;
use crate::lightmap_bake::{CellBlock, CutParent};
use postretro_level_format::shadowmask_atlas::ShadowmaskAtlasSection;

const ENCODE: &str = "lightmap_layer_encode";
const MASK: &str = "shadowmask_layer";
const ESTIMATE: &str = "shadowmask_cut_estimate";

/// How one fixture bake runs.
#[derive(Clone, Copy)]
pub(super) struct Run<'a> {
    pub(super) cache: Option<&'a StageCache>,
    /// Id-40 membership, by light index.
    pub(super) selection: &'a [u32],
    /// A small pool edge cuts large faces; `None` keeps the production edge.
    pub(super) pool_edge: Option<u32>,
    pub(super) penumbra_floor: bool,
}

/// One fused bake's outputs and the atlas it baked.
pub(super) struct Baked {
    pub(super) lightmap: postretro_level_format::lightmap::LightmapSection,
    pub(super) shadowmask: Vec<u8>,
    mask_section: Option<ShadowmaskAtlasSection>,
    report: TexelStepReport,
    /// Every texel-step warning logged, in order.
    pub(super) warnings: Vec<String>,
    pub(super) placements: Vec<ChartPlacement>,
    pub(super) blocks: Vec<CellBlock>,
    pub(super) cut_parents: Vec<CutParent>,
    pub(super) layer_count: u32,
    atlas_size: (u32, u32),
    /// Each probed layer's lightmap encode memo outcome, from its debug
    /// line: `true` where it hit. Empty when no layer was probed.
    pub(super) encode_hits: Vec<(u32, bool)>,
    /// Each probed layer's ShadowmaskAtlas memo outcome after the cut-group
    /// closure: `true` where the layer was served.
    pub(super) mask_hits: Vec<(u32, bool)>,
    /// Each probed layer's ShadowmaskAtlas memo probe, before the closure:
    /// `true` where its entry was found.
    pub(super) mask_probe_hits: Vec<(u32, bool)>,
    /// The lightmap stage's progress: (published total, completed).
    pub(super) lightmap_progress: (Option<usize>, usize),
    /// The ShadowmaskAtlas stage's progress: (published total, completed).
    pub(super) shadowmask_progress: (Option<usize>, usize),
    /// Reached texels the stage walked this build, over every light.
    pub(super) traced: u64,
}

impl Baked {
    /// Layer `layer`'s encoded blocks, as id 22 stores them.
    fn layer_blocks(&self, layer: u32) -> Vec<Vec<u8>> {
        self.blocks
            .iter()
            .zip(&self.lightmap.blocks)
            .filter(|(block, _)| block.layer == layer)
            .map(|(_, stored)| [stored.irradiance.clone(), stored.direction.clone()].concat())
            .collect()
    }

    /// Every bake layer a cut face's sub-faces sit on.
    fn cut_layers(&self) -> BTreeSet<u32> {
        self.cut_parents
            .iter()
            .flat_map(|cut| cut.faces.clone())
            .map(|face| self.placements[face].layer)
            .collect()
    }

    pub(super) fn assert_equals(&self, cold: &Baked, case: &str) {
        assert!(
            self.lightmap.to_bytes() == cold.lightmap.to_bytes(),
            "{case}: the warm lightmap differs from the cold build"
        );
        if let (Some(warm), Some(cold)) = (&self.mask_section, &cold.mask_section) {
            assert_eq!(warm.owners, cold.owners, "{case}: id-42 owners");
            assert_eq!(
                warm.mask_offsets, cold.mask_offsets,
                "{case}: id-42 offsets"
            );
            assert_eq!(warm.extents, cold.extents, "{case}: id-42 extents");
            for (block, (w, c)) in warm.blocks.iter().zip(&cold.blocks).enumerate() {
                assert!(w == c, "{case}: id-42 block {block} planes");
            }
        }
        assert!(
            self.shadowmask == cold.shadowmask,
            "{case}: the warm ShadowmaskAtlas differs from the cold build"
        );
        assert_eq!(self.report, cold.report, "{case}: texel-step report");
        assert_eq!(self.warnings, cold.warnings, "{case}: texel-step warnings");
    }
}

pub(super) fn bake(quads: &[Quad], lights: &[MapLight], run: Run<'_>) -> Baked {
    bake_windowed(quads, lights, run, &PartitionWindow::default())
}

/// [`bake`] under `window`, with the stage's progress observed.
pub(super) fn bake_windowed(
    quads: &[Quad],
    lights: &[MapLight],
    run: Run<'_>,
    window: &PartitionWindow,
) -> Baked {
    bake_with_args(quads, lights, run, window, &test_args())
}

/// [`bake_windowed`] under `args`.
pub(super) fn bake_with_args(
    quads: &[Quad],
    lights: &[MapLight],
    run: Run<'_>,
    window: &PartitionWindow,
    args: &Args,
) -> Baked {
    bake_governed(
        quads,
        lights,
        run,
        window,
        args,
        Arc::new(Governor::new(usize::MAX, false)),
    )
}

/// [`bake_with_args`] under `governor`, which both stages share.
pub(super) fn bake_governed(
    quads: &[Quad],
    lights: &[MapLight],
    run: Run<'_>,
    window: &PartitionWindow,
    args: &Args,
    governor: Arc<Governor>,
) -> Baked {
    let mut geometry = geometry_of(quads);
    let static_lights = StaticBakedLights::from_lights(lights);
    let alpha_lights = AlphaLightsNs::from_lights(lights);
    let config = LightmapConfig {
        penumbra_floor: run.penumbra_floor,
        ..config(false)
    };
    let control = BakeControl::unrestricted();
    let prepared = lightmap_bake::prepare_atlas_within(
        &mut geometry,
        &static_lights,
        config.lightmap_density,
        &[],
        lightmap_bake::BlockOrdering::by_cell_id(config.direction_texel_scale),
        run.pool_edge
            .unwrap_or(postretro_level_format::lightmap::LIGHTMAP_POOL_LAYER_EDGE),
        &control,
    )
    .expect("fixture atlas prepares");
    let blocks = prepared.layout.blocks.clone();
    let layer_count = prepared.layer_count;
    let atlas_size = (prepared.atlas_width, prepared.atlas_height);
    let (bvh, primitives, _) = build_bvh(&geometry).expect("fixture BVH builds");
    let selection = EntityShadowLightsSection {
        light_indices: run.selection.to_vec(),
    };
    let labels: Vec<String> = (0..lights.len())
        .map(|i| format!("entity {} 'light'", 10 + i))
        .collect();
    let lightmap_progress = StageProgress::indeterminate();
    let shadowmask_progress = StageProgress::indeterminate();
    let logs = LogCapture::start();
    let output = bake_fused_windowed(
        args,
        run.cache,
        &BakeControl::new(Arc::clone(&governor), &lightmap_progress),
        &BakeControl::new(governor, &shadowmask_progress),
        &mut geometry,
        &static_lights,
        &alpha_lights,
        Some(&selection),
        &labels,
        &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
        &bvh,
        &primitives,
        &config,
        prepared,
        None,
        window,
    )
    .expect("fixture bake succeeds");
    let records = logs.records();
    let warnings = records
        .iter()
        .filter(|record| record.level == Level::Warn && record.message.contains("texel step"))
        .map(|record| record.message.clone())
        .collect();
    let layer_outcomes = |prefix: &str, hit: &dyn Fn(&str) -> bool| -> Vec<(u32, bool)> {
        records
            .iter()
            .filter_map(|record| {
                let rest = record.message.strip_prefix(prefix)?;
                let (layer, outcome) = rest.split_once(':')?;
                Some((layer.parse().ok()?, hit(outcome)))
            })
            .collect()
    };
    let encode_hits = layer_outcomes("[cache] lightmap layer ", &|outcome| {
        outcome.ends_with("encode memo hit")
    });
    let mask_hits = layer_outcomes("[cache] shadowmask layer ", &|outcome| {
        outcome == " memo hit"
    });
    let mask_probe_hits = layer_outcomes("[cache] shadowmask layer ", &|outcome| {
        outcome.starts_with(" memo hit")
    });
    Baked {
        lightmap: output.lightmap.section,
        shadowmask: output
            .shadowmask
            .as_ref()
            .map(|s| s.to_bytes())
            .unwrap_or_default(),
        mask_section: output.shadowmask,
        report: output.texel_steps,
        warnings,
        placements: output.lightmap.placements,
        blocks,
        cut_parents: output.cut_parents,
        layer_count,
        atlas_size,
        encode_hits,
        mask_hits,
        mask_probe_hits,
        lightmap_progress: (lightmap_progress.total(), lightmap_progress.completed()),
        shadowmask_progress: (shadowmask_progress.total(), shadowmask_progress.completed()),
        traced: output.locality.retraced(),
    }
}

/// A hard point light at `origin` reaching `range` metres.
pub(super) fn hard(origin: [f64; 3], range: f32) -> MapLight {
    let mut light = point_light(DVec3::from_array(origin), [1.0, 0.9, 0.8]);
    light.falloff_range = range;
    light
}

/// Room A in cell 0 and room B in cell 1, 60 m east, each a 12 m floor under
/// a 2 m plate resting 5 mm above it, whose hard shadow steps, and each lit
/// by its own hard light; neither light reaches the other room. Each room's
/// block fills a bake layer of its own. Room B's plate sits `b_plate_x` in
/// from its floor's edge, and its floor is `b_floor` metres across.
fn two_plated_rooms(b_plate_x: f32, b_floor: f32) -> (Vec<Quad>, Vec<MapLight>) {
    let quads = vec![
        floor(0.0, 0.0, 12.0, 12.0, 0.0, 0),
        floor(5.0, 5.0, 2.0, 2.0, 0.005, 0),
        floor(60.0, 0.0, b_floor, b_floor, 0.0, 1),
        floor(60.0 + b_plate_x, 5.0, 2.0, 2.0, 0.005, 1),
    ];
    (
        quads,
        vec![hard([6.0, 3.0, 6.0], 12.0), hard([66.0, 3.0, 6.0], 12.0)],
    )
}

fn run(cache: Option<&StageCache>) -> Run<'_> {
    Run {
        cache,
        selection: &[0, 1],
        pool_edge: None,
        penumbra_floor: false,
    }
}

// L12: a brush edit in room B leaves room A's layer (its placements, the
// layer size, its contributing partition, that light's photometric fields
// and the encode parameters) alone. Room A's layer hits its encode memo and
// its ShadowmaskAtlas layer memo; its encoded blocks equal the cold build's
// byte for byte, and the warm build logs the cold build's texel-step
// warnings for light A, which only the memo could have supplied.
#[test]
fn an_unchanged_layer_hits_its_encode_memo_and_replays_its_texel_steps() {
    let (before, lights) = two_plated_rooms(5.0, 12.0);
    let (after, _) = two_plated_rooms(5.5, 12.0);
    let dir = fresh_cache_dir("layer_memo_unchanged");
    let cache = StageCache::new(&dir).expect("create layer memo cache");
    let base = bake(&before, &lights, run(Some(&cache)));
    cache.clear_test_accesses();
    let warm = bake(&after, &lights, run(Some(&cache)));
    let cold = bake(&after, &lights, run(None));
    warm.assert_equals(&cold, "room B plate moved");

    let room_a = warm.placements[0].layer;
    let room_b = warm.placements[2].layer;
    assert_ne!(room_a, room_b, "each room has its own bake layer");
    assert_eq!(
        base.placements[0], warm.placements[0],
        "room A did not move"
    );
    assert_eq!(warm.layer_count, 2);
    assert_eq!(cache.test_access("lightmap_section").read_hits, 0);
    let encode = cache.test_access(ENCODE);
    assert_eq!(
        (encode.read_attempts, encode.read_hits, encode.writes),
        (2, 1, 1),
        "room A's layer hits; room B's re-encodes: {encode:?}"
    );
    let mask = cache.test_access(MASK);
    assert_eq!((mask.read_attempts, mask.read_hits), (2, 1), "{mask:?}");
    assert_eq!(
        warm.layer_blocks(room_a),
        cold.layer_blocks(room_a),
        "the served layer equals the cold build's encoded layer"
    );
    assert!(
        warm.warnings
            .iter()
            .any(|w| w.contains("entity 10 'light'")),
        "light A's steps replay from the memo: {:?}",
        warm.warnings
    );
    assert!(
        warm.warnings
            .iter()
            .any(|w| w.contains("entity 11 'light'")),
        "light B's steps are scanned fresh: {:?}",
        warm.warnings
    );
    drop(cache);
    let _ = std::fs::remove_dir_all(&dir);
}

// W12 (RW-7): growing room B's floor raises the bake layer size. Room A's
// charts keep their placements, but the layer size is in every layer key, so
// room A's layer misses its encode and ShadowmaskAtlas memos with the rest.
// Warm equals cold.
#[test]
fn a_layer_size_change_misses_a_layer_whose_placements_held() {
    let (before, lights) = two_plated_rooms(5.0, 12.0);
    let (after, _) = two_plated_rooms(5.0, 24.0);
    let dir = fresh_cache_dir("layer_memo_size");
    let cache = StageCache::new(&dir).expect("create layer size cache");
    let base = bake(&before, &lights, run(Some(&cache)));
    cache.clear_test_accesses();
    let warm = bake(&after, &lights, run(Some(&cache)));
    warm.assert_equals(&bake(&after, &lights, run(None)), "layer size grew");

    assert_ne!(base.atlas_size, warm.atlas_size, "the layer size changed");
    for face in [0, 1] {
        let (was, now) = (base.placements[face], warm.placements[face]);
        assert_eq!(
            (was.x, was.y, was.transposed),
            (now.x, now.y, now.transposed),
            "room A's chart {face} keeps its placement"
        );
    }
    let encode = cache.test_access(ENCODE);
    assert_eq!(encode.read_hits, 0, "no layer hits: {encode:?}");
    assert_eq!(encode.read_attempts, warm.layer_count as usize);
    assert_eq!(cache.test_access(MASK).read_hits, 0);
    drop(cache);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The cut fixture: a 24 m floor in cell 0, cut at a 64-texel pool edge into
/// sub-faces over several bake layers, under light C; a 6 m floor 100 m east
/// in cell 1, under light D. Neither light reaches the other floor.
/// `far_plate` adds a plate over the far floor.
fn cut_scene(far_plate: bool) -> (Vec<Quad>, Vec<MapLight>) {
    let mut quads = vec![
        floor(0.0, 0.0, 24.0, 24.0, 0.0, 0),
        floor(100.0, 0.0, 6.0, 6.0, 0.0, 1),
    ];
    if far_plate {
        quads.push(floor(102.0, 2.0, 2.0, 2.0, 0.005, 1));
    }
    let mut c = point_light(DVec3::new(12.0, 8.0, 12.0), [1.0; 3]);
    c.falloff_range = 40.0;
    c.intensity = 5.0;
    let mut d = point_light(DVec3::new(103.0, 4.0, 3.0), [1.0; 3]);
    d.falloff_range = 10.0;
    (quads, vec![c, d])
}

fn cut_run<'a>(cache: Option<&'a StageCache>, selection: &'a [u32]) -> Run<'a> {
    Run {
        cache,
        selection,
        pool_edge: Some(CUT_POOL_EDGE),
        penumbra_floor: PENUMBRA_FLOOR_DEFAULT,
    }
}

/// Bake the cut fixture twice through one cache, `before` then `after`, and
/// once cold; return the base, the warm build and the cache's accesses for
/// the warm build.
struct CutWarm {
    base: Baked,
    warm: Baked,
    estimate_traces: usize,
    encode: crate::cache::CacheTestAccess,
    mask: crate::cache::CacheTestAccess,
    estimate: crate::cache::CacheTestAccess,
    section_hits: usize,
}

fn cut_warm(
    label: &str,
    (before, before_selection): (bool, &[u32]),
    (after, after_selection): (bool, &[u32]),
    override_after: Option<(usize, usize)>,
) -> CutWarm {
    let (base_quads, lights) = cut_scene(before);
    let (warm_quads, _) = cut_scene(after);
    let dir = fresh_cache_dir(label);
    let cache = StageCache::new(&dir).expect("create cut memo cache");
    shadowmask_bake::override_cut_estimate(None);
    let base = bake(
        &base_quads,
        &lights,
        cut_run(Some(&cache), before_selection),
    );
    shadowmask_bake::override_cut_estimate(override_after);
    cache.clear_test_accesses();
    shadowmask_bake::reset_estimate_trace_count();
    let warm = bake(&warm_quads, &lights, cut_run(Some(&cache), after_selection));
    let estimate_traces = shadowmask_bake::estimate_trace_count();
    let cold = bake(&warm_quads, &lights, cut_run(None, after_selection));
    shadowmask_bake::override_cut_estimate(None);
    warm.assert_equals(&cold, label);
    let out = CutWarm {
        base,
        warm,
        estimate_traces,
        encode: cache.test_access(ENCODE),
        mask: cache.test_access(MASK),
        estimate: cache.test_access(ESTIMATE),
        section_hits: cache.test_access("lightmap_section").read_hits,
    };
    drop(cache);
    let _ = std::fs::remove_dir_all(&dir);
    out
}

impl CutWarm {
    /// The far floor's layer, which the cut face never reaches.
    fn far_layer(&self) -> u32 {
        let far = self.warm.cut_parents[0].faces.end;
        let layer = self.warm.placements[far].layer;
        assert!(
            !self.warm.cut_layers().contains(&layer),
            "the far floor has a layer of its own"
        );
        layer
    }
}

// L10, first half: only the cut face's estimate changes (a channel of its
// estimated owners is cleared after the estimate memo serves it). Every
// layer the cut face spans re-bakes its ShadowmaskAtlas output; the far
// floor's layer hits. The lightmap is untouched: its section memo hits.
#[test]
fn a_cut_estimate_change_rebakes_every_layer_the_cut_face_spans() {
    let all: &[u32] = &[0, 1];
    let result = cut_warm(
        "layer_memo_cut_estimate",
        (false, all),
        (false, all),
        Some((0, 0)),
    );
    let spanned = result.warm.cut_layers();
    assert!(spanned.len() >= 2, "the cut face spans layers: {spanned:?}");
    let _ = result.far_layer();
    assert_ne!(
        result.warm.shadowmask, result.base.shadowmask,
        "the cleared owner changes id 42"
    );
    assert_eq!(result.estimate.read_hits, 1, "the estimate memo serves");
    assert_eq!(result.estimate_traces, 0, "no estimate trace");
    assert_eq!(result.section_hits, 1, "the lightmap section memo serves");
    assert_eq!(
        result.mask.read_attempts, result.warm.layer_count as usize,
        "{:?}",
        result.mask
    );
    assert_eq!(
        result.mask.read_attempts - result.mask.read_hits,
        spanned.len(),
        "every spanned layer, and only those, re-bakes: {:?}",
        result.mask
    );
}

// L10, second half: demoting light C from id 40 re-bakes the
// ShadowmaskAtlas output of every layer holding its channels (each layer the
// cut floor spans) and re-estimates the cut face it reaches; the far floor's
// layer, which light C never reaches, hits. Warm equals cold.
#[test]
fn an_id40_membership_change_rebakes_every_layer_holding_that_light() {
    let result = cut_warm("layer_memo_id40", (false, &[0, 1]), (false, &[1]), None);
    let spanned = result.warm.cut_layers();
    let _ = result.far_layer();
    assert_eq!(result.section_hits, 1, "id 40 never reaches the lightmap");
    assert_eq!(result.estimate.read_hits, 0, "the estimate keys id 40");
    assert!(result.estimate_traces > 0, "the cut face re-estimates");
    assert_eq!(
        result.mask.read_attempts - result.mask.read_hits,
        spanned.len(),
        "{:?}",
        result.mask
    );
    assert_eq!(
        result.mask.read_hits, 1,
        "the far layer hits: {:?}",
        result.mask
    );
}

// L11, the cut-face estimate: a brush edit in the far room, inside light D's
// reach and far from the cut face, leaves the cut face's estimate memo and
// every layer it spans serving; only the far layer re-bakes, in the lightmap
// and the ShadowmaskAtlas alike. Warm equals cold.
#[test]
fn a_far_edit_keeps_the_cut_estimate_and_every_layer_it_spans() {
    let all: &[u32] = &[0, 1];
    let result = cut_warm("layer_memo_far_edit", (false, all), (true, all), None);
    let spanned = result.warm.cut_layers();
    let _ = result.far_layer();
    assert_eq!(result.estimate.read_hits, 1, "{:?}", result.estimate);
    assert_eq!(
        result.estimate_traces, 0,
        "the cut face is not re-estimated"
    );
    assert_eq!(result.section_hits, 0);
    assert_eq!(
        result.encode.read_hits,
        spanned.len(),
        "{:?}",
        result.encode
    );
    assert_eq!(result.mask.read_hits, spanned.len(), "{:?}", result.mask);
    assert_eq!(
        result.encode.read_attempts, result.warm.layer_count as usize,
        "{:?}",
        result.encode
    );
}
