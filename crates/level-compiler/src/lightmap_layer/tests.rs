// Per-light lightmap layer tests: sparse codec, composite parity, cache keys, and validation.
// See: context/lib/build_pipeline.md §Build Cache

use super::cache_keys::atlas_layout_fingerprint;
use super::*;
use crate::affinity_grid::{AABB_PADDING_METERS, light_aabb};
use crate::bake_control::BakeControl;
use crate::bvh_build::BvhPrimitive;
use crate::bvh_build::build_bvh;
use crate::chart_raster::{chart_interior_dims, chart_texel_world_position};
use crate::geometry::GeometryResult;
use crate::governor::Governor;
use crate::lightmap_bake::{
    BlockLayout, CutParent, bake_monolithic_atlas, bake_monolithic_atlas_controlled, prepare_atlas,
};
use crate::lightmap_bake::{
    CompositedAtlas, light_contribution_and_direction, light_texel_is_covered,
};
use crate::map_data::{FalloffModel, ShadowType};
use crate::map_data::{LightType, MapLight};
use crate::ray_traversal::TRACER_EPOCH;
use crate::reporter::StageProgress;
use crate::texel_footprint::TexelSite;
use crate::texel_footprint::{PENUMBRA_FLOOR_DEFAULT, TexelFrame, TexelSampler};
use crate::texel_step_detector::TEXEL_STEP_THRESHOLD;
use glam::DVec3;
use glam::Vec3;
use postretro_level_format::geometry::{FaceMeta, GeometrySection, Vertex};
use postretro_level_format::texture_names::TextureNamesSection;
use rayon::ThreadPoolBuilder;
use std::sync::Arc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

const AREA_SAMPLES: u32 = 16;
const DENSITY: f32 = 0.25;

/// Two coplanar quads on the floor (Y=0), separate faces so the atlas packs
/// more than one chart and `split_shared_vertices` has work to do.
fn two_quad_geometry() -> GeometryResult {
    let mk = |x: f32, z: f32| {
        let n = [0.0, 1.0, 0.0];
        let t = [1.0, 0.0, 0.0];
        vec![
            Vertex::new([x, 0.0, z], [0.0, 0.0], n, t, true, [0.0, 0.0], 0),
            Vertex::new([x + 1.0, 0.0, z], [1.0, 0.0], n, t, true, [0.0, 0.0], 0),
            Vertex::new(
                [x + 1.0, 0.0, z + 1.0],
                [1.0, 1.0],
                n,
                t,
                true,
                [0.0, 0.0],
                0,
            ),
            Vertex::new([x, 0.0, z + 1.0], [0.0, 1.0], n, t, true, [0.0, 0.0], 0),
        ]
    };
    let mut vertices = mk(0.0, 0.0);
    vertices.extend(mk(3.0, 0.0));
    GeometryResult {
        geometry: GeometrySection {
            vertices,
            indices: vec![0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7],
            faces: vec![
                FaceMeta {
                    leaf_index: 0,
                    texture_index: 0,
                },
                FaceMeta {
                    leaf_index: 0,
                    texture_index: 0,
                },
            ],
        },
        texture_names: TextureNamesSection { names: Vec::new() },
        face_index_ranges: vec![
            crate::geometry::FaceIndexRange {
                index_offset: 0,
                index_count: 6,
            },
            crate::geometry::FaceIndexRange {
                index_offset: 6,
                index_count: 6,
            },
        ],
        face_ids: Vec::new(),
        see_through: Vec::new(),
        sky: Default::default(),
    }
}

fn point_light(origin: [f64; 3], range: f32) -> MapLight {
    MapLight {
        origin: DVec3::new(origin[0], origin[1], origin[2]),
        carrier: String::new(),
        light_type: LightType::Point,
        intensity: 1.0,
        color: [1.0, 1.0, 1.0],
        falloff_model: FalloffModel::Linear,
        falloff_range: range,
        light_size: 0.0,
        angular_diameter: 0.0,
        cone_angle_inner: None,
        cone_angle_outer: None,
        cone_direction: None,
        animation: None,
        bake_only: false,
        is_dynamic: false,
        casts_entity_shadows: false,
        is_animated: false,
        tags: vec![],
        shadow_type: ShadowType::StaticLightMap,
        area: None,
    }
}

fn directional_light() -> MapLight {
    let mut l = point_light([0.0, 5.0, 0.0], 0.0);
    l.light_type = LightType::Directional;
    l.cone_direction = Some([0.0, -1.0, 0.0]);
    l
}

fn bake_layer_for_test(
    light: &MapLight,
    atlas: &SharedAtlas<'_>,
    bvh: &bvh::bvh::Bvh<f32, 3>,
    primitives: &[BvhPrimitive],
    geometry: &GeometryResult,
    area_sample_count: u32,
) -> LightmapLayer {
    let progress = StageProgress::indeterminate();
    let control = BakeControl::new(Arc::new(Governor::new(1, false)), &progress);
    bake_light_layer_controlled(
        light,
        atlas,
        bvh,
        primitives,
        geometry,
        0,
        area_sample_count,
        PENUMBRA_FLOOR_DEFAULT,
        ExactSkips::ON,
        &control,
    )
}

fn expected_chart_texel_order(atlas: &SharedAtlas<'_>) -> Vec<(u32, u32)> {
    let padding = crate::chart_raster::CHART_PADDING_TEXELS as i32;
    let mut order = Vec::new();
    for (face_idx, placement) in atlas.placements.iter().enumerate() {
        let chart = &atlas.charts[face_idx];
        if chart.uv_extent[0] <= 0.0 || chart.uv_extent[1] <= 0.0 {
            continue;
        }
        let (interior_w, interior_h) = chart_interior_dims(chart);
        for ty in 0..interior_h {
            for tx in 0..interior_w {
                let atlas_x = placement.x as i32 + padding + tx;
                let atlas_y = placement.y as i32 + padding + ty;
                order.push((
                    placement.layer,
                    atlas_y as u32 * atlas.atlas_width + atlas_x as u32,
                ));
            }
        }
    }
    order.sort_unstable();
    order
}

#[test]
fn analytic_coverage_matches_baked_coverage_fixture_matrix() {
    let light = point_light([0.5, 1.0, 0.5], 4.0);
    let samples = [
        ("visible", Vec3::new(0.5, 0.0, 0.5), Vec3::Y, true, true),
        (
            "fully occluded",
            Vec3::new(0.5, 0.0, 0.5),
            Vec3::Y,
            false,
            true,
        ),
        (
            "beyond falloff",
            Vec3::new(20.0, 0.0, 20.0),
            Vec3::Y,
            true,
            false,
        ),
        (
            "backfacing",
            Vec3::new(0.5, 0.0, 0.5),
            -Vec3::Y,
            true,
            false,
        ),
    ];

    for (name, world_p, normal, trace_is_clear, expected_coverage) in samples {
        let analytic = light_texel_is_covered(&light, world_p, normal);
        let (_, _, raw_visibility) = crate::lightmap_bake::light_texel_contribution_and_visibility(
            &light,
            world_p,
            normal,
            7,
            AREA_SAMPLES,
            |_, _| trace_is_clear,
        );
        assert_eq!(analytic, raw_visibility.is_some(), "{name}");
        assert_eq!(analytic, expected_coverage, "{name}");
    }

    let contributing_point = Vec3::new(0.5, 0.0, 0.5);
    assert!(light_texel_is_covered(&light, contributing_point, Vec3::Y));
}

#[test]
fn analytic_and_baked_chart_walks_both_skip_non_positive_extent() {
    let geometry = two_quad_geometry();
    let charts = vec![Chart {
        origin: Vec3::ZERO,
        u_axis: Vec3::X,
        v_axis: Vec3::Z,
        uv_min: [0.0, 0.0],
        uv_extent: [0.0, 1.0],
        normal: Vec3::Y,
        width_texels: 5,
        height_texels: 5,
        leaf_index: 0,
        window: None,
    }];
    let placements = vec![ChartPlacement {
        x: 0,
        y: 0,
        layer: 0,
        transposed: false,
    }];
    let shared = SharedAtlas {
        charts: &charts,
        placements: &placements,
        atlas_width: 5,
        atlas_height: 5,
        layout: &BlockLayout::whole_layers(5, 5, &placements, 2),
    };
    let (bvh, primitives, _) = build_bvh(&geometry).unwrap();
    let light = point_light([0.5, 1.0, 0.5], 4.0);
    let baked = bake_light_layer_chart_controlled(
        &light,
        &shared,
        0,
        &bvh,
        &primitives,
        &geometry,
        AREA_SAMPLES,
        PENUMBRA_FLOOR_DEFAULT,
        false,
        ExactSkips::ON,
        &std::sync::OnceLock::new(),
        &BakeControl::unrestricted(),
    );
    let mut analytic = Vec::new();
    visit_light_chart_coverage_controlled(
        &light,
        &shared,
        0,
        &BakeControl::unrestricted(),
        |texel| analytic.push(texel),
    );

    assert!(baked.is_empty());
    assert!(analytic.is_empty());
}

/// The production warm fold reproduces the cold monolith on a synthetic
/// multi-light, multi-atlas-layer layout. Two point lights over different
/// quads plus one directional light exercise sparse + dense partitions,
/// ordered direction accumulation, and the covered-but-dark fallback.
#[test]
fn incremental_layer_fold_matches_monolithic_section_bytes() {
    // One geometry clone per path so each path's prepare_atlas mutates its own
    // copy identically; the BVH is built once from the shared pre-bake state.
    let mut mono_geo = two_quad_geometry();
    let mut layer_geo = two_quad_geometry();

    let lights = vec![
        point_light([0.5, 1.0, 0.5], 5.0),
        point_light([3.5, 1.0, 0.5], 5.0),
        directional_light(),
    ];
    let static_lights = crate::light_namespaces::StaticBakedLights::from_lights(&lights);
    let light_refs: Vec<&MapLight> = static_lights.entries().iter().map(|e| e.light).collect();

    // Monolithic path.
    let mut mono_prepared = prepare_atlas(&mut mono_geo, &static_lights, DENSITY, &[]).unwrap();
    mono_prepared.placements[1].layer = 1;
    mono_prepared.layer_count = 2;
    mono_prepared.layout = BlockLayout::whole_layers(
        mono_prepared.atlas_width,
        mono_prepared.atlas_height,
        &mono_prepared.placements,
        crate::lightmap_bake::DIRECTION_TEXEL_SCALE,
    );
    let (mono_bvh, mono_prims, _) = build_bvh(&mono_geo).unwrap();
    let mono_progress = StageProgress::with_total(mono_prepared.placements.len());
    let mono_control = BakeControl::new(Arc::new(Governor::new(1, false)), &mono_progress);
    let mono_atlas = bake_monolithic_atlas_controlled(
        &mono_bvh,
        &mono_prims,
        &mono_geo,
        &light_refs,
        &mono_prepared.charts,
        &mono_prepared.placements,
        mono_prepared.atlas_width,
        mono_prepared.atlas_height,
        mono_prepared.layer_count,
        AREA_SAMPLES,
        PENUMBRA_FLOOR_DEFAULT,
        &mono_control,
    );
    assert_eq!(mono_progress.completed(), mono_prepared.placements.len());

    // Warm production fold, with the same forced two-plane layout.
    let mut layer_prepared = prepare_atlas(&mut layer_geo, &static_lights, DENSITY, &[]).unwrap();
    layer_prepared.placements[1].layer = 1;
    layer_prepared.layer_count = 2;
    layer_prepared.layout = BlockLayout::whole_layers(
        layer_prepared.atlas_width,
        layer_prepared.atlas_height,
        &layer_prepared.placements,
        crate::lightmap_bake::DIRECTION_TEXEL_SCALE,
    );
    let (layer_bvh, layer_prims, _) = build_bvh(&layer_geo).unwrap();
    let shared = SharedAtlas {
        charts: &layer_prepared.charts,
        placements: &layer_prepared.placements,
        atlas_width: layer_prepared.atlas_width,
        atlas_height: layer_prepared.atlas_height,
        layout: &layer_prepared.layout,
    };
    let warm_section = compose_section(&light_refs, &shared, &layer_bvh, &layer_prims, &layer_geo);
    assert_eq!(
        mono_atlas.encode_section(
            &mono_prepared.layout,
            true,
            postretro_level_format::coded_plane::BlockCodec::Raw
        ),
        warm_section,
        "layer-major incremental warm fold must equal the cold monolith byte-for-byte"
    );
    assert_eq!(
        mono_atlas.encode_section(
            &mono_prepared.layout,
            false,
            postretro_level_format::coded_plane::BlockCodec::Raw
        ),
        compose_section_with_format(
            &light_refs,
            &shared,
            &layer_bvh,
            &layer_prims,
            &layer_geo,
            false,
        ),
        "incremental layer assembly must preserve the cold BC6H bytes too"
    );
}

#[test]
fn layer_bake_preserves_chart_order_and_bytes_across_thread_counts() {
    let mut geo = two_quad_geometry();
    let lights = vec![point_light([0.5, 1.0, 0.5], 5.0)];
    let static_lights = crate::light_namespaces::StaticBakedLights::from_lights(&lights);
    let prepared = prepare_atlas(&mut geo, &static_lights, DENSITY, &[]).unwrap();
    assert!(
        prepared.placements.len() > 1,
        "fixture must have enough charts to exercise ordered parallel collection"
    );
    let (bvh, primitives, _) = build_bvh(&geo).unwrap();
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };

    let single_progress = StageProgress::with_total(prepared.placements.len());
    let single_control = BakeControl::new(Arc::new(Governor::new(1, false)), &single_progress);
    let one_thread = ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .expect("single-worker rayon pool");
    let single_thread_layer = one_thread.install(|| {
        bake_light_layer_controlled(
            &lights[0],
            &shared,
            &bvh,
            &primitives,
            &geo,
            0,
            AREA_SAMPLES,
            PENUMBRA_FLOOR_DEFAULT,
            ExactSkips::ON,
            &single_control,
        )
    });

    let multi_progress = StageProgress::with_total(prepared.placements.len());
    let multi_control = BakeControl::new(Arc::new(Governor::new(2, false)), &multi_progress);
    let multi_thread = ThreadPoolBuilder::new()
        .num_threads(2)
        .build()
        .expect("multi-worker rayon pool");
    let multi_thread_layer = multi_thread.install(|| {
        bake_light_layer_controlled(
            &lights[0],
            &shared,
            &bvh,
            &primitives,
            &geo,
            0,
            AREA_SAMPLES,
            PENUMBRA_FLOOR_DEFAULT,
            ExactSkips::ON,
            &multi_control,
        )
    });

    assert_eq!(
        single_progress.completed(),
        prepared.placements.len(),
        "one progress advance is required for every chart"
    );
    assert_eq!(
        single_progress.total(),
        Some(single_progress.completed()),
        "single-worker bake must advance its published chart total exactly"
    );
    assert_eq!(
        multi_progress.completed(),
        prepared.placements.len(),
        "parallel workers must advance every chart exactly once"
    );
    assert_eq!(
        multi_progress.total(),
        Some(multi_progress.completed()),
        "parallel bake must advance its published chart total exactly"
    );
    assert_eq!(
        single_thread_layer.to_bytes(),
        multi_thread_layer.to_bytes(),
        "layer cache bytes must not depend on Rayon worker count"
    );
    assert_eq!(
        multi_thread_layer
            .texels
            .iter()
            .map(|texel| (multi_thread_layer.target_layer, texel.idx))
            .collect::<Vec<_>>(),
        expected_chart_texel_order(&shared),
        "parallel chart buffers must concatenate in placement order"
    );
}

#[test]
fn layer_bake_degenerate_chart_advances_progress_and_keeps_ordered_empty_slot() {
    let mut geo = two_quad_geometry();
    let lights = vec![point_light([0.5, 1.0, 0.5], 5.0)];
    let static_lights = crate::light_namespaces::StaticBakedLights::from_lights(&lights);
    let mut prepared = prepare_atlas(&mut geo, &static_lights, DENSITY, &[]).unwrap();
    assert!(
        prepared.placements.len() > 1,
        "fixture must have a non-degenerate chart after the forced skip"
    );
    prepared.charts[0].uv_extent[0] = 0.0;
    let (bvh, primitives, _) = build_bvh(&geo).unwrap();
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };
    let progress = StageProgress::with_total(prepared.placements.len());
    let control = BakeControl::new(Arc::new(Governor::new(2, false)), &progress);
    let pool = ThreadPoolBuilder::new()
        .num_threads(2)
        .build()
        .expect("multi-worker rayon pool");
    let layer = pool.install(|| {
        bake_light_layer_controlled(
            &lights[0],
            &shared,
            &bvh,
            &primitives,
            &geo,
            0,
            AREA_SAMPLES,
            PENUMBRA_FLOOR_DEFAULT,
            ExactSkips::ON,
            &control,
        )
    });

    assert_eq!(progress.completed(), prepared.placements.len());
    assert_eq!(
        progress.total(),
        Some(progress.completed()),
        "the degenerate chart must still complete the published chart total"
    );
    assert_eq!(
        layer
            .texels
            .iter()
            .map(|texel| (layer.target_layer, texel.idx))
            .collect::<Vec<_>>(),
        expected_chart_texel_order(&shared),
        "the degenerate chart must contribute an empty ordered buffer"
    );
}

#[test]
fn layer_bake_paused_before_permit_release_starts_no_chart() {
    let mut geo = two_quad_geometry();
    let lights = vec![point_light([0.5, 1.0, 0.5], 5.0)];
    let static_lights = crate::light_namespaces::StaticBakedLights::from_lights(&lights);
    let prepared = prepare_atlas(&mut geo, &static_lights, DENSITY, &[]).unwrap();
    let (bvh, primitives, _) = build_bvh(&geo).unwrap();
    let chart_count = prepared.placements.len();
    let expected_texel_count = expected_chart_texel_order(&SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    })
    .len();
    let governor = Arc::new(Governor::new(1, false));
    let held_permit = governor.enter();
    let progress = StageProgress::with_total(chart_count);
    let control = BakeControl::new(Arc::clone(&governor), &progress);
    let (started_tx, started_rx) = mpsc::channel();
    let (finished_tx, finished_rx) = mpsc::channel();

    let worker = thread::spawn(move || {
        let shared = SharedAtlas {
            charts: &prepared.charts,
            placements: &prepared.placements,
            atlas_width: prepared.atlas_width,
            atlas_height: prepared.atlas_height,
            layout: &prepared.layout,
        };
        started_tx.send(()).expect("test coordinator is waiting");
        let layer = ThreadPoolBuilder::new()
            .num_threads(2)
            .build()
            .expect("multi-worker rayon pool")
            .install(|| {
                bake_light_layer_controlled(
                    &lights[0],
                    &shared,
                    &bvh,
                    &primitives,
                    &geo,
                    0,
                    AREA_SAMPLES,
                    PENUMBRA_FLOOR_DEFAULT,
                    ExactSkips::ON,
                    &control,
                )
            });
        finished_tx
            .send(layer)
            .expect("test coordinator is waiting");
    });

    started_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("bake worker did not start");
    // The held permit prevents an in-flight chart. Pausing before releasing
    // it makes every pending `enter` observe the pause, without a timing
    // window in which a new chart could begin.
    governor.set_paused(true);
    drop(held_permit);
    assert_eq!(
        progress.completed(),
        0,
        "no chart may advance after pause and before admission resumes"
    );

    governor.set_paused(false);
    let layer = finished_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("bake did not resume after unpausing");
    worker.join().expect("bake worker must not panic");
    assert_eq!(progress.completed(), chart_count);
    assert_eq!(
        progress.total(),
        Some(progress.completed()),
        "the resumed layer bake must advance its published chart total exactly"
    );
    assert_eq!(
        layer.texels.len(),
        expected_texel_count,
        "every placement must bake once after resume"
    );
}

#[test]
fn layer_roundtrips_through_codec() {
    let mut geo = two_quad_geometry();
    let lights = vec![point_light([0.5, 1.0, 0.5], 5.0)];
    let static_lights = crate::light_namespaces::StaticBakedLights::from_lights(&lights);
    let prepared = prepare_atlas(&mut geo, &static_lights, DENSITY, &[]).unwrap();
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };
    let layer = bake_layer_for_test(&lights[0], &shared, &bvh, &prims, &geo, AREA_SAMPLES);

    let bytes = layer.to_bytes();
    assert_eq!(
        bytes.len(),
        LAYER_HEADER_BYTES + layer.texels.len() * 8,
        "sparse cache payload must use one 8-byte record per reached texel"
    );
    let decoded = LightmapLayer::from_bytes(&bytes).expect("round-trip decode");
    assert_eq!(layer, decoded, "layer codec must round-trip exactly");
}

#[test]
fn sparse_codec_preserves_zero_and_nan_visibility_bits() {
    let nan = f32::from_bits(0x7fc0_1234);
    let layer = LightmapLayer {
        atlas_width: 8,
        atlas_height: 8,
        layer_count: 2,
        target_layer: 1,
        texels: vec![
            LayerTexel {
                idx: 7,
                raw_visibility: 0.0,
            },
            LayerTexel {
                idx: 19,
                raw_visibility: nan,
            },
        ],
    };
    let bytes = layer.to_bytes();
    assert_eq!(bytes.len(), 20 + 2 * 8);
    let decoded = LightmapLayer::from_bytes(&bytes).unwrap();
    assert_eq!(decoded.target_layer, 1);
    assert_eq!(decoded.texels[0].raw_visibility.to_bits(), 0.0f32.to_bits());
    assert_eq!(decoded.texels[1].raw_visibility.to_bits(), nan.to_bits());
}

/// A floor texel at `world_p` on a unit-pitch frame, for the single-texel
/// sparse-writer tests, whose mock traces stand for every footprint ray.
fn floor_site(world_p: Vec3) -> TexelSite {
    TexelSite {
        world_p,
        normal: Vec3::Y,
        seed: 0,
        frame: TexelFrame::new(Vec3::X, Vec3::Z),
        may_clip: true,
    }
}

/// The chart walk's record step ([`bake_sparse_layer_texel`]) at a
/// [`floor_site`], with every shadow and clip trace returning `clear` and
/// every lead-in clear.
fn mock_traced_record(
    idx: u32,
    light: &MapLight,
    world_p: Vec3,
    clear: bool,
) -> Option<LayerTexel> {
    let site = floor_site(world_p);
    let sampler = TexelSampler::new(light, 1, PENUMBRA_FLOOR_DEFAULT, false);
    bake_sparse_layer_texel(idx, light, &site, || {
        sampler.visibility(light, &site, |_, _| clear, |_, _| clear, |_, _| true)
    })
}

#[test]
fn sparse_presence_and_reconstruction_preserve_dense_edge_semantics() {
    let light = point_light([0.5, 1.0, 0.5], 5.0);
    let world_p = Vec3::new(0.5, 0.0, 0.5);

    let unreached = mock_traced_record(3, &light, Vec3::new(20.0, 0.0, 20.0), true);
    assert!(
        unreached.is_none(),
        "an unreached texel must have no record"
    );

    let occluded = mock_traced_record(3, &light, world_p, false)
        .expect("analytic coverage survives full occlusion");
    assert_eq!(occluded.raw_visibility.to_bits(), 0.0f32.to_bits());
    let (irradiance, weighted_dir) =
        reconstruct_light_texel(&light, world_p, Vec3::Y, occluded.raw_visibility);
    assert!(irradiance.to_array().iter().all(|v| v.to_bits() == 0));
    assert!(weighted_dir.to_array().iter().all(|v| v.to_bits() == 0));

    let nan = f32::from_bits(0x7fc0_1234);
    let (contribution, to_light) = light_contribution_and_direction(&light, world_p, Vec3::Y);
    let expected_irradiance = contribution * nan;
    let expected_direction = to_light * ((contribution.x + contribution.y + contribution.z) * nan);
    let (actual_irradiance, actual_direction) =
        reconstruct_light_texel(&light, world_p, Vec3::Y, nan);
    assert_eq!(
        actual_irradiance.to_array().map(f32::to_bits),
        expected_irradiance.to_array().map(f32::to_bits)
    );
    assert_eq!(
        actual_direction.to_array().map(f32::to_bits),
        expected_direction.to_array().map(f32::to_bits)
    );
}

#[test]
fn sparse_skip_preserves_dense_signed_zero_fold_bits() {
    let light = directional_light();
    let (_, term) = reconstruct_light_texel(&light, Vec3::ZERO, Vec3::Y, 1.0);
    assert_eq!(term.x.to_bits(), (-0.0f32).to_bits());
    let sparse = Vec3::ZERO + term;
    let dense = Vec3::ZERO + term + Vec3::ZERO;
    assert_eq!(
        sparse.to_array().map(f32::to_bits),
        dense.to_array().map(f32::to_bits),
        "omitting a later unreached +0 term must preserve dense fold bits"
    );
}

#[test]
fn sparse_writer_uses_adjacent_values_around_coverage_epsilon() {
    let mut light = directional_light();
    let threshold = (crate::lightmap_bake::LIGHT_TEXEL_CONTRIBUTION_EPSILON_SQUARED / 3.0).sqrt();
    let mut below = threshold;
    while crate::lightmap_bake::contribution_covers_shadowmask(3.0 * below * below) {
        below = f32::from_bits(below.to_bits() - 1);
    }
    let above = f32::from_bits(below.to_bits() + 1);
    assert!(!crate::lightmap_bake::contribution_covers_shadowmask(
        3.0 * below * below
    ));
    assert!(crate::lightmap_bake::contribution_covers_shadowmask(
        3.0 * above * above
    ));

    light.intensity = below;
    assert!(mock_traced_record(0, &light, Vec3::ZERO, true).is_none());
    light.intensity = above;
    assert!(mock_traced_record(0, &light, Vec3::ZERO, true).is_some());
}

#[test]
fn sparse_cache_epochs_are_pinned() {
    assert_eq!(LAYER_FORMAT_VERSION, 16);
    assert_eq!(LIGHTMAP_SECTION_VERSION, 8);
}

#[test]
fn pre_sparse_cache_epochs_are_unreadable() {
    let dir = fresh_cache_dir("pre_sparse_epochs");
    let cache = StageCache::new(&dir).unwrap();
    let digest = [0x5a; 32];
    let old_layer = CacheKey::new("lightmap_layer", 5, &digest);
    let new_layer = CacheKey::new("lightmap_layer", LAYER_FORMAT_VERSION, &digest);
    let old_section = CacheKey::new("lightmap_section", 2, &digest);
    let new_section = CacheKey::new("lightmap_section", LIGHTMAP_SECTION_VERSION, &digest);
    cache.put(&old_layer, b"old dense layer");
    cache.put(&old_section, b"old section");
    assert!(cache.get(&new_layer).is_none());
    assert!(cache.get(&new_section).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn empty_sparse_partition_roundtrips_and_has_no_fold_effect() {
    let mut geo = two_quad_geometry();
    let lights = vec![point_light([100.0, 1.0, 100.0], 1.0)];
    let static_lights = crate::light_namespaces::StaticBakedLights::from_lights(&lights);
    let prepared = prepare_atlas(&mut geo, &static_lights, DENSITY, &[]).unwrap();
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };
    let partition = bake_light_layer_controlled(
        &lights[0],
        &shared,
        &bvh,
        &prims,
        &geo,
        0,
        AREA_SAMPLES,
        PENUMBRA_FLOOR_DEFAULT,
        ExactSkips::ON,
        &BakeControl::unrestricted(),
    );
    assert!(partition.texels.is_empty());
    validate_layer_partition(&partition, &shared, 0).unwrap();
    assert_eq!(
        LightmapLayer::from_bytes(&partition.to_bytes()),
        Some(partition.clone())
    );

    let mut accumulator = IncrementalLayerAccumulator::for_atlas_layer(&shared, 0);
    accumulator.fold_partition(&lights[0], &partition, &shared);
    let folded = accumulator.finish();
    assert!(folded.coverage.iter().any(|covered| *covered));
    assert!(
        folded
            .irradiance
            .as_chunks::<4>()
            .0
            .iter()
            .all(|rgba| rgba[..3].iter().all(|value| value.to_bits() == 0))
    );
}

#[test]
fn sparse_multilayer_payload_is_below_one_tenth_dense_bytes() {
    let mut geo = two_quad_geometry();
    let lights = vec![point_light([0.5, 1.0, 0.5], 1.0)];
    let static_lights = crate::light_namespaces::StaticBakedLights::from_lights(&lights);
    let mut prepared = prepare_atlas(&mut geo, &static_lights, 0.1, &[]).unwrap();
    prepared.placements[0].layer = 0;
    prepared.placements[1].layer = 1;
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };
    let partitions = bake_light_layer(
        &lights[0],
        &shared,
        &bvh,
        &prims,
        &geo,
        AREA_SAMPLES,
        PENUMBRA_FLOOR_DEFAULT,
        ExactSkips::ON,
        &BakeControl::unrestricted(),
    );
    assert_eq!(partitions.len(), 2, "named fixture must remain multi-layer");
    assert!(
        partitions[1].texels.is_empty(),
        "remote layer must be empty"
    );
    let sparse_bytes: usize = partitions
        .iter()
        .map(|partition| partition.to_bytes().len())
        .sum();
    let former_dense_records = expected_chart_texel_order(&shared).len();
    let former_dense_bytes = former_dense_records * 48;
    assert!(
        sparse_bytes * 10 < former_dense_bytes,
        "sparse {sparse_bytes} bytes must be below one tenth of former dense {former_dense_bytes} bytes"
    );
}

#[test]
fn corrupt_layer_blob_is_a_miss() {
    // `from_bytes` rejects a garbage blob and returns `None` (format-validation
    // path). This is independent of the `StageCache` byte-level length/hash
    // check — it calls `from_bytes` directly, exercising only the codec.
    assert!(LightmapLayer::from_bytes(b"not a valid header+body layer").is_none());
}

#[test]
fn from_bytes_rejects_overflowing_texel_count() {
    // Pins the overflow-guard defense: a header with count = u32::MAX causes
    // count * size_of::<LayerTexel>() to overflow; from_bytes must return None,
    // never panic.
    let mut blob = Vec::new();
    blob.extend_from_slice(&1u32.to_ne_bytes()); // atlas_width
    blob.extend_from_slice(&1u32.to_ne_bytes()); // atlas_height
    blob.extend_from_slice(&1u32.to_ne_bytes()); // layer_count
    blob.extend_from_slice(&0u32.to_ne_bytes()); // target_layer
    blob.extend_from_slice(&u32::MAX.to_ne_bytes()); // count = u32::MAX
    // No body bytes — the implied body cannot match.
    assert!(LightmapLayer::from_bytes(&blob).is_none());
}

#[test]
fn layer_input_hash_changes_when_light_moves() {
    let mut geo = two_quad_geometry();
    let lights = vec![point_light([0.5, 1.0, 0.5], 5.0)];
    let static_lights = crate::light_namespaces::StaticBakedLights::from_lights(&lights);
    let prepared = prepare_atlas(&mut geo, &static_lights, DENSITY, &[]).unwrap();
    let (_, prims, _) = build_bvh(&geo).unwrap();
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };

    let base = point_light([0.5, 1.0, 0.5], 5.0);
    let moved = point_light([10.0, 1.0, 0.5], 5.0);
    let h_base = layer_input_hash(
        &base,
        &shared,
        &prims,
        &geo,
        DENSITY,
        AREA_SAMPLES,
        PENUMBRA_FLOOR_DEFAULT,
        TRACER_EPOCH,
        0,
    );
    let h_moved = layer_input_hash(
        &moved,
        &shared,
        &prims,
        &geo,
        DENSITY,
        AREA_SAMPLES,
        PENUMBRA_FLOOR_DEFAULT,
        TRACER_EPOCH,
        0,
    );
    assert_ne!(
        h_base, h_moved,
        "moving the light must change its layer cache key"
    );
}

// The per-bake key context and the one-shot helper agree: the derived layer
// hash the section, ShadowmaskAtlas and mover-gate memos fold is the light's
// prefix finished per layer, and distinct layers never alias.
#[test]
fn layer_key_context_reproduces_the_layer_input_hash_layout() {
    let mut geo = two_quad_geometry();
    let light = point_light([0.5, 1.0, 0.5], 5.0);
    let static_lights =
        crate::light_namespaces::StaticBakedLights::from_lights(std::slice::from_ref(&light));
    let prepared = prepare_atlas(&mut geo, &static_lights, DENSITY, &[]).unwrap();
    let (_, prims, _) = build_bvh(&geo).unwrap();
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };
    let context = LayerKeyContext::new(&shared, &geo, DENSITY, AREA_SAMPLES, false, TRACER_EPOCH);
    let prefix = context.light_prefix(&light, false, &prims, &geo);
    let mut hashes = Vec::new();
    for target_layer in [0u32, 3] {
        let expected = LayerKeyContext::layer_hash(&prefix, target_layer);
        assert_eq!(
            layer_input_hash(
                &light,
                &shared,
                &prims,
                &geo,
                DENSITY,
                AREA_SAMPLES,
                false,
                TRACER_EPOCH,
                target_layer
            ),
            expected
        );
        hashes.push(expected);
    }
    assert_ne!(hashes[0], hashes[1]);
}

#[test]
fn target_layer_partitions_are_disjoint_and_rekeyed() {
    let mut geo = two_quad_geometry();
    let lights = vec![point_light([0.5, 1.0, 0.5], 5.0)];
    let static_lights = crate::light_namespaces::StaticBakedLights::from_lights(&lights);
    let mut prepared = prepare_atlas(&mut geo, &static_lights, DENSITY, &[]).unwrap();
    assert_eq!(prepared.placements.len(), 2, "fixture needs two charts");
    // Force a two-layer layout while retaining chart coordinates and seeds.
    prepared.placements[0].layer = 0;
    prepared.placements[1].layer = 1;
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };
    let control = BakeControl::unrestricted();
    let first = bake_light_layer_controlled(
        &lights[0],
        &shared,
        &bvh,
        &prims,
        &geo,
        0,
        AREA_SAMPLES,
        PENUMBRA_FLOOR_DEFAULT,
        ExactSkips::ON,
        &control,
    );
    let second = bake_light_layer_controlled(
        &lights[0],
        &shared,
        &bvh,
        &prims,
        &geo,
        1,
        AREA_SAMPLES,
        PENUMBRA_FLOOR_DEFAULT,
        ExactSkips::ON,
        &control,
    );

    assert!(!first.texels.is_empty() && !second.texels.is_empty());
    assert_eq!(first.target_layer, 0);
    assert_eq!(second.target_layer, 1);
    assert!(validate_layer_partition(&first, &shared, 0).is_ok());
    assert!(validate_layer_partition(&second, &shared, 1).is_ok());
    assert!(
        validate_layer_partition(&first, &shared, 1).is_err(),
        "a partition from another atlas layer must be a soft cache miss"
    );

    let key_for = |target_layer| {
        CacheKey::new(
            "lightmap_layer",
            LAYER_FORMAT_VERSION,
            &layer_input_hash(
                &lights[0],
                &shared,
                &prims,
                &geo,
                DENSITY,
                AREA_SAMPLES,
                PENUMBRA_FLOOR_DEFAULT,
                TRACER_EPOCH,
                target_layer,
            ),
        )
        .as_filename()
    };
    assert_ne!(
        key_for(0),
        key_for(1),
        "one light's partitions must not share a cache key"
    );
}

#[test]
fn validate_layer_partition_accepts_sparse_and_rejects_invalid_records() {
    let mut geo = two_quad_geometry();
    let lights = vec![point_light([0.5, 1.0, 0.5], 5.0)];
    let static_lights = crate::light_namespaces::StaticBakedLights::from_lights(&lights);
    let prepared = prepare_atlas(&mut geo, &static_lights, DENSITY, &[]).unwrap();
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };
    let original = bake_light_layer_controlled(
        &lights[0],
        &shared,
        &bvh,
        &prims,
        &geo,
        0,
        AREA_SAMPLES,
        PENUMBRA_FLOOR_DEFAULT,
        ExactSkips::ON,
        &BakeControl::unrestricted(),
    );
    assert!(original.texels.len() > 1, "fixture needs multiple texels");

    let mut missing = original.clone();
    missing.texels.remove(missing.texels.len() / 2);
    assert!(
        validate_layer_partition(&missing, &shared, 0).is_ok(),
        "absence is the sparse encoding of an analytically unreached texel"
    );

    let mut duplicate = original.clone();
    duplicate.texels[1] = duplicate.texels[0];
    assert!(
        validate_layer_partition(&duplicate, &shared, 0).is_err(),
        "a duplicate replacing another in-bounds texel must be rejected"
    );

    let mut out_of_bounds = original.clone();
    out_of_bounds.texels[0].idx = shared.atlas_width * shared.atlas_height;
    out_of_bounds.texels.sort_unstable_by_key(|texel| texel.idx);
    assert!(validate_layer_partition(&out_of_bounds, &shared, 0).is_err());

    let mut outside_chart = original;
    outside_chart.texels[0].idx = 0;
    outside_chart.texels.sort_unstable_by_key(|texel| texel.idx);
    assert!(validate_layer_partition(&outside_chart, &shared, 0).is_err());

    let mut nan_visibility = missing.clone();
    nan_visibility.texels[0].raw_visibility = f32::from_bits(0x7fc0_1234);
    assert!(
        validate_layer_partition(&nan_visibility, &shared, 0).is_ok(),
        "NaN visibility remains a valid sparse record"
    );

    for (visibility, name) in [(f32::INFINITY, "+infinity"), (2.0, "above one")] {
        let mut invalid_visibility = missing.clone();
        invalid_visibility.texels[0].raw_visibility = visibility;
        assert!(
            validate_layer_partition(&invalid_visibility, &shared, 0).is_err(),
            "{name} visibility must become a semantic cache miss"
        );
    }
}

#[test]
fn all_sdf_fallback_encodes_every_block_uncovered() {
    let mut geo = two_quad_geometry();
    let lights = vec![point_light([0.5, 1.0, 0.5], 5.0)];
    let static_lights = crate::light_namespaces::StaticBakedLights::from_lights(&lights);
    let mut prepared = prepare_atlas(&mut geo, &static_lights, DENSITY, &[]).unwrap();
    prepared.placements[1].layer = 1;
    prepared.layer_count = 2;
    prepared.layout = BlockLayout::whole_layers(
        prepared.atlas_width,
        prepared.atlas_height,
        &prepared.placements,
        crate::lightmap_bake::DIRECTION_TEXEL_SCALE,
    );
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };

    let warm_fallback = compose_section(&[], &shared, &bvh, &prims, &geo);
    let mut uncovered = CompositedAtlas::zeroed(shared.atlas_width, shared.atlas_height, 2);
    uncovered.dilate();
    assert_eq!(
        warm_fallback,
        uncovered.encode_section(
            shared.layout,
            true,
            postretro_level_format::coded_plane::BlockCodec::Raw
        ),
        "all-Sdf warm fallback must encode every block from an uncovered plane"
    );
    assert_eq!(warm_fallback.blocks.len(), 2);
    for block in &warm_fallback.blocks {
        assert!(block.irradiance.iter().all(|&byte| byte == 0));
        assert!(
            block
                .direction
                .as_chunks::<2>()
                .0
                .iter()
                .all(|texel| *texel == [128, 255])
        );
    }
}

fn lone_chart_layout_fingerprint(
    width_texels: u32,
    height_texels: u32,
    uv_extent: [f32; 2],
) -> Vec<u8> {
    lone_chart_layout_fingerprint_placed(width_texels, height_texels, uv_extent, false)
}

fn lone_chart_layout_fingerprint_placed(
    width_texels: u32,
    height_texels: u32,
    uv_extent: [f32; 2],
    transposed: bool,
) -> Vec<u8> {
    let charts = [Chart {
        origin: Vec3::ZERO,
        u_axis: Vec3::X,
        v_axis: Vec3::Z,
        uv_min: [0.0, 0.0],
        uv_extent,
        normal: Vec3::Y,
        width_texels,
        height_texels,
        leaf_index: 0,
        window: None,
    }];
    // Both P2 variants remain at the packer's 64² minimum and at the same
    // sole-chart placement. Only the resolved chart dimensions may re-key.
    let placements = [ChartPlacement {
        x: 0,
        y: 0,
        layer: 0,
        transposed,
    }];
    atlas_layout_fingerprint(&SharedAtlas {
        charts: &charts,
        placements: &placements,
        atlas_width: 64,
        atlas_height: 64,
        layout: &BlockLayout::whole_layers(64, 64, &placements, 2),
    })
}

/// A chart turned in place, same corner and layer, moves every texel
/// but its corner, so every layer keyed on the layout must miss once.
#[test]
fn atlas_layout_fingerprint_rekeys_a_chart_turned_in_place() {
    let upright = lone_chart_layout_fingerprint_placed(40, 20, [1.0, 1.0], false);
    let turned = lone_chart_layout_fingerprint_placed(40, 20, [1.0, 1.0], true);
    assert_ne!(upright, turned);
    assert_eq!(
        turned,
        lone_chart_layout_fingerprint_placed(40, 20, [1.0, 1.0], true),
        "the same turned layout keys the same"
    );
}

#[test]
fn atlas_layout_fingerprint_rekeys_lone_chart_when_scale_changes_dimensions() {
    let fine = lone_chart_layout_fingerprint(40, 40, [1.0, 1.0]);
    let coarse = lone_chart_layout_fingerprint(20, 20, [1.0, 1.0]);
    assert_ne!(
        fine, coarse,
        "P2: chart dimensions must re-key even when 64² placement is unchanged"
    );
}

#[test]
fn atlas_layout_fingerprint_tracks_resolved_dimensions_not_region_definition_order() {
    // Two region orderings that resolve to the same chart dimensions reach
    // this boundary as identical chart/placement data and must share a key.
    let equivalent_a = lone_chart_layout_fingerprint(20, 20, [1.0, 1.0]);
    let equivalent_b = lone_chart_layout_fingerprint(20, 20, [1.0, 1.0]);
    let different = lone_chart_layout_fingerprint(40, 40, [1.0, 1.0]);
    assert_eq!(
        equivalent_a, equivalent_b,
        "P11: equivalent resolved scale outcomes must not spuriously miss"
    );
    assert_ne!(
        equivalent_a, different,
        "P11: a changed resolved chart dimension must miss"
    );
}

#[test]
fn atlas_layout_fingerprint_rekeys_lone_chart_when_uv_extent_changes() {
    // A scale edit can move chart sample positions without changing a
    // small chart's rounded dimensions or its sole 64² placement.
    let baseline = lone_chart_layout_fingerprint(20, 20, [1.0, 1.0]);
    let rescaled = lone_chart_layout_fingerprint(20, 20, [1.1, 1.0]);
    assert_ne!(
        baseline, rescaled,
        "resolved sampling extent must re-key a warm layer"
    );
}

#[test]
fn reach_geometry_ignores_faces_outside_influence() {
    // A light tightly bounded near the first quad holds only that quad's
    // triangles in its reach geometry, so editing the far quad leaves its
    // keys unchanged, and editing the near quad changes them.
    let reach_ids = |geo: &mut GeometryResult| {
        let light = point_light([0.5, 0.5, 0.5], 1.0);
        let static_lights =
            crate::light_namespaces::StaticBakedLights::from_lights(std::slice::from_ref(&light));
        let prepared = prepare_atlas(geo, &static_lights, DENSITY, &[]).unwrap();
        let (_, prims, _) = build_bvh(geo).unwrap();
        let shared = SharedAtlas {
            charts: &prepared.charts,
            placements: &prepared.placements,
            atlas_width: prepared.atlas_width,
            atlas_height: prepared.atlas_height,
            layout: &prepared.layout,
        };
        let context =
            LayerKeyContext::new(&shared, geo, DENSITY, AREA_SAMPLES, false, TRACER_EPOCH);
        context
            .reach_geometry(&light, &prims, geo)
            .iter()
            .map(|triangle| triangle.id)
            .collect::<Vec<_>>()
    };
    let near = reach_ids(&mut two_quad_geometry());
    assert_eq!(
        near.len(),
        2,
        "only the near quad's two triangles are in reach"
    );

    let mut far_moved = two_quad_geometry();
    for v in far_moved.geometry.vertices[4..].iter_mut() {
        v.position[1] += 2.0;
    }
    assert_eq!(reach_ids(&mut far_moved), near);

    let mut near_moved = two_quad_geometry();
    for v in near_moved.geometry.vertices[..4].iter_mut() {
        v.position[1] += 0.25;
    }
    assert_ne!(reach_ids(&mut near_moved), near);
}

// The influence bound's emitter branch widens only a sphere that overhangs
// the light's reach. Every other point or spot light keeps the bound the
// footprint pad alone gave it, and at radius 0 the unpadded cube, so its
// layer keys are unchanged; an overhanging sphere's bound holds the sphere,
// or the footprint pad when that is wider; a sun ignores both.
#[test]
fn the_influence_bound_widens_only_for_an_emitter_past_the_reach() {
    let world = (DVec3::splat(-100.0), DVec3::splat(100.0));
    let unwidened = |light: &MapLight, radius: f32| {
        let (min, max) = light_aabb(light, world);
        if radius > 0.0 {
            let pad = DVec3::splat(f64::from(radius));
            (min - pad, max + pad)
        } else {
            (min, max)
        }
    };
    let radii = [0.0, 0.1, 0.75];
    let mut checked = 0;
    for light_type in [LightType::Point, LightType::Spot] {
        for range in [0.4f32, 3.0, 12.0] {
            let reach = (range + AABB_PADDING_METERS).max(0.01);
            for size in [0.0, crate::map_data::DEFAULT_LIGHT_SIZE, 0.5 * reach, reach] {
                let mut light = point_light([1.5, 2.0, -0.5], range);
                light.light_type = light_type;
                light.light_size = size;
                for radius in radii {
                    assert_eq!(
                        layer_influence_aabb(&light, world, radius),
                        unwidened(&light, radius),
                        "{light_type:?}, range {range}, size {size}, radius {radius}"
                    );
                    checked += 1;
                }
            }
        }
    }
    assert_eq!(checked, 2 * 3 * 4 * radii.len());

    // Range 0.4 reaches 0.9 m; a 1.5 m sphere overhangs it by 0.6 m.
    let mut oversized = point_light([1.5, 2.0, -0.5], 0.4);
    oversized.light_size = 1.5;
    let origin = oversized.origin;
    let (min, max) = layer_influence_aabb(&oversized, world, 0.0);
    for (corner, expected) in [(min, origin - 1.5), (max, origin + 1.5)] {
        assert!(
            (corner - expected).abs().max_element() < 1.0e-6,
            "{corner} vs {expected}"
        );
    }
    assert_eq!(
        layer_influence_aabb(&oversized, world, 0.4),
        layer_influence_aabb(&oversized, world, 0.0),
        "a footprint pad under the overhang adds nothing"
    );
    assert_eq!(
        layer_influence_aabb(&oversized, world, 0.75),
        unwidened(&oversized, 0.75),
        "a footprint pad over the overhang is the bound"
    );

    let mut sun = directional_light();
    sun.light_size = 50.0;
    assert_eq!(layer_influence_aabb(&sun, world, 0.75), world);
}

// The receiver-footprint switch is part of every layer key, so the section
// key, which folds the layer hashes, moves with it too.
#[test]
fn layer_and_section_keys_fold_the_penumbra_floor_switch() {
    let mut geo = two_quad_geometry();
    let light = point_light([0.5, 1.0, 0.5], 5.0);
    let static_lights =
        crate::light_namespaces::StaticBakedLights::from_lights(std::slice::from_ref(&light));
    let prepared = prepare_atlas(&mut geo, &static_lights, DENSITY, &[]).unwrap();
    let (_, prims, _) = build_bvh(&geo).unwrap();
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };
    let hash = |on: bool| {
        layer_input_hash(
            &light,
            &shared,
            &prims,
            &geo,
            DENSITY,
            AREA_SAMPLES,
            on,
            TRACER_EPOCH,
            0,
        )
    };
    assert_ne!(hash(true), hash(false));
    let section = |on: bool| {
        section_input_hash(
            [hash(on)].into_iter(),
            &shared,
            DENSITY,
            false,
            1,
            TEXEL_STEP_THRESHOLD,
            &[],
            TRACER_EPOCH,
            postretro_level_format::coded_plane::CodecIdentity::current(
                postretro_level_format::coded_plane::BlockCodec::Zstd,
            ),
        )
    };
    assert_ne!(section(true), section(false));
}

#[test]
fn lightmap_layer_key_changes_with_tracer_epoch() {
    let mut geo = two_quad_geometry();
    let light = point_light([0.5, 1.0, 0.5], 5.0);
    let static_lights =
        crate::light_namespaces::StaticBakedLights::from_lights(std::slice::from_ref(&light));
    let prepared = prepare_atlas(&mut geo, &static_lights, DENSITY, &[]).unwrap();
    let (_, prims, _) = build_bvh(&geo).unwrap();
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };
    let hash = |tracer_epoch| {
        layer_input_hash(
            &light,
            &shared,
            &prims,
            &geo,
            DENSITY,
            AREA_SAMPLES,
            PENUMBRA_FLOOR_DEFAULT,
            tracer_epoch,
            0,
        )
    };
    assert_ne!(hash(TRACER_EPOCH), hash(TRACER_EPOCH + 1));
}

#[test]
fn lightmap_section_key_changes_with_tracer_epoch() {
    let mut geo = two_quad_geometry();
    let light = point_light([0.5, 1.0, 0.5], 5.0);
    let static_lights =
        crate::light_namespaces::StaticBakedLights::from_lights(std::slice::from_ref(&light));
    let prepared = prepare_atlas(&mut geo, &static_lights, DENSITY, &[]).unwrap();
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };
    // The same layer hashes on both sides: the section folds the epoch
    // itself, not only through them.
    let section = |tracer_epoch| {
        section_input_hash(
            [[0x5a; 32]].into_iter(),
            &shared,
            DENSITY,
            false,
            1,
            TEXEL_STEP_THRESHOLD,
            &[],
            tracer_epoch,
            postretro_level_format::coded_plane::CodecIdentity::current(
                postretro_level_format::coded_plane::BlockCodec::Zstd,
            ),
        )
    };
    assert_ne!(section(TRACER_EPOCH), section(TRACER_EPOCH + 1));
}

// Regression: the cut-face estimate let a zero-range light reach every box,
// while the static bake's falloff reads that range as 1e-4 m and lights
// nothing past it. Both now share this cull, which agrees with `falloff` at
// every model.
#[test]
fn a_zero_range_light_reaches_only_where_its_falloff_lights() {
    let near = Some((Vec3::new(-1.0, 1.0, -1.0), Vec3::new(1.0, 1.0, 1.0)));
    let far = Some((Vec3::new(-1.0, 0.0, -1.0), Vec3::new(1.0, 0.0, 1.0)));
    for model in [
        FalloffModel::Linear,
        FalloffModel::InverseDistance,
        FalloffModel::InverseSquared,
    ] {
        let mut light = point_light([0.0, 1.0, 0.0], 0.0);
        light.falloff_model = model;
        assert!(light_may_reach(&light, near), "{model:?}");
        assert!(!light_may_reach(&light, far), "{model:?}");
        assert_eq!(crate::lightmap_bake::falloff(&light, 1.0), 0.0, "{model:?}");
    }
}

// The section memo stores the texel-step report, which names a cut face by
// its pre-cut index and counts a pair in the sub-face that owns it, so every
// part of the cut map re-keys the section; no cut keys like an empty map.
#[test]
fn section_key_folds_the_cut_map() {
    let mut geo = two_quad_geometry();
    let light = point_light([0.5, 1.0, 0.5], 5.0);
    let static_lights =
        crate::light_namespaces::StaticBakedLights::from_lights(std::slice::from_ref(&light));
    let prepared = prepare_atlas(&mut geo, &static_lights, DENSITY, &[]).unwrap();
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };
    let section = |cut_parents: &[CutParent]| {
        section_input_hash(
            [[0x5a; 32]].into_iter(),
            &shared,
            DENSITY,
            false,
            1,
            TEXEL_STEP_THRESHOLD,
            cut_parents,
            TRACER_EPOCH,
            postretro_level_format::coded_plane::CodecIdentity::current(
                postretro_level_format::coded_plane::BlockCodec::Zstd,
            ),
        )
    };
    let cut = CutParent {
        parent: 0,
        faces: 0..2,
        own: vec![[0..4, 0..8], [4..8, 0..8]],
    };
    let mut keys = vec![section(&[]), section(std::slice::from_ref(&cut))];
    let mut parent = cut.clone();
    parent.parent = 1;
    let mut faces = cut.clone();
    faces.faces = 1..3;
    let mut own = cut.clone();
    own.own[1][0] = 5..8;
    for changed in [parent, faces, own] {
        keys.push(section(&[changed]));
    }
    for (i, a) in keys.iter().enumerate() {
        for b in &keys[i + 1..] {
            assert_ne!(a, b, "every cut-map edit re-keys the section");
        }
    }
}

// P10: with the floor on, a light's key bound widens by the largest footprint
// radius among the charts it reaches, so one coarse region widens only the
// lights that reach it; with the floor off nothing widens.
#[test]
fn footprint_padding_follows_the_charts_each_light_reaches() {
    let mut geo = two_quad_geometry();
    // Coarsen the second quad (x in [3, 4]) to 0.5 m texels.
    let coarse = crate::map_data::MapLightmapScaleRegion {
        min: [2.5, -1.0, -1.0],
        max: [5.0, 1.0, 2.0],
        planes: Vec::new(),
        scale: 0.5,
    };
    let fine_only = point_light([0.5, 0.5, 0.5], 1.0);
    let coarse_only = point_light([3.5, 0.5, 0.5], 1.0);
    let both = point_light([2.0, 0.5, 0.5], 3.0);
    let lights = vec![fine_only.clone(), coarse_only.clone(), both.clone()];
    let static_lights = crate::light_namespaces::StaticBakedLights::from_lights(&lights);
    let prepared = prepare_atlas(&mut geo, &static_lights, DENSITY, &[coarse]).unwrap();
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };
    let radius = |face: usize| {
        crate::texel_footprint::TexelFrame::for_chart(&prepared.charts[face]).radius()
    };
    assert_eq!(radius(0), DENSITY);
    assert_eq!(radius(1), 2.0 * DENSITY);

    let on = LayerKeyContext::new(&shared, &geo, DENSITY, AREA_SAMPLES, true, TRACER_EPOCH);
    assert_eq!(on.footprint_radius(&fine_only), radius(0));
    assert_eq!(on.footprint_radius(&coarse_only), radius(1));
    assert_eq!(on.footprint_radius(&both), radius(1));
    let off = LayerKeyContext::new(&shared, &geo, DENSITY, AREA_SAMPLES, false, TRACER_EPOCH);
    for light in &lights {
        assert_eq!(off.footprint_radius(light), 0.0);
    }
}

// -----------------------------------------------------------------------
// Cache-key behaviors at the module API seam and the full-fixture
// determinism gate (1).

use crate::cache::{CacheKey, StageCache};
use std::sync::atomic::{AtomicU64, Ordering};

fn fresh_cache_dir(label: &str) -> std::path::PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nonce = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "postretro_lmlayer_test_{label}_{nonce}_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// Build one light's layer cache key the same way the production pipeline
/// does, so the locality/round-trip tests assert on its key derivation.
fn layer_key(
    light: &MapLight,
    shared: &SharedAtlas<'_>,
    prims: &[BvhPrimitive],
    geo: &GeometryResult,
) -> CacheKey {
    let h = layer_input_hash(
        light,
        shared,
        prims,
        geo,
        DENSITY,
        AREA_SAMPLES,
        PENUMBRA_FLOOR_DEFAULT,
        TRACER_EPOCH,
        0,
    );
    CacheKey::new("lightmap_layer", LAYER_FORMAT_VERSION, &h)
}

/// Round-trip skip: with a real `StageCache`, the first per-light bake is a
/// miss + put, the second build serves every layer from cache (hit) and
/// re-bakes nothing. Proves the lightmap-layer half of the
/// "build twice → all entries hit" AC (the SH base half lives in
/// `surface_radiance`'s layer cache tests).
#[test]
fn layer_cache_round_trip_skips_rebake() {
    let mut geo = two_quad_geometry();
    let lights = vec![
        point_light([0.5, 1.0, 0.5], 5.0),
        point_light([3.5, 1.0, 0.5], 5.0),
    ];
    let static_lights = crate::light_namespaces::StaticBakedLights::from_lights(&lights);
    let prepared = prepare_atlas(&mut geo, &static_lights, DENSITY, &[]).unwrap();
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };

    let dir = fresh_cache_dir("roundtrip");
    let cache = StageCache::new(&dir).expect("cache dir");

    // First build: every light is a miss, so bake + put.
    for light in &lights {
        let key = layer_key(light, &shared, &prims, &geo);
        assert!(cache.get(&key).is_none(), "first build must miss");
        let layer = bake_layer_for_test(light, &shared, &bvh, &prims, &geo, AREA_SAMPLES);
        cache.put(&key, &layer.to_bytes());
    }

    // Second build: every light hits and decodes; nothing re-bakes.
    for light in &lights {
        let key = layer_key(light, &shared, &prims, &geo);
        let bytes = cache.get(&key).expect("second build must hit");
        assert!(
            LightmapLayer::from_bytes(&bytes).is_some(),
            "cached layer must decode on the round-trip"
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}

/// Single point-light edit: only the edited light's layer key changes; every
/// other light's key is untouched (so only its layer re-bakes, the rest hit).
/// This is the lightmap side of the "edit one point/spot light" AC.
#[test]
fn single_light_edit_invalidates_only_its_own_layer() {
    let mut geo = two_quad_geometry();
    // Two well-separated lights so an edit to one is provably outside the
    // other's influence slice.
    let lights = vec![
        point_light([0.5, 1.0, 0.5], 1.0),
        point_light([3.5, 1.0, 0.5], 1.0),
    ];
    let static_lights = crate::light_namespaces::StaticBakedLights::from_lights(&lights);
    let prepared = prepare_atlas(&mut geo, &static_lights, DENSITY, &[]).unwrap();
    let (_, prims, _) = build_bvh(&geo).unwrap();
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };

    let base_keys: Vec<String> = lights
        .iter()
        .map(|l| layer_key(l, &shared, &prims, &geo).as_filename())
        .collect();

    // Edit the first light's color only.
    let mut edited = lights.clone();
    edited[0].color = [0.3, 0.3, 0.3];
    let edited_keys: Vec<String> = edited
        .iter()
        .map(|l| layer_key(l, &shared, &prims, &geo).as_filename())
        .collect();

    assert_ne!(
        base_keys[0], edited_keys[0],
        "edited light's layer key must change (it re-bakes)"
    );
    assert_eq!(
        base_keys[1], edited_keys[1],
        "an untouched light's layer key must stay identical (it hits)"
    );
}

/// Directional-light edit: the directional's own layer key changes, and no
/// other (point) light's layer key is affected. (The SH base keys each light's
/// patch layer on that light's content alone; `surface_radiance`'s layer cache
/// tests cover its edits.)
#[test]
fn directional_light_edit_does_not_disturb_point_layers() {
    let mut geo = two_quad_geometry();
    let lights = vec![directional_light(), point_light([0.5, 1.0, 0.5], 2.0)];
    let static_lights = crate::light_namespaces::StaticBakedLights::from_lights(&lights);
    let prepared = prepare_atlas(&mut geo, &static_lights, DENSITY, &[]).unwrap();
    let (_, prims, _) = build_bvh(&geo).unwrap();
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };

    let dir_base = layer_key(&lights[0], &shared, &prims, &geo).as_filename();
    let pt_base = layer_key(&lights[1], &shared, &prims, &geo).as_filename();

    let mut edited = lights.clone();
    edited[0].color = [0.5, 0.4, 0.3]; // edit the directional only
    let dir_edited = layer_key(&edited[0], &shared, &prims, &geo).as_filename();
    let pt_edited = layer_key(&edited[1], &shared, &prims, &geo).as_filename();

    assert_ne!(
        dir_base, dir_edited,
        "edited directional layer must re-bake"
    );
    assert_eq!(
        pt_base, pt_edited,
        "a directional edit must not disturb a point light's layer key"
    );
}

/// Localized geometry edit: moving the far quad changes the far light's
/// influence-bounded slice (its key — and only its key — changes), while the
/// near light's slice is provably unchanged (its key is identical, so it
/// hits). This exercises lightmap geometry-slice locality non-vacuously — at
/// least one layer misses and at least one hits on the same edit.
#[test]
fn localized_geometry_edit_invalidates_only_overlapping_layers() {
    let geo = two_quad_geometry();
    let mut prep_geo = two_quad_geometry();
    let near = point_light([0.5, 0.5, 0.5], 1.0); // bounds the first quad only
    let far = point_light([3.5, 0.5, 0.5], 1.0); // bounds the second quad only
    let lights = vec![near.clone(), far.clone()];
    let static_lights = crate::light_namespaces::StaticBakedLights::from_lights(&lights);
    let prepared = prepare_atlas(&mut prep_geo, &static_lights, DENSITY, &[]).unwrap();
    let (_, prims, _) = build_bvh(&geo).unwrap();
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };

    let near_base = layer_key(&near, &shared, &prims, &geo).as_filename();
    let far_base = layer_key(&far, &shared, &prims, &geo).as_filename();

    // Edit the FAR quad's geometry (vertices 4..8).
    let mut geo2 = two_quad_geometry();
    for v in geo2.geometry.vertices[4..].iter_mut() {
        v.position[1] += 0.5;
    }
    let (_, prims2, _) = build_bvh(&geo2).unwrap();

    let near_edited = layer_key(&near, &shared, &prims2, &geo2).as_filename();
    let far_edited = layer_key(&far, &shared, &prims2, &geo2).as_filename();

    assert_eq!(
        near_base, near_edited,
        "near light's slice is outside the edit — its layer must hit"
    );
    assert_ne!(
        far_base, far_edited,
        "far light's slice covers the edited quad — its layer must re-bake"
    );
}

/// Corruption recovery at the real `StageCache`: a stored layer overwritten
/// with garbage is detected (length/hash fail → `get` returns `None`, or a
/// format-skewed payload → `from_bytes` returns `None`), so the caller
/// re-bakes and the rebuilt layer is byte-identical to the original.
#[test]
fn corrupt_layer_entry_is_discarded_and_rebaked() {
    let mut geo = two_quad_geometry();
    let lights = vec![point_light([0.5, 1.0, 0.5], 5.0)];
    let static_lights = crate::light_namespaces::StaticBakedLights::from_lights(&lights);
    let prepared = prepare_atlas(&mut geo, &static_lights, DENSITY, &[]).unwrap();
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };

    let dir = fresh_cache_dir("corrupt");
    let cache = StageCache::new(&dir).expect("cache dir");
    let key = layer_key(&lights[0], &shared, &prims, &geo);

    let original = bake_layer_for_test(&lights[0], &shared, &bvh, &prims, &geo, AREA_SAMPLES);
    cache.put(&key, &original.to_bytes());

    // Corrupt every file in the cache dir.
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            std::fs::write(&path, b"corrupt").unwrap();
        }
    }

    // The cache rejects it (returns None), so the pipeline re-bakes.
    let recovered = match cache
        .get(&key)
        .and_then(|bytes| LightmapLayer::from_bytes(&bytes))
    {
        Some(layer) => layer,
        None => bake_layer_for_test(&lights[0], &shared, &bvh, &prims, &geo, AREA_SAMPLES),
    };
    assert_eq!(
        original, recovered,
        "re-bake after corruption must reproduce the original layer"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn malformed_partition_cache_hits_soft_miss_before_warm_fold() {
    let mut geo = two_quad_geometry();
    let lights = vec![point_light([0.5, 1.0, 0.5], 5.0)];
    let static_lights = crate::light_namespaces::StaticBakedLights::from_lights(&lights);
    let prepared = prepare_atlas(&mut geo, &static_lights, DENSITY, &[]).unwrap();
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };
    let control = BakeControl::unrestricted();
    let expected = bake_light_layer_controlled(
        &lights[0],
        &shared,
        &bvh,
        &prims,
        &geo,
        0,
        AREA_SAMPLES,
        PENUMBRA_FLOOR_DEFAULT,
        ExactSkips::ON,
        &control,
    );
    assert!(expected.texels.len() > 1, "fixture needs multiple texels");
    let key = layer_key(&lights[0], &shared, &prims, &geo);
    let dir = fresh_cache_dir("malformed_partition_soft_miss");
    let cache = StageCache::new(&dir).expect("cache dir");

    for malformed in [
        {
            let mut layer = expected.clone();
            layer.texels[0].idx = 0;
            layer
        },
        {
            let mut layer = expected.clone();
            layer.texels[1] = layer.texels[0];
            layer
        },
        {
            let mut layer = expected.clone();
            layer.texels.last_mut().unwrap().idx = shared.atlas_width * shared.atlas_height;
            layer
        },
    ] {
        cache.put(&key, &malformed.to_bytes());
        let recovered = cache
            .get(&key)
            .and_then(|bytes| LightmapLayer::from_bytes(&bytes))
            .and_then(|partition| {
                validate_layer_partition(&partition, &shared, 0)
                    .ok()
                    .map(|()| partition)
            })
            .unwrap_or_else(|| {
                bake_light_layer_controlled(
                    &lights[0],
                    &shared,
                    &bvh,
                    &prims,
                    &geo,
                    0,
                    AREA_SAMPLES,
                    PENUMBRA_FLOOR_DEFAULT,
                    ExactSkips::ON,
                    &control,
                )
            });
        assert_eq!(
            recovered, expected,
            "malformed decoded payload must degrade to the exact re-bake"
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}

/// `--cache-dir` redirect (module-level): a `StageCache` opened on an
/// override directory writes its layer entries there, under that path —
/// nothing lands in the default `.build-caches/prl-cache/`.
#[test]
fn cache_dir_override_places_entries_under_override() {
    let mut geo = two_quad_geometry();
    let lights = vec![point_light([0.5, 1.0, 0.5], 5.0)];
    let static_lights = crate::light_namespaces::StaticBakedLights::from_lights(&lights);
    let prepared = prepare_atlas(&mut geo, &static_lights, DENSITY, &[]).unwrap();
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };

    let dir = fresh_cache_dir("override");
    let cache = StageCache::new(&dir).expect("cache dir");
    let key = layer_key(&lights[0], &shared, &prims, &geo);
    let layer = bake_layer_for_test(&lights[0], &shared, &bvh, &prims, &geo, AREA_SAMPLES);
    cache.put(&key, &layer.to_bytes());

    let entry = dir.join(key.as_filename());
    assert!(
        entry.is_file(),
        "layer entry must land under the override dir: {}",
        entry.display()
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// Determinism GATE (1): the warm per-light composite is byte-identical to
/// the monolithic `bake_face_chart` atlas (pre-BC6H `CompositedAtlas`) on
/// every `GATE_FIXTURES` entry. The synthetic
/// `composite_matches_monolithic_atlas_bit_for_bit` proves the mechanism;
/// this runs the real fixtures through both paths.
///
/// `#[ignore]` because each fixture bake casts the full per-texel ray load
/// (roughly a minute or two across the gate fixture set). Run manually:
///   cargo test -p postretro-level-compiler -- --ignored --nocapture \
///       lightmap_composite_equals_monolithic_on_fixtures
#[test]
#[ignore = "full-fixture lightmap bake; run with --ignored"]
fn lightmap_composite_equals_monolithic_on_fixtures() {
    use crate::fixture_pipeline::{GATE_FIXTURES, load_fixture};

    for &name in GATE_FIXTURES {
        let fx = load_fixture(name);
        // Match the pipeline's direct-lightmap light set: global static order,
        // Sdf-shadow lights dropped (their direct term resolves at runtime).
        let static_lights = crate::light_namespaces::StaticBakedLights::from_lights(&fx.lights);
        let layer_lights: Vec<&MapLight> = static_lights
            .entries()
            .iter()
            .map(|e| e.light)
            .filter(|l| l.shadow_type != crate::map_data::ShadowType::Sdf)
            .collect();
        if layer_lights.is_empty() {
            // Placeholder path; no atlas to compare. Skip (still meaningful
            // for the other fixtures).
            continue;
        }

        // Two geometry clones so each path's prepare_atlas mutates its own.
        let mut mono_geo = fx.geometry.clone();
        let mut layer_geo = fx.geometry.clone();
        let density = crate::lightmap_bake::DEFAULT_TEXEL_DENSITY_METERS;

        let mono_prepared = prepare_atlas(&mut mono_geo, &static_lights, density, &[]).unwrap();
        if mono_prepared.placements.is_empty() {
            continue;
        }
        let (mono_bvh, mono_prims, _) = build_bvh(&mono_geo).unwrap();
        let mono_atlas = bake_monolithic_atlas(
            &mono_bvh,
            &mono_prims,
            &mono_geo,
            &layer_lights,
            &mono_prepared.charts,
            &mono_prepared.placements,
            mono_prepared.atlas_width,
            mono_prepared.atlas_height,
            mono_prepared.layer_count,
            AREA_SAMPLES,
            PENUMBRA_FLOOR_DEFAULT,
        );

        let layer_prepared = prepare_atlas(&mut layer_geo, &static_lights, density, &[]).unwrap();
        let (layer_bvh, layer_prims, _) = build_bvh(&layer_geo).unwrap();
        let shared = SharedAtlas {
            charts: &layer_prepared.charts,
            placements: &layer_prepared.placements,
            atlas_width: layer_prepared.atlas_width,
            atlas_height: layer_prepared.atlas_height,
            layout: &layer_prepared.layout,
        };
        let layers: Vec<Vec<LightmapLayer>> = layer_lights
            .iter()
            .map(|light| {
                bake_light_layer(
                    light,
                    &shared,
                    &layer_bvh,
                    &layer_prims,
                    &layer_geo,
                    AREA_SAMPLES,
                    PENUMBRA_FLOOR_DEFAULT,
                    ExactSkips::ON,
                    &BakeControl::unrestricted(),
                )
            })
            .collect();
        let light_layers: Vec<_> = layer_lights
            .iter()
            .zip(&layers)
            .flat_map(|(&light, partitions)| {
                partitions.iter().map(move |partition| (light, partition))
            })
            .collect();
        let mut composite = composite_layers(&light_layers, &shared);
        composite.dilate();

        assert_eq!(
            mono_atlas, composite,
            "fixture {name}: per-light composite must equal the monolithic atlas bit-for-bit"
        );
    }
}

// -----------------------------------------------------------------------
// Second-level "lightmap_section" cache behaviors, mirroring the layer
// suite above. These protect the warm no-edit rebuild (section hit → one
// decode, no layer reads / composite / encode) and the section-key
// invalidation coupling that the production pipeline relies on.

use postretro_level_format::lightmap::LightmapSection;

/// Build the section cache key the same way the lightmap stage's section memo
/// (`pipeline/lightmap_stage/section_memo.rs`) does:
/// fold the ordered per-light `layer_input_hash` set through
/// `section_input_hash`, then `CacheKey::new("lightmap_section", ...)`.
/// Mirrors the existing `layer_key` helper so the section tests assert on
/// the production key derivation, not a test-only reimplementation.
fn section_key(
    layer_input_hashes: &[[u8; 32]],
    shared: &SharedAtlas<'_>,
    density: f32,
    uncompressed_irradiance: bool,
) -> CacheKey {
    let h = section_input_hash(
        layer_input_hashes.iter().copied(),
        shared,
        density,
        uncompressed_irradiance,
        crate::lightmap_bake::DIRECTION_TEXEL_SCALE,
        TEXEL_STEP_THRESHOLD,
        &[],
        TRACER_EPOCH,
        postretro_level_format::coded_plane::CodecIdentity::current(
            postretro_level_format::coded_plane::BlockCodec::Zstd,
        ),
    );
    CacheKey::new("lightmap_section", LIGHTMAP_SECTION_VERSION, &h)
}

// The section memo key folds the codec identity, so a cached id 22
// written by another codec, zstd level or zstd library version is never
// reused.
#[test]
fn section_key_changes_with_codec_zstd_level_and_version() {
    use postretro_level_format::coded_plane::{BlockCodec, CodecIdentity};
    let charts = [Chart {
        origin: Vec3::ZERO,
        u_axis: Vec3::X,
        v_axis: Vec3::Z,
        uv_min: [0.0, 0.0],
        uv_extent: [1.0, 1.0],
        normal: Vec3::Y,
        width_texels: 5,
        height_texels: 5,
        leaf_index: 0,
        window: None,
    }];
    let placements = [ChartPlacement {
        x: 0,
        y: 0,
        layer: 0,
        transposed: false,
    }];
    let shared = SharedAtlas {
        charts: &charts,
        placements: &placements,
        atlas_width: 64,
        atlas_height: 64,
        layout: &BlockLayout::whole_layers(64, 64, &placements, 2),
    };
    let key = |codec| {
        section_input_hash(
            [[0x5a; 32]].into_iter(),
            &shared,
            DENSITY,
            false,
            crate::lightmap_bake::DIRECTION_TEXEL_SCALE,
            TEXEL_STEP_THRESHOLD,
            &[],
            TRACER_EPOCH,
            codec,
        )
    };
    let current = CodecIdentity::current(BlockCodec::Zstd);
    let reference = key(current);
    assert_eq!(reference, key(current));
    for other in [
        CodecIdentity::current(BlockCodec::Raw),
        CodecIdentity {
            level: current.level + 1,
            ..current
        },
        CodecIdentity {
            zstd_version: current.zstd_version + 1,
            ..current
        },
    ] {
        assert_ne!(reference, key(other), "{other:?}");
    }
}

#[test]
fn direction_texel_scale_rekeys_section_without_rekeying_light_layers() {
    // The layer hash represents an already-baked full-resolution light
    // contribution. Direction coarsening occurs only during section encode,
    // so the two builds must retain this exact layer key while their
    // composited-section keys differ.
    let layer_input_hashes = [[0x5a; 32]];
    let charts = [Chart {
        origin: Vec3::ZERO,
        u_axis: Vec3::X,
        v_axis: Vec3::Z,
        uv_min: [0.0, 0.0],
        uv_extent: [1.0, 1.0],
        normal: Vec3::Y,
        width_texels: 5,
        height_texels: 5,
        leaf_index: 0,
        window: None,
    }];
    let placements = [ChartPlacement {
        x: 0,
        y: 0,
        layer: 0,
        transposed: false,
    }];
    let shared = SharedAtlas {
        charts: &charts,
        placements: &placements,
        atlas_width: 64,
        atlas_height: 64,
        layout: &BlockLayout::whole_layers(64, 64, &placements, 2),
    };
    let at_scale_two = CacheKey::new(
        "lightmap_section",
        LIGHTMAP_SECTION_VERSION,
        &section_input_hash(
            layer_input_hashes.iter().copied(),
            &shared,
            DENSITY,
            true,
            2,
            TEXEL_STEP_THRESHOLD,
            &[],
            TRACER_EPOCH,
            postretro_level_format::coded_plane::CodecIdentity::current(
                postretro_level_format::coded_plane::BlockCodec::Zstd,
            ),
        ),
    );
    let at_scale_one = CacheKey::new(
        "lightmap_section",
        LIGHTMAP_SECTION_VERSION,
        &section_input_hash(
            layer_input_hashes.iter().copied(),
            &shared,
            DENSITY,
            true,
            1,
            TEXEL_STEP_THRESHOLD,
            &[],
            TRACER_EPOCH,
            postretro_level_format::coded_plane::CodecIdentity::current(
                postretro_level_format::coded_plane::BlockCodec::Zstd,
            ),
        ),
    );
    assert_ne!(
        at_scale_two.as_filename(),
        at_scale_one.as_filename(),
        "changing only direction scale must re-key the warm section memo"
    );

    let dir = fresh_cache_dir("section_direction_scale");
    let cache = StageCache::new(&dir).expect("cache dir");
    cache.put(&at_scale_two, b"scale-two-section");
    assert!(
        cache.get(&at_scale_one).is_none(),
        "a factor-1 rebuild must miss a factor-2 section memo"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn all_sdf_section_cache_rekeys_when_prepared_dimensions_change() {
    // Regression: the empty layer-hash list previously let an all-Sdf
    // fallback from prepared layout A alias layout B even though its bytes
    // are dimension-dependent.
    let charts = [Chart {
        origin: Vec3::ZERO,
        u_axis: Vec3::X,
        v_axis: Vec3::Z,
        uv_min: [0.0, 0.0],
        uv_extent: [1.0, 1.0],
        normal: Vec3::Y,
        width_texels: 5,
        height_texels: 5,
        leaf_index: 0,
        window: None,
    }];
    let placements = [ChartPlacement {
        x: 0,
        y: 0,
        layer: 0,
        transposed: false,
    }];
    let layout_a = SharedAtlas {
        charts: &charts,
        placements: &placements,
        atlas_width: 64,
        atlas_height: 64,
        layout: &BlockLayout::whole_layers(64, 64, &placements, 2),
    };
    let layout_b = SharedAtlas {
        charts: &charts,
        placements: &placements,
        atlas_width: 128,
        atlas_height: 64,
        layout: &BlockLayout::whole_layers(128, 64, &placements, 2),
    };
    let key_a = section_key(&[], &layout_a, DENSITY, true);
    let key_b = section_key(&[], &layout_b, DENSITY, true);
    assert_ne!(key_a.as_filename(), key_b.as_filename());

    let dir = fresh_cache_dir("all_sdf_layout_change");
    let cache = StageCache::new(&dir).expect("cache dir");
    cache.put(&key_a, b"layout-a-section");
    assert!(
        cache.get(&key_b).is_none(),
        "layout B must miss a fallback section memo written for layout A"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Exercise the production warm fold: for each atlas layer, bake/load one
/// light partition at a time in global light order, fold it, then
/// dilate/encode/append that plane before advancing to the next one.
fn compose_section(
    lights: &[&MapLight],
    shared: &SharedAtlas<'_>,
    bvh: &bvh::bvh::Bvh<f32, 3>,
    prims: &[BvhPrimitive],
    geo: &GeometryResult,
) -> LightmapSection {
    compose_section_with_format(lights, shared, bvh, prims, geo, true)
}

#[allow(clippy::too_many_arguments)]
fn compose_section_with_format(
    lights: &[&MapLight],
    shared: &SharedAtlas<'_>,
    bvh: &bvh::bvh::Bvh<f32, 3>,
    prims: &[BvhPrimitive],
    geo: &GeometryResult,
    uncompressed_irradiance: bool,
) -> LightmapSection {
    let control = BakeControl::unrestricted();
    let mut builder = crate::lightmap_bake::BlockSectionBuilder::new(
        shared.layout,
        uncompressed_irradiance,
        postretro_level_format::coded_plane::BlockCodec::Raw,
    );
    for target_layer in 0..atlas_layer_count(shared) {
        let mut plane = if lights.is_empty() {
            empty_composite(shared.atlas_width, shared.atlas_height)
        } else {
            let mut accumulator =
                IncrementalLayerAccumulator::for_atlas_layer(shared, target_layer);
            for light in lights {
                let partition = bake_light_layer_controlled(
                    light,
                    shared,
                    bvh,
                    prims,
                    geo,
                    target_layer,
                    AREA_SAMPLES,
                    PENUMBRA_FLOOR_DEFAULT,
                    ExactSkips::ON,
                    &control,
                );
                accumulator.fold_partition(light, &partition, shared);
            }
            accumulator.finish()
        };
        plane.dilate();
        builder.push_layer(target_layer, &plane);
    }
    builder.finish()
}

/// Compute the filtered direct-lightmap light set + their ordered
/// `layer_input_hash`es exactly as the warm path does (global static order,
/// `Sdf` dropped). Returned alongside the light refs so a test can key the
/// section and bake from the same ordering.
fn layer_input_hashes(
    light_refs: &[&MapLight],
    shared: &SharedAtlas<'_>,
    prims: &[BvhPrimitive],
    geo: &GeometryResult,
) -> Vec<[u8; 32]> {
    (0..atlas_layer_count(shared))
        .flat_map(|target_layer| {
            light_refs.iter().map(move |light| {
                layer_input_hash(
                    light,
                    shared,
                    prims,
                    geo,
                    DENSITY,
                    AREA_SAMPLES,
                    PENUMBRA_FLOOR_DEFAULT,
                    TRACER_EPOCH,
                    target_layer,
                )
            })
        })
        .collect()
}

/// Round-trip skip (section level): with a real `StageCache`, the first
/// build is a section miss → recompose → `put`; the second build serves the
/// section from cache (`get` + `from_bytes`) and reads NO per-light layer
/// blob. Asserts the cached section decodes, equals the original, and the
/// section key is identical across builds. Section-level mirror of
/// `layer_cache_round_trip_skips_rebake`.
#[test]
fn section_cache_round_trip_skips_recompose() {
    let mut geo = two_quad_geometry();
    let lights = vec![
        point_light([0.5, 1.0, 0.5], 5.0),
        point_light([3.5, 1.0, 0.5], 5.0),
        directional_light(),
    ];
    let static_lights = crate::light_namespaces::StaticBakedLights::from_lights(&lights);
    let light_refs: Vec<&MapLight> = static_lights.entries().iter().map(|e| e.light).collect();
    let prepared = prepare_atlas(&mut geo, &static_lights, DENSITY, &[]).unwrap();
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };

    let hashes = layer_input_hashes(&light_refs, &shared, &prims, &geo);
    let key_build1 = section_key(&hashes, &shared, DENSITY, true);

    let dir = fresh_cache_dir("section_roundtrip");
    let cache = StageCache::new(&dir).expect("cache dir");

    // First build: section miss → recompose → put.
    assert!(
        cache.get(&key_build1).is_none(),
        "first build must miss the section key"
    );
    let composed = compose_section(&light_refs, &shared, &bvh, &prims, &geo);
    cache.put(&key_build1, &composed.to_bytes());

    // Second build: same key, section hits and decodes — no layer blob read.
    let key_build2 = section_key(&hashes, &shared, DENSITY, true);
    assert_eq!(
        key_build1.as_filename(),
        key_build2.as_filename(),
        "an unchanged build must derive the identical section key"
    );
    let bytes = cache
        .get(&key_build2)
        .expect("second build must hit the section");
    let decoded = LightmapSection::from_bytes(&bytes).expect("cached section must decode");
    assert_eq!(
        decoded, composed,
        "the hit-path section must equal the originally composited section"
    );

    // No layer blob was ever written: only the section entry exists on disk.
    let layer_key0 = CacheKey::new("lightmap_layer", LAYER_FORMAT_VERSION, &hashes[0]);
    assert!(
        cache.get(&layer_key0).is_none(),
        "the section round-trip must not read or write any per-light layer blob"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cached_section_validation_covers_current_block_layout_and_encode_config() {
    let mut geo = two_quad_geometry();
    let lights = vec![point_light([0.5, 1.0, 0.5], 5.0)];
    let static_lights = crate::light_namespaces::StaticBakedLights::from_lights(&lights);
    let light_refs: Vec<&MapLight> = static_lights.entries().iter().map(|e| e.light).collect();
    let prepared = prepare_atlas(&mut geo, &static_lights, DENSITY, &[]).unwrap();
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };
    let expected = compose_section(&light_refs, &shared, &bvh, &prims, &geo);
    let validate =
        |section: &LightmapSection| validate_cached_lightmap_section(section, &shared, true);
    validate(&expected).expect("freshly composed section matches current inputs");

    let mut stale = expected.clone();
    stale.direction_texel_scale *= 2;
    assert!(validate(&stale).is_err(), "direction scale");
    let mut stale = expected.clone();
    stale.irradiance_format = postretro_level_format::lightmap::IRRADIANCE_FORMAT_BC6H;
    assert!(validate(&stale).is_err(), "irradiance format");
    let mut stale = expected.clone();
    stale.mode = postretro_level_format::lightmap::LightmapMode::Unshadowed;
    assert!(validate(&stale).is_err(), "mode");
    let mut stale = expected.clone();
    stale.blocks.pop();
    assert!(validate(&stale).is_err(), "block count");
    let mut stale = expected.clone();
    stale.blocks[0].width += 4;
    assert!(validate(&stale).is_err(), "block extent");
    let mut stale = expected.clone();
    stale.blocks[0].cell_id += 7;
    assert!(validate(&stale).is_err(), "block cell");
}

#[test]
fn mismatched_decoded_section_cache_hit_soft_misses_and_recomposes() {
    let mut geo = two_quad_geometry();
    let lights = vec![point_light([0.5, 1.0, 0.5], 5.0)];
    let static_lights = crate::light_namespaces::StaticBakedLights::from_lights(&lights);
    let light_refs: Vec<&MapLight> = static_lights.entries().iter().map(|e| e.light).collect();
    let prepared = prepare_atlas(&mut geo, &static_lights, DENSITY, &[]).unwrap();
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };
    let hashes = layer_input_hashes(&light_refs, &shared, &prims, &geo);
    let key = section_key(&hashes, &shared, DENSITY, true);
    let expected = compose_section(&light_refs, &shared, &bvh, &prims, &geo);
    let mut stale = expected.clone();
    stale.direction_texel_scale *= 2;

    let dir = fresh_cache_dir("section_metadata_soft_miss");
    let cache = StageCache::new(&dir).expect("cache dir");
    cache.put(&key, &stale.to_bytes());
    let recovered = cache
        .get(&key)
        .and_then(|bytes| LightmapSection::from_bytes(&bytes).ok())
        .and_then(|section| {
            validate_cached_lightmap_section(&section, &shared, true)
                .ok()
                .map(|()| section)
        })
        .unwrap_or_else(|| compose_section(&light_refs, &shared, &bvh, &prims, &geo));
    assert_eq!(recovered, expected);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Single-light edit: editing one light changes its `layer_input_hash`,
/// hence the section key (a miss → recompose), while every OTHER light's
/// layer key is unchanged (those layers still hit). Section-level proxy for
/// the plan's primary correctness criterion. Mirror of
/// `single_light_edit_invalidates_only_its_own_layer`.
#[test]
fn single_light_edit_changes_section_key_but_not_unedited_layer_key() {
    let mut geo = two_quad_geometry();
    // Well-separated lights so the edit to one is outside the other's slice.
    let lights = vec![
        point_light([0.5, 1.0, 0.5], 1.0),
        point_light([3.5, 1.0, 0.5], 1.0),
    ];
    let static_lights = crate::light_namespaces::StaticBakedLights::from_lights(&lights);
    let light_refs: Vec<&MapLight> = static_lights.entries().iter().map(|e| e.light).collect();
    let prepared = prepare_atlas(&mut geo, &static_lights, DENSITY, &[]).unwrap();
    let (_, prims, _) = build_bvh(&geo).unwrap();
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };

    let base_hashes = layer_input_hashes(&light_refs, &shared, &prims, &geo);
    let base_section = section_key(&base_hashes, &shared, DENSITY, true).as_filename();
    let base_layer1 =
        CacheKey::new("lightmap_layer", LAYER_FORMAT_VERSION, &base_hashes[1]).as_filename();

    // Edit only the first light's color.
    let mut edited = lights.clone();
    edited[0].color = [0.3, 0.3, 0.3];
    let edited_static = crate::light_namespaces::StaticBakedLights::from_lights(&edited);
    let edited_refs: Vec<&MapLight> = edited_static.entries().iter().map(|e| e.light).collect();
    let edited_hashes = layer_input_hashes(&edited_refs, &shared, &prims, &geo);
    let edited_section = section_key(&edited_hashes, &shared, DENSITY, true).as_filename();
    let edited_layer1 =
        CacheKey::new("lightmap_layer", LAYER_FORMAT_VERSION, &edited_hashes[1]).as_filename();

    assert_ne!(
        base_section, edited_section,
        "editing a light must change the section key (section miss → recompose)"
    );
    assert_eq!(
        base_layer1, edited_layer1,
        "an unedited light's layer key must be unchanged (it still hits)"
    );
}

/// Corruption recovery (section level): a present-but-undecodable
/// `lightmap_section` entry — written through the cache so its length/hash
/// check passes, but whose bytes `LightmapSection::from_bytes` rejects — is
/// treated as a miss, so the pipeline recomposes. Asserts the recovered
/// section equals the originally-composited one. Mirror of
/// `corrupt_layer_entry_is_discarded_and_rebaked`, exercising the
/// `get`-succeeds-but-`from_bytes`-fails branch guarded by `pipeline/lightmap_stage/section_memo.rs`.
#[test]
fn corrupt_section_entry_is_discarded_and_recomposed() {
    let mut geo = two_quad_geometry();
    let lights = vec![
        point_light([0.5, 1.0, 0.5], 5.0),
        point_light([3.5, 1.0, 0.5], 5.0),
    ];
    let static_lights = crate::light_namespaces::StaticBakedLights::from_lights(&lights);
    let light_refs: Vec<&MapLight> = static_lights.entries().iter().map(|e| e.light).collect();
    let prepared = prepare_atlas(&mut geo, &static_lights, DENSITY, &[]).unwrap();
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };

    let hashes = layer_input_hashes(&light_refs, &shared, &prims, &geo);
    let key = section_key(&hashes, &shared, DENSITY, true);
    let original = compose_section(&light_refs, &shared, &bvh, &prims, &geo);

    let dir = fresh_cache_dir("section_corrupt");
    let cache = StageCache::new(&dir).expect("cache dir");
    // Store a blob that PASSES the cache's length/hash check (it is `put`
    // through the cache) but is too short for `LightmapSection::from_bytes`
    // to parse — the exact format skew the pipeline recovers from.
    cache.put(&key, b"not a valid lightmap section blob");

    let recovered = match cache
        .get(&key)
        .and_then(|bytes| LightmapSection::from_bytes(&bytes).ok())
    {
        Some(section) => section,
        None => compose_section(&light_refs, &shared, &bvh, &prims, &geo),
    };
    assert_eq!(
        original, recovered,
        "recompose after a corrupt section entry must reproduce the original section"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// `--cache-dir` redirect (section level): a `StageCache` opened on an
/// override directory writes the `lightmap_section` entry under that path.
/// Mirror of `cache_dir_override_places_entries_under_override`.
#[test]
fn cache_dir_override_places_section_entry_under_override() {
    let mut geo = two_quad_geometry();
    let lights = vec![point_light([0.5, 1.0, 0.5], 5.0)];
    let static_lights = crate::light_namespaces::StaticBakedLights::from_lights(&lights);
    let light_refs: Vec<&MapLight> = static_lights.entries().iter().map(|e| e.light).collect();
    let prepared = prepare_atlas(&mut geo, &static_lights, DENSITY, &[]).unwrap();
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };

    let hashes = layer_input_hashes(&light_refs, &shared, &prims, &geo);
    let key = section_key(&hashes, &shared, DENSITY, true);
    let section = compose_section(&light_refs, &shared, &bvh, &prims, &geo);

    let dir = fresh_cache_dir("section_override");
    let cache = StageCache::new(&dir).expect("cache dir");
    cache.put(&key, &section.to_bytes());

    let entry = dir.join(key.as_filename());
    assert!(
        entry.is_file(),
        "section entry must land under the override dir: {}",
        entry.display()
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// `--no-cache` bypass (section level): the section key is only ever
/// consulted when a `StageCache` exists. With no cache, the warm branch is
/// not entered at all (`pipeline/lightmap_stage/section_memo.rs` derives the section key only
/// when a `StageCache` exists), so no section entry is created.
/// A clean unit assertion for "no cache → no entry" is to open a cache dir,
/// derive the key WITHOUT putting anything (modeling the no-cache control
/// flow that never reaches `put`), and confirm the entry does not exist.
#[test]
fn no_cache_path_writes_no_section_entry() {
    let mut geo = two_quad_geometry();
    let lights = vec![point_light([0.5, 1.0, 0.5], 5.0)];
    let static_lights = crate::light_namespaces::StaticBakedLights::from_lights(&lights);
    let light_refs: Vec<&MapLight> = static_lights.entries().iter().map(|e| e.light).collect();
    let prepared = prepare_atlas(&mut geo, &static_lights, DENSITY, &[]).unwrap();
    let (_, prims, _) = build_bvh(&geo).unwrap();
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };

    let hashes = layer_input_hashes(&light_refs, &shared, &prims, &geo);
    let key = section_key(&hashes, &shared, DENSITY, true);

    // No-cache control flow: the key is derivable, but with the section-cache
    // block skipped nothing is ever `put`. Model that by never calling `put`.
    let dir = fresh_cache_dir("section_nocache");
    let cache = StageCache::new(&dir).expect("cache dir");
    let entry = dir.join(key.as_filename());
    assert!(
        !entry.is_file(),
        "no section entry may exist when the warm path never puts one"
    );
    assert!(
        cache.get(&key).is_none(),
        "a section key must miss when no entry was written"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// Add / remove / reorder invalidation: each mutation changes the folded
/// `layer_input_hash` set (its length and/or order), so the section key
/// changes versus the two-light baseline. Reorder is the subtle case — the
/// fold concatenates the hashes in order, so the same two hashes in swapped
/// order must still yield a different key.
#[test]
fn section_key_changes_on_add_remove_and_reorder() {
    let mut geo = two_quad_geometry();
    let lights = vec![
        point_light([0.5, 1.0, 0.5], 5.0),
        point_light([3.5, 1.0, 0.5], 5.0),
    ];
    let static_lights = crate::light_namespaces::StaticBakedLights::from_lights(&lights);
    let light_refs: Vec<&MapLight> = static_lights.entries().iter().map(|e| e.light).collect();
    let prepared = prepare_atlas(&mut geo, &static_lights, DENSITY, &[]).unwrap();
    let (_, prims, _) = build_bvh(&geo).unwrap();
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };

    let base = layer_input_hashes(&light_refs, &shared, &prims, &geo);
    let base_key = section_key(&base, &shared, DENSITY, true).as_filename();

    // Add a light: a third hash extends the fold.
    let mut added = base.clone();
    added.push(layer_input_hash(
        &point_light([2.0, 1.0, 0.5], 5.0),
        &shared,
        &prims,
        &geo,
        DENSITY,
        AREA_SAMPLES,
        PENUMBRA_FLOOR_DEFAULT,
        TRACER_EPOCH,
        0,
    ));
    assert_ne!(
        base_key,
        section_key(&added, &shared, DENSITY, true).as_filename(),
        "adding a light must change the section key"
    );

    // Remove a light: drop the second hash.
    let removed = vec![base[0]];
    assert_ne!(
        base_key,
        section_key(&removed, &shared, DENSITY, true).as_filename(),
        "removing a light must change the section key"
    );

    // Reorder: swap the two hashes. Same set, different concatenation order.
    let reordered = vec![base[1], base[0]];
    assert_ne!(
        base_key,
        section_key(&reordered, &shared, DENSITY, true).as_filename(),
        "reordering lights must change the section key (the fold is ordered)"
    );
    // Guard against an accidental commutative fold: the swap must NOT be a
    // no-op even though the hash multiset is identical.
    assert_ne!(
        base[0], base[1],
        "the two lights must have distinct layer hashes for the reorder check to bite"
    );
}

/// `--soft-shadow-samples` change → section miss: the sample count folds
/// into every `layer_input_hash` (as `area_sample_count`), hence into the
/// section key. Two different sample counts must yield different keys.
#[test]
fn section_key_changes_when_soft_shadow_samples_change() {
    let mut geo = two_quad_geometry();
    let lights = vec![point_light([0.5, 1.0, 0.5], 5.0)];
    let static_lights = crate::light_namespaces::StaticBakedLights::from_lights(&lights);
    let light_refs: Vec<&MapLight> = static_lights.entries().iter().map(|e| e.light).collect();
    let prepared = prepare_atlas(&mut geo, &static_lights, DENSITY, &[]).unwrap();
    let (_, prims, _) = build_bvh(&geo).unwrap();
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };

    let samples_a = 16u32;
    let samples_b = 32u32;
    let hashes_a: Vec<[u8; 32]> = light_refs
        .iter()
        .map(|l| {
            layer_input_hash(
                l,
                &shared,
                &prims,
                &geo,
                DENSITY,
                samples_a,
                PENUMBRA_FLOOR_DEFAULT,
                TRACER_EPOCH,
                0,
            )
        })
        .collect();
    let hashes_b: Vec<[u8; 32]> = light_refs
        .iter()
        .map(|l| {
            layer_input_hash(
                l,
                &shared,
                &prims,
                &geo,
                DENSITY,
                samples_b,
                PENUMBRA_FLOOR_DEFAULT,
                TRACER_EPOCH,
                0,
            )
        })
        .collect();

    assert_ne!(
        section_key(&hashes_a, &shared, DENSITY, true).as_filename(),
        section_key(&hashes_b, &shared, DENSITY, true).as_filename(),
        "changing --soft-shadow-samples must change the section key (section miss)"
    );
}

// --- chart coverage cull ---------------------------------------------------

/// Whether the direct term covers any interior texel of `chart`, at the
/// positions and normal the walk reads.
fn any_texel_covered(light: &MapLight, chart: &Chart) -> bool {
    let (width, height) = chart_interior_dims(chart);
    (0..height).any(|ty| {
        (0..width).any(|tx| {
            light_texel_is_covered(
                light,
                chart_texel_world_position(chart, tx, ty),
                chart.normal,
            )
        })
    })
}

fn unit(v: [f32; 3]) -> Vec3 {
    let v = Vec3::from(v);
    if v.length_squared() < 1.0e-4 {
        Vec3::Y
    } else {
        v.normalize()
    }
}

/// A `width × height` interior chart of `pitch` m texels, its u axis along
/// `u`, its normal leaning off the face by `lean` toward u (as a vertex normal
/// may), v as chart planning derives it, and with `window` a sub-chart at
/// that texel of a parent grid two texels larger each way.
#[allow(clippy::too_many_arguments)]
fn cull_chart(
    origin: [f32; 3],
    u: [f32; 3],
    across: [f32; 3],
    lean: f32,
    uv_min: [f32; 2],
    pitch: f32,
    [width, height]: [u32; 2],
    window: Option<[u32; 2]>,
) -> Chart {
    let u_axis = unit(u);
    let face = u_axis.cross(unit(across));
    let face_normal = if face.length_squared() < 1.0e-4 {
        u_axis.any_orthonormal_vector()
    } else {
        face.normalize()
    };
    let normal = (face_normal + u_axis * lean).normalize();
    let padding = crate::chart_raster::CHART_PADDING_TEXELS;
    let parent = window.map(|origin| [width + origin[0] + 2, height + origin[1] + 2]);
    Chart {
        origin: Vec3::from(origin),
        u_axis,
        v_axis: normal.cross(u_axis).normalize(),
        uv_min,
        uv_extent: [pitch * width as f32, pitch * height as f32],
        normal,
        width_texels: width + 2 * padding,
        height_texels: height + 2 * padding,
        leaf_index: 0,
        window: window
            .zip(parent)
            .map(|(origin, grid)| crate::lightmap_bake::ChartWindow {
                grid_uv_min: uv_min,
                grid_uv_extent: [pitch * grid[0] as f32, pitch * grid[1] as f32],
                grid_interior: grid,
                origin,
            }),
    }
}

proptest::proptest! {
    // A pair the chart coverage cull drops has no covered texel: points,
    // spots and suns of any falloff and cone, against charts of any frame,
    // normal lean, size and sub-chart window, the light placed near the
    // chart's plane, range and cone edges as often as far from them.
    #[test]
    fn chart_cull_drops_only_pairs_with_no_covered_texel(
        chart_origin in proptest::array::uniform3(-200.0f32..200.0),
        u in proptest::array::uniform3(-1.0f32..1.0),
        across in proptest::array::uniform3(-1.0f32..1.0),
        lean in proptest::prop_oneof![proptest::strategy::Just(0.0f32), -0.3f32..0.3],
        uv_min in proptest::array::uniform2(-20.0f32..20.0),
        pitch in 0.05f32..1.0,
        size in proptest::array::uniform2(1u32..12),
        window in proptest::option::of(proptest::array::uniform2(0u32..4)),
        at in proptest::array::uniform2(-0.3f32..1.3),
        height in proptest::prop_oneof![-0.01f32..0.01, -6.0f32..6.0],
        kind in 0u8..3,
        model in 0u8..3,
        range_scale in proptest::prop_oneof![0.999f32..1.001, 0.2f32..2.0],
        aim in proptest::array::uniform3(-1.0f32..1.0),
        outer in proptest::prop_oneof![0.005f32..1.0, -0.5f32..2.0],
        authored_cone in proptest::prelude::any::<bool>(),
    ) {
        let chart = cull_chart(chart_origin, u, across, lean, uv_min, pitch, size, window);
        let (width, height_texels) = chart_interior_dims(&chart);
        let on_chart = chart_texel_world_position(
            &chart,
            ((width - 1) as f32 * at[0]).round() as i32,
            ((height_texels - 1) as f32 * at[1]).round() as i32,
        ) + chart.u_axis * (at[0] - at[0].clamp(0.0, 1.0)) * 4.0;
        let origin = on_chart + chart.normal * height;
        let mut light = point_light(origin.as_dvec3().to_array(), 1.0);
        light.light_type = [LightType::Point, LightType::Spot, LightType::Directional][kind as usize];
        light.falloff_model =
            [FalloffModel::Linear, FalloffModel::InverseDistance, FalloffModel::InverseSquared]
                [model as usize];
        light.falloff_range = origin.distance(chart_texel_world_position(&chart, 0, 0)) * range_scale;
        if authored_cone {
            light.cone_direction = Some(aim);
            light.cone_angle_inner = Some(outer * 0.5);
            light.cone_angle_outer = Some(outer);
        } else if kind == 2 {
            light.cone_direction = Some(aim);
        }
        if !chart_may_cover(&light, &chart) {
            proptest::prop_assert!(
                !any_texel_covered(&light, &chart),
                "dropped a pair that covers a texel: {light:?} {chart:?}"
            );
        }
    }
}

/// Every bit of a folded plane: irradiance, direction, coverage and the
/// transposed mask.
fn plane_bits(atlas: &CompositedAtlas) -> (Vec<u32>, Vec<[u32; 3]>, Vec<bool>, Vec<bool>) {
    (
        atlas
            .irradiance
            .iter()
            .map(|value| value.to_bits())
            .collect(),
        atlas
            .direction
            .iter()
            .map(|dir| dir.to_array().map(f32::to_bits))
            .collect(),
        atlas.coverage.clone(),
        atlas.transposed.clone(),
    )
}

// F1: the fused walk skips a partition whose records are all at or below
// zero, and only such a one: NaN is visible, as the fold reads it.
#[test]
fn a_layer_holds_no_visible_record_only_when_every_record_is_at_or_below_zero() {
    let layer = |visibilities: &[f32]| LightmapLayer {
        atlas_width: 4,
        atlas_height: 4,
        layer_count: 1,
        target_layer: 0,
        texels: visibilities
            .iter()
            .enumerate()
            .map(|(idx, &raw_visibility)| LayerTexel {
                idx: idx as u32,
                raw_visibility,
            })
            .collect(),
    };
    assert!(layer(&[]).holds_no_visible_record(), "no record at all");
    assert!(layer(&[0.0, -0.0, 0.0]).holds_no_visible_record());
    assert!(!layer(&[0.0, f32::NAN]).holds_no_visible_record(), "NaN");
    assert!(!layer(&[0.0, f32::from_bits(1)]).holds_no_visible_record());
    assert!(!layer(&[1.0]).holds_no_visible_record());
}

// F1: folding a partition with no visible record leaves every bit of the
// plane as it was, first in light order or between lit ones, so skipping it
// changes no byte; a partition whose only nonzero record is NaN changes the
// plane, so it is still folded.
#[test]
fn folding_a_partition_with_no_visible_record_leaves_the_plane_bit_identical() {
    let mut geo = two_quad_geometry();
    let lights = vec![
        point_light([0.5, 1.0, 0.5], 5.0),
        point_light([3.5, 1.0, 0.5], 5.0),
        directional_light(),
    ];
    let static_lights = crate::light_namespaces::StaticBakedLights::from_lights(&lights);
    let prepared = prepare_atlas(&mut geo, &static_lights, DENSITY, &[]).unwrap();
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };
    let partitions: Vec<LightmapLayer> = lights
        .iter()
        .map(|light| {
            bake_light_layer_controlled(
                light,
                &shared,
                &bvh,
                &prims,
                &geo,
                0,
                AREA_SAMPLES,
                PENUMBRA_FLOOR_DEFAULT,
                ExactSkips::ON,
                &BakeControl::unrestricted(),
            )
        })
        .collect();
    assert!(
        partitions
            .iter()
            .all(|partition| !partition.texels.is_empty())
    );
    // The second light's records, every one occluded.
    let mut occluded = partitions[1].clone();
    for (n, texel) in occluded.texels.iter_mut().enumerate() {
        texel.raw_visibility = if n % 2 == 0 { 0.0 } else { -0.0 };
    }
    assert!(occluded.holds_no_visible_record());
    let fold = |order: &[(&MapLight, &LightmapLayer)]| {
        let mut accumulator = IncrementalLayerAccumulator::for_atlas_layer(&shared, 0);
        for (light, partition) in order {
            accumulator.fold_partition(light, partition, &shared);
        }
        plane_bits(&accumulator.finish())
    };
    let without = fold(&[(&lights[0], &partitions[0]), (&lights[2], &partitions[2])]);
    assert_eq!(
        fold(&[
            (&lights[0], &partitions[0]),
            (&lights[1], &occluded),
            (&lights[2], &partitions[2]),
        ]),
        without,
        "between lit partitions"
    );
    assert_eq!(
        fold(&[
            (&lights[1], &occluded),
            (&lights[0], &partitions[0]),
            (&lights[2], &partitions[2]),
        ]),
        without,
        "first, onto the zeroed plane"
    );

    let mut nan = occluded.clone();
    nan.texels[0].raw_visibility = f32::NAN;
    assert!(!nan.holds_no_visible_record());
    assert_ne!(
        fold(&[
            (&lights[0], &partitions[0]),
            (&lights[1], &nan),
            (&lights[2], &partitions[2]),
        ]),
        without,
        "a NaN record reaches the plane, so it is folded"
    );
}
