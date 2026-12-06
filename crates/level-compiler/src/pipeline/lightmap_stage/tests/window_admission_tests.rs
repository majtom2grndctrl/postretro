// Byte-budgeted window admission tests: fold order, share, overrun report, slots, peak (W1, W2).
// See: context/lib/build_pipeline.md §Compiler pipeline (step 12, Working-set gate)

use std::collections::BTreeMap;

use postretro_sim::alloc_probe::{PeakWindow, run_alone_in_process};

use super::window_tests::Gate;
use super::*;
use crate::chart_raster::{CHART_PADDING_TEXELS, ChartPlacement};
use crate::geometry::StableFaceId;
use crate::lightmap_bake::{BlockLayout, Chart};
use crate::lightmap_layer::{
    ChartRecords, ChartTexel, StoredChart, assemble_layer, chart_frame_digest, chart_tile_count,
    decode_partition, encode_partition,
};
use crate::pipeline::lightmap_stage::window_admission::item_cost;

/// The admission fixture's quads: 12 m each, in one cell, on one bake layer.
const QUADS: usize = 8;
/// Fine enough that a quad's partition outweighs an item's slot costs, so a
/// light reaching every quad passes a share two one-quad lights fit.
const ADMISSION_DENSITY: f32 = 0.04;
/// The light reaching every quad, in fold order after three one-quad lights.
const BIG: usize = 3;

/// A light over quad `quad` whose range reaches that quad's chart alone.
fn one_quad_light(quad: usize) -> MapLight {
    let mut light = point_light(
        DVec3::new(14.0 * quad as f64 + 6.0, 3.0, 6.0),
        [1.0, 0.3 + 0.1 * quad as f32, 0.5],
    );
    light.falloff_range = 7.0;
    light
}

/// Three one-quad lights, a light reaching every quad, two one-quad lights.
fn admission_lights() -> Vec<MapLight> {
    let mut big = point_light(DVec3::new(55.0, 8.0, 6.0), [0.6, 0.6, 1.0]);
    big.falloff_range = 200.0;
    vec![
        one_quad_light(0),
        one_quad_light(1),
        one_quad_light(2),
        big,
        one_quad_light(3),
        one_quad_light(4),
    ]
}

/// One fused bake's bytes and the gate's report.
struct Admitted {
    lightmap: Vec<u8>,
    shadowmask: Option<Vec<u8>>,
    report: WindowReport,
}

impl Admitted {
    fn bytes(&self) -> (&[u8], Option<&[u8]>) {
        (&self.lightmap, self.shadowmask.as_deref())
    }
}

/// Bake `lights` over `geometry` at `density` under `window` with a stage
/// budget of `budget`, four permits on four threads.
fn bake_at(
    geometry: fn() -> GeometryResult,
    density: f32,
    pool_edge: u32,
    lights: &[MapLight],
    cache: Option<&StageCache>,
    window: &PartitionWindow,
    budget: u64,
) -> Admitted {
    let mut args = test_args();
    args.working_set_max_bytes = budget;
    let config = LightmapConfig {
        lightmap_density: density,
        ..config(false)
    };
    let mut geometry = geometry();
    let (bvh, primitives, _) = build_bvh(&geometry).expect("admission fixture BVH");
    let static_lights = StaticBakedLights::from_lights(lights);
    let alpha_lights = AlphaLightsNs::from_lights(lights);
    let control = BakeControl::new(
        Arc::new(Governor::new(4, false)),
        &StageProgress::indeterminate(),
    );
    ThreadPoolBuilder::new()
        .num_threads(4)
        .build()
        .expect("admission fixture pool")
        .install(|| {
            let prepared = lightmap_bake::prepare_atlas_within(
                &mut geometry,
                &static_lights,
                density,
                &[],
                lightmap_bake::BlockOrdering::by_cell_id(config.direction_texel_scale),
                pool_edge,
                &BakeControl::unrestricted(),
            )
            .expect("admission fixture atlas");
            let output = bake_fused_windowed(
                &args,
                cache,
                &control,
                &BakeControl::unrestricted(),
                &geometry,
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
                window,
            )
            .expect("the lightmap stage never refuses");
            Admitted {
                lightmap: output.lightmap.section.to_bytes(),
                shadowmask: output.shadowmask.map(|section| section.to_bytes()),
                report: output.working_set,
            }
        })
}

fn admission_quads() -> GeometryResult {
    quads_in_one_cell(QUADS)
}

/// Bake the admission fixture.
fn bake_admission(cache: Option<&StageCache>, window: &PartitionWindow, budget: u64) -> Admitted {
    bake_at(
        admission_quads,
        ADMISSION_DENSITY,
        2048,
        &admission_lights(),
        cache,
        window,
        budget,
    )
}

/// What one window's events show.
#[derive(Debug, Default)]
struct Replayed {
    /// Items admitted with a cost past the share, each alone.
    lone: Vec<usize>,
    /// Most partitions resident at once.
    max_resident: usize,
    /// Most items admitted and not consumed at once.
    max_admitted: usize,
    /// Every item's cost, by item.
    costs: BTreeMap<usize, u64>,
}

/// Replay a window's events against `share`: items are admitted and
/// consumed in fold order; the admitted items' charge stays within the share
/// except for a lone over-share item, which nothing joins; resident record
/// bytes stay within the share likewise, and within each item's own cost.
fn replay(probe: &WindowProbe, share: u64, items: usize) -> Replayed {
    let mut replayed = Replayed::default();
    let mut in_window: Vec<usize> = Vec::new();
    let mut charged = 0u64;
    let mut resident: BTreeMap<usize, u64> = BTreeMap::new();
    let mut next_admit = 0;
    for event in probe.events() {
        match event {
            WindowEvent::Admitted {
                item,
                cost,
                admitted,
            } => {
                assert_eq!(item, next_admit, "admission keeps fold order");
                next_admit += 1;
                assert_eq!(admitted, in_window.len(), "item {item}");
                assert!(
                    in_window.iter().all(|other| replayed.costs[other] <= share),
                    "item {item} joined a lone over-share item"
                );
                in_window.push(item);
                charged += cost;
                replayed.costs.insert(item, cost);
                if cost > share {
                    assert_eq!(admitted, 0, "over-share item {item} is admitted alone");
                    replayed.lone.push(item);
                } else {
                    assert!(charged <= share, "item {item}: {charged} past {share}");
                }
                replayed.max_admitted = replayed.max_admitted.max(in_window.len());
            }
            WindowEvent::Ready { item, bytes } => {
                assert!(
                    bytes <= replayed.costs[&item],
                    "item {item}'s {bytes} record bytes pass its predicted cost"
                );
                resident.insert(item, bytes);
                let total: u64 = resident.values().sum();
                if resident.keys().any(|item| replayed.costs[item] > share) {
                    assert_eq!(
                        resident.len(),
                        1,
                        "a lone over-share partition is resident alone"
                    );
                } else {
                    assert!(total <= share, "{total} resident bytes past {share}");
                }
                replayed.max_resident = replayed.max_resident.max(resident.len());
            }
            WindowEvent::Consumed { item } => {
                assert_eq!(
                    in_window.first(),
                    Some(&item),
                    "consumption keeps fold order"
                );
                in_window.remove(0);
                charged -= replayed.costs[&item];
                assert!(resident.remove(&item).is_some(), "item {item} was resident");
            }
        }
    }
    assert_eq!(next_admit, items, "every item admitted");
    assert!(in_window.is_empty() && resident.is_empty());
    assert_eq!(probe.consumed(), (0..items).collect::<Vec<_>>());
    replayed
}

// W1 (P8): with a share two one-quad partitions fit and the light reaching
// every quad past it, admission stays in fold order, so the next item to fold
// is never held behind a later one; the admitted charge and the resident
// partition bytes stay within the share, two partitions resident at once
// while the first is held, except while the over-share partition is
// resident, which is admitted alone and completes, the window refilling
// after it. The gate reports the predicted overrun naming that light, the
// same report cold, filling a cache, warm reading every partition from the
// cache and warm serving the layer from its memo; the stage never refuses,
// and every build's bytes equal the retired fixed window's.
#[test]
fn byte_window_admits_in_fold_order_within_its_share_and_a_lone_over_share_partition() {
    let lights = admission_lights();
    let fixed = bake_admission(
        None,
        &PartitionWindow {
            count: Some(8),
            ..PartitionWindow::default()
        },
        AMPLE_BUDGET,
    );
    let fixed_one = bake_admission(
        None,
        &PartitionWindow {
            count: Some(1),
            ..PartitionWindow::default()
        },
        AMPLE_BUDGET,
    );
    assert_eq!(fixed.bytes(), fixed_one.bytes());
    assert!(!fixed.report.overrun());

    // The share fits two one-quad partitions and not the light over every quad.
    let probe = WindowProbe::default();
    bake_admission(
        None,
        &PartitionWindow {
            probe: Some(probe.clone()),
            ..PartitionWindow::default()
        },
        AMPLE_BUDGET,
    );
    let costs = replay(&probe, fixed.report.share, lights.len()).costs;
    let small = costs[&0];
    assert!(
        (0..lights.len())
            .filter(|&item| item != BIG)
            .all(|item| costs[&item] == small)
    );
    assert!(
        costs[&BIG] > 2 * small,
        "the fixture's big partition outweighs two small"
    );
    let share = 2 * small;
    let budget = fixed.report.other_terms + share;

    // Cold, light 0's first chart held until light 1's partition is ready, so
    // the window holds two partitions at once.
    let light_one_ready = Arc::new(Gate::default());
    let probe = WindowProbe::with_on_ready({
        let ready = Arc::clone(&light_one_ready);
        move |item| {
            if item == 1 {
                ready.open();
            }
        }
    });
    let held = Arc::new(std::sync::Mutex::new(false));
    let mut window = PartitionWindow {
        probe: Some(probe.clone()),
        ..PartitionWindow::default()
    };
    window.hooks.before_chart = Some(Arc::new({
        let ready = Arc::clone(&light_one_ready);
        move |light, _layer, _chart| {
            let mut held = held.lock().unwrap();
            if light == 0 && !*held {
                *held = true;
                drop(held);
                assert!(ready.wait(), "light 1 never became ready");
            }
        }
    }));
    let cold = bake_admission(None, &window, budget);
    let replayed = replay(&probe, share, lights.len());
    assert_eq!(replayed.lone, vec![BIG]);
    assert_eq!(replayed.max_resident, 2, "the window held two partitions");
    assert_eq!(replayed.max_admitted, 2);
    assert_eq!(cold.bytes(), fixed.bytes());
    let report = cold.report;
    assert!(report.overrun());
    assert_eq!(report.share, share);
    assert_eq!(report.over_share_items, 1);
    let largest = report.largest.expect("the big light's partition");
    assert_eq!(
        (largest.light, largest.source_index, largest.layer),
        (BIG, BIG, 0)
    );
    assert_eq!(largest.bytes, costs[&BIG]);
    assert_eq!(report.predicted_total(), report.other_terms + costs[&BIG]);

    // Filling a cache, reading every partition from it under another step
    // threshold (which keys the section and layer memos, not partitions),
    // then serving the layer from its memo: the same report, the same bytes.
    let dir = fresh_cache_dir("window_admission");
    let cache = StageCache::new(&dir).expect("admission cache");
    for (name, step_threshold, partitions_read) in [
        ("populate", None, false),
        ("warm", Some(0.5), true),
        ("served", Some(0.5), false),
    ] {
        let probe = WindowProbe::default();
        cache.clear_test_accesses();
        let built = bake_admission(
            Some(&cache),
            &PartitionWindow {
                probe: Some(probe.clone()),
                step_threshold,
                ..PartitionWindow::default()
            },
            budget,
        );
        assert_eq!(
            built.report, report,
            "{name}: the report is the prediction's"
        );
        assert_eq!(built.bytes(), fixed.bytes(), "{name}");
        if name == "served" {
            assert_eq!(
                cache.test_access("lightmap_section").read_hits,
                1,
                "served from its memo"
            );
            assert!(probe.events().is_empty(), "a served layer opens no window");
        } else {
            let replayed = replay(&probe, share, lights.len());
            assert_eq!(replayed.lone, vec![BIG], "{name}");
            assert_eq!(
                replayed.costs, costs,
                "{name}: each item's cost is the same with a cache"
            );
            let reads = cache.test_access("lightmap_layer").read_hits;
            assert_eq!(
                reads > 0,
                partitions_read,
                "{name}: {reads} partition reads"
            );
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Four 12 m quads, each its own 64² bake layer.
fn layered_quads() -> GeometryResult {
    quads_in_one_cell(4)
}

/// The tiny-partition fixture's lights: per quad, three lights whose range
/// reaches a corner of it alone, and three whose range reaches nothing.
fn tiny_lights() -> Vec<MapLight> {
    (0..4)
        .flat_map(|quad| {
            let corner = (0..3).map(move |n| {
                let mut light = point_light(
                    DVec3::new(14.0 * quad as f64 + 0.3 + 0.1 * n as f64, 0.2, 0.3),
                    [1.0, 0.8, 0.6],
                );
                light.falloff_range = 0.6;
                light
            });
            let away = (0..3).map(move |n| {
                let mut light = point_light(
                    DVec3::new(1000.0 + 10.0 * (3 * quad + n) as f64, 50.0, 0.0),
                    [0.5; 3],
                );
                light.falloff_range = 1.0;
                light
            });
            corner.chain(away)
        })
        .collect()
}

/// The stage's counts and other terms over the tiny-partition fixture.
fn tiny_prediction(budget: u64) -> (peak::PredictedLightmapPeak, WindowReport) {
    let lights = tiny_lights();
    let mut geometry = layered_quads();
    let static_lights = StaticBakedLights::from_lights(&lights);
    let prepared = lightmap_bake::prepare_atlas_within(
        &mut geometry,
        &static_lights,
        0.25,
        &[],
        lightmap_bake::BlockOrdering::by_cell_id(lightmap_bake::DIRECTION_TEXEL_SCALE),
        64,
        &BakeControl::unrestricted(),
    )
    .expect("tiny fixture atlas");
    assert_eq!(prepared.layer_count, 4);
    let (_, primitives, _) = build_bvh(&geometry).expect("tiny fixture BVH");
    let counts = MetadataCounts::new(
        &static_lights,
        &AlphaLightsNs::from_lights(&lights),
        primitives.len(),
    );
    let peak = predicted_peak(&prepared, counts, false, &static_lights, budget);
    let report = gate_at(&prepared, &lights, counts, false, budget);
    (peak, report)
}

fn bake_tiny(cache: Option<&StageCache>, window: &PartitionWindow, budget: u64) -> Admitted {
    bake_at(
        layered_quads,
        0.25,
        64,
        &tiny_lights(),
        cache,
        window,
        budget,
    )
}

// W2 (P8): with many lights whose partitions are tiny (a quad's corner) or
// empty (out of range), each admitted item is charged its slot costs, so a
// share three slots wide never holds more than three items however few
// records they carry. Alone in its process, the observed peak above the live
// bytes at the stage's entry stays at or under the predicted peak, the four
// layers' pipelined closes included, cold without a cache, filling one, and
// warm reading every partition from it.
#[test]
fn tiny_partitions_are_charged_their_slots_and_the_stage_peak_stays_within_the_prediction() {
    run_alone_in_process(
        module_path!(),
        "tiny_partitions_are_charged_their_slots_and_the_stage_peak_stays_within_the_prediction",
        || {
            let lights = tiny_lights();
            let (ample, _) = tiny_prediction(AMPLE_BUDGET);
            let slot = item_cost(0, 0, 0, 1);
            let share = 3 * slot;
            let budget = ample.other_terms() + share;
            let (predicted, report) = tiny_prediction(budget);
            assert_eq!(report.share, share);
            assert!(!report.overrun(), "every item fits the share: {report:?}");
            let items = 4 * lights.len();
            let dir = fresh_cache_dir("window_admission_peak");
            let cache = StageCache::new(&dir).expect("peak cache");
            let mut reference = None;
            for (name, cache, step_threshold) in [
                ("cold", None, None),
                ("populate", Some(&cache), None),
                ("warm", Some(&cache), Some(0.5)),
            ] {
                let probe = WindowProbe::default();
                let window = PartitionWindow {
                    probe: Some(probe.clone()),
                    step_threshold,
                    ..PartitionWindow::default()
                };
                let peak = PeakWindow::open();
                let built = bake_tiny(cache, &window, budget);
                let observed = peak.peak_above_open();
                drop(peak);
                println!(
                    "TINY PEAK {name}: observed {observed} B, predicted {} B",
                    predicted.total()
                );
                assert!(
                    observed as u64 <= predicted.total(),
                    "{name}: observed {observed} past predicted {}",
                    predicted.total()
                );
                let replayed = replay(&probe, share, items);
                assert!(replayed.lone.is_empty(), "{name}");
                assert!(
                    replayed.max_admitted <= 3,
                    "{name}: {} items at once on a share of three slots",
                    replayed.max_admitted
                );
                // Every item pays its slot; past it, a corner light pays its
                // quad's chart on that quad's layer alone, and an out-of-range
                // light pays nothing more.
                let mut charted = vec![0; lights.len()];
                for (&item, &cost) in &replayed.costs {
                    assert!(cost >= slot, "{name}: item {item}");
                    charted[item % lights.len()] += usize::from(cost > slot);
                }
                for (light, charted) in charted.into_iter().enumerate() {
                    assert_eq!(charted, usize::from(light % 6 < 3), "{name}: light {light}");
                }
                let bytes = (built.lightmap, built.shadowmask);
                match &reference {
                    None => reference = Some(bytes),
                    Some(reference) => assert_eq!(&bytes, reference, "{name}"),
                }
            }
            let _ = std::fs::remove_dir_all(&dir);
        },
    );
}

// W2 (P8): across a budget sweep the stage's other terms, key building
// included, stay the same, and every budget's bytes equal the retired fixed
// window's. At or below the other terms the share is zero: the gate reports
// the overrun and the window admits one partition at a time; the same holds
// warm, reading partitions from a cache and serving the layer, each equal to
// cold.
#[test]
fn a_budget_sweep_keeps_the_other_terms_and_bytes_and_admits_singly_below_them() {
    let lights = tiny_lights();
    let fixed = bake_tiny(
        None,
        &PartitionWindow {
            count: Some(8),
            ..PartitionWindow::default()
        },
        AMPLE_BUDGET,
    );
    let (ample, ample_report) = tiny_prediction(AMPLE_BUDGET);
    let other = ample.other_terms();
    let largest = ample_report.largest.expect("items").bytes;
    let items = 4 * lights.len();
    assert_eq!(super::super::light_entries::KEY_BATCH_WIDTH, 8);
    for budget in [
        0,
        1,
        other / 2,
        other,
        other + largest - 1,
        other + largest,
        other + 2 * largest,
        AMPLE_BUDGET,
    ] {
        let (peak, report) = tiny_prediction(budget);
        assert_eq!(peak.other_terms(), other, "budget {budget}");
        assert_eq!(peak.key_building, ample.key_building, "budget {budget}");
        assert_eq!(
            peak::PredictedLightmapPeak {
                partitions: 0,
                ..peak
            },
            peak::PredictedLightmapPeak {
                partitions: 0,
                ..ample
            },
            "budget {budget}"
        );
        let probe = WindowProbe::default();
        let built = bake_tiny(
            None,
            &PartitionWindow {
                probe: Some(probe.clone()),
                ..PartitionWindow::default()
            },
            budget,
        );
        assert_eq!(built.report, report, "budget {budget}");
        assert_eq!(built.report.other_terms, other, "budget {budget}");
        assert_eq!(built.bytes(), fixed.bytes(), "budget {budget}");
        let replayed = replay(&probe, report.share, items);
        if budget <= other {
            assert_eq!(report.share, 0, "budget {budget}");
            assert!(report.overrun(), "budget {budget}");
            assert_eq!(replayed.max_admitted, 1, "budget {budget}: singly");
            assert_eq!(replayed.lone.len(), items, "budget {budget}");
        }
        assert_eq!(
            report.overrun(),
            budget < other + largest,
            "budget {budget}"
        );
    }

    let dir = fresh_cache_dir("window_admission_sweep");
    let cache = StageCache::new(&dir).expect("sweep cache");
    let (_, below) = tiny_prediction(0);
    for (name, step_threshold) in [
        ("populate", None),
        ("warm", Some(0.5)),
        ("served", Some(0.5)),
    ] {
        let built = bake_tiny(
            Some(&cache),
            &PartitionWindow {
                step_threshold,
                ..PartitionWindow::default()
            },
            0,
        );
        assert_eq!(built.report, below, "{name}");
        assert_eq!(built.bytes(), fixed.bytes(), "{name}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The dense partition's chart interior, texels a side: 363² = 131,769
/// records, just past 2¹⁷, where a partition grown by doubling would peak
/// near 32 bytes per record, its source records included.
const DENSE_SIDE: u32 = 363;
const _: () = assert!(DENSE_SIDE * DENSE_SIDE > 1 << 17);

/// One chart of `DENSE_SIDE`² interior texels alone on its bake layer, and
/// a light over its middle that covers every texel, so the remap keeps
/// every record.
fn dense_chart() -> (Chart, ChartPlacement, MapLight) {
    let padded = DENSE_SIDE + 2 * CHART_PADDING_TEXELS;
    let side = DENSE_SIDE as f32 * 0.025;
    let chart = Chart {
        origin: Vec3::ZERO,
        u_axis: Vec3::X,
        v_axis: Vec3::Z,
        uv_min: [0.0, 0.0],
        uv_extent: [side, side],
        normal: Vec3::Y,
        width_texels: padded,
        height_texels: padded,
        leaf_index: 0,
        window: None,
    };
    let middle = f64::from(side) / 2.0;
    let mut light = point_light(DVec3::new(middle, 4.0, middle), [1.0, 0.8, 0.6]);
    light.falloff_range = 200.0;
    (chart, ChartPlacement::at(0, 0, 0), light)
}

/// The chart's records as its walk leaves them: one record per interior
/// texel, in a buffer reserved once at the interior's size.
fn dense_records(chart: &Chart) -> ChartRecords {
    let interior = (DENSE_SIDE * DENSE_SIDE) as usize;
    let mut texels = Vec::with_capacity(interior);
    texels.extend((0..interior as u32).map(|local| ChartTexel {
        local,
        raw_visibility: 1.0,
    }));
    ChartRecords {
        texels,
        // An untested verdict per shaft tile; its value moves no byte count.
        tiles: vec![0; chart_tile_count(chart)],
    }
}

// W1 (P8): a lone partition is admitted on its own predicted cost, so its
// observed peak must stay inside it. One light densely covering one chart,
// alone in its process: on each path a partition takes (no cache; a miss
// put to the cache; a hit read from it) the peak above the live bytes
// before its records exist stays at or under the item's charge for its
// texels, its slot costs left out. A partition grown by doubling would
// pass it: the last move holds 2¹⁷ and 2¹⁸ texels beside the records.
#[test]
fn a_dense_lone_partition_peaks_within_its_texel_charge_on_every_path() {
    run_alone_in_process(
        module_path!(),
        "a_dense_lone_partition_peaks_within_its_texel_charge_on_every_path",
        || {
            let (chart, placement, light) = dense_chart();
            let layout = BlockLayout::default();
            let shared = SharedAtlas {
                charts: std::slice::from_ref(&chart),
                placements: std::slice::from_ref(&placement),
                atlas_width: chart.width_texels,
                atlas_height: chart.height_texels,
                layout: &layout,
            };
            let padded = u64::from(chart.width_texels) * u64::from(chart.height_texels);
            // What admission charges the item past its slots: its texels and
            // its one chart.
            let charge = item_cost(padded, 1, 0, 1) - item_cost(0, 0, 0, 1);
            let record_count = (DENSE_SIDE * DENSE_SIDE) as usize;
            let id = StableFaceId {
                geometry: 1,
                variant: 0,
            };
            let frame = chart_frame_digest(&chart);
            let stored_payload = encode_partition(&[StoredChart {
                id,
                frame,
                records: dense_records(&chart),
            }]);
            // The partition's texel count, remapped from `stored` as the
            // stage remaps a cached or baked partition.
            let assemble = |stored: &[StoredChart]| {
                assemble_layer(
                    &light,
                    &shared,
                    0,
                    stored
                        .iter()
                        .map(|stored_chart| (0, stored_chart.records.texels.as_slice())),
                )
                .texels
                .len()
            };
            // No cache: the walked records remapped as they are.
            let no_cache = || {
                let walked = dense_records(&chart);
                assemble_layer(
                    &light,
                    &shared,
                    0,
                    std::iter::once((0, walked.texels.as_slice())),
                )
                .texels
                .len()
            };
            // A miss: the walked records filed, their put payload dropped
            // before the remap.
            let miss = || {
                let stored = vec![StoredChart {
                    id,
                    frame,
                    records: dense_records(&chart),
                }];
                drop(encode_partition(&stored));
                assemble(&stored)
            };
            // A hit: the get's payload, sized exactly, dropped once decoded.
            let hit = || {
                let payload = stored_payload.clone();
                let stored = decode_partition(&payload).expect("the payload decodes");
                drop(payload);
                assemble(&stored)
            };
            let paths: [(&str, &dyn Fn() -> usize); 3] =
                [("no cache", &no_cache), ("miss", &miss), ("hit", &hit)];
            for (name, path) in paths {
                let peak = PeakWindow::open();
                let kept = path();
                let observed = peak.peak_above_open() as u64;
                drop(peak);
                println!("DENSE PEAK {name}: observed {observed} B, charged {charge} B");
                assert_eq!(kept, record_count, "{name}: the light covers every texel");
                // Two copies of 8 bytes a record are live at once, so the
                // probe saw the partition.
                assert!(
                    observed >= 16 * record_count as u64,
                    "{name}: observed {observed} under two copies"
                );
                assert!(
                    observed <= charge,
                    "{name}: observed {observed} past the charge {charge}"
                );
            }
        },
    );
}
