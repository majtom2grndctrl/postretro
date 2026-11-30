// Tests for the billboard direct-scatter bakes (ids 47, 48).
// See: context/lib/build_pipeline.md §PRL section IDs

use std::collections::HashSet;

use glam::DVec3;
use postretro_level_format::geometry::{FaceMeta, GeometrySection, Vertex};
use postretro_level_format::texture_names::TextureNamesSection;

use super::*;
use crate::bvh_build::build_bvh;
use crate::geometry::{FaceIndexRange, GeometryResult};
use crate::light_namespaces::StaticBakedLights;
use crate::map_data::ShadowType;
use crate::map_data::{FalloffModel, LightAnimation, LightType};
use crate::partition::{Aabb as CompilerAabb, BspLeaf, BspTree};
use crate::ray_traversal::RAY_EPSILON;
use postretro_level_format::animated_billboard_direct_scatter_delta_volumes::AnimatedBillboardDirectScatterDeltaVolumesSection;
use postretro_level_format::animated_direct_sh_delta_volumes::AnimatedDirectShDeltaVolumesSection;

fn light(light_type: LightType) -> MapLight {
    MapLight {
        origin: DVec3::new(0.0, 0.0, 4.0),
        carrier: String::new(),
        light_type,
        intensity: 2.0,
        color: [0.5, 1.0, 0.25],
        falloff_model: FalloffModel::Linear,
        falloff_range: 10.0,
        light_size: 0.0,
        angular_diameter: 0.0,
        cone_angle_inner: None,
        cone_angle_outer: None,
        cone_direction: Some([0.0, 0.0, -1.0]),
        animation: None,
        bake_only: false,
        is_dynamic: false,
        casts_entity_shadows: false,
        is_animated: false,
        tags: Vec::new(),
        shadow_type: ShadowType::StaticLightMap,
        area: None,
    }
}

fn assert_vec3_close(actual: Vec3, expected: Vec3) {
    assert!(
        actual.abs_diff_eq(expected, 1.0e-6),
        "expected {expected:?}, got {actual:?}"
    );
}

fn cube_geometry() -> GeometryResult {
    let positions = [
        [-1.0, -1.0, -1.0],
        [1.0, -1.0, -1.0],
        [1.0, 1.0, -1.0],
        [-1.0, 1.0, -1.0],
        [-1.0, -1.0, 1.0],
        [1.0, -1.0, 1.0],
        [1.0, 1.0, 1.0],
        [-1.0, 1.0, 1.0],
    ];
    GeometryResult {
        geometry: GeometrySection {
            vertices: positions
                .into_iter()
                .map(|position| {
                    Vertex::new(
                        position,
                        [0.0, 0.0],
                        [0.0, 1.0, 0.0],
                        [1.0, 0.0, 0.0],
                        true,
                        [0.0, 0.0],
                        0,
                    )
                })
                .collect(),
            indices: vec![0, 1, 2],
            faces: vec![FaceMeta {
                leaf_index: 0,
                texture_index: 0,
            }],
        },
        texture_names: TextureNamesSection { names: Vec::new() },
        face_index_ranges: vec![FaceIndexRange {
            index_offset: 0,
            index_count: 3,
        }],
        face_ids: Vec::new(),
    }
}

fn empty_tree() -> BspTree {
    BspTree {
        nodes: Vec::new(),
        leaves: vec![BspLeaf {
            face_indices: Vec::new(),
            bounds: CompilerAabb {
                min: DVec3::splat(-100.0),
                max: DVec3::splat(100.0),
            },
            is_solid: false,
            defining_planes: Vec::new(),
        }],
    }
}

#[test]
fn visible_scatter_sums_normal_free_point_spot_and_directional_radiance() {
    let point = light(LightType::Point);
    let mut spot = light(LightType::Spot);
    spot.origin = DVec3::new(0.0, 0.0, 3.0);
    spot.cone_angle_inner = Some(0.2);
    spot.cone_angle_outer = Some(0.4);
    let mut directional = light(LightType::Directional);
    directional.origin = DVec3::ZERO;
    directional.cone_direction = Some([0.0, -1.0, 0.0]);

    let probe = Vec3::ZERO;
    let lights = [&point, &spot, &directional];
    let expected = lights.iter().fold(Vec3::ZERO, |sum, light| {
        sum + incident_radiance_at_point(light, probe)
            .expect("fixture must reach probe")
            .0
    });
    let actual = visible_radiance_sum(
        probe,
        lights
            .iter()
            .copied()
            .zip([0, 1, 2])
            .map(|(light, index)| (light, index, ProbeEarlyOut::Agreed)),
        0,
        |_, _| true,
    );

    assert_vec3_close(actual, expected);
}

#[test]
fn visible_scatter_is_zero_for_an_occluded_light() {
    let point = light(LightType::Point);
    let actual = visible_radiance_sum(
        Vec3::ZERO,
        [(&point, 0, ProbeEarlyOut::Agreed)],
        0,
        |_, _| false,
    );

    assert_vec3_close(actual, Vec3::ZERO);
}

#[test]
fn visible_scatter_bake_trace_blocks_an_occluded_light() {
    let geometry = cube_geometry();
    let (bvh, primitives, _) = build_bvh(&geometry).expect("fixture geometry must build a BVH");
    let trace_ctx = RaytracingCtx {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &primitives,
        geometry: &geometry,
    };
    let mut point = light(LightType::Point);
    point.origin = DVec3::new(0.5, -0.5, 0.0);
    let probe = Vec3::new(0.5, -0.5, -2.0);

    let actual = visible_radiance_sum(
        probe,
        [(&point, 0, ProbeEarlyOut::Agreed)],
        0,
        |from, to| segment_clear(&trace_ctx, from, to),
    );

    assert_vec3_close(actual, Vec3::ZERO);
}

#[test]
fn visible_scatter_retains_falloff_and_spot_cone_rejection() {
    let mut out_of_range = light(LightType::Point);
    out_of_range.origin = DVec3::new(0.0, 0.0, 20.0);
    let mut outside_cone = light(LightType::Spot);
    outside_cone.origin = DVec3::new(0.0, 0.0, 3.0);
    outside_cone.cone_angle_inner = Some(0.1);
    outside_cone.cone_angle_outer = Some(0.2);
    outside_cone.cone_direction = Some([1.0, 0.0, 0.0]);

    let actual = visible_radiance_sum(
        Vec3::ZERO,
        [
            (&out_of_range, 0, ProbeEarlyOut::Agreed),
            (&outside_cone, 1, ProbeEarlyOut::Agreed),
        ],
        0,
        |_, _| true,
    );
    assert_vec3_close(actual, Vec3::ZERO);
}

#[test]
fn animated_scatter_layout_copies_section_45_exactly() {
    let direct = AnimatedDirectShDeltaVolumesSection {
        affinity_factor: 4,
        affinity_dims: [2, 1, 1],
        tile_dimension: 6,
        tile_border: 1,
        animation_descriptor_indices: vec![0, u32::MAX],
        valid_probe_masks: vec![u64::MAX; 2],
        cell_levels: vec![0; 2],
        affinity_offsets: vec![0, 1, 2],
        affinity_lights: vec![0, 1],
        delta_subblocks: Vec::new(),
    };
    let scatter = AnimatedBillboardDirectScatterDeltaVolumesSection {
        animation_descriptor_indices: direct.animation_descriptor_indices.clone(),
        affinity_factor: direct.affinity_factor,
        affinity_dims: direct.affinity_dims,
        affinity_offsets: direct.affinity_offsets.clone(),
        affinity_lights: direct.affinity_lights.clone(),
        delta_rgba: vec![0; 2 * 64 * 4],
    };

    assert!(animated_layout_matches(&direct, &scatter));
    assert_eq!(scatter.delta_rgba.len(), 2 * 64 * 4);
    assert!(
        scatter
            .delta_rgba
            .as_chunks::<4>()
            .0
            .iter()
            .all(|rgba| rgba[3] == 0)
    );
}

// Regression: retained script-mutable id-45 CSR entries can have empty
// direct-SH payloads while still requiring dense 512-byte id-48 blocks.
#[test]
fn animated_scatter_compiler_cap_counts_dense_bytes_before_bake_or_cache() {
    let direct = AnimatedDirectShDeltaVolumesSection {
        affinity_factor: 4,
        affinity_dims: [2, 1, 1],
        tile_dimension: 6,
        tile_border: 1,
        animation_descriptor_indices: vec![0],
        valid_probe_masks: vec![0; 2],
        cell_levels: vec![0; 2],
        affinity_offsets: vec![0, 1, 2],
        affinity_lights: vec![0, 0],
        delta_subblocks: Vec::new(),
    };
    let encoded_bytes = AnimatedBillboardDirectScatterDeltaVolumesSection::encoded_len_for_layout(
        direct.animation_descriptor_indices.len(),
        direct.affinity_offsets.len(),
        direct.affinity_lights.len(),
    )
    .expect("fixture layout must have a finite encoded size");

    assert!(animated_scatter_layout_fits_pack_cap_with_limit(
        &direct,
        encoded_bytes,
    ));
    assert!(!animated_scatter_layout_fits_pack_cap_with_limit(
        &direct,
        encoded_bytes - 1,
    ));
    assert_eq!(encoded_bytes, 18 + 4 + 12 + 8 + 2 * 64 * 4 * 2);
}

#[test]
fn animated_scatter_bake_preserves_final_section_45_mapping_and_unit_scale() {
    // Regression: an animated-only static-light-map emitter previously
    // produced id 45 but no id 47, which cascaded into no id 48.
    let mut animated = light(LightType::Point);
    animated.animation = Some(LightAnimation {
        period: 1.0,
        phase: 0.0,
        brightness: Some(vec![0.0, 1.0]),
        color: Some(vec![[0.5, 1.0, 0.25]]),
        direction: None,
        start_active: true,
    });
    let lights = vec![animated];
    let geometry = cube_geometry();
    let (bvh, primitives, _) = build_bvh(&geometry).expect("fixture geometry must build a BVH");
    let tree = empty_tree();
    let exterior = HashSet::new();
    let static_lights = StaticBakedLights::from_lights(&lights);
    let animated_lights = AnimatedBakedLights::from_lights(&lights);
    let sh_ctx = ShBakeCtx {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &primitives,
        geometry: &geometry,
        tree: &tree,
        exterior_leaves: &exterior,
        static_lights: &static_lights,
        animated_lights: &animated_lights,
        total_light_count: lights.len(),
    };
    let inputs = BillboardDirectScatterBakeInputs {
        sh_ctx: &sh_ctx,
        portals: &[],
        animated_lights: &animated_lights,
        static_embedded_emitters: &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
        animated_embedded_emitters: &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
    };
    let direct = AnimatedDirectShDeltaVolumesSection {
        affinity_factor: 4,
        affinity_dims: [1, 1, 1],
        tile_dimension: 6,
        tile_border: 1,
        animation_descriptor_indices: vec![0],
        valid_probe_masks: vec![u64::MAX],
        cell_levels: vec![0],
        affinity_offsets: vec![0, 1],
        affinity_lights: vec![0],
        delta_subblocks: Vec::new(),
    };
    assert!(has_animated_static_light_map_entries(
        &direct,
        &animated_lights
    ));

    let base = bake_billboard_direct_scatter_volume_cached_controlled(
        &inputs,
        &ShConfig { probe_spacing: 1.0 },
        has_animated_static_light_map_entries(&direct, &animated_lights),
        None,
        &BakeControl::unrestricted(),
    )
    .expect("animated-only scatter entries require a section-47 anchor");
    assert!(base.scatter_rgba.as_chunks::<4>().0.iter().all(|rgba| {
        rgba[..3] == [0, 0, 0]
            && (rgba[3] == 0 || rgba[3] == BILLBOARD_DIRECT_SCATTER_VALIDITY_ONE_F16)
    }));
    assert!(
        base.scatter_rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|rgba| rgba[3] == BILLBOARD_DIRECT_SCATTER_VALIDITY_ONE_F16),
        "the zero-RGB anchor must still carry usable probe validity"
    );

    let scatter = bake_animated_billboard_direct_scatter_delta_volumes_cached_controlled(
        &inputs,
        &ShConfig { probe_spacing: 1.0 },
        &direct,
        None,
        &BakeControl::unrestricted(),
    )
    .expect("a valid final section-45 mapping must bake dense scatter deltas");

    assert!(animated_layout_matches(&direct, &scatter));
    assert_eq!(scatter.delta_rgba.len(), 64 * 4);
    assert!(
        scatter
            .delta_rgba
            .as_chunks::<4>()
            .0
            .iter()
            .all(|rgba| rgba[3] == 0)
    );
    assert!(
        scatter
            .delta_rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|rgba| rgba[..3].iter().any(|&channel| channel != 0)),
        "unit-scale animated scatter must retain visible transport"
    );
}

/// Run `check` over a one-light cube scene's scatter inputs, its probe
/// layout and a one-entry id-45 section.
fn with_key_inputs(
    check: impl FnOnce(
        &BillboardDirectScatterBakeInputs<'_, '_>,
        &ProbeGridLayout,
        &AnimatedDirectShDeltaVolumesSection,
    ),
) {
    let lights = vec![light(LightType::Point)];
    let geometry = cube_geometry();
    let (bvh, primitives, _) = build_bvh(&geometry).expect("fixture geometry must build a BVH");
    let tree = empty_tree();
    let exterior = HashSet::new();
    let static_lights = StaticBakedLights::from_lights(&lights);
    let animated_lights = AnimatedBakedLights::from_lights(&lights);
    let sh_ctx = ShBakeCtx {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &primitives,
        geometry: &geometry,
        tree: &tree,
        exterior_leaves: &exterior,
        static_lights: &static_lights,
        animated_lights: &animated_lights,
        total_light_count: lights.len(),
    };
    let inputs = BillboardDirectScatterBakeInputs {
        sh_ctx: &sh_ctx,
        portals: &[],
        animated_lights: &animated_lights,
        static_embedded_emitters: &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
        animated_embedded_emitters: &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
    };
    let layout = probe_grid_layout(&sh_ctx, &ShConfig { probe_spacing: 1.0 });
    let direct = AnimatedDirectShDeltaVolumesSection {
        affinity_factor: 4,
        affinity_dims: [1, 1, 1],
        tile_dimension: 6,
        tile_border: 1,
        animation_descriptor_indices: vec![0],
        valid_probe_masks: vec![u64::MAX],
        cell_levels: vec![0],
        affinity_offsets: vec![0, 1],
        affinity_lights: vec![0],
        delta_subblocks: Vec::new(),
    };
    check(&inputs, &layout, &direct);
}

#[test]
fn billboard_direct_scatter_key_changes_with_tracer_epoch() {
    with_key_inputs(|inputs, layout, _| {
        let static_lights = static_light_refs(inputs.sh_ctx);
        let (lights, global_indices) = static_direct_lights(&static_lights);
        let key = |tracer_epoch| {
            static_cache_key(inputs, layout, &lights, &global_indices, 1.0, tracer_epoch)
                .as_filename()
        };
        let epoch = crate::ray_traversal::TRACER_EPOCH;
        assert_ne!(key(epoch), key(epoch + 1));
    });
}

#[test]
fn animated_billboard_direct_scatter_key_changes_with_tracer_epoch() {
    with_key_inputs(|inputs, layout, direct| {
        let key = |tracer_epoch| {
            animated_cache_key(inputs, layout, 1.0, direct, tracer_epoch).as_filename()
        };
        let epoch = crate::ray_traversal::TRACER_EPOCH;
        assert_ne!(key(epoch), key(epoch + 1));
    });
}

#[test]
fn static_scatter_omission_is_source_based_not_zero_grid_based() {
    let mut sdf = light(LightType::Point);
    sdf.shadow_type = ShadowType::Sdf;
    let static_lights = vec![&sdf];
    let (direct, _) = static_direct_lights(&static_lights);
    assert!(direct.is_empty());
    assert!(!scatter_base_required(false, false));
    assert!(scatter_base_required(false, true));

    let mut animated_sdf = sdf.clone();
    animated_sdf.animation = Some(LightAnimation {
        period: 1.0,
        phase: 0.0,
        brightness: Some(vec![0.0, 1.0]),
        color: None,
        direction: None,
        start_active: true,
    });
    let animated_sdf = vec![animated_sdf];
    let animated_sdf_namespace = AnimatedBakedLights::from_lights(&animated_sdf);
    let direct = AnimatedDirectShDeltaVolumesSection {
        affinity_factor: 4,
        affinity_dims: [1, 1, 1],
        tile_dimension: 6,
        tile_border: 1,
        animation_descriptor_indices: vec![0],
        valid_probe_masks: vec![u64::MAX],
        cell_levels: vec![0],
        affinity_offsets: vec![0, 1],
        affinity_lights: vec![0],
        delta_subblocks: Vec::new(),
    };
    assert!(!has_animated_static_light_map_entries(
        &direct,
        &animated_sdf_namespace
    ));
}

/// Geometry from a list of triangles, one BVH face per triangle.
fn triangle_geometry(triangles: &[[[f32; 3]; 3]]) -> GeometryResult {
    let vertices = triangles
        .iter()
        .flatten()
        .map(|&position| {
            Vertex::new(
                position,
                [0.0, 0.0],
                [0.0, 1.0, 0.0],
                [1.0, 0.0, 0.0],
                true,
                [0.0, 0.0],
                0,
            )
        })
        .collect();
    let count = triangles.len() as u32;
    GeometryResult {
        geometry: GeometrySection {
            vertices,
            indices: (0..count * 3).collect(),
            faces: (0..count)
                .map(|_| FaceMeta {
                    leaf_index: 0,
                    texture_index: 0,
                })
                .collect(),
        },
        texture_names: TextureNamesSection { names: Vec::new() },
        face_index_ranges: (0..count)
            .map(|face| FaceIndexRange {
                index_offset: face * 3,
                index_count: 3,
            })
            .collect(),
        face_ids: Vec::new(),
    }
}

#[test]
fn bounded_segment_clear_matches_brute_force_around_a_blocker() {
    // A blocker quad at y = 0 (x, z in [-1, 1]) split on its x = z
    // diagonal, plus tiles and a far floor below it: tree nodes past the
    // segment ends for the bound to prune.
    let mut triangles = vec![
        [[-1.0, 0.0, -1.0], [1.0, 0.0, -1.0], [1.0, 0.0, 1.0]],
        [[-1.0, 0.0, -1.0], [1.0, 0.0, 1.0], [-1.0, 0.0, 1.0]],
        [
            [-30.0, -12.0, -30.0],
            [30.0, -12.0, -30.0],
            [30.0, -12.0, 30.0],
        ],
        [
            [-30.0, -12.0, -30.0],
            [30.0, -12.0, 30.0],
            [-30.0, -12.0, 30.0],
        ],
    ];
    for k in 0..10 {
        let x = -6.0 + k as f32 * 1.3;
        triangles.push([[x, -5.0, -2.0], [x + 0.6, -5.0, -2.0], [x, -5.5, -1.4]]);
    }
    let geometry = triangle_geometry(&triangles);
    let (bvh, primitives, _) = build_bvh(&geometry).expect("fixture geometry must build a BVH");
    let ctx = RaytracingCtx {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &primitives,
        geometry: &geometry,
    };
    let (mut clear, mut blocked) = (0, 0);
    // Inside the blocker, on its shared diagonal, and beside it.
    for (x, z) in [(0.1, -0.6), (0.4, 0.4), (-0.3, -0.3), (1.5, 0.2)] {
        for from in [Vec3::new(x, 4.0, z), Vec3::new(x + 1.5, 4.0, z - 2.0)] {
            // Ends short of, at, and past the blocker, then the tiles and floor.
            for end_y in [
                0.01,
                RAY_EPSILON,
                1.0e-6,
                0.0,
                -1.0e-6,
                -RAY_EPSILON,
                -0.01,
                -5.0,
                -12.0,
                -13.0,
            ] {
                let to = Vec3::new(x, end_y, z);
                let full = crate::ray_traversal::segment_clear_brute_force(&geometry, from, to);
                assert_eq!(segment_clear(&ctx, from, to), full, "{from} -> {to}");
                if full {
                    clear += 1;
                } else {
                    blocked += 1;
                }
            }
        }
    }
    assert!(clear > 0 && blocked > 0, "{clear} clear, {blocked} blocked");
}
