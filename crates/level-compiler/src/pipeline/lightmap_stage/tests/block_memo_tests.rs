//! The lightmap block memo: a block whose folded, undilated rect is unchanged reuses
//! its encoded planes. A change to one texel's irradiance, coverage, direction or
//! transposed flag misses that block only; a codec or encode-parameter change misses
//! every block; a hit still dumps its charts; a layer or section hit keeps its blocks'
//! entries through the next sweep; a stopped build's entries serve the re-run. Every
//! warm build equals its cold build.
//! See: context/lib/build_pipeline.md §Build Cache (Lightmap — encoded layers)

use std::collections::BTreeSet;
use std::sync::atomic::AtomicUsize;

use super::block_close_tests::{dump_files, folded_planes, mixed_layout_geometry};
use super::layer_memo_tests::{Baked, Run, bake, bake_windowed, bake_with_args, hard};
use super::warm_diff_tests::{Quad, floor};
use super::*;
use crate::chart_dump::capture::LightmapCapture;
use crate::chart_dump::format::{DumpKind, SharedDumpWriter};
use crate::chart_dump::{ChartDumpConfig, prepare_dir};
use crate::lightmap_bake::{BlockLayout, BlockSectionBuilder, CompositedAtlas};
use crate::pipeline::lightmap_stage::block_memo::{
    BLOCK_MEMO_STAGE, BlockMemo, BlockProbe, block_key_input, block_key_prefix,
};
use postretro_level_format::coded_plane::{BlockCodec, CodecIdentity};
use postretro_level_format::lightmap::LightmapSection;

const SECTION: &str = "lightmap_section";
const ENCODE: &str = "lightmap_layer_encode";

/// The mixed synthetic layout (cut faces, several layers, transposed
/// charts, blocks sharing layers) at direction scale 2, and one light's
/// folded, undilated plane per layer.
struct Synthetic {
    prepared: PreparedAtlas,
    planes: Vec<CompositedAtlas>,
}

fn synthetic() -> Synthetic {
    let mut light = point_light(DVec3::new(40.0, 6.0, 10.0), [1.0, 0.6, 0.3]);
    light.falloff_range = 200.0;
    let lights = vec![light.clone()];
    let static_lights = StaticBakedLights::from_lights(&lights);
    let mut geometry = mixed_layout_geometry();
    let mut prepared = lightmap_bake::prepare_atlas_within(
        &mut geometry,
        &static_lights,
        0.25,
        &[],
        lightmap_bake::BlockOrdering::by_cell_id(2),
        CUT_POOL_EDGE,
        &BakeControl::unrestricted(),
    )
    .expect("mixed fixture prepares");
    let mut squares = 0;
    for (chart, placement) in prepared.charts.iter().zip(&mut prepared.placements) {
        if chart.width_texels == chart.height_texels {
            placement.transposed = squares % 2 == 0;
            squares += 1;
        }
    }
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };
    let planes = folded_planes(&shared, prepared.layer_count, &light);
    Synthetic { prepared, planes }
}

fn encode(uncompressed_irradiance: bool, codec: BlockCodec) -> LightmapConfig {
    LightmapConfig {
        section_codec: codec,
        direction_texel_scale: 2,
        ..config(uncompressed_irradiance)
    }
}

/// Close every layer of `planes`: through a block memo over `cache` when
/// given, else with no memo (the cold close). Returns the section and each
/// block's outcome, in close order.
fn close_planes(
    planes: &[CompositedAtlas],
    layout: &BlockLayout,
    config: &LightmapConfig,
    cache: Option<&StageCache>,
    dump: Option<LightmapCapture<'_>>,
) -> (LightmapSection, Vec<(usize, bool)>) {
    let mut builder =
        BlockSectionBuilder::new(layout, config.uncompressed_irradiance, config.section_codec);
    if let Some(capture) = dump {
        builder.attach_chart_dump(capture);
    }
    let probe = BlockProbe::default();
    match cache {
        Some(cache) => {
            let mut memo = BlockMemo::new(
                cache,
                config,
                layout.direction_texel_scale,
                layout.blocks.len(),
            )
            .with_test_holds(Some(probe.clone()), None);
            let governor = Governor::new(usize::MAX, false);
            for (layer, plane) in planes.iter().enumerate() {
                memo.close_layer(&mut builder, layer as u32, plane, &governor);
            }
        }
        None => {
            for (layer, plane) in planes.iter().enumerate() {
                builder.close_layer(layer as u32, Some(plane));
            }
        }
    }
    (builder.finish(), probe.outcomes())
}

/// The blocks that missed, out of `outcomes`; every block must have closed
/// once.
fn missed_blocks(outcomes: &[(usize, bool)], blocks: usize, case: &str) -> BTreeSet<usize> {
    let closed: Vec<usize> = {
        let mut ids: Vec<usize> = outcomes.iter().map(|(id, _)| *id).collect();
        ids.sort_unstable();
        ids
    };
    assert_eq!(
        closed,
        (0..blocks).collect::<Vec<_>>(),
        "{case}: every block closes once"
    );
    outcomes
        .iter()
        .filter(|(_, hit)| !hit)
        .map(|(id, _)| *id)
        .collect()
}

/// A covered texel inside block `id`'s rect, as a plane index of its layer.
fn covered_texel(synthetic: &Synthetic, id: usize) -> usize {
    let block = &synthetic.prepared.layout.blocks[id];
    let plane = &synthetic.planes[block.layer as usize];
    (block.y..block.y + block.height)
        .flat_map(|y| (block.x..block.x + block.width).map(move |x| (x, y)))
        .map(|(x, y)| y as usize * plane.atlas_width as usize + x as usize)
        .find(|&idx| plane.coverage[idx])
        .expect("the block covers a texel")
}

// F3 (P11): a change confined to one texel of one block, in its irradiance,
// coverage, direction or transposed flag alone, misses that block and hits
// every other; each warm close equals the cold close of the same planes.
#[test]
fn a_one_texel_change_of_any_kind_misses_only_its_block() {
    let synthetic = synthetic();
    let layout = &synthetic.prepared.layout;
    let config = encode(false, BlockCodec::Zstd);
    let dir = fresh_cache_dir("block_memo_texel");
    let cache = StageCache::new(&dir).unwrap();
    let blocks = layout.blocks.len();
    assert!(blocks > 2, "the fixture has several blocks");

    let (base, outcomes) = close_planes(&synthetic.planes, layout, &config, Some(&cache), None);
    assert_eq!(
        missed_blocks(&outcomes, blocks, "first close").len(),
        blocks,
        "an empty cache misses every block"
    );
    assert_eq!(cache.test_access(BLOCK_MEMO_STAGE).writes, blocks);
    let cold = close_planes(&synthetic.planes, layout, &config, None, None).0;
    assert_eq!(base, cold, "the first close equals cold");
    let (again, outcomes) = close_planes(&synthetic.planes, layout, &config, Some(&cache), None);
    assert!(missed_blocks(&outcomes, blocks, "unchanged").is_empty());
    assert_eq!(again, cold, "a close served whole equals cold");

    // A block sharing its layer with another, so the hit beside the miss
    // is a neighbour's.
    let target = (0..blocks)
        .find(|&id| {
            let layer = layout.blocks[id].layer;
            layout
                .blocks
                .iter()
                .enumerate()
                .any(|(other, block)| other != id && block.layer == layer)
        })
        .expect("blocks share a layer");
    let layer = layout.blocks[target].layer as usize;
    let idx = covered_texel(&synthetic, target);
    type Change = fn(&mut CompositedAtlas, usize);
    let changes: [(&str, Change); 4] = [
        ("irradiance", |plane, idx| {
            let red = &mut plane.irradiance[idx * 4];
            *red = f32::from_bits(red.to_bits() + 1);
        }),
        ("coverage", |plane, idx| {
            plane.coverage[idx] = !plane.coverage[idx];
        }),
        ("direction", |plane, idx| {
            plane.direction[idx] = -plane.direction[idx];
        }),
        ("transposed", |plane, idx| {
            plane.transposed[idx] = !plane.transposed[idx];
        }),
    ];
    for (case, change) in changes {
        let mut planes = synthetic.planes.clone();
        change(&mut planes[layer], idx);
        assert_ne!(planes[layer], synthetic.planes[layer], "{case}: changed");
        let (warm, outcomes) = close_planes(&planes, layout, &config, Some(&cache), None);
        assert_eq!(
            missed_blocks(&outcomes, blocks, case),
            BTreeSet::from([target]),
            "{case}: only the changed block misses"
        );
        let cold = close_planes(&planes, layout, &config, None, None).0;
        assert_eq!(warm, cold, "{case}: warm equals cold");
    }
    drop(cache);
    std::fs::remove_dir_all(dir).unwrap();
}

// F3: the key folds the irradiance format and the plane codec's identity,
// so changing either misses every block, though every rect held; each warm
// close equals cold. The original build's entries still serve it after.
#[test]
fn a_codec_or_encode_parameter_change_misses_every_block() {
    let synthetic = synthetic();
    let layout = &synthetic.prepared.layout;
    let dir = fresh_cache_dir("block_memo_codec");
    let cache = StageCache::new(&dir).unwrap();
    let blocks = layout.blocks.len();
    let base = encode(false, BlockCodec::Zstd);
    close_planes(&synthetic.planes, layout, &base, Some(&cache), None);
    for (case, config) in [
        ("raw codec", encode(false, BlockCodec::Raw)),
        ("uncompressed irradiance", encode(true, BlockCodec::Zstd)),
    ] {
        let (warm, outcomes) = close_planes(&synthetic.planes, layout, &config, Some(&cache), None);
        assert_eq!(
            missed_blocks(&outcomes, blocks, case).len(),
            blocks,
            "{case}: every block misses"
        );
        let cold = close_planes(&synthetic.planes, layout, &config, None, None).0;
        assert_eq!(warm, cold, "{case}: warm equals cold");
    }
    let (warm, outcomes) = close_planes(&synthetic.planes, layout, &base, Some(&cache), None);
    assert!(missed_blocks(&outcomes, blocks, "back to base").is_empty());
    assert_eq!(
        warm,
        close_planes(&synthetic.planes, layout, &base, None, None).0
    );

    // The prefix also folds the direction scale and every codec field.
    let rect = &synthetic.planes[0];
    let key = |uncompressed, scale, codec| {
        block_key_input(&block_key_prefix(uncompressed, scale, codec), rect)
    };
    let zstd = CodecIdentity::current(BlockCodec::Zstd);
    let reference = key(false, 2, zstd);
    for (case, other) in [
        ("scale", key(false, 4, zstd)),
        ("format", key(true, 2, zstd)),
        (
            "codec",
            key(false, 2, CodecIdentity::current(BlockCodec::Raw)),
        ),
        (
            "zstd version",
            key(
                false,
                2,
                CodecIdentity {
                    zstd_version: zstd.zstd_version + 1,
                    ..zstd
                },
            ),
        ),
        (
            "zstd level",
            key(
                false,
                2,
                CodecIdentity {
                    level: zstd.level + 1,
                    ..zstd
                },
            ),
        ),
    ] {
        assert_ne!(other, reference, "{case} keys the block");
    }
    drop(cache);
    std::fs::remove_dir_all(dir).unwrap();
}

fn dump_capture<'a>(writer: &SharedDumpWriter, synthetic: &'a Synthetic) -> LightmapCapture<'a> {
    LightmapCapture::new(
        writer.clone(),
        &synthetic.prepared.charts,
        &synthetic.prepared.placements,
        &synthetic.prepared.layout,
    )
}

fn dump_writer(label: &str) -> (std::path::PathBuf, SharedDumpWriter) {
    let dir = fresh_cache_dir(label);
    let writer = SharedDumpWriter::create(
        &ChartDumpConfig {
            dir: dir.clone(),
            texels: true,
        },
        DumpKind::Lightmap,
    )
    .expect("dump writer");
    (dir, writer)
}

// F3 (P11): with a chart dump attached, a served block still captures its
// charts before the memo short-circuits, so the dump of a close served
// whole equals the cold close's, file for file.
#[test]
fn a_served_block_dumps_the_charts_its_encode_would() {
    let synthetic = synthetic();
    let layout = &synthetic.prepared.layout;
    let config = encode(false, BlockCodec::Zstd);
    let dir = fresh_cache_dir("block_memo_dump");
    let cache = StageCache::new(&dir).unwrap();
    close_planes(&synthetic.planes, layout, &config, Some(&cache), None);

    let (cold_dir, cold_writer) = dump_writer("block_memo_dump_cold");
    let cold = close_planes(
        &synthetic.planes,
        layout,
        &config,
        None,
        Some(dump_capture(&cold_writer, &synthetic)),
    )
    .0;
    cold_writer.finish().unwrap();
    let (warm_dir, warm_writer) = dump_writer("block_memo_dump_warm");
    let (warm, outcomes) = close_planes(
        &synthetic.planes,
        layout,
        &config,
        Some(&cache),
        Some(dump_capture(&warm_writer, &synthetic)),
    );
    warm_writer.finish().unwrap();
    assert!(
        missed_blocks(&outcomes, layout.blocks.len(), "dumped").is_empty(),
        "every block hits"
    );
    assert_eq!(warm, cold);
    assert_eq!(dump_files(&warm_dir), dump_files(&cold_dir), "chart dump");
    drop(cache);
    for dir in [dir, cold_dir, warm_dir] {
        std::fs::remove_dir_all(dir).unwrap();
    }
}

/// Room A: an 8 m floor in cell 0 under a 2 m plate resting 5 mm above it
/// at `a_plate_x`, and a 4 m floor in cell 1 beside it, both under light A;
/// their blocks share a bake layer. Room B: a 12 m floor in cell 2, 60 m
/// east, under a plate at `b_plate_x` in from its edge, under light B; its
/// block fills a layer of its own. Neither light reaches the other room.
fn block_rooms(a_plate_x: f32, b_plate_x: f32) -> Vec<Quad> {
    vec![
        floor(0.0, 0.0, 8.0, 8.0, 0.0, 0),
        floor(a_plate_x, 3.0, 2.0, 2.0, 0.005, 0),
        floor(0.0, 10.0, 4.0, 4.0, 0.0, 1),
        floor(60.0, 0.0, 12.0, 12.0, 0.0, 2),
        floor(60.0 + b_plate_x, 5.0, 2.0, 2.0, 0.005, 2),
    ]
}

fn block_room_lights() -> Vec<MapLight> {
    vec![hard([4.0, 3.0, 6.0], 20.0), hard([66.0, 3.0, 6.0], 12.0)]
}

fn run_in(cache: Option<&StageCache>) -> Run<'_> {
    Run {
        cache,
        selection: &[0, 1],
        pool_edge: None,
        penumbra_floor: false,
    }
}

/// A window recording each block's memo outcome.
fn probed() -> (PartitionWindow, BlockProbe) {
    let probe = BlockProbe::default();
    let window = PartitionWindow {
        block_probe: Some(probe.clone()),
        ..PartitionWindow::default()
    };
    (window, probe)
}

/// The block holding cell `cell`'s charts.
fn block_of_cell(baked: &Baked, cell: u32) -> usize {
    baked
        .blocks
        .iter()
        .position(|block| block.cell_id == cell)
        .expect("the cell has a block")
}

/// Room A's two blocks, cells 0 and 1, share a bake layer room B's does
/// not: (room A's plated block, room A's bare block, room B's block).
fn assert_room_layout(baked: &Baked) -> (usize, usize, usize) {
    let (a0, a2, b) = (
        block_of_cell(baked, 0),
        block_of_cell(baked, 1),
        block_of_cell(baked, 2),
    );
    assert_eq!(baked.blocks.len(), 3, "one block per cell");
    assert_eq!(
        baked.blocks[a0].layer, baked.blocks[a2].layer,
        "room A's blocks share a layer"
    );
    assert_ne!(
        baked.blocks[a0].layer, baked.blocks[b].layer,
        "room B's block has a layer of its own"
    );
    (a0, a2, b)
}

/// Each block's stored planes, as id 22 holds them.
fn block_bytes(baked: &Baked, id: usize) -> Vec<u8> {
    let block = &baked.lightmap.blocks[id];
    [block.irradiance.clone(), block.direction.clone()].concat()
}

// F3, through the stage: moving room A's plate misses room A's layer memo,
// and of its blocks only the plated block's, whose plane the plate's shadow moved;
// the bare block (cell 1) hits. Warm equals cold.
#[test]
fn a_brush_edit_re_encodes_only_the_block_whose_plane_changed() {
    let lights = block_room_lights();
    let dir = fresh_cache_dir("block_memo_brush");
    let cache = StageCache::new(&dir).unwrap();
    let base = bake(&block_rooms(3.0, 5.0), &lights, run_in(Some(&cache)));
    let (a0, a2, b) = assert_room_layout(&base);
    cache.clear_test_accesses();
    let (window, probe) = probed();
    let edited = block_rooms(3.5, 5.0);
    let warm = bake_windowed(&edited, &lights, run_in(Some(&cache)), &window);
    let cold = bake(&edited, &lights, run_in(None));
    warm.assert_equals(&cold, "room A's plate moved");
    assert_eq!(assert_room_layout(&warm), (a0, a2, b));
    let a_layer = warm.blocks[a0].layer;
    assert_eq!(
        warm.encode_hits
            .iter()
            .filter(|(_, hit)| !hit)
            .map(|(layer, _)| *layer)
            .collect::<Vec<_>>(),
        vec![a_layer],
        "only room A's layer misses its encode memo"
    );
    assert_eq!(
        probe.outcomes(),
        vec![(a0.min(a2), a0 > a2), (a0.max(a2), a0 < a2)],
        "room A's blocks close in id order: the plated block misses, the bare one hits"
    );
    assert_ne!(block_bytes(&warm, a0), block_bytes(&base, a0));
    assert_eq!(block_bytes(&warm, a2), block_bytes(&base, a2));
    let access = cache.test_access(BLOCK_MEMO_STAGE);
    assert_eq!((access.read_hits, access.writes), (1, 1), "{access:?}");
    drop(cache);
    std::fs::remove_dir_all(dir).unwrap();
}

// F3 (P11), through the stage: a cached build with a chart dump bypasses
// the section and layer memos and folds every layer, and every block hits
// its memo; its dump and its sections equal a cold build's with the dump.
#[test]
fn a_dumping_warm_build_serves_every_block_and_dumps_as_cold() {
    let lights = block_room_lights();
    let quads = block_rooms(3.0, 5.0);
    let dir = fresh_cache_dir("block_memo_stage_dump");
    let cache = StageCache::new(&dir).unwrap();
    bake(&quads, &lights, run_in(Some(&cache)));
    let dumped = |label: &str, cache: Option<&StageCache>, window: &PartitionWindow| {
        let dump_dir = fresh_cache_dir(label);
        let args = crate::parse_args_from(
            [
                "fixture.map",
                "--verbose",
                "--soft-shadow-samples",
                "4",
                "--dump-chart-texels",
                dump_dir.to_str().expect("utf-8 temp path"),
            ]
            .into_iter()
            .map(str::to_owned),
        )
        .expect("dump arguments parse");
        prepare_dir(args.chart_dump.as_ref().expect("a dump")).unwrap();
        let baked = bake_with_args(&quads, &lights, run_in(cache), window, &args);
        (baked, dump_dir)
    };
    let (cold, cold_dir) = dumped(
        "block_memo_stage_dump_cold",
        None,
        &PartitionWindow::default(),
    );
    cache.clear_test_accesses();
    let (window, probe) = probed();
    let (warm, warm_dir) = dumped("block_memo_stage_dump_warm", Some(&cache), &window);
    warm.assert_equals(&cold, "dumped");
    assert_eq!(
        cache.test_access(SECTION).read_attempts,
        0,
        "section bypassed"
    );
    assert_eq!(
        cache.test_access(ENCODE).read_attempts,
        0,
        "layers bypassed"
    );
    let outcomes = probe.outcomes();
    assert_eq!(outcomes.len(), warm.blocks.len(), "every block closes");
    assert!(outcomes.iter().all(|(_, hit)| *hit), "{outcomes:?}");
    assert_eq!(dump_files(&warm_dir), dump_files(&cold_dir), "chart dump");
    drop(cache);
    for dir in [dir, cold_dir, warm_dir] {
        std::fs::remove_dir_all(dir).unwrap();
    }
}

/// A build-scoped cache over `dir` for `input`, swept to `budget` at open;
/// bakes `quads`, checks warm equals cold, files the build's record and
/// returns the build with its block outcomes and block-memo accesses.
fn recorded_build(
    dir: &std::path::Path,
    input: &std::path::Path,
    budget: u64,
    quads: &[Quad],
    case: &str,
) -> (Baked, Vec<(usize, bool)>, crate::cache::CacheTestAccess) {
    let lights = block_room_lights();
    let cache = StageCache::open_for_build(dir, input, budget).expect("open build");
    let (window, probe) = probed();
    let warm = bake_windowed(quads, &lights, run_in(Some(&cache)), &window);
    warm.assert_equals(&bake(quads, &lights, run_in(None)), case);
    let access = cache.test_access(BLOCK_MEMO_STAGE);
    cache.finish_successful_build(u64::MAX);
    (warm, probe.outcomes(), access)
}

// F4 (P7): in one build room A's layer memo hits while room B's misses;
// the hit stands in for room A's block entries, which a sweep then spares.
// A brush edit on room A after the sweep re-encodes only the plated block:
// the bare block's entry, written two builds before and never read since, serves.
#[test]
fn a_layer_hit_keeps_its_block_entries_through_the_next_sweep() {
    let root = tempfile::tempdir().expect("temp dir");
    let input = root.path().join("rooms.map");
    std::fs::write(&input, "").expect("write input");
    let dir = root.path().join("cache");
    let (base, _, _) = recorded_build(&dir, &input, u64::MAX, &block_rooms(3.0, 5.0), "base");
    let (a0, a2, b) = assert_room_layout(&base);

    let (split, outcomes, _) = recorded_build(
        &dir,
        &input,
        u64::MAX,
        &block_rooms(3.0, 5.5),
        "room B's plate moved",
    );
    let (a_layer, b_layer) = (split.blocks[a0].layer, split.blocks[b].layer);
    assert!(
        split.encode_hits.contains(&(a_layer, true))
            && split.encode_hits.contains(&(b_layer, false)),
        "room A's layer hits, room B's misses: {:?}",
        split.encode_hits
    );
    assert_eq!(outcomes, vec![(b, false)], "only room B's block closes");

    // A zero budget sweeps every entry the split build's record does not
    // spare.
    let (warm, outcomes, access) = recorded_build(
        &dir,
        &input,
        0,
        &block_rooms(3.5, 5.5),
        "room A's plate moved after a sweep",
    );
    assert_eq!(
        outcomes,
        vec![(a0.min(a2), a0 > a2), (a0.max(a2), a0 < a2)],
        "the plated block misses; the bare one survived the sweep and hits"
    );
    assert_eq!((access.read_hits, access.writes), (1, 1), "{access:?}");
    assert!(warm.encode_hits.contains(&(a_layer, false)));
}

// P7: a no-op's section hit stands in for every block entry its section
// lists, so after a sweep a brush edit on room A still serves the bare
// block.
#[test]
fn a_section_hit_keeps_its_block_entries_through_the_next_sweep() {
    let root = tempfile::tempdir().expect("temp dir");
    let input = root.path().join("rooms.map");
    std::fs::write(&input, "").expect("write input");
    let dir = root.path().join("cache");
    let quads = block_rooms(3.0, 5.0);
    let (base, _, _) = recorded_build(&dir, &input, u64::MAX, &quads, "base");
    let (a0, a2, _) = assert_room_layout(&base);
    let (_, outcomes, _) = recorded_build(&dir, &input, u64::MAX, &quads, "no-op");
    assert!(
        outcomes.is_empty(),
        "the no-op's section hit closes no block"
    );
    let (_, outcomes, access) = recorded_build(
        &dir,
        &input,
        0,
        &block_rooms(3.5, 5.0),
        "room A's plate moved after a sweep",
    );
    assert_eq!(
        outcomes,
        vec![(a0.min(a2), a0 > a2), (a0.max(a2), a0 < a2)],
        "the bare block survived the sweep and hits"
    );
    assert_eq!((access.read_hits, access.writes), (1, 1), "{access:?}");
}

// X2 (P16): a cold build stopped after its first block entry is filed, its
// layer and section entries unwritten, then re-run: the filed block hits,
// the rest re-encode, and the re-run equals cold.
#[test]
fn a_build_stopped_after_a_block_entry_reruns_equal_to_cold() {
    let lights = block_room_lights();
    let quads = block_rooms(3.0, 5.0);
    let dir = fresh_cache_dir("block_memo_stopped");
    let cache = StageCache::new(&dir).unwrap();
    let written = Arc::new(AtomicUsize::new(0));
    let mut stopping = PartitionWindow::default();
    let counted = Arc::clone(&written);
    stopping.hooks.after_block_write = Some(Arc::new(move |_id| {
        counted.fetch_add(1, Ordering::SeqCst);
        panic!("the build stops after its first block entry is filed");
    }));
    let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        bake_windowed(&quads, &lights, run_in(Some(&cache)), &stopping)
    }));
    assert!(stopped.is_err(), "the hook stops the build");
    assert_eq!(written.load(Ordering::SeqCst), 1, "one block entry filed");
    assert_eq!(cache.test_access(BLOCK_MEMO_STAGE).writes, 1);
    assert_eq!(cache.test_access(ENCODE).writes, 0, "no layer entry");
    assert_eq!(cache.test_access(SECTION).writes, 0, "no section entry");

    cache.clear_test_accesses();
    let (window, probe) = probed();
    let warm = bake_windowed(&quads, &lights, run_in(Some(&cache)), &window);
    warm.assert_equals(&bake(&quads, &lights, run_in(None)), "re-run after a stop");
    let outcomes = probe.outcomes();
    assert_eq!(outcomes.len(), warm.blocks.len());
    assert_eq!(
        outcomes.iter().filter(|(_, hit)| *hit).count(),
        1,
        "the stopped build's block serves: {outcomes:?}"
    );
    drop(cache);
    std::fs::remove_dir_all(dir).unwrap();
}
