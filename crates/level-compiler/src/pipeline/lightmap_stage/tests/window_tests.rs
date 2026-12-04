//! Lightmap partition-window behavior: fold order, throttle and pause, cache I/O
//! outside permits, the consumer's permit, paused cache hits, the resident
//! bound, chart-cull byte identity with the exact skips on and off, a warm
//! rebuild over a plan the chart cull emptied, and a memo-hit rebuild followed
//! by a one-light edit.
//! Governing context: `context/lib/build_pipeline.md` §Build Cache and §Progress reporting, controls, and logging.

use super::*;
use crate::texel_footprint::PENUMBRA_FLOOR_DEFAULT;
use std::sync::mpsc;
use std::sync::{Condvar, Mutex};
use std::thread;

const TIMEOUT: Duration = Duration::from_secs(10);
const QUIET: Duration = Duration::from_millis(100);

/// Four quads in one bake layer, so each light bakes four governed charts.
const WINDOW_QUADS: usize = 4;

/// Progress units one (light, chart) pair of the window fixture counts: its
/// chart's shaft-cull tiles. The fixture's quads are alike, so every pair
/// counts the same.
fn window_tiles_per_pair() -> usize {
    let mut geometry = quads_in_one_cell(WINDOW_QUADS);
    let prepared = lightmap_bake::prepare_atlas(
        &mut geometry,
        &StaticBakedLights::from_lights(&window_lights(1)),
        config(false).lightmap_density,
        &[],
    )
    .expect("window fixture atlas");
    let tiles: Vec<usize> = prepared
        .charts
        .iter()
        .map(crate::lightmap_layer::chart_tile_count)
        .collect();
    assert!(
        tiles.iter().all(|&count| count == tiles[0]) && tiles[0] > 0,
        "{tiles:?}"
    );
    tiles[0]
}

fn window_lights(count: usize) -> Vec<MapLight> {
    (0..count)
        .map(|index| {
            let mut light = point_light(
                DVec3::new(6.0 + 12.0 * index as f64, 5.0 + index as f64, 6.0),
                [1.0, 0.2 + 0.15 * index as f32, 0.4],
            );
            light.falloff_range = 80.0;
            light
        })
        .collect()
}

fn selection() -> EntityShadowLightsSection {
    EntityShadowLightsSection {
        light_indices: vec![0, 1],
    }
}

/// (lightmap bytes, shadowmask bytes) of one fused bake on its own pool.
fn bake_window(
    lights: &[MapLight],
    cache: Option<&StageCache>,
    window: &PartitionWindow,
    governor: Arc<Governor>,
    progress: &StageProgress,
) -> (Vec<u8>, Vec<u8>) {
    bake_window_with_irradiance(lights, cache, window, governor, progress, false)
}

/// [`bake_window`] with a chosen irradiance encoding. The encoding keys the
/// lightmap section memo but no partition.
fn bake_window_with_irradiance(
    lights: &[MapLight],
    cache: Option<&StageCache>,
    window: &PartitionWindow,
    governor: Arc<Governor>,
    progress: &StageProgress,
    uncompressed_irradiance: bool,
) -> (Vec<u8>, Vec<u8>) {
    let args = test_args();
    let config = config(uncompressed_irradiance);
    let selection = selection();
    let mut geometry = quads_in_one_cell(WINDOW_QUADS);
    let (bvh, primitives, _) = build_bvh(&geometry).expect("window fixture BVH");
    let static_lights = StaticBakedLights::from_lights(lights);
    let alpha_lights = AlphaLightsNs::from_lights(lights);
    let control = BakeControl::new(governor, progress);
    ThreadPoolBuilder::new()
        .num_threads(4)
        .build()
        .expect("window fixture pool")
        .install(|| {
            let prepared = lightmap_bake::prepare_atlas(
                &mut geometry,
                &static_lights,
                config.lightmap_density,
                &[],
            )
            .expect("window fixture atlas");
            assert_eq!(prepared.layer_count, 1, "window fixture bakes one layer");
            assert_eq!(prepared.placements.len(), WINDOW_QUADS);
            let output = bake_fused_windowed(
                &args,
                cache,
                &control,
                &BakeControl::unrestricted(),
                &mut geometry,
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
                window,
            )
            .expect("window fixture bake");
            (
                output.lightmap.section.to_bytes(),
                output
                    .shadowmask
                    .expect("lit window fixture faces emit id 42")
                    .to_bytes(),
            )
        })
}

/// The retired fixed window: at most `size` items admitted at once, beside
/// the byte share.
fn sized(size: usize) -> PartitionWindow {
    PartitionWindow {
        count: Some(size),
        ..PartitionWindow::default()
    }
}

fn unthrottled(lights: &[MapLight]) -> (Vec<u8>, Vec<u8>) {
    bake_window(
        lights,
        None,
        &sized(1),
        Arc::new(Governor::new(4, false)),
        &StageProgress::indeterminate(),
    )
}

/// A one-shot gate a hook thread waits on until the test opens it.
#[derive(Default)]
pub(super) struct Gate {
    open: Mutex<bool>,
    changed: Condvar,
}

impl Gate {
    pub(super) fn open(&self) {
        *self.open.lock().unwrap_or_else(|p| p.into_inner()) = true;
        self.changed.notify_all();
    }

    pub(super) fn is_open(&self) -> bool {
        *self.open.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Wait until opened; false on timeout.
    pub(super) fn wait(&self) -> bool {
        let open = self.open.lock().unwrap_or_else(|p| p.into_inner());
        let (open, _) = self
            .changed
            .wait_timeout_while(open, TIMEOUT, |open| !*open)
            .unwrap_or_else(|p| p.into_inner());
        *open
    }
}

// Light 1's partition is ready before light 0's; fold and consume still run in
// global light order, and the bytes equal the window-1 bake.
#[test]
fn lightmap_window_folds_in_global_light_order_when_later_light_finishes_first() {
    let lights = window_lights(3);
    let baseline = unthrottled(&lights);

    let light_one_ready = Arc::new(Gate::default());
    let ready_order = Arc::new(Mutex::new(Vec::new()));
    let held = Arc::new(Mutex::new(false));
    let mut window = sized(2);
    let probe_ready = Arc::clone(&light_one_ready);
    let probe_order = Arc::clone(&ready_order);
    window.probe = Some(WindowProbe::with_on_ready(move |item| {
        probe_order.lock().unwrap().push(item);
        if item == 1 {
            probe_ready.open();
        }
    }));
    let hook_ready = Arc::clone(&light_one_ready);
    let hook_held = Arc::clone(&held);
    window.hooks.before_chart = Some(Arc::new(move |light, _layer, _chart| {
        // Hold light 0's first chart, outside any permit.
        let mut held = hook_held.lock().unwrap();
        if light == 0 && !*held {
            *held = true;
            drop(held);
            assert!(hook_ready.wait(), "light 1 never became ready");
        }
    }));
    let probe = window.probe.clone().unwrap();

    let bytes = bake_window(
        &lights,
        None,
        &window,
        Arc::new(Governor::new(4, false)),
        &StageProgress::indeterminate(),
    );

    let ready_order = ready_order.lock().unwrap().clone();
    let position = |item| ready_order.iter().position(|&ready| ready == item).unwrap();
    assert!(
        position(1) < position(0),
        "light 1 must be ready before light 0: {ready_order:?}"
    );
    assert_eq!(probe.consumed(), vec![0, 1, 2], "fold and consume order");
    assert_eq!(bytes, baseline, "window-2 bytes differ from window 1");
}

// The resident partition count reaches the window and never exceeds it, cold
// and warm all-miss, at more permits than the window.
#[test]
fn lightmap_window_resident_partitions_reach_and_never_exceed_window() {
    let lights = window_lights(5);
    let baseline = unthrottled(&lights);
    for warm in [false, true] {
        let dir = fresh_cache_dir("window_bound");
        let cache = warm.then(|| StageCache::new(&dir).expect("window bound cache"));
        let window_size = 2;
        let mut window = sized(window_size);
        let light_one_ready = Arc::new(Gate::default());
        let probe_ready = Arc::clone(&light_one_ready);
        window.probe = Some(WindowProbe::with_on_ready(move |item| {
            if item == 1 {
                probe_ready.open();
            }
        }));
        // Holding light 0 until light 1 is resident makes both resident at once.
        let held = Arc::new(Mutex::new(false));
        let hook_ready = Arc::clone(&light_one_ready);
        window.hooks.before_chart = Some(Arc::new(move |light, _layer, _chart| {
            let mut held = held.lock().unwrap();
            if light == 0 && !*held {
                *held = true;
                drop(held);
                assert!(hook_ready.wait(), "light 1 never became ready");
            }
        }));
        let probe = window.probe.clone().unwrap();

        let bytes = bake_window(
            &lights,
            cache.as_ref(),
            &window,
            Arc::new(Governor::new(4, false)),
            &StageProgress::indeterminate(),
        );

        assert_eq!(probe.max_resident(), window_size, "warm: {warm}");
        assert_eq!(probe.consumed(), (0..lights.len()).collect::<Vec<_>>());
        assert_eq!(bytes, baseline, "warm: {warm}");
        if let Some(cache) = cache {
            let layers = cache.test_access("lightmap_layer");
            assert_eq!(layers.read_hits, 0);
            assert_eq!(layers.writes, lights.len());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

// Permits drop to one while the window is partly admitted, then pause holds
// admission; a bake started at one permit matches too.
#[test]
fn lightmap_window_throttle_and_pause_admit_one_item_and_keep_bytes() {
    let lights = window_lights(5);
    let baseline = unthrottled(&lights);
    let tiles_per_pair = window_tiles_per_pair();

    let at_one = bake_window(
        &lights,
        None,
        &sized(3),
        Arc::new(Governor::new(1, false)),
        &StageProgress::indeterminate(),
    );
    assert_eq!(at_one, baseline, "a bake started at one permit");

    let governor = Arc::new(Governor::new(4, false));
    let progress = StageProgress::indeterminate();
    let release = Arc::new(Gate::default());
    let throttled = Arc::new(Mutex::new(false));
    let max_active_after = Arc::new(AtomicU64::new(0));
    let (admitted_tx, admitted_rx) = mpsc::channel();
    let admitted_tx = Mutex::new(admitted_tx);
    let hook_governor = Arc::downgrade(&governor);
    let hook_release = Arc::clone(&release);
    let hook_throttled = Arc::clone(&throttled);
    let hook_max = Arc::clone(&max_active_after);
    governor.set_enter_hook(Arc::new(move || {
        let governor = hook_governor.upgrade().expect("governor outlives the bake");
        if *hook_throttled.lock().unwrap() {
            hook_max.fetch_max(governor.active() as u64, Ordering::SeqCst);
            admitted_tx.lock().unwrap().send(()).unwrap();
            return;
        }
        admitted_tx.lock().unwrap().send(()).unwrap();
        assert!(hook_release.wait(), "in-flight items were never released");
    }));

    let (done_tx, done_rx) = mpsc::channel();
    thread::scope(|scope| {
        let bake_governor = Arc::clone(&governor);
        let bake_progress = progress.clone();
        let lights = &lights;
        scope.spawn(move || {
            done_tx
                .send(bake_window(
                    lights,
                    None,
                    &sized(3),
                    bake_governor,
                    &bake_progress,
                ))
                .unwrap();
        });

        // Four items hold permits inside the window; the rest wait.
        for _ in 0..4 {
            admitted_rx
                .recv_timeout(TIMEOUT)
                .expect("initial admission");
        }
        *throttled.lock().unwrap() = true;
        governor.set_paused(true);
        governor.set_permits(1);
        release.open();

        // Admitted items drain, and pause admits nothing new. Resume
        // before asserting: a failed assertion while paused would leave the
        // bake parked and the scope joining it forever.
        let in_flight = 4 * tiles_per_pair;
        let deadline = std::time::Instant::now() + TIMEOUT;
        while progress.completed() < in_flight && std::time::Instant::now() < deadline {
            thread::yield_now();
        }
        let drained = progress.completed();
        let quiet = matches!(
            admitted_rx.recv_timeout(QUIET),
            Err(mpsc::RecvTimeoutError::Timeout)
        );
        governor.set_paused(false);
        assert_eq!(drained, in_flight, "in-flight items must finish");
        assert!(quiet, "a paused window admitted a new item");

        let bytes = done_rx
            .recv_timeout(TIMEOUT)
            .expect("throttled bake stalled");
        assert_eq!(bytes, baseline, "throttled bytes");
    });
    assert_eq!(
        max_active_after.load(Ordering::SeqCst),
        1,
        "at most one lightmap ray item runs after permits drop to one"
    );
}

/// Chart-cull fixture: the window quads, all on one bake layer.
fn cull_quads() -> GeometryResult {
    quads_in_one_cell(WINDOW_QUADS)
}

/// One cached bake of a fixture with every exact skip on, beside what an
/// uncached bake with the skips off and unculled per-light bakes produce.
struct CullRun {
    /// `(light, layer, chart)` for every chart the culls let through, sorted.
    baked: Vec<(usize, u32, usize)>,
    /// The same with the exact skips off: every chart in range.
    reached: Vec<(usize, u32, usize)>,
    /// Bake layers the fixture atlas holds.
    layer_count: u32,
    /// Texels each light's unculled partitions light, summed over layers.
    lit_texels: Vec<usize>,
}

impl CullRun {
    /// Whether light `light`'s pair with layer-0 chart `chart` was in range
    /// and the chart coverage cull dropped it.
    fn dropped(&self, light: usize, chart: usize) -> bool {
        self.reached.contains(&(light, 0, chart)) && !self.baked.contains(&(light, 0, chart))
    }

    /// Whether light `light`'s pair with layer-0 chart `chart` was baked.
    fn kept(&self, light: usize, chart: usize) -> bool {
        self.baked.contains(&(light, 0, chart))
    }
}

/// The fixture's charts in face order. Chart planning never reads the lights,
/// so a placeholder light stands in for the real set.
fn fixture_charts(build: fn() -> GeometryResult) -> Vec<lightmap_bake::Chart> {
    let mut geometry = build();
    let placeholder = vec![point_light(DVec3::ZERO, [1.0, 1.0, 1.0])];
    let static_lights = StaticBakedLights::from_lights(&placeholder);
    lightmap_bake::prepare_atlas(
        &mut geometry,
        &static_lights,
        config(false).lightmap_density,
        &[],
    )
    .expect("cull fixture atlas")
    .charts
}

/// One fused bake of a fixture, and the charts it walked.
struct CullBake {
    /// `(light, layer, chart)` for every chart baked, sorted.
    baked: Vec<(usize, u32, usize)>,
    lightmap: Vec<u8>,
    shadowmask: Option<Vec<u8>>,
}

/// Bake `lights` through the window with `exact_skips`, and assert progress
/// completes at its published total. `uncompressed_irradiance` keys the
/// lightmap section memo but no partition, so a second bake under the other
/// setting misses the memo and reads every cached partition.
fn cull_bake(
    build: fn() -> GeometryResult,
    lights: &[MapLight],
    cache: Option<&StageCache>,
    exact_skips: lightmap_layer::ExactSkips,
    uncompressed_irradiance: bool,
) -> CullBake {
    let args = test_args();
    let config = config(uncompressed_irradiance);
    let baked = Arc::new(Mutex::new(Vec::new()));
    let mut window = sized(2);
    window.exact_skips = exact_skips;
    let record = Arc::clone(&baked);
    window.hooks.before_chart = Some(Arc::new(move |light, layer, chart| {
        record.lock().unwrap().push((light, layer, chart));
    }));
    let progress = StageProgress::indeterminate();

    let mut geometry = build();
    let (bvh, primitives, _) = build_bvh(&geometry).expect("cull fixture BVH");
    let static_lights = StaticBakedLights::from_lights(lights);
    let alpha_lights = AlphaLightsNs::from_lights(lights);
    let control = BakeControl::new(Arc::new(Governor::new(4, false)), &progress);
    let (chart_tiles, output) = ThreadPoolBuilder::new()
        .num_threads(4)
        .build()
        .expect("cull fixture pool")
        .install(|| {
            let prepared = lightmap_bake::prepare_atlas(
                &mut geometry,
                &static_lights,
                config.lightmap_density,
                &[],
            )
            .expect("cull fixture atlas");
            let chart_tiles: usize = prepared
                .charts
                .iter()
                .take(prepared.placements.len())
                .map(crate::lightmap_layer::chart_tile_count)
                .sum();
            let output = bake_fused_windowed(
                &args,
                cache,
                &control,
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
            .expect("cull fixture bake");
            (chart_tiles, output)
        });
    // One unit per shaft-cull tile of each (light, chart) pair.
    let published = progress.total().expect("lightmap total is published");
    assert_eq!(published, chart_tiles * lights.len());
    assert_eq!(progress.completed(), published);
    let mut baked = baked.lock().unwrap().clone();
    baked.sort_unstable();
    CullBake {
        baked,
        lightmap: output.lightmap.section.to_bytes(),
        shadowmask: output.shadowmask.map(|section| section.to_bytes()),
    }
}

/// Bake `lights` through the window with every exact skip on and a cache,
/// then assert: progress completes at its published total, the lightmap and
/// shadowmask bytes equal an uncached bake with the skips off, and every
/// cached partition equals the per-light, per-layer face walk with both
/// exact skips off, which no cull reaches.
fn cull_bake_matches_unculled(
    build: fn() -> GeometryResult,
    lights: &[MapLight],
    label: &str,
) -> CullRun {
    let args = test_args();
    let config = config(false);
    let dir = fresh_cache_dir(label);
    let cache = StageCache::new(&dir).expect("cull cache");
    let culled = cull_bake(
        build,
        lights,
        Some(&cache),
        lightmap_layer::ExactSkips::ON,
        false,
    );
    let unculled = cull_bake(build, lights, None, lightmap_layer::ExactSkips::OFF, false);
    assert!(
        culled.lightmap == unculled.lightmap,
        "{label}: lightmap bytes differ with the exact skips off"
    );
    assert!(
        culled.shadowmask == unculled.shadowmask,
        "{label}: shadowmask bytes differ with the exact skips off"
    );

    // Each cached partition equals a bake of that light and layer with both
    // exact skips off.
    let mut geometry = build();
    let (bvh, primitives, _) = build_bvh(&geometry).unwrap();
    let static_lights = StaticBakedLights::from_lights(lights);
    let prepared =
        lightmap_bake::prepare_atlas(&mut geometry, &static_lights, config.lightmap_density, &[])
            .unwrap();
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };
    let mut lit_texels = vec![0; lights.len()];
    for (index, light) in lights.iter().enumerate() {
        for layer in 0..prepared.layer_count {
            let stored = lightmap_layer::test_stored_layer(
                &cache,
                light,
                &shared,
                &primitives,
                &geometry,
                config.lightmap_density,
                args.soft_shadow_samples,
                config.penumbra_floor,
                layer,
            );
            let unculled = lightmap_layer::bake_light_layer_controlled(
                light,
                &shared,
                &bvh,
                &primitives,
                &geometry,
                layer,
                args.soft_shadow_samples,
                PENUMBRA_FLOOR_DEFAULT,
                lightmap_layer::ExactSkips::OFF,
                &BakeControl::unrestricted(),
            );
            lit_texels[index] += unculled.texels.len();
            assert_eq!(
                stored,
                Some(unculled),
                "light {index} layer {layer}: culled partition differs from the unculled bake"
            );
        }
    }
    let layer_count = prepared.layer_count;
    drop(cache);
    let _ = std::fs::remove_dir_all(&dir);
    CullRun {
        baked: culled.baked,
        reached: unculled.baked,
        layer_count,
        lit_texels,
    }
}

// A light that reaches some charts plus a directional light that reaches all.
// The cull skips charts out of the point light's range, yet every cached
// partition equals the unculled per-light bake, and progress completes at the
// published total.
#[test]
fn chart_cull_is_byte_identical_and_progress_completes() {
    let mut near = point_light(DVec3::new(6.0, 3.0, 6.0), [1.0, 0.6, 0.3]);
    near.falloff_range = 6.0;
    let mut sun = point_light(DVec3::ZERO, [0.3, 0.4, 1.0]);
    sun.light_type = LightType::Directional;
    sun.cone_direction = Some([0.2, -1.0, 0.1]);
    let lights = vec![near, sun];

    let run = cull_bake_matches_unculled(cull_quads, &lights, "chart_cull");

    assert_eq!(
        run.baked.iter().filter(|(light, _, _)| *light == 0).count(),
        1,
        "the near light reaches one quad: {:?}",
        run.baked
    );
    assert_eq!(
        run.baked.iter().filter(|(light, _, _)| *light == 1).count(),
        WINDOW_QUADS,
        "the directional light reaches every quad"
    );
    assert!(
        run.lit_texels.iter().all(|&lit| lit > 0),
        "each light lights something"
    );
}

/// One window quad whose vertex normal leans off the face toward −X, so its
/// chart normal is not orthogonal to the chart's u axis (+X).
fn leaning_normal_quad() -> GeometryResult {
    let mut geometry = quads_in_one_cell(1);
    let normal = Vec3::new(-0.5, 1.0, 0.0).normalize().to_array();
    for vertex in &mut geometry.geometry.vertices {
        *vertex = Vertex::new(
            vertex.position,
            vertex.uv,
            normal,
            [1.0, 0.0, 0.0],
            true,
            [0.0, 0.0],
            0,
        );
    }
    geometry
}

/// A chart's interior corner texel centres.
fn corner_texels(chart: &lightmap_bake::Chart) -> [Vec3; 4] {
    let (width, height) = crate::chart_raster::chart_interior_dims(chart);
    [
        (0, 0),
        (width - 1, 0),
        (0, height - 1),
        (width - 1, height - 1),
    ]
    .map(|(tx, ty)| crate::chart_raster::chart_texel_world_position(chart, tx, ty))
}

/// A sphere about a chart's corner texels' centre, through the farthest.
fn texel_sphere(chart: &lightmap_bake::Chart) -> (Vec3, f32) {
    let corners = corner_texels(chart);
    let centre = (corners[0] + corners[3]) * 0.5;
    let radius = corners
        .iter()
        .map(|corner| corner.distance(centre))
        .fold(0.0, f32::max);
    (centre, radius)
}

fn spot_light(origin: Vec3, aim: Option<[f32; 3]>, outer: Option<f32>) -> MapLight {
    let mut light = point_light(origin.as_dvec3(), [1.0, 0.8, 0.5]);
    light.light_type = LightType::Spot;
    light.falloff_range = 13.0;
    light.cone_direction = aim;
    light.cone_angle_inner = outer.map(|_| 0.1);
    light.cone_angle_outer = outer;
    light
}

// A point light 1 cm behind a chart's plane lights no texel and is dropped;
// 1 cm in front it lights the chart and is kept. A soft light whose centre is
// behind is dropped though its sphere crosses the plane: the direct term
// reads the centre only.
#[test]
fn chart_cull_drops_a_light_behind_the_plane_and_keeps_one_just_in_front() {
    let at = |y: f64, light_size: f32| {
        let mut light = point_light(DVec3::new(6.0, y, 6.0), [1.0, 0.6, 0.3]);
        light.light_size = light_size;
        light
    };
    let lights = vec![at(-0.01, 0.0), at(0.01, 0.0), at(-0.01, 0.25)];

    let run = cull_bake_matches_unculled(cull_quads, &lights, "chart_cull_behind_plane");

    assert!(run.dropped(0, 0), "1 cm behind: {:?}", run.baked);
    assert!(run.kept(1, 0), "1 cm in front: {:?}", run.baked);
    assert!(run.dropped(2, 0), "soft, centre behind: {:?}", run.baked);
    assert_eq!(run.lit_texels[0], 0);
    assert!(run.lit_texels[1] > 0, "the light in front lights the chart");
    assert_eq!(run.lit_texels[2], 0);
}

// The warm side of an emptied plan. Range and the chart cull together drop
// every chart of the light behind the plane, yet the bake that fills the
// cache stores its empty partition, and a warm rebuild loads it like any
// other: no chart is walked, progress completes at its published total
// (`cull_bake`), and the bytes equal an uncached cold bake's.
#[test]
fn chart_cull_emptied_plan_loads_from_the_cache_on_a_warm_rebuild() {
    let at = |y: f64| point_light(DVec3::new(6.0, y, 6.0), [1.0, 0.6, 0.3]);
    let lights = vec![at(-0.01), at(0.01)];
    let charts = fixture_charts(cull_quads);
    let bounds = lightmap_layer::chart_texel_bounds(&charts[0]);
    assert!(
        lightmap_layer::light_may_reach(&lights[0], bounds),
        "range keeps the light behind the plane on chart 0; the chart cull drops it"
    );
    let cold = cull_bake(
        cull_quads,
        &lights,
        None,
        lightmap_layer::ExactSkips::ON,
        false,
    );

    let dir = fresh_cache_dir("chart_cull_emptied_plan_warm");
    let cache = StageCache::new(&dir).expect("emptied plan cache");
    // Fill the partitions under the other irradiance encoding, so the warm
    // bake below misses the section memo and reads every partition.
    let fill = cull_bake(
        cull_quads,
        &lights,
        Some(&cache),
        lightmap_layer::ExactSkips::ON,
        true,
    );
    assert!(
        fill.baked.iter().all(|&(light, _, _)| light != 0),
        "the light behind the plane walks no chart: {:?}",
        fill.baked
    );
    cache.clear_test_accesses();

    let warm = cull_bake(
        cull_quads,
        &lights,
        Some(&cache),
        lightmap_layer::ExactSkips::ON,
        false,
    );
    let layers = cache.test_access("lightmap_layer");
    assert_eq!(
        layers.read_hits,
        lights.len(),
        "each light's one partition loads, the empty one too"
    );
    assert_eq!(layers.writes, 0, "no partition re-bakes");
    assert!(
        warm.baked.is_empty(),
        "a warm rebuild walks no chart: {:?}",
        warm.baked
    );
    assert!(
        warm.lightmap == cold.lightmap,
        "warm lightmap bytes differ from the cold bake"
    );
    assert!(
        warm.shadowmask == cold.shadowmask,
        "warm shadowmask bytes differ from the cold bake"
    );
    drop(cache);
    let _ = std::fs::remove_dir_all(&dir);
}

// The chart normal comes from a vertex normal, here leaning off the face, so
// it is not orthogonal to the u axis and the texel centres sit at different
// heights along it. A light behind the normal's plane at one corner texel and
// in front at another lights the texels in front, and is kept.
#[test]
fn chart_cull_keeps_a_leaning_normal_chart_whose_light_is_behind_at_one_corner_only() {
    let charts = fixture_charts(leaning_normal_quad);
    let chart = &charts[0];
    assert!(
        chart.normal.dot(chart.u_axis).abs() > 0.1,
        "fixture: the normal leans along u"
    );
    let mut light = point_light(DVec3::new(6.0, -0.5, 6.0), [1.0, 0.6, 0.3]);
    light.falloff_range = 20.0;
    let heights =
        corner_texels(chart).map(|corner| chart.normal.dot(light.origin.as_vec3() - corner));
    assert!(
        heights.iter().any(|&h| h < 0.0) && heights.iter().any(|&h| h > 0.0),
        "fixture: the light is behind at one corner and in front at another: {heights:?}"
    );

    let run = cull_bake_matches_unculled(
        leaning_normal_quad,
        std::slice::from_ref(&light),
        "chart_cull_leaning_normal",
    );

    assert!(run.kept(0, 0), "{:?}", run.baked);
    assert!(run.lit_texels[0] > 0, "the texels in front light");
}

// A spot whose outer cone passes just clear of a chart's texel bounding sphere
// is dropped, and one whose cone just crosses the sphere is kept.
#[test]
fn chart_cull_drops_a_spot_just_outside_its_outer_cone_and_keeps_one_just_inside() {
    let charts = fixture_charts(cull_quads);
    let (centre, radius) = texel_sphere(&charts[0]);
    let height = 12.0;
    let origin = centre + Vec3::Y * height;
    let outer = 0.3_f32;
    // Tilt the aim off the line to the sphere's centre, toward −X, by the
    // sphere's angular radius and the outer angle, plus `gap`.
    let spot = |gap: f32| {
        let tilt = (radius / height).asin() + outer + gap;
        spot_light(origin, Some([-tilt.sin(), -tilt.cos(), 0.0]), Some(outer))
    };
    let lights = vec![spot(0.002), spot(-0.002)];

    let run = cull_bake_matches_unculled(cull_quads, &lights, "chart_cull_cone_edge");

    assert!(run.dropped(0, 0), "just outside: {:?}", run.baked);
    assert!(run.kept(1, 0), "just inside: {:?}", run.baked);
    assert_eq!(run.lit_texels[0], 0);
}

// A spot with no authored aim or angles takes the bake's defaults, a 0.01 rad
// cone straight down: beside a chart it is dropped, and over a texel it is
// kept and lights it.
#[test]
fn chart_cull_culls_a_spot_with_no_authored_cone_by_the_bake_defaults() {
    let charts = fixture_charts(cull_quads);
    let (centre, radius) = texel_sphere(&charts[0]);
    let texel = crate::chart_raster::chart_texel_world_position(&charts[0], 24, 24);
    let lights = vec![
        spot_light(centre + Vec3::new(0.0, 12.0, radius + 1.0), None, None),
        spot_light(texel + Vec3::Y * 12.0, None, None),
    ];

    let run = cull_bake_matches_unculled(cull_quads, &lights, "chart_cull_cone_defaults");

    assert!(run.dropped(0, 0), "beside the chart: {:?}", run.baked);
    assert!(run.kept(1, 0), "over a texel: {:?}", run.baked);
    assert_eq!(run.lit_texels[0], 0);
    assert!(
        run.lit_texels[1] > 0,
        "the default cone lights the texel below"
    );
}

// The cone test declines, keeping the pair, for an outer angle at or past a
// right angle or negative, for a zero aim, and for a light inside the chart's
// bounding sphere, each aimed away from the chart.
#[test]
fn chart_cull_keeps_spots_the_cone_test_declines() {
    let charts = fixture_charts(cull_quads);
    let (centre, _) = texel_sphere(&charts[0]);
    let above = centre + Vec3::Y * 12.0;
    let up = Some([0.0, 1.0, 0.0]);
    let lights = vec![
        spot_light(above, up, Some(std::f32::consts::FRAC_PI_2)),
        spot_light(above, up, Some(2.0)),
        spot_light(above, up, Some(-0.3)),
        spot_light(above, Some([0.0, 0.0, 0.0]), Some(0.3)),
        spot_light(centre + Vec3::Y, up, Some(0.3)),
    ];

    let run = cull_bake_matches_unculled(cull_quads, &lights, "chart_cull_cone_declines");

    for (light, label) in [
        "outer at a right angle",
        "outer past a right angle",
        "negative outer",
        "zero aim",
        "inside the bounding sphere",
    ]
    .into_iter()
    .enumerate()
    {
        assert!(run.kept(light, 0), "{label}: {:?}", run.baked);
    }
}

// For each falloff model, a light 1 mm past falloff_range of the nearest texel
// centre is dropped, and one exactly at range is kept: a texel there still
// lights under the inverse models and is zero under Linear.
#[test]
fn chart_cull_drops_a_light_just_past_range_and_keeps_one_at_range_for_each_falloff_model() {
    let charts = fixture_charts(cull_quads);
    let texel = crate::chart_raster::chart_texel_world_position(&charts[0], 0, 0);
    let models = [
        ("linear", FalloffModel::Linear, false),
        ("inverse_distance", FalloffModel::InverseDistance, true),
        ("inverse_squared", FalloffModel::InverseSquared, true),
    ];
    for (label, model, lights_at_range) in models {
        // Straight above the corner texel, so no other texel is nearer.
        let origin = DVec3::new(
            f64::from(texel.x),
            f64::from(texel.y + 4.0),
            f64::from(texel.z),
        );
        let light_with_range = |range: f32| {
            let mut light = point_light(origin, [1.0, 0.6, 0.3]);
            light.falloff_model = model;
            light.falloff_range = range;
            light
        };
        // The bake measures from the f32 origin, so use that exact distance.
        let distance = origin.as_vec3().distance(texel);
        let lights = vec![
            light_with_range(distance),
            light_with_range(distance - 0.001),
        ];
        let at_range = lightmap_bake::falloff(&lights[0], distance);

        let run = cull_bake_matches_unculled(
            cull_quads,
            &lights,
            &format!("chart_cull_texel_range_{label}"),
        );

        assert_eq!(
            run.baked,
            vec![(0, 0, 0)],
            "{label}: only the light at range bakes the chart"
        );
        assert!(run.dropped(1, 0), "{label}: just past range");
        assert_eq!(run.lit_texels[1], 0, "{label}: nothing lights past range");
        if lights_at_range {
            assert!(at_range > 0.0, "{label}: falloff at range");
            assert!(run.lit_texels[0] > 0, "{label}: texel at range lights");
        } else {
            assert!(at_range < 1.0e-6, "{label}: falloff at range");
            assert_eq!(run.lit_texels[0], 0, "{label}: nothing lights");
        }
    }
}

// A sun with N·L ≤ 0 lights no texel and is dropped from every chart, one
// with N·L just above 0 lights them all and is kept. The aims graze the
// decoded chart normal, so the sign does not rest on its quantization.
#[test]
fn chart_cull_drops_a_sun_with_n_dot_l_at_most_zero_and_keeps_one_just_above() {
    let charts = fixture_charts(cull_quads);
    let normal = charts[0].normal;
    assert!(
        charts.iter().all(|chart| chart.normal == normal),
        "fixture: every quad shares one normal"
    );
    let along = normal.cross(Vec3::Z).normalize();
    let sun = |aim: Vec3| {
        let mut light = point_light(DVec3::ZERO, [0.3, 0.4, 1.0]);
        light.light_type = LightType::Directional;
        light.cone_direction = Some(aim.to_array());
        light
    };
    // A sun shines along its aim, so N·L is −(normal · aim).
    let lights = vec![
        sun(normal),
        sun((along + normal * 1.0e-4).normalize()),
        sun((along - normal * 1.0e-4).normalize()),
    ];

    let run = cull_bake_matches_unculled(cull_quads, &lights, "chart_cull_sun");

    for chart in 0..WINDOW_QUADS {
        assert!(run.dropped(0, chart), "N·L = −1: {:?}", run.baked);
        assert!(run.dropped(1, chart), "N·L just below 0: {:?}", run.baked);
        assert!(run.kept(2, chart), "N·L just above 0: {:?}", run.baked);
    }
    assert_eq!(run.lit_texels[..2], [0, 0]);
    assert!(run.lit_texels[2] > 0, "the grazing sun lights the quads");
}

// `light_may_reach` compares the padded texel bounds with `<=`: a light whose
// range reaches them exactly keeps the chart in range, one ulp short it does
// not. Neither range reaches a texel, so the coverage cull drops the pair the
// range test keeps.
#[test]
fn chart_cull_drops_a_chart_the_light_reaches_only_through_its_padded_bounds() {
    let charts = fixture_charts(cull_quads);
    let (min, max) = chart_texel_bounds(&charts[0]).expect("fixture chart has texels");
    let origin = Vec3::new((min.x + max.x) * 0.5, max.y + 3.0, (min.z + max.z) * 0.5);
    let at_bounds = origin.distance(Vec3::new(origin.x, max.y, origin.z));
    let one_ulp_short = f32::from_bits(at_bounds.to_bits() - 1);
    for (label, range, in_range) in [("at", at_bounds, true), ("beyond", one_ulp_short, false)] {
        let mut light = point_light(
            DVec3::new(
                f64::from(origin.x),
                f64::from(origin.y),
                f64::from(origin.z),
            ),
            [1.0, 0.6, 0.3],
        );
        light.falloff_model = FalloffModel::InverseSquared;
        light.falloff_range = range;

        let run = cull_bake_matches_unculled(
            cull_quads,
            std::slice::from_ref(&light),
            &format!("chart_cull_bounds_range_{label}"),
        );

        let expected = if in_range {
            vec![(0, 0, 0)]
        } else {
            Vec::new()
        };
        assert_eq!(run.reached, expected, "{label}: charts in range");
        assert_eq!(run.baked, Vec::new(), "{label}: baked charts");
        assert_eq!(
            run.lit_texels[0], 0,
            "{label}: padded texels are out of range"
        );
    }
}

// Every quad is in range of a spot 40 m long, but the cone test drops the
// quads its cone points away from. Down keeps only the quad below it; up keeps
// only the quad whose bounding sphere holds the light, and lights nothing.
#[test]
fn chart_cull_drops_charts_a_spot_cone_points_away_from() {
    let spot = |direction: [f32; 3]| {
        let mut light = point_light(DVec3::new(20.0, 6.0, 6.0), [1.0, 0.8, 0.5]);
        light.light_type = LightType::Spot;
        light.falloff_range = 40.0;
        light.cone_direction = Some(direction);
        light.cone_angle_inner = Some(0.1);
        light.cone_angle_outer = Some(0.3);
        light
    };
    // Down lights part of the quad below the spot; up lights nothing.
    let lights = vec![spot([0.0, -1.0, 0.0]), spot([0.0, 1.0, 0.0])];

    let run = cull_bake_matches_unculled(cull_quads, &lights, "chart_cull_spot");

    let every_quad_per_light: Vec<_> = (0..lights.len())
        .flat_map(|light| (0..WINDOW_QUADS).map(move |chart| (light, 0, chart)))
        .collect();
    assert_eq!(run.reached, every_quad_per_light, "every quad is in range");
    assert_eq!(
        run.baked,
        vec![(0, 0, 1), (1, 0, 1)],
        "only the quad under the spot"
    );
    assert!(run.lit_texels[0] > 0, "the downward cone lights a quad");
    assert_eq!(run.lit_texels[1], 0, "the upward cone lights nothing");
}

// A zero or negative falloff_range clamps to a tiny positive range: a light
// away from the surface reaches no chart, and one inside a chart's bounds
// reaches only that chart. Neither lights a texel.
#[test]
fn chart_cull_reaches_only_enclosing_chart_when_falloff_range_is_not_positive() {
    let light_at = |origin: DVec3, range: f32| {
        let mut light = point_light(origin, [1.0, 0.6, 0.3]);
        light.falloff_range = range;
        light
    };
    let above = DVec3::new(6.0, 3.0, 6.0);
    let in_chart_zero = DVec3::new(6.0, 0.0, 6.0);
    let lights = vec![
        light_at(above, 0.0),
        light_at(above, -5.0),
        light_at(in_chart_zero, 0.0),
        light_at(in_chart_zero, -5.0),
    ];

    let run = cull_bake_matches_unculled(cull_quads, &lights, "chart_cull_range_not_positive");

    assert_eq!(
        run.baked,
        vec![(2, 0, 0), (3, 0, 0)],
        "only the lights inside chart 0's bounds bake it"
    );
    assert!(run.lit_texels.iter().all(|&lit| lit == 0), "nothing lights");
}

// Charts on two bake layers: each (layer, light) item culls only its own
// layer's charts, and every cached partition still equals the unculled bake.
#[test]
fn chart_cull_is_byte_identical_when_charts_span_two_bake_layers() {
    let mut first = point_light(DVec3::new(6.0, 3.0, 6.0), [1.0, 0.6, 0.3]);
    first.falloff_range = 6.0;
    let mut second = point_light(DVec3::new(22.0, 3.0, 6.0), [0.3, 0.6, 1.0]);
    second.falloff_range = 6.0;
    let lights = vec![first, second];

    let run = cull_bake_matches_unculled(two_layer_geometry, &lights, "chart_cull_two_layers");

    assert_eq!(run.layer_count, 2, "fixture must exercise two bake layers");
    let reached: Vec<_> = run
        .baked
        .iter()
        .map(|&(light, _, chart)| (light, chart))
        .collect();
    assert_eq!(reached, vec![(0, 0), (1, 1)], "each light reaches its quad");
    assert_ne!(
        run.baked[0].1, run.baked[1].1,
        "the reached charts sit on different bake layers"
    );
    assert!(
        run.lit_texels.iter().all(|&lit| lit > 0),
        "each light lights"
    );
}

// At one permit, a held partition put (or get) holds no permit: another
// light's chart work admits and runs before the I/O is released.
#[test]
fn lightmap_window_cache_io_holds_no_permit() {
    let lights = window_lights(3);
    let baseline = unthrottled(&lights);
    let mut edited = lights.clone();
    edited[1].intensity = 0.5;
    let edited_baseline = unthrottled(&edited);

    for held_get in [false, true] {
        let dir = fresh_cache_dir("window_io");
        let cache = StageCache::new(&dir).expect("window io cache");
        if held_get {
            // Seed every partition, then edit light 1 so only it misses.
            bake_window(
                &lights,
                Some(&cache),
                &sized(1),
                Arc::new(Governor::new(4, false)),
                &StageProgress::indeterminate(),
            );
        }
        let bake_lights = if held_get { &edited } else { &lights };
        let expected = if held_get {
            &edited_baseline
        } else {
            &baseline
        };

        let governor = Arc::new(Governor::new(1, false));
        let holding = Arc::new(Gate::default());
        let release = Arc::new(Gate::default());
        let max_active = Arc::new(AtomicU64::new(0));
        let admitted_while_held = Arc::new(AtomicU64::new(0));
        let hook_governor = Arc::downgrade(&governor);
        let hook_max = Arc::clone(&max_active);
        let hook_holding = Arc::clone(&holding);
        let hook_admitted = Arc::clone(&admitted_while_held);
        let hook_release = Arc::clone(&release);
        governor.set_enter_hook(Arc::new(move || {
            let governor = hook_governor.upgrade().expect("governor outlives the bake");
            hook_max.fetch_max(governor.active() as u64, Ordering::SeqCst);
            if *hook_holding.open.lock().unwrap() && !*hook_release.open.lock().unwrap() {
                hook_admitted.fetch_add(1, Ordering::SeqCst);
            }
        }));

        let mut window = sized(2);
        let io_holding = Arc::clone(&holding);
        let io_release = Arc::clone(&release);
        let hold = Arc::new(move |light: usize, _layer: u32| {
            if light == 0 {
                io_holding.open();
                assert!(io_release.wait(), "held cache I/O was never released");
            }
        });
        if held_get {
            window.hooks.before_get = Some(hold);
        } else {
            window.hooks.before_put = Some(hold);
        }
        // Light 1's chart work waits, outside any permit, until light 0's
        // I/O is held, so it is necessarily ready during the hold.
        let charts_wait = Arc::clone(&holding);
        window.hooks.before_chart = Some(Arc::new(move |light, _layer, _chart| {
            if light != 0 {
                assert!(charts_wait.wait(), "light 0's cache I/O never started");
            }
        }));

        let (done_tx, done_rx) = mpsc::channel();
        thread::scope(|scope| {
            let bake_governor = Arc::clone(&governor);
            let window = &window;
            let cache = &cache;
            scope.spawn(move || {
                done_tx
                    .send(bake_window(
                        bake_lights,
                        Some(cache),
                        window,
                        bake_governor,
                        &StageProgress::indeterminate(),
                    ))
                    .unwrap();
            });

            assert!(holding.wait(), "light 0's cache I/O never started");
            let deadline = std::time::Instant::now() + TIMEOUT;
            while admitted_while_held.load(Ordering::SeqCst) == 0
                && std::time::Instant::now() < deadline
            {
                thread::yield_now();
            }
            let admitted = admitted_while_held.load(Ordering::SeqCst);
            release.open();
            assert!(
                admitted > 0,
                "held_get {held_get}: no chart ray work admitted while light 0's I/O was held"
            );
            let bytes = done_rx.recv_timeout(TIMEOUT).expect("io-held bake stalled");
            assert_eq!(&bytes, expected, "held_get {held_get}");
        });
        assert_eq!(
            max_active.load(Ordering::SeqCst),
            1,
            "one chart item at a time"
        );
        drop(cache);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

// At one permit, a chart released while the consumer is inside its permit is
// not admitted until the consumer returns, so fold and layer close never run
// beside chart ray work. Light 1's first chart waits, outside any permit, until
// the consumer starts item 0, so a chart necessarily reaches `enter()` during
// the hold. Were the consumer's `enter()` removed, the consumer would hold no
// permit: that chart (and any light-1 chart already parked in `enter()`) would
// admit at once, the enter hook would count it, and the zero-admissions
// assertion would fail.
#[test]
fn lightmap_window_consumer_permit_keeps_chart_work_out_of_fold_at_one_permit() {
    let lights = window_lights(3);
    let baseline = unthrottled(&lights);

    let governor = Arc::new(Governor::new(1, false));
    let consuming = Arc::new(Gate::default());
    let consume_released = Arc::new(Gate::default());
    let chart_entering = Arc::new(Gate::default());
    let admitted_during_consume = Arc::new(AtomicU64::new(0));
    let hook_consuming = Arc::clone(&consuming);
    let hook_released = Arc::clone(&consume_released);
    let hook_admitted = Arc::clone(&admitted_during_consume);
    governor.set_enter_hook(Arc::new(move || {
        // The consumer's own entry returns before it opens `consuming`, so only
        // chart entries count.
        if hook_consuming.is_open() && !hook_released.is_open() {
            hook_admitted.fetch_add(1, Ordering::SeqCst);
        }
    }));

    let mut window = sized(2);
    let held = Arc::new(Mutex::new(false));
    let chart_consuming = Arc::clone(&consuming);
    let chart_signal = Arc::clone(&chart_entering);
    window.hooks.before_chart = Some(Arc::new(move |light, _layer, _chart| {
        if light == 0 {
            return;
        }
        // Holding one chart blocks one worker, so light 0 still bakes; item 1
        // cannot finish before the consumer starts item 0.
        let mut held = held.lock().unwrap();
        if !*held {
            *held = true;
            drop(held);
            assert!(chart_consuming.wait(), "the consumer never started item 0");
        }
        // This chart now calls `enter()` while the consumer holds item 0.
        if chart_consuming.is_open() {
            chart_signal.open();
        }
    }));
    let consume_consuming = Arc::clone(&consuming);
    let consume_entering = Arc::clone(&chart_entering);
    let consume_release = Arc::clone(&consume_released);
    window.hooks.in_consume = Some(Arc::new(move |item| {
        if item != 0 {
            return;
        }
        consume_consuming.open();
        assert!(
            consume_entering.wait(),
            "no chart reached its permit while the consumer held one"
        );
        // Room for that chart to be admitted, were the consumer unpermitted.
        thread::sleep(QUIET);
        consume_release.open();
    }));

    let bytes = bake_window(
        &lights,
        None,
        &window,
        Arc::clone(&governor),
        &StageProgress::indeterminate(),
    );

    assert!(consume_released.is_open(), "the consumer never held item 0");
    assert_eq!(
        admitted_during_consume.load(Ordering::SeqCst),
        0,
        "chart ray work was admitted while the consumer held its permit"
    );
    assert_eq!(bytes, baseline, "consumer-held bytes");
}

/// Releases a pause when dropped, including while a failed assertion unwinds.
pub(super) struct UnpauseOnDrop<'a>(pub(super) &'a Governor);

impl Drop for UnpauseOnDrop<'_> {
    fn drop(&mut self) {
        self.0.set_paused(false);
    }
}

// A paused warm bake whose partitions all hit the cache advances no progress
// while paused, and completes after resume. The pause lands inside the last
// partition-key admission; the bake then looks up the section memo (a miss:
// the seed used the other irradiance encoding, which keys no partition) and
// starts the window. Were `start`'s checkpoint after `source.load`, the
// admitted items would load their hits and advance progress by their chart
// counts while paused, failing the zero-progress and zero-read assertions.
#[test]
fn lightmap_window_paused_warm_hits_advance_no_progress_until_resume() {
    let lights = window_lights(3);
    let baseline = unthrottled(&lights);
    let dir = fresh_cache_dir("window_paused_hits");
    let cache = StageCache::new(&dir).expect("paused hits cache");
    bake_window_with_irradiance(
        &lights,
        Some(&cache),
        &sized(2),
        Arc::new(Governor::new(4, false)),
        &StageProgress::indeterminate(),
        true,
    );
    cache.clear_test_accesses();

    let governor = Arc::new(Governor::new(4, false));
    let progress = StageProgress::indeterminate();
    // Partition keys hash as one governed item per light: the governor's first
    // admissions in this stage.
    let key_items = lights.len() as u64;
    let admissions = Arc::new(AtomicU64::new(0));
    let hook_governor = Arc::downgrade(&governor);
    let hook_admissions = Arc::clone(&admissions);
    governor.set_enter_hook(Arc::new(move || {
        if hook_admissions.fetch_add(1, Ordering::SeqCst) + 1 == key_items {
            hook_governor
                .upgrade()
                .expect("governor outlives the bake")
                .set_paused(true);
        }
    }));
    let gets = Arc::new(AtomicU64::new(0));
    let mut window = sized(2);
    let hook_gets = Arc::clone(&gets);
    window.hooks.before_get = Some(Arc::new(move |_light, _layer| {
        hook_gets.fetch_add(1, Ordering::SeqCst);
    }));

    let (done_tx, done_rx) = mpsc::channel();
    thread::scope(|scope| {
        // A failed assertion below must not hang the run: the scope joins the
        // bake thread before re-raising, and a paused bake never finishes.
        let _unpause = UnpauseOnDrop(&governor);
        let bake_governor = Arc::clone(&governor);
        let bake_progress = progress.clone();
        let (lights, window, cache) = (&lights, &window, &cache);
        scope.spawn(move || {
            done_tx
                .send(bake_window(
                    lights,
                    Some(cache),
                    window,
                    bake_governor,
                    &bake_progress,
                ))
                .unwrap();
        });

        // The section memo lookup follows key hashing, so reaching it proves
        // the pause parked nothing before the window.
        let deadline = std::time::Instant::now() + TIMEOUT;
        while cache.test_access("lightmap_section").read_attempts == 0
            && std::time::Instant::now() < deadline
        {
            thread::yield_now();
        }
        // Read everything while paused, then resume before asserting: a
        // failed assertion while paused would leave the bake parked and the
        // scope joining it forever.
        let section_reads = cache.test_access("lightmap_section").read_attempts;
        let still_paused = governor.is_paused();
        let while_paused = done_rx.recv_timeout(QUIET);
        let paused_progress = progress.completed();
        let paused_gets = gets.load(Ordering::SeqCst);
        governor.set_paused(false);
        assert_eq!(section_reads, 1, "the bake never reached the section memo");
        assert!(still_paused, "the pause lands before the window");
        assert!(
            matches!(while_paused, Err(mpsc::RecvTimeoutError::Timeout)),
            "a paused bake finished"
        );
        assert_eq!(paused_progress, 0, "paused cache hits advanced progress");
        assert_eq!(paused_gets, 0, "a paused window read a partition");

        let bytes = done_rx.recv_timeout(TIMEOUT).expect("resumed bake stalled");
        assert_eq!(bytes, baseline, "resumed bytes");
    });
    assert_eq!(
        Some(progress.completed()),
        progress.total(),
        "progress completes after resume"
    );
    let layers = cache.test_access("lightmap_layer");
    assert_eq!(layers.read_hits, lights.len(), "every partition hits");
    assert_eq!(layers.writes, 0, "no partition re-bakes");
    drop(cache);
    let _ = std::fs::remove_dir_all(&dir);
}

// A no-edit rebuild hits both section memos and reads no partition, yet its
// use record keeps every partition the memos summarize. The next build's
// prune, under a budget smaller than the set, spares them, so a one-light edit
// re-bakes only that light.
#[test]
fn memo_hit_rebuild_then_light_edit_rebakes_one_light() {
    // Lights 0 and 1 are shadow-selected; light 2 is unselected and kept only
    // by the memos' marks (the shadowmask memo marks every eligible light, not
    // just selected ones), and light 3 is the one edited.
    let lights = window_lights(4);
    let root = fresh_cache_dir("memo_record");
    let input = root.join("fixture.map");
    let cache_dir = root.join("cache");
    let args = crate::parse_args_from(
        [
            input.to_string_lossy().into_owned(),
            "--verbose".to_owned(),
            "--soft-shadow-samples".to_owned(),
            "4".to_owned(),
            "--cache-dir".to_owned(),
            cache_dir.to_string_lossy().into_owned(),
            "--cache-max-size".to_owned(),
            "1".to_owned(),
        ]
        .into_iter(),
    )
    .expect("memo record arguments");
    let build = |lights: &[MapLight]| {
        let cache = crate::construct_stage_cache(&args).expect("cache enabled");
        bake_window(
            lights,
            Some(&cache),
            &sized(2),
            Arc::new(Governor::new(4, false)),
            &StageProgress::indeterminate(),
        );
        let section_hit = cache.test_access("lightmap_section").read_hits == 1;
        let shadowmask_hit = cache.test_access("shadowmask_atlas").read_hits == 1;
        let layers = cache.test_access("lightmap_layer");
        cache.finish_successful_build(1);
        (section_hit, shadowmask_hit, layers)
    };

    let (_, _, first) = build(&lights);
    assert_eq!(first.writes, lights.len());

    let (section_hit, shadowmask_hit, rebuild) = build(&lights);
    assert!(section_hit && shadowmask_hit, "both memos must hit");
    assert_eq!(rebuild.read_attempts, 0, "memo hits read no partition");

    // Move the edited light as well as dimming it: the lightmap layout never
    // reads a light, so its fingerprint, and every other layer's key, holds.
    let mut edited = lights.clone();
    edited[3].intensity = 0.5;
    edited[3].origin += DVec3::new(0.5, -0.25, 0.75);
    let layout_fingerprint = |lights: &[MapLight]| {
        let mut geometry = quads_in_one_cell(WINDOW_QUADS);
        let static_lights = StaticBakedLights::from_lights(lights);
        let prepared = lightmap_bake::prepare_atlas(
            &mut geometry,
            &static_lights,
            config(false).lightmap_density,
            &[],
        )
        .expect("window fixture atlas");
        crate::lightmap_layer::atlas_layout_fingerprint(&crate::lightmap_layer::SharedAtlas {
            charts: &prepared.charts,
            placements: &prepared.placements,
            atlas_width: prepared.atlas_width,
            atlas_height: prepared.atlas_height,
            layout: &prepared.layout,
        })
    };
    assert_eq!(
        layout_fingerprint(&lights),
        layout_fingerprint(&edited),
        "moving a light leaves the atlas layout fingerprint unchanged"
    );
    let (section_hit, _, after_edit) = build(&edited);
    assert!(!section_hit, "the edit must miss the lightmap memo");
    assert_eq!(
        after_edit.read_hits,
        lights.len() - 1,
        "unedited lights hit"
    );
    assert_eq!(
        after_edit.read_attempts - after_edit.read_hits,
        1,
        "only the edited light re-bakes"
    );
    let _ = std::fs::remove_dir_all(&root);
}
