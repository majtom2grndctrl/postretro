//! The per-block layer close: one chart walk per layer, block-rect close equal
//! to the whole-plane close, and the close's allocations against its prediction.
use super::*;
use crate::chart_dump::format::{DumpKind, SharedDumpWriter};
use crate::chart_dump::{ChartDumpConfig, capture::LightmapCapture};
use crate::lightmap_bake::{BlockSectionBuilder, CompositedAtlas};
use crate::lightmap_layer::{
    ChartWalkProbe, IncrementalLayerAccumulator, LayerChartIndex, LayerTexel, LightmapLayer,
};
use postretro_level_format::coded_plane::BlockCodec;
use postretro_sim::alloc_probe::{PeakWindow, run_alone_in_process};
use std::sync::Mutex;

/// Append a horizontal `size_x × size_z` rect at `(x, z)`, height `y`, as one
/// face of `leaf`.
fn push_rect(
    geometry: &mut GeometryResult,
    (x, z): (f32, f32),
    (size_x, size_z): (f32, f32),
    leaf: u32,
) {
    let first = geometry.geometry.vertices.len();
    push_quad(geometry, 0.0, 0.0, 1.0, 0.0, leaf);
    for vertex in &mut geometry.geometry.vertices[first..] {
        vertex.position[0] = x + vertex.position[0] * size_x;
        vertex.position[2] = z + vertex.position[2] * size_z;
    }
}

/// A 24 m floor cut by the 64-texel test pool edge (cut faces, several
/// layers), then rects of mixed aspect in their own cells, so blocks hold
/// charts placed upright and transposed against block and layer edges.
pub(super) fn mixed_layout_geometry() -> GeometryResult {
    let mut geometry = horizontal_quads(&[FLOOR]);
    let rects = [
        (2.0, 5.0),
        (5.0, 2.0),
        (3.0, 3.0),
        (1.0, 7.0),
        (6.0, 1.5),
        (0.75, 0.75),
        (4.0, 9.0),
        (9.0, 4.0),
    ];
    for (leaf, &size) in rects.iter().enumerate() {
        push_rect(
            &mut geometry,
            (30.0 + 12.0 * leaf as f32, 0.0),
            size,
            leaf as u32 + 1,
        );
        push_rect(
            &mut geometry,
            (30.0 + 12.0 * leaf as f32, 15.0),
            size,
            leaf as u32 + 1,
        );
    }
    geometry
}

/// A deterministic visibility in [0, 1], exactly 0 on every seventh texel.
fn visibility_of(idx: u32) -> f32 {
    if idx.is_multiple_of(7) {
        return 0.0;
    }
    let mixed = idx.wrapping_mul(0x9E37_79B9) >> 8;
    (mixed % 1000) as f32 / 999.0
}

/// One folded, undilated plane per layer: a light's synthetic partition over
/// every covered texel.
pub(super) fn folded_planes(
    shared: &SharedAtlas<'_>,
    layer_count: u32,
    light: &MapLight,
) -> Vec<CompositedAtlas> {
    (0..layer_count)
        .map(|layer| {
            let index = LayerChartIndex::walk(shared, layer);
            let texels: Vec<LayerTexel> = index
                .texels()
                .enumerate()
                .filter(|(_, face)| face.is_some())
                .map(|(idx, _)| LayerTexel {
                    idx: idx as u32,
                    raw_visibility: visibility_of(idx as u32),
                })
                .collect();
            let partition = LightmapLayer {
                atlas_width: shared.atlas_width,
                atlas_height: shared.atlas_height,
                layer_count,
                target_layer: layer,
                texels,
            };
            let mut accumulator = IncrementalLayerAccumulator::for_atlas_layer(shared, layer);
            accumulator.fold_partition(light, &partition, shared);
            accumulator.finish()
        })
        .collect()
}

pub(super) fn dump_files(dir: &std::path::Path) -> (Vec<u8>, Vec<u8>) {
    (
        std::fs::read(DumpKind::Lightmap.index_path(dir)).expect("dump index"),
        std::fs::read(DumpKind::Lightmap.data_path(dir)).expect("dump texels"),
    )
}

// The block-rect close (dilate and encode each cell block's rect alone)
// equals the whole-plane close's block slices byte for byte, and the chart
// dump captured block by block equals the whole-plane capture file for file.
#[test]
fn block_rect_close_equals_whole_plane_close_on_synthetic_layers() {
    let mut light = point_light(DVec3::new(40.0, 6.0, 10.0), [1.0, 0.6, 0.3]);
    light.falloff_range = 200.0;
    let lights = vec![light.clone()];
    let static_lights = StaticBakedLights::from_lights(&lights);
    for scale in [1, 2] {
        let mut geometry = mixed_layout_geometry();
        let mut prepared = lightmap_bake::prepare_atlas_within(
            &mut geometry,
            &static_lights,
            0.25,
            &[],
            lightmap_bake::BlockOrdering::by_cell_id(scale),
            CUT_POOL_EDGE,
            &BakeControl::unrestricted(),
        )
        .expect("mixed fixture prepares");
        // Turn every other square chart in place: its placed rect is
        // unchanged, so nothing overlaps, and dilation and the direction
        // reduction read it in its turned order.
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
        // The fixture holds what the close must survive.
        assert!(
            !prepared.cut_parents.is_empty(),
            "scale {scale}: a cut face"
        );
        assert!(prepared.layer_count > 1, "scale {scale}: several layers");
        assert!(
            prepared.placements.iter().any(|p| p.transposed),
            "scale {scale}: a transposed chart"
        );
        let mut per_layer = vec![0usize; prepared.layer_count as usize];
        for block in &prepared.layout.blocks {
            per_layer[block.layer as usize] += 1;
        }
        assert!(
            per_layer.iter().any(|&n| n > 1),
            "scale {scale}: blocks share a layer"
        );
        let at_layer_edge = prepared
            .placements
            .iter()
            .zip(&prepared.charts)
            .any(|(p, c)| {
                let (w, h) = p.placed_extent(c.width_texels, c.height_texels);
                p.x == 0
                    || p.y == 0
                    || p.x + w == prepared.atlas_width
                    || p.y + h == prepared.atlas_height
            });
        assert!(at_layer_edge, "scale {scale}: a chart against a layer edge");

        let planes = folded_planes(&shared, prepared.layer_count, &light);
        for uncompressed in [false, true] {
            for codec in [BlockCodec::Raw, BlockCodec::Zstd] {
                let label = format!("scale {scale}, uncompressed {uncompressed}, {codec:?}");
                let dirs = ["block", "whole"].map(|kind| fresh_cache_dir(&format!("dump_{kind}")));
                let writers = dirs.clone().map(|dir| {
                    SharedDumpWriter::create(
                        &ChartDumpConfig { dir, texels: true },
                        DumpKind::Lightmap,
                    )
                    .expect("dump writer")
                });
                let capture = |writer: &SharedDumpWriter| {
                    LightmapCapture::new(
                        writer.clone(),
                        &prepared.charts,
                        &prepared.placements,
                        &prepared.layout,
                    )
                };
                let mut blocks = BlockSectionBuilder::new(&prepared.layout, uncompressed, codec);
                blocks.attach_chart_dump(capture(&writers[0]));
                let mut whole = BlockSectionBuilder::new(&prepared.layout, uncompressed, codec);
                whole.attach_chart_dump(capture(&writers[1]));
                for (layer, plane) in planes.iter().enumerate() {
                    let layer = layer as u32;
                    blocks.close_layer(layer, Some(plane));
                    let mut dilated = plane.clone();
                    dilated.dilate();
                    whole.push_layer(layer, &dilated);
                }
                for writer in &writers {
                    writer.finish().expect("dump finishes");
                }
                assert_eq!(blocks.finish(), whole.finish(), "{label}: block bytes");
                assert_eq!(
                    dump_files(&dirs[0]),
                    dump_files(&dirs[1]),
                    "{label}: chart dump"
                );
                for dir in dirs {
                    std::fs::remove_dir_all(dir).unwrap();
                }
            }
        }

        // A layer no light lit closes from zeroed rects as from a zeroed plane.
        let mut blocks = BlockSectionBuilder::new(&prepared.layout, false, BlockCodec::Zstd);
        let mut whole = BlockSectionBuilder::new(&prepared.layout, false, BlockCodec::Zstd);
        for layer in 0..prepared.layer_count {
            blocks.close_layer(layer, None);
            let mut empty =
                lightmap_layer::empty_composite(prepared.atlas_width, prepared.atlas_height);
            empty.dilate();
            whole.push_layer(layer, &empty);
        }
        assert_eq!(
            blocks.finish(),
            whole.finish(),
            "scale {scale}: empty layers"
        );
    }
}

/// The four-layer cut floor, baked fused through `window`.
fn four_layer_cut(
    window: &PartitionWindow,
    cache: Option<&StageCache>,
    selection: Option<&EntityShadowLightsSection>,
) -> FusedLightingOutput {
    let lights = broad_and_corner();
    let mut geometry = horizontal_quads(&[FLOOR]);
    let static_lights = StaticBakedLights::from_lights(&lights);
    let alpha_lights = AlphaLightsNs::from_lights(&lights);
    let config = config(false);
    let prepared = lightmap_bake::prepare_atlas_within(
        &mut geometry,
        &static_lights,
        config.lightmap_density,
        &[],
        lightmap_bake::BlockOrdering::by_cell_id(config.direction_texel_scale),
        CUT_POOL_EDGE,
        &BakeControl::unrestricted(),
    )
    .expect("cut fixture prepares");
    assert_eq!(prepared.layer_count, 4);
    let (bvh, primitives, _) = build_bvh(&geometry).expect("cut fixture BVH");
    bake_fused_windowed(
        &test_args(),
        cache,
        &BakeControl::unrestricted(),
        &BakeControl::unrestricted(),
        &mut geometry,
        &static_lights,
        &alpha_lights,
        selection,
        &[],
        &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
        &bvh,
        &primitives,
        &config,
        prepared,
        None,
        window,
    )
    .expect("cut fixture bakes")
}

// Accumulator init and the shadowmask fill share one chart walk per layer:
// cold, both fold and fill on every layer; warm, with the lightmap section
// served and id 42 missed by a selection edit, the shadowmask-only pass
// walks each layer once.
#[test]
fn each_layer_is_walked_once_per_pass_for_fold_and_fill() {
    let dir = fresh_cache_dir("chart_walk_once");
    let cache = StageCache::new(&dir).unwrap();
    let probe = ChartWalkProbe::default();
    let window = PartitionWindow {
        chart_walk_probe: Some(probe.clone()),
        ..PartitionWindow::default()
    };
    let cold = four_layer_cut(&window, Some(&cache), None);
    assert!(cold.shadowmask.is_some(), "the fill consumed every layer");
    assert_eq!(probe.layers(), vec![0, 1, 2, 3]);

    let probe = ChartWalkProbe::default();
    let window = PartitionWindow {
        chart_walk_probe: Some(probe.clone()),
        skip_layer_memo_reads: true,
        ..PartitionWindow::default()
    };
    cache.clear_test_accesses();
    let selection = EntityShadowLightsSection {
        light_indices: vec![0],
    };
    let warm = four_layer_cut(&window, Some(&cache), Some(&selection));
    assert_eq!(cache.test_access("lightmap_section").read_hits, 1);
    assert_eq!(warm.lightmap.section, cold.lightmap.section);
    assert!(warm.shadowmask.is_some());
    assert_eq!(probe.layers(), vec![0, 1, 2, 3]);
    drop(cache);
    std::fs::remove_dir_all(dir).unwrap();
}

// The block-rect close equals the whole-plane close at every layer close of
// a fused bake of every gate fixture.
// Measured at 0.25 s for the whole list, so it runs in the default suite.
#[test]
fn block_rect_close_equals_whole_plane_close_on_every_gate_fixture() {
    use crate::fixture_pipeline::{GATE_FIXTURES, load_fixture};
    for &name in GATE_FIXTURES {
        let started = std::time::Instant::now();
        let fx = load_fixture(name);
        let mut geometry = fx.geometry.clone();
        let static_lights = StaticBakedLights::from_lights(&fx.lights);
        let alpha_lights = AlphaLightsNs::from_lights(&fx.lights);
        let config = config(false);
        let prepared = lightmap_bake::prepare_atlas(
            &mut geometry,
            &static_lights,
            config.lightmap_density,
            &[],
        )
        .expect("gate fixture prepares");
        let blocks = prepared.layout.blocks.len();
        let (bvh, primitives, _) = build_bvh(&geometry).expect("gate fixture BVH");
        let oracle = CloseOracle::default();
        let window = PartitionWindow {
            close_oracle: Some(oracle.clone()),
            ..PartitionWindow::default()
        };
        let output = bake_fused_windowed(
            &test_args(),
            None,
            &BakeControl::unrestricted(),
            &BakeControl::unrestricted(),
            &mut geometry,
            &static_lights,
            &alpha_lights,
            None,
            &[],
            &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
            &bvh,
            &primitives,
            &config,
            prepared,
            None,
            &window,
        )
        .expect("gate fixture bakes");
        let (compared, differing) = oracle.tally();
        println!(
            "CLOSE ORACLE {name}: {compared} of {blocks} blocks compared, {} differ, {:.1}s",
            differing.len(),
            started.elapsed().as_secs_f64()
        );
        assert!(differing.is_empty(), "{name}: blocks differ: {differing:?}");
        // A fixture with no layer-bearing light closes from zeroed rects and
        // folds nothing to compare.
        if !output.lightmap.section.blocks.is_empty() && compared > 0 {
            assert_eq!(compared, blocks, "{name}: every block compared once");
        }
    }
}

/// The bake-layer edge the close-peak fixture packs under.
const PEAK_POOL_EDGE: u32 = 256;

/// One 20 m quad, whose block sets the bake layer's edge, then sixteen 4 m
/// quads, each its own cell and block, packed beside it: blocks share a
/// layer and none fills it. A second 20 m quad, in a cell of its own, fits
/// no layer beside the first, so the stage closes two layers.
fn many_block_geometry() -> GeometryResult {
    let mut geometry = horizontal_quads(&[]);
    push_quad(&mut geometry, 0.0, 0.0, 20.0, 0.0, 0);
    push_quad(&mut geometry, 0.0, 30.0, 20.0, 0.0, 17);
    for cell in 1..=16u32 {
        let (column, row) = (cell % 4, cell / 4);
        push_quad(
            &mut geometry,
            30.0 + 6.0 * column as f32,
            6.0 * row as f32,
            4.0,
            0.0,
            cell,
        );
    }
    geometry
}

// Regression: the whole-plane close copied the full plane three ways per
// dilation pass and encoded the whole plane at once.
//
// F6: one layer's close, alone in its process, off the permits with its
// BC6H bands in parallel, the window held at one item and the next layer's
// fold held by a handshake until the close ends, so no partition bakes or
// folds beside it: its peak above the live bytes at its start (dilation
// snapshots, encode scratch, stored blocks and the memo streams included)
// stays within `predicted_close_peak`; no single allocation reaches one
// full irradiance plane (RGBA f32, 16 B per layer texel, which the
// whole-plane close copied every dilation pass) or passes the largest
// block's irradiance rect. A narrower plane cannot bound it: a bake layer
// is sized to its largest block, so that block's rect is a sizeable share
// of the layer. It holds on the block memo's two paths: a cold close files
// every block's entry; a second build, under another step threshold so the
// section and layer memos miss over the same planes, serves every block
// from its entry.
#[test]
fn a_layer_close_allocates_no_full_plane_and_stays_within_its_prediction() {
    run_alone_in_process(
        module_path!(),
        "a_layer_close_allocates_no_full_plane_and_stays_within_its_prediction",
        || {
            let mut light = point_light(DVec3::new(48.0, 8.0, 30.0), [1.0, 0.8, 0.6]);
            light.falloff_range = 120.0;
            let lights = vec![light];
            let static_lights = StaticBakedLights::from_lights(&lights);
            let alpha_lights = AlphaLightsNs::from_lights(&lights);
            let config = config(false);
            let prepare = || {
                let mut geometry = many_block_geometry();
                let prepared = lightmap_bake::prepare_atlas_within(
                    &mut geometry,
                    &static_lights,
                    config.lightmap_density,
                    &[],
                    lightmap_bake::BlockOrdering::by_cell_id(config.direction_texel_scale),
                    PEAK_POOL_EDGE,
                    &BakeControl::unrestricted(),
                )
                .expect("many-block fixture prepares");
                (geometry, prepared)
            };
            let (geometry, prepared) = prepare();
            let irradiance_plane =
                16 * prepared.atlas_width as usize * prepared.atlas_height as usize;
            let largest_block = prepared
                .layout
                .blocks
                .iter()
                .map(|block| block.width as usize * block.height as usize)
                .max()
                .expect("the fixture has blocks");
            assert_eq!(prepared.layout.blocks.len(), 18);
            let layer_count = prepared.layer_count;
            assert!(
                layer_count > 1,
                "a close is held while the next layer waits to fold"
            );
            let first_layer_blocks = prepared
                .layout
                .blocks
                .iter()
                .filter(|block| block.layer == 0)
                .count();
            assert!(first_layer_blocks > 1, "blocks share the first layer");
            let predicted = predicted_close_peak(&prepared, config.uncompressed_irradiance);
            let (bvh, primitives, _) = build_bvh(&geometry).expect("many-block BVH");

            type Reading = (u32, usize, usize);
            let open: Arc<Mutex<Option<PeakWindow>>> = Arc::default();
            let readings: Arc<Mutex<Vec<Reading>>> = Arc::default();
            // Layers whose close has ended, which the consumer waits on after
            // each hand-off before it folds the next layer.
            let closed: Arc<(Mutex<Vec<u32>>, std::sync::Condvar)> = Arc::default();
            let hooks = PartitionHooks {
                before_close: Some(Arc::new({
                    let open = open.clone();
                    move |_| *open.lock().unwrap() = Some(PeakWindow::open())
                })),
                after_close: Some(Arc::new({
                    let (open, readings, closed) = (open.clone(), readings.clone(), closed.clone());
                    move |layer| {
                        let window = open.lock().unwrap().take().expect("a close window is open");
                        let reading =
                            (layer, window.peak_above_open(), window.largest_since_open());
                        drop(window);
                        readings.lock().unwrap().push(reading);
                        closed.0.lock().unwrap().push(layer);
                        closed.1.notify_all();
                    }
                })),
                after_hand_off: Some(Arc::new({
                    let closed = closed.clone();
                    move |layer| {
                        let ended = closed.0.lock().unwrap();
                        let (ended, timeout) = closed
                            .1
                            .wait_timeout_while(
                                ended,
                                std::time::Duration::from_secs(60),
                                |ended| !ended.contains(&layer),
                            )
                            .unwrap();
                        assert!(!timeout.timed_out(), "layer {layer}'s close never ended");
                        drop(ended);
                    }
                })),
                ..PartitionHooks::default()
            };
            let block_count = prepared.layout.blocks.len();
            let dir = fresh_cache_dir("close_peak");
            let cache = StageCache::new(&dir).unwrap();
            for step_threshold in [None, Some(0.5)] {
                closed.0.lock().unwrap().clear();
                let window = PartitionWindow {
                    count: Some(1),
                    hooks: hooks.clone(),
                    step_threshold,
                    ..PartitionWindow::default()
                };
                cache.clear_test_accesses();
                let (mut geometry, prepared) = prepare();
                bake_fused_windowed(
                    &test_args(),
                    Some(&cache),
                    &BakeControl::unrestricted(),
                    &BakeControl::unrestricted(),
                    &mut geometry,
                    &static_lights,
                    &alpha_lights,
                    None,
                    &[],
                    &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
                    &bvh,
                    &primitives,
                    &config,
                    prepared,
                    None,
                    &window,
                )
                .expect("many-block fixture bakes");
                assert_eq!(
                    cache.test_access("lightmap_layer_encode").writes,
                    layer_count as usize
                );
                let blocks = cache.test_access("lightmap_block");
                if step_threshold.is_none() {
                    assert_eq!(blocks.writes, block_count, "cold: every block files");
                } else {
                    assert_eq!(blocks.read_hits, block_count, "every block serves");
                }
            }
            drop(cache);
            std::fs::remove_dir_all(dir).unwrap();

            let readings = readings.lock().unwrap().clone();
            assert_eq!(
                readings.len(),
                2 * layer_count as usize,
                "every layer closes in both builds"
            );
            for (layer, peak, largest) in readings {
                println!(
                    "CLOSE PEAK layer {layer}: peak {peak} B, largest {largest} B, predicted \
                     {predicted} B, irradiance plane {irradiance_plane} B, largest block \
                     {largest_block} texels"
                );
                assert!(
                    largest < irradiance_plane,
                    "layer {layer}: largest {largest} B reaches an irradiance plane"
                );
                assert!(
                    largest <= 16 * largest_block,
                    "layer {layer}: largest {largest} B passes the largest block's rect"
                );
                assert!(
                    peak <= predicted as usize,
                    "layer {layer}: peak {peak} B over {predicted} B"
                );
            }
        },
    );
}
