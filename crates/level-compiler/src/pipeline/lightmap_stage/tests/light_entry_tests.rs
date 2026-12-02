//! A light's warm-build bookkeeping through the fused stage: its directory files only once
//! every partition it lists is written, an embedded-emitter flip names the light baked whole
//! with the brushes behind it, and a re-framed chart names its brush. Every warm build equals
//! its cold build.
//! See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use std::sync::atomic::AtomicUsize;

use super::warm_diff_tests::{
    FAR_LARGE, Quad, crate_at, floor, geometry_of, layer_light, layer_move_scene, open_floor,
    two_room_lights, two_rooms,
};
use super::*;
use crate::cache::EntryIdentity;
use crate::geometry::StableFaceId;
use crate::lightmap_layer::LightDirectory;
use crate::map_data::MapLightmapScaleRegion;
use crate::pipeline::stage_costs::{CostNames, lightmap_cost};
use crate::reporter::{BakedWhole, BakedWholeReason};

/// One fused bake's outputs, its warm-build accounting and the geometry it
/// traced.
struct Run {
    lightmap: Vec<u8>,
    shadowmask: Vec<u8>,
    locality: LightmapLocality,
    geometry: GeometryResult,
}

impl Run {
    fn assert_equals(&self, cold: &Run, case: &str) {
        assert!(
            self.lightmap == cold.lightmap,
            "{case}: the warm lightmap differs from the cold build"
        );
        assert!(
            self.shadowmask == cold.shadowmask,
            "{case}: the warm ShadowmaskAtlas differs from the cold build"
        );
    }

    fn light(&self, source: usize) -> LightLocality {
        *self
            .locality
            .lights
            .iter()
            .find(|light| light.source_index == source)
            .expect("the light bakes")
    }
}

/// The fused stage over `quads` and `lights`, charted under `regions`,
/// through `cache` when given, with `window`'s test hooks.
fn run(
    quads: &[Quad],
    lights: &[MapLight],
    cache: Option<&StageCache>,
    regions: &[MapLightmapScaleRegion],
    window: &PartitionWindow,
) -> Run {
    let mut geometry = geometry_of(quads);
    let (bvh, primitives, _) = build_bvh(&geometry).expect("fixture BVH must build");
    let static_lights = StaticBakedLights::from_lights(lights);
    let alpha_lights = AlphaLightsNs::from_lights(lights);
    let config = config(false);
    let prepared = lightmap_bake::prepare_atlas(
        &mut geometry,
        &static_lights,
        config.lightmap_density,
        regions,
    )
    .expect("fixture atlas must prepare");
    let selection = EntityShadowLightsSection {
        light_indices: (0..lights.len() as u32).collect(),
    };
    let output = bake_fused_windowed(
        &test_args(),
        cache,
        &BakeControl::unrestricted(),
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
    .expect("fused fixture bake must succeed");
    Run {
        lightmap: output.lightmap.section.to_bytes(),
        shadowmask: output.shadowmask.map(|s| s.to_bytes()).unwrap_or_default(),
        locality: output.locality,
        geometry,
    }
}

/// The identity `light`'s directory files under in these bakes.
fn directory_identity_of(light: &MapLight) -> EntryIdentity {
    let identity = crate::lightmap_layer::light_identities(std::iter::once(light))[0];
    crate::lightmap_layer::directory_identity(
        &identity,
        test_args().soft_shadow_samples,
        config(false).penumbra_floor,
        crate::ray_traversal::TRACER_EPOCH,
    )
}

/// Each face of `traced` by the quad of `quads` it came from, as the cost
/// lines' brushes: quad `i` is brush `i`.
fn face_brushes(quads: &[Quad], traced: &GeometryResult) -> Vec<Option<u32>> {
    let ids: Vec<StableFaceId> = geometry_of(quads).face_ids;
    (0..traced.face_index_ranges.len())
        .map(|face| {
            ids.iter()
                .position(|&id| id == traced.face_id(face))
                .map(|quad| quad as u32)
        })
        .collect()
}

// A build stopped after one of a light's partitions is written files no
// directory, so the light's nearest baseline stays the last complete
// build's. The next build hits the partition the stopped build wrote, diffs
// its miss against that complete directory, copying what the edit leaves,
// and equals cold.
#[test]
fn a_build_stopped_mid_light_leaves_the_last_complete_directory_nearest() {
    let light = layer_light();
    let lights = vec![light.clone()];
    let base = layer_move_scene(FAR_LARGE);
    // A small plate above the light, facing away from it: inside its reach,
    // so every partition re-keys, and on no texel's segment.
    let mut edited = base.clone();
    edited.push(floor(35.45, 2.45, 0.1, 0.1, 5.5, 0));
    let dir = fresh_cache_dir("light_entry_stopped");
    // The plate is a sparse change; pin the diff this test proves.
    let cache = StageCache::new(&dir)
        .expect("create stopped build cache")
        .with_dense_change_threshold(1.0);
    let no_hooks = PartitionWindow::default();
    run(&base, &lights, Some(&cache), &[], &no_hooks);
    assert!(
        cache.test_access("lightmap_layer").writes >= 2,
        "the light keeps partitions on two layers"
    );
    let identity = directory_identity_of(&light);
    let nearest = || {
        cache
            .find_baseline(&identity, |bytes| LightDirectory::decode(&bytes))
            .expect("a directory serves")
            .digest
    };
    let complete = nearest();

    let puts = Arc::new(AtomicUsize::new(0));
    let mut stopping = PartitionWindow::default();
    let counted = Arc::clone(&puts);
    stopping.hooks.before_put = Some(Arc::new(move |_light, _layer| {
        if counted.fetch_add(1, Ordering::SeqCst) == 1 {
            panic!("the build stops after the light's first partition is written");
        }
    }));
    let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run(&edited, &lights, Some(&cache), &[], &stopping)
    }));
    assert!(stopped.is_err(), "the hook stops the build");
    // The first put wrote its partition; the second stopped the build.
    assert!(puts.load(Ordering::SeqCst) >= 2, "a partition was written");
    assert_eq!(nearest(), complete, "the stopped build filed no directory");

    cache.clear_test_accesses();
    let warm = run(&edited, &lights, Some(&cache), &[], &no_hooks);
    warm.assert_equals(&run(&edited, &lights, None, &[], &no_hooks), "after a stop");
    let report = warm.light(0);
    assert!(report.diffed, "{report:?}");
    assert!(
        report.hits >= 1,
        "the stopped build's partition hits: {report:?}"
    );
    assert!(
        report.copied > 0,
        "the miss copies from the complete directory: {report:?}"
    );
    assert_ne!(nearest(), complete, "the finished build files its own");
    drop(cache);
    let _ = std::fs::remove_dir_all(&dir);
}

// An embedded-emitter flip bakes the light whole. The cost lines name it
// baked whole for the flip, never as a changed light, and name the brushes
// whose geometry flipped it. Warm equals cold.
#[test]
fn an_embedded_emitter_flip_names_the_light_baked_whole_and_its_brushes() {
    let (floor_quads, light) = open_floor();
    let lights = vec![light];
    // The flip fixture of `warm_diff_tests`: two plates 2 cm either side of
    // the light's centre, each front facing it.
    let mut embedded = floor_quads.clone();
    let mut plate = floor(2.0, 2.0, 2.0, 2.0, 2.98, 0);
    plate.corners.swap(1, 3);
    embedded.push(plate);
    let mut lid = floor(2.0, 2.0, 2.0, 2.0, 3.02, 0);
    lid.normal = [0.0, -1.0, 0.0];
    embedded.push(lid);

    let dir = fresh_cache_dir("light_entry_flip");
    let cache = StageCache::new(&dir).expect("create flip cache");
    let window = PartitionWindow::default();
    run(&floor_quads, &lights, Some(&cache), &[], &window);
    let warm = run(&embedded, &lights, Some(&cache), &[], &window);
    warm.assert_equals(&run(&embedded, &lights, None, &[], &window), "flip");
    let report = warm.light(0);
    assert!(
        report.embedded_flip && !report.diffed && report.dense.is_none(),
        "{report:?}"
    );
    assert!(report.retraced > 0, "{report:?}");
    assert!(
        !warm.locality.changed_faces.is_empty(),
        "the plates are the changed set"
    );

    let brushes = face_brushes(&embedded, &warm.geometry);
    let brush_labels = ["floor".to_owned(), "plate".to_owned(), "lid".to_owned()];
    let light_labels = ["the light".to_owned()];
    let cost = lightmap_cost(
        &warm.locality,
        &CostNames {
            geometry: &warm.geometry,
            face_brushes: &brushes,
            brush_labels: &brush_labels,
            light_labels: &light_labels,
            edits: None,
        },
    )
    .expect("the light found its baseline");
    assert!(cost.lights.is_empty(), "not a changed light: {cost:?}");
    assert_eq!(
        cost.baked_whole,
        [BakedWhole {
            name: "the light".to_owned(),
            reason: BakedWholeReason::EmbeddedFlip,
            unit: "lightmap tiles",
            ..BakedWhole::default()
        }]
    );
    assert_eq!(cost.brushes, ["plate", "lid"], "{cost:?}");
    assert_eq!(cost.recut_faces, 0);
    drop(cache);
    let _ = std::fs::remove_dir_all(&dir);
}

// A `_lightmap_scale` region over room A's crate re-frames its chart and
// changes no triangle. Room A's light diffs with an empty changed set,
// re-traces the crate's chart, and the cost lines name the crate's brush,
// with no re-partition and no light. Warm equals cold.
#[test]
fn a_reframed_chart_names_its_brush() {
    let quads = two_rooms(crate_at(2.0), &[]);
    let lights = two_room_lights();
    let region = MapLightmapScaleRegion {
        min: [1.9, 0.9, 1.9],
        max: [3.1, 1.1, 3.1],
        planes: Vec::new(),
        scale: 2.0,
    };
    let regions = std::slice::from_ref(&region);
    let dir = fresh_cache_dir("light_entry_reframe");
    let cache = StageCache::new(&dir).expect("create reframe cache");
    let window = PartitionWindow::default();
    run(&quads, &lights, Some(&cache), &[], &window);
    let warm = run(&quads, &lights, Some(&cache), regions, &window);
    warm.assert_equals(&run(&quads, &lights, None, regions, &window), "reframe");

    let near = warm.light(0);
    assert!(
        near.diffed && near.changed_triangles == 0 && near.retraced > 0,
        "{near:?}"
    );
    let crate_id = geometry_of(&quads).face_ids[1];
    assert_eq!(warm.locality.reframed_faces, [crate_id]);
    assert!(warm.locality.changed_faces.is_empty());

    let brushes = face_brushes(&quads, &warm.geometry);
    let brush_labels = [
        "room A floor".to_owned(),
        "crate".to_owned(),
        "room B floor".to_owned(),
    ];
    let light_labels = ["room A light".to_owned(), "room B light".to_owned()];
    let cost = lightmap_cost(
        &warm.locality,
        &CostNames {
            geometry: &warm.geometry,
            face_brushes: &brushes,
            brush_labels: &brush_labels,
            light_labels: &light_labels,
            edits: None,
        },
    )
    .expect("the lights found their baselines");
    assert_eq!(cost.brushes, ["crate"], "{cost:?}");
    assert!(cost.lights.is_empty(), "{cost:?}");
    assert!(cost.baked_whole.is_empty(), "{cost:?}");
    assert_eq!((cost.recut_faces, cost.unnamed_faces), (0, 0), "{cost:?}");
    drop(cache);
    let _ = std::fs::remove_dir_all(&dir);
}
