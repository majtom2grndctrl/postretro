//! Cross-stage cache contracts.
//!
//! The individual bakers test their local algorithms. This suite deliberately
//! drives their public controlled entry points through one disk-backed cache so
//! cache identity, CSR locality, and post-bake policy ordering are checked at
//! the compiler seam where regressions otherwise cross module boundaries.

use crate::texel_footprint::PENUMBRA_FLOOR_DEFAULT;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use glam::DVec3;
use log::Level;
use postretro_level_format::animated_direct_sh_delta_volumes::AnimatedDirectShDeltaVolumesSection;
use postretro_level_format::delta_sh_volumes::{DELTA_TILE_TEXEL_F16_COUNT, DeltaShVolumesSection};
use postretro_level_format::direct_sh_delta_volumes::DirectShDeltaVolumesSection;
use postretro_level_format::entity_shadow_lights::EntityShadowLightsSection;
use postretro_level_format::geometry::{FaceMeta, GeometrySection, Vertex};
use postretro_level_format::sh_volume::{OctahedralShProbe, OctahedralShVolumeSection};
use postretro_level_format::texture_names::TextureNamesSection;
use postretro_test_log_capture::LogCapture;

use crate::animated_direct_sh_bake::{
    ANIMATED_DIRECT_DELTA_SH_STAGE, AnimatedDirectShBakeInputs,
    bake_animated_direct_sh_delta_volumes_controlled_with_tally,
};
use crate::bake_control::BakeControl;
use crate::billboard_direct_scatter_bake::{
    ANIMATED_BILLBOARD_DIRECT_SCATTER_STAGE_ID, ANIMATED_BILLBOARD_DIRECT_SCATTER_STAGE_VERSION,
    BILLBOARD_DIRECT_SCATTER_STAGE_ID, BILLBOARD_DIRECT_SCATTER_STAGE_VERSION,
    BillboardDirectScatterBakeInputs,
    bake_animated_billboard_direct_scatter_delta_volumes_cached_controlled,
    bake_billboard_direct_scatter_volume_cached_controlled,
};
use crate::bvh_build::build_bvh;
use crate::cache::{CacheKey, StageCache};
use crate::cell_visibility_bake::{
    CELL_VISIBILITY_STAGE_VERSION, cell_visibility_bake_cached, cell_visibility_cache_key,
};
use crate::chunk_light_list_bake::{
    CHUNK_LIGHT_LIST_STAGE_ID, CHUNK_LIGHT_LIST_STAGE_VERSION, ChunkLightListInputs,
    bake_chunk_light_list_cached, chunk_light_list_cache_key_of,
    chunk_light_list_cache_key_with_version,
};
use crate::delta_drop_policy::ScriptMutableDescriptorSlots;
use crate::delta_sections::{DeltaSectionConfig, PostBakeDeltaSections};
use crate::delta_sh_bake::{
    DeltaBakeInputs, INDIRECT_DELTA_SH_STAGE_ID, INDIRECT_DELTA_SH_STAGE_VERSION,
    bake_delta_sh_volumes_controlled_with_tally,
};
use crate::delta_sh_cache::{DeltaShEntryKeyInputs, delta_sh_entry_cache_key};
use crate::direct_sh_bake::{
    DIRECT_SH_DELTA_STAGE, DIRECT_SH_STAGE_ID, DIRECT_SH_STAGE_VERSION, DirectBakeInputs,
    bake_direct_sh_delta_volumes_controlled_with_tally, bake_direct_sh_volume_cached_controlled,
};
use crate::geometry::{FaceIndexRange, GeometryResult};
use crate::governor::Governor;
use crate::light_namespaces::{AlphaLightsNs, AnimatedBakedLights, StaticBakedLights};
use crate::lightmap_bake;
use crate::map_data::{
    FalloffModel, LightAnimation, LightType, MapLight, MapLightmapScaleRegion, ShadowType,
};
use crate::partition::{Aabb, BspLeaf, BspTree};
use crate::pipeline::lightmap_stage;
use crate::portals::Portal;
use crate::reporter::StageProgress;
use crate::sh_bake::{ShBakeCtx, ShConfig};
use crate::surface_radiance::{
    SH_BASE_VOLUME_STAGE_ID, SH_BASE_VOLUME_STAGE_VERSION, SH_PATCH_LAYER_STAGE_ID,
    SH_PATCH_LAYER_STAGE_VERSION, SH_RAY_CHUNK_STAGE_ID,
};

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn fresh_cache(label: &str) -> (PathBuf, StageCache) {
    let dir = std::env::temp_dir().join(format!(
        "postretro_cross_bake_{label}_{}_{}",
        std::process::id(),
        TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed),
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let cache = StageCache::new(&dir).expect("create cross-bake cache");
    (dir, cache)
}

fn vertex(position: [f32; 3]) -> Vertex {
    Vertex::new(
        position,
        [0.0, 0.0],
        [0.0, 1.0, 0.0],
        [1.0, 0.0, 0.0],
        true,
        [0.0, 0.0],
        0,
    )
}

fn cube_geometry_with_extent(extent: f32) -> GeometryResult {
    let corners = [
        [-extent, -extent, -extent],
        [extent, -extent, -extent],
        [extent, extent, -extent],
        [-extent, extent, -extent],
        [-extent, -extent, extent],
        [extent, -extent, extent],
        [extent, extent, extent],
        [-extent, extent, extent],
    ];
    GeometryResult {
        geometry: GeometrySection {
            vertices: corners.map(vertex).to_vec(),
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
        see_through: Vec::new(),
        sky: Default::default(),
    }
}

fn cube_geometry() -> GeometryResult {
    cube_geometry_with_extent(2.0)
}

fn empty_tree() -> BspTree {
    BspTree {
        nodes: Vec::new(),
        leaves: vec![BspLeaf {
            face_indices: Vec::new(),
            bounds: Aabb {
                min: DVec3::splat(-100.0),
                max: DVec3::splat(100.0),
            },
            is_solid: false,
            defining_planes: Vec::new(),
        }],
    }
}

fn tree_with_leaves(centres: &[DVec3]) -> BspTree {
    BspTree {
        nodes: Vec::new(),
        leaves: centres
            .iter()
            .map(|&centre| BspLeaf {
                face_indices: Vec::new(),
                bounds: Aabb {
                    min: centre - DVec3::splat(0.5),
                    max: centre + DVec3::splat(0.5),
                },
                is_solid: false,
                defining_planes: Vec::new(),
            })
            .collect(),
    }
}

fn portal(front_leaf: usize, back_leaf: usize, centre: DVec3, width: f64) -> Portal {
    let half = width * 0.5;
    Portal {
        polygon: vec![
            centre + DVec3::new(-half, -half, 0.0),
            centre + DVec3::new(half, -half, 0.0),
            centre + DVec3::new(half, half, 0.0),
            centre + DVec3::new(-half, half, 0.0),
        ],
        front_leaf,
        back_leaf,
    }
}

fn light(origin: DVec3, animated: bool) -> MapLight {
    MapLight {
        origin,
        light_type: LightType::Point,
        carrier: String::new(),
        intensity: 1.0,
        color: [1.0, 1.0, 1.0],
        falloff_model: FalloffModel::Linear,
        falloff_range: 3.0,
        light_size: 0.0,
        angular_diameter: 0.0,
        cone_angle_inner: None,
        cone_angle_outer: None,
        cone_direction: None,
        animation: animated.then(|| LightAnimation {
            period: 1.0,
            phase: 0.0,
            brightness: Some(vec![0.0, 1.0]),
            color: None,
            direction: None,
            start_active: true,
        }),
        bake_only: false,
        is_dynamic: false,
        casts_entity_shadows: false,
        is_animated: false,
        tags: Vec::new(),
        shadow_type: ShadowType::StaticLightMap,
        area: None,
    }
}

fn delta_lights() -> Vec<MapLight> {
    vec![
        light(DVec3::new(-0.5, 0.0, 0.0), false),
        light(DVec3::new(0.5, 0.0, 0.0), false),
        light(DVec3::new(-0.5, 0.0, 0.0), true),
        light(DVec3::new(0.5, 0.0, 0.0), true),
    ]
}

#[derive(Debug)]
struct DeltaSnapshot {
    indirect: DeltaShVolumesSection,
    direct: DirectShDeltaVolumesSection,
    animated_direct: AnimatedDirectShDeltaVolumesSection,
    indirect_tally: crate::delta_sh_cache::ProbeEntryTally,
    direct_tally: crate::delta_sh_cache::ProbeEntryTally,
    animated_direct_tally: crate::delta_sh_cache::ProbeEntryTally,
    direct_stats: crate::direct_sh_bake::DirectDeltaBakeStats,
}

fn control() -> BakeControl {
    BakeControl::unrestricted()
}

fn bake_deltas(lights: &[MapLight], cache: Option<&StageCache>) -> DeltaSnapshot {
    bake_deltas_over(lights, &cube_geometry(), cache)
}

fn bake_deltas_over(
    lights: &[MapLight],
    geometry: &GeometryResult,
    cache: Option<&StageCache>,
) -> DeltaSnapshot {
    let indirect_control = control();
    let direct_control = control();
    let animated_control = control();
    bake_deltas_with_controls(
        lights,
        geometry,
        cache,
        &indirect_control,
        &direct_control,
        &animated_control,
    )
}

fn bake_deltas_with_controls(
    lights: &[MapLight],
    geometry: &GeometryResult,
    cache: Option<&StageCache>,
    indirect_control: &BakeControl,
    direct_control: &BakeControl,
    animated_control: &BakeControl,
) -> DeltaSnapshot {
    let (bvh, primitives, _) = build_bvh(geometry).expect("build delta test BVH");
    let tree = empty_tree();
    let exterior = HashSet::new();
    let static_lights = StaticBakedLights::from_lights(lights);
    let animated_lights = AnimatedBakedLights::from_lights(lights);
    let alpha_lights = AlphaLightsNs::from_lights(lights);
    let sh_ctx = ShBakeCtx {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &primitives,
        geometry,
        tree: &tree,
        exterior_leaves: &exterior,
        static_lights: &static_lights,
        animated_lights: &animated_lights,
        total_light_count: lights.len(),
    };
    let config = ShConfig { probe_spacing: 1.0 };
    let indirect_inputs = DeltaBakeInputs {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &primitives,
        geometry,
        tree: &tree,
        exterior_leaves: &exterior,
        portals: &[],
        animated_lights: &animated_lights,
    };
    let animated_inputs = AnimatedDirectShBakeInputs {
        sh_ctx: &sh_ctx,
        portals: &[],
        animated_lights: &animated_lights,
        mutable_descriptors: &ScriptMutableDescriptorSlots::empty(animated_lights.len()),
        embedded_emitters: &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
    };
    let direct_inputs = DirectBakeInputs {
        sh_ctx: &sh_ctx,
        portals: &[],
        embedded_emitters: &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
    };
    let selected = EntityShadowLightsSection {
        light_indices: vec![0, 1],
    };
    let (indirect, indirect_tally) = bake_delta_sh_volumes_controlled_with_tally(
        &indirect_inputs,
        &indirect_inputs.own_flood(&config),
        &config,
        cache,
        indirect_control,
    );
    let (animated_direct, animated_direct_tally) =
        bake_animated_direct_sh_delta_volumes_controlled_with_tally(
            &animated_inputs,
            &animated_inputs.own_grid(&config),
            &config,
            cache,
            animated_control,
        );
    let (direct, direct_tally) = bake_direct_sh_delta_volumes_controlled_with_tally(
        &direct_inputs,
        &direct_inputs.own_grid(&config),
        &config,
        &alpha_lights,
        &selected,
        cache,
        direct_control,
    );
    let (direct, direct_stats) = direct.expect("selected static lights produce delta entries");
    DeltaSnapshot {
        indirect: indirect.expect("animated lights produce indirect delta entries"),
        direct,
        animated_direct: animated_direct.expect("animated lights produce direct delta entries"),
        indirect_tally,
        direct_tally,
        animated_direct_tally,
        direct_stats,
    }
}

fn bake_animated_delta_pair(
    lights: &[MapLight],
    geometry: &GeometryResult,
    cache: Option<&StageCache>,
) -> (
    DeltaShVolumesSection,
    crate::delta_sh_cache::ProbeEntryTally,
    AnimatedDirectShDeltaVolumesSection,
    crate::delta_sh_cache::ProbeEntryTally,
) {
    let (bvh, primitives, _) = build_bvh(geometry).expect("build paired delta test BVH");
    let tree = empty_tree();
    let exterior = HashSet::new();
    let static_lights = StaticBakedLights::from_lights(lights);
    let animated_lights = AnimatedBakedLights::from_lights(lights);
    let sh_ctx = ShBakeCtx {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &primitives,
        geometry,
        tree: &tree,
        exterior_leaves: &exterior,
        static_lights: &static_lights,
        animated_lights: &animated_lights,
        total_light_count: lights.len(),
    };
    let indirect_inputs = DeltaBakeInputs {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &primitives,
        geometry,
        tree: &tree,
        exterior_leaves: &exterior,
        portals: &[],
        animated_lights: &animated_lights,
    };
    let animated_inputs = AnimatedDirectShBakeInputs {
        sh_ctx: &sh_ctx,
        portals: &[],
        animated_lights: &animated_lights,
        mutable_descriptors: &ScriptMutableDescriptorSlots::empty(animated_lights.len()),
        embedded_emitters: &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
    };
    let config = ShConfig { probe_spacing: 1.0 };
    let (indirect, indirect_tally) = bake_delta_sh_volumes_controlled_with_tally(
        &indirect_inputs,
        &indirect_inputs.own_flood(&config),
        &config,
        cache,
        &control(),
    );
    let (animated_direct, animated_direct_tally) =
        bake_animated_direct_sh_delta_volumes_controlled_with_tally(
            &animated_inputs,
            &animated_inputs.own_grid(&config),
            &config,
            cache,
            &control(),
        );
    (
        indirect.expect("animated fixture produces indirect entries"),
        indirect_tally,
        animated_direct.expect("animated fixture produces direct entries"),
        animated_direct_tally,
    )
}

fn bake_direct_delta_only(
    lights: &[MapLight],
    selected: &EntityShadowLightsSection,
    control: &BakeControl,
) -> (
    Option<(
        DirectShDeltaVolumesSection,
        crate::direct_sh_bake::DirectDeltaBakeStats,
    )>,
    crate::delta_sh_cache::ProbeEntryTally,
) {
    let geometry = cube_geometry();
    let (bvh, primitives, _) = build_bvh(&geometry).expect("build direct-delta test BVH");
    let tree = empty_tree();
    let exterior = HashSet::new();
    let static_lights = StaticBakedLights::from_lights(lights);
    let animated_lights = AnimatedBakedLights::from_lights(lights);
    let alpha_lights = AlphaLightsNs::from_lights(lights);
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
    let inputs = DirectBakeInputs {
        sh_ctx: &sh_ctx,
        portals: &[],
        embedded_emitters: &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
    };
    let config = ShConfig { probe_spacing: 1.0 };
    bake_direct_sh_delta_volumes_controlled_with_tally(
        &inputs,
        &inputs.own_grid(&config),
        &config,
        &alpha_lights,
        selected,
        None,
        control,
    )
}

fn base_for(section: &DeltaShVolumesSection) -> OctahedralShVolumeSection {
    let mut base = OctahedralShVolumeSection::placeholder();
    base.grid_dimensions = section.affinity_dims.map(|dimension| dimension * 4);
    base.probes = vec![
        OctahedralShProbe {
            validity: 1,
            ..OctahedralShProbe::default()
        };
        base.grid_dimensions.iter().product::<u32>() as usize
    ];
    base
}

fn finalized_delta_bytes(snapshot: DeltaSnapshot) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let base = base_for(&snapshot.indirect);
    let mut sections = PostBakeDeltaSections::new(
        DeltaSectionConfig::default(),
        Some(snapshot.indirect),
        Some(EntityShadowLightsSection {
            light_indices: vec![0, 1],
        }),
        Some(snapshot.direct),
        Some(snapshot.animated_direct),
    );
    sections
        .apply_exact_zero_drop_policy(&ScriptMutableDescriptorSlots::empty(2))
        .expect("drop policy");
    sections.enforce_id41_only_coarsening_policy();
    sections
        .apply_valid_probe_compaction(&base)
        .expect("valid-probe compaction");
    sections.enforce_payload_cap().expect("payload cap");
    (
        sections.indirect.expect("indirect section").to_bytes(),
        sections.direct.expect("direct section").to_bytes(),
        sections
            .animated_direct
            .expect("animated direct section")
            .try_to_bytes()
            .expect("fallible animated-direct codec"),
    )
}

fn corrupt_cache_entries(dir: &PathBuf) {
    for entry in std::fs::read_dir(dir).expect("read cache dir") {
        let path = entry.expect("cache dir entry").path();
        if path.is_file() {
            std::fs::write(path, b"corrupt cross-bake cache entry").expect("corrupt cache entry");
        }
    }
}

#[test]
fn p1_p2_cell_visibility_portal_edit_misses_while_light_only_edit_hits() {
    let tree = tree_with_leaves(&[DVec3::ZERO, DVec3::new(2.0, 0.0, 0.0)]);
    let portals = vec![portal(0, 1, DVec3::X, 2.0)];
    let (dir, cache) = fresh_cache("cell_visibility_pins");
    let uncached = cell_visibility_bake_cached(&tree, &portals, None, &control())
        .expect("uncached CellVisibility bake");
    let baseline = cell_visibility_bake_cached(&tree, &portals, Some(&cache), &control())
        .expect("initial CellVisibility bake");
    assert_eq!(
        baseline, uncached,
        "CellVisibility warm output matches --no-cache"
    );
    // P2: no light parameter appears in the structural-only API/key, so the
    // same stage entry is hit after a light-only authoring edit.
    let light_only = cell_visibility_bake_cached(&tree, &portals, Some(&cache), &control())
        .expect("light-only CellVisibility hit");
    assert_eq!(baseline, light_only);
    cache.put(
        &cell_visibility_cache_key(&tree, &portals, CELL_VISIBILITY_STAGE_VERSION),
        b"invalid CellVisibility section",
    );
    assert_eq!(
        cell_visibility_bake_cached(&tree, &portals, Some(&cache), &control())
            .expect("CellVisibility corruption is a soft miss"),
        baseline
    );

    // P1: leaf count and portal endpoints stay fixed while the portal polygon
    // changes. Render geometry is not an input to either bake call.
    let narrow = vec![portal(0, 1, DVec3::X, 0.25)];
    let baseline_key = cell_visibility_cache_key(&tree, &portals, CELL_VISIBILITY_STAGE_VERSION);
    let narrow_key = cell_visibility_cache_key(&tree, &narrow, CELL_VISIBILITY_STAGE_VERSION);
    assert_ne!(baseline_key.as_filename(), narrow_key.as_filename());
    let rebaked = cell_visibility_bake_cached(&tree, &narrow, Some(&cache), &control())
        .expect("structural CellVisibility miss");
    assert_ne!(baseline.coupled_pairs, rebaked.coupled_pairs);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn p10_cell_visibility_one_leaf_aperture_edit_creates_a_distinct_cache_entry() {
    let tree = tree_with_leaves(&[DVec3::ZERO]);
    // A portal cannot connect two distinct cells in a one-leaf grid. A
    // self-loop is the smallest structurally accepted Portal value and leaves
    // the one-cell baked relation unchanged. That makes cache identity, rather
    // than changed output, the observable proof that aperture is folded.
    let wide = vec![portal(0, 0, DVec3::ZERO, 1.0)];
    let narrow = vec![portal(0, 0, DVec3::ZERO, 0.25)];
    let wide_key = cell_visibility_cache_key(&tree, &wide, CELL_VISIBILITY_STAGE_VERSION);
    let narrow_key = cell_visibility_cache_key(&tree, &narrow, CELL_VISIBILITY_STAGE_VERSION);
    assert_ne!(wide_key.as_filename(), narrow_key.as_filename());

    let (dir, cache) = fresh_cache("cell_visibility_one_leaf_aperture");
    let wide_bytes = cell_visibility_bake_cached(&tree, &wide, Some(&cache), &control())
        .expect("cache one-leaf wide aperture");
    assert!(cache.get(&wide_key).is_some());
    assert_eq!(cache.get(&narrow_key), None, "changed aperture must miss");

    let narrow_bytes = cell_visibility_bake_cached(&tree, &narrow, Some(&cache), &control())
        .expect("rebake one-leaf narrow aperture");
    assert!(
        cache.get(&narrow_key).is_some(),
        "miss path must write its entry"
    );
    assert_eq!(
        wide_bytes, narrow_bytes,
        "one cell has no distinct coupled pair regardless of self-loop aperture"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn p4_p5_p9_chunk_light_dynamic_edits_and_empty_static_cache_contract() {
    let geometry = cube_geometry();
    let (bvh, primitives, _) = build_bvh(&geometry).expect("chunk test BVH");
    let tree = empty_tree();
    let exterior = HashSet::new();
    let static_light = light(DVec3::ZERO, false);
    let dynamic = MapLight {
        is_dynamic: true,
        ..light(DVec3::new(10.0, 0.0, 0.0), false)
    };
    let base_lights = vec![static_light.clone(), dynamic.clone()];
    let inserted_lights = vec![
        MapLight {
            is_dynamic: true,
            ..light(DVec3::new(-10.0, 0.0, 0.0), false)
        },
        static_light,
        dynamic.clone(),
    ];
    let mut dynamic_edit = dynamic;
    dynamic_edit.intensity = 3.0;
    let edited_lights = vec![base_lights[0].clone(), dynamic_edit];
    let base_ns = AlphaLightsNs::from_lights(&base_lights);
    let inserted_ns = AlphaLightsNs::from_lights(&inserted_lights);
    let edited_ns = AlphaLightsNs::from_lights(&edited_lights);
    let inputs = |lights| ChunkLightListInputs {
        bvh: &bvh,
        primitives: &primitives,
        geometry: &geometry,
        lights,
        tree: &tree,
        portals: &[],
        exterior_leaves: &exterior,
    };
    let base_inputs = inputs(&base_ns);
    let inserted_inputs = inputs(&inserted_ns);
    let edited_inputs = inputs(&edited_ns);
    let (dir, cache) = fresh_cache("chunk_pins");
    let uncached = bake_chunk_light_list_cached(&base_inputs, 8.0, 64, None)
        .expect("uncached chunk-light bake")
        .to_bytes();
    let first = bake_chunk_light_list_cached(&base_inputs, 8.0, 64, Some(&cache))
        .expect("base chunk-light bake")
        .to_bytes();
    assert_eq!(
        first, uncached,
        "ChunkLightList warm output matches --no-cache"
    );
    assert_eq!(
        chunk_light_list_cache_key_of(&base_inputs, 8.0, 64).as_filename(),
        chunk_light_list_cache_key_of(&inserted_inputs, 8.0, 64).as_filename(),
        "P4: dynamic insertion cannot perturb compacted static slots"
    );
    assert_eq!(
        first,
        bake_chunk_light_list_cached(&inserted_inputs, 8.0, 64, Some(&cache))
            .expect("P4 cache hit")
            .to_bytes()
    );
    assert_eq!(
        chunk_light_list_cache_key_of(&base_inputs, 8.0, 64).as_filename(),
        chunk_light_list_cache_key_of(&edited_inputs, 8.0, 64).as_filename(),
        "P5: dynamic parameters cannot perturb static-only cache identity"
    );
    assert_eq!(
        first,
        bake_chunk_light_list_cached(&edited_inputs, 8.0, 64, Some(&cache))
            .expect("P5 cache hit")
            .to_bytes(),
        "P5 dynamic parameter edit must return the cached static-only payload"
    );

    let only_dynamic_lights = [MapLight {
        is_dynamic: true,
        ..light(DVec3::ZERO, false)
    }];
    let only_dynamic = AlphaLightsNs::from_lights(&only_dynamic_lights);
    let empty_inputs = inputs(&only_dynamic);
    let placeholder = bake_chunk_light_list_cached(&empty_inputs, 8.0, 64, Some(&cache))
        .expect("P9 empty static placeholder");
    assert_eq!(placeholder.has_grid, 0);
    assert_eq!(
        bake_chunk_light_list_cached(&empty_inputs, 8.0, 64, Some(&cache))
            .expect("P9 warm empty-static hit"),
        placeholder
    );
    let empty_key = chunk_light_list_cache_key_of(&empty_inputs, 8.0, 64);
    cache.put(&empty_key, b"invalid chunk list");
    assert_eq!(
        bake_chunk_light_list_cached(&empty_inputs, 8.0, 64, Some(&cache))
            .expect("P9 corrupt placeholder cache is a miss"),
        placeholder
    );
    let _ = std::fs::remove_dir_all(dir);
}

// Regression: hash-only coverage never exercised the SH and lightmap memo callers.
#[test]
fn lightmap_density_and_scale_edits_preserve_pre_atlas_sh_and_chunk_identity() {
    let (dir, cache) = fresh_cache("pre_atlas_density_scale");
    run_pre_atlas_and_fused_cache_fixture(&cache, 0.5, &[]);
    for stage_id in PRE_ATLAS_MEMO_STAGE_IDS
        .into_iter()
        .chain(SH_VOLUME_STANDS_IN_FOR)
    {
        let access = cache.test_access(stage_id);
        assert!(
            access.read_attempts > 0 && access.writes > 0,
            "baseline must seed the real {stage_id} memo: {access:?}"
        );
        assert_eq!(
            access.read_hits, 0,
            "fresh {stage_id} cache unexpectedly hit"
        );
    }
    assert_real_lightmap_section_miss(&cache, "baseline", true);

    cache.clear_test_accesses();
    run_pre_atlas_and_fused_cache_fixture(&cache, 0.25, &[]);
    assert_pre_atlas_memos_hit_without_rewrite(&cache, "density edit");
    assert_real_lightmap_section_miss(&cache, "density edit", true);

    let region = MapLightmapScaleRegion {
        min: [-10.0; 3],
        max: [10.0; 3],
        planes: Vec::new(),
        scale: 2.0,
    };
    cache.clear_test_accesses();
    run_pre_atlas_and_fused_cache_fixture(&cache, 0.5, &[region]);
    assert_pre_atlas_memos_hit_without_rewrite(&cache, "scale-region edit");
    // A partition keys its own charts' frames, not the density or the
    // atlas layout: one whose charts the region leaves unscaled keeps its
    // key and hits, while the section, which reads the layout, misses.
    assert_real_lightmap_section_miss(&cache, "scale-region edit", false);

    let _ = std::fs::remove_dir_all(dir);
}

/// What the section memos stand in for on a hit: the SH base's gathered
/// volume, the per-light patch layers it sums and the ray-chunk memo entries
/// its gather used; the direct SH section, its per-light entries. A hit
/// reads and writes none of them.
const SH_VOLUME_STANDS_IN_FOR: [&str; 3] = [
    SH_PATCH_LAYER_STAGE_ID,
    SH_RAY_CHUNK_STAGE_ID,
    DIRECT_SH_STAGE_ID,
];

/// Pre-atlas memos a lightmap-only edit must hit. The SH base's gathered
/// volume and the direct SH section stand in for the stages
/// [`SH_VOLUME_STANDS_IN_FOR`] names.
const PRE_ATLAS_MEMO_STAGE_IDS: [&str; 8] = [
    SH_BASE_VOLUME_STAGE_ID,
    INDIRECT_DELTA_SH_STAGE_ID,
    crate::direct_sh_bake::DIRECT_SH_SECTION_STAGE_ID,
    DIRECT_SH_DELTA_STAGE.id,
    ANIMATED_DIRECT_DELTA_SH_STAGE.id,
    BILLBOARD_DIRECT_SCATTER_STAGE_ID,
    ANIMATED_BILLBOARD_DIRECT_SCATTER_STAGE_ID,
    CHUNK_LIGHT_LIST_STAGE_ID,
];

fn assert_pre_atlas_memos_hit_without_rewrite(cache: &StageCache, edit: &str) {
    for stage_id in SH_VOLUME_STANDS_IN_FOR {
        let access = cache.test_access(stage_id);
        assert!(
            access.read_attempts == 0 && access.writes == 0,
            "{edit}: a section memo hit must read and write no {stage_id} entry: {access:?}"
        );
    }
    for stage_id in PRE_ATLAS_MEMO_STAGE_IDS {
        let access = cache.test_access(stage_id);
        assert!(access.read_attempts > 0, "{edit} did not probe {stage_id}");
        assert_eq!(
            access.read_hits, access.read_attempts,
            "{edit} must hit every {stage_id} memo: {access:?}"
        );
        assert_eq!(
            access.writes, 0,
            "{edit} must not rewrite {stage_id}: {access:?}"
        );
    }
}

/// With `every_layer`, no lightmap partition may hit; otherwise any may.
/// Either way each miss is rewritten.
fn assert_real_lightmap_section_miss(cache: &StageCache, build: &str, every_layer: bool) {
    let section = cache.test_access("lightmap_section");
    assert_eq!(
        section.read_attempts, 1,
        "{build} must probe one section memo"
    );
    assert_eq!(section.read_hits, 0, "{build} section memo must miss");
    assert_eq!(
        section.writes, 1,
        "{build} must publish the recomposed section"
    );

    let layers = cache.test_access("lightmap_layer");
    assert!(
        layers.read_attempts > 0,
        "{build} must traverse real layer callers"
    );
    if every_layer {
        assert_eq!(layers.read_hits, 0, "{build} layer inputs must be re-keyed");
    }
    assert_eq!(
        layers.writes,
        layers.read_attempts - layers.read_hits,
        "{build} must replace every re-keyed layer partition"
    );
}

fn run_pre_atlas_and_fused_cache_fixture(
    cache: &StageCache,
    lightmap_density: f32,
    scale_regions: &[MapLightmapScaleRegion],
) {
    let lights = delta_lights();
    let mut geometry = cube_geometry();
    let (bvh, primitives, _) = build_bvh(&geometry).expect("pre-atlas fixture BVH");
    let tree = empty_tree();
    let exterior = HashSet::new();
    let static_lights = StaticBakedLights::from_lights(&lights);
    let animated_lights = AnimatedBakedLights::from_lights(&lights);
    let alpha_lights = AlphaLightsNs::from_lights(&lights);
    let sh_config = ShConfig { probe_spacing: 2.0 };
    let selection = EntityShadowLightsSection {
        light_indices: vec![0, 1],
    };

    {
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
        let static_refs = crate::sh_bake::static_light_refs(&sh_ctx);
        let (handoff, _) = crate::surface_radiance::plan_sh_base(
            &geometry,
            &static_refs,
            0,
            sh_config.probe_spacing,
            crate::surface_radiance::DEFAULT_BOUNCE_FILL,
            u64::MAX,
        )
        .expect("SH base gate admits the fixture");
        crate::surface_radiance::bake_sh_base(
            &sh_ctx,
            &sh_config,
            handoff,
            &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
            Some(cache),
            &control(),
            postretro_level_format::probe_depth_tiles::MAX_PROBE_DEPTH_TILES,
        );

        let indirect_inputs = DeltaBakeInputs {
            bounce_materials: None,
            bvh: &bvh,
            primitives: &primitives,
            geometry: &geometry,
            tree: &tree,
            exterior_leaves: &exterior,
            portals: &[],
            animated_lights: &animated_lights,
        };
        let (indirect, _) = bake_delta_sh_volumes_controlled_with_tally(
            &indirect_inputs,
            &indirect_inputs.own_flood(&sh_config),
            &sh_config,
            Some(cache),
            &control(),
        );
        assert!(
            indirect.is_some(),
            "fixture must exercise indirect delta memos"
        );

        let direct_inputs = DirectBakeInputs {
            sh_ctx: &sh_ctx,
            portals: &[],
            embedded_emitters: &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
        };
        bake_direct_sh_volume_cached_controlled(
            &direct_inputs,
            &sh_config,
            Some(cache),
            &control(),
        );

        let animated_inputs = AnimatedDirectShBakeInputs {
            sh_ctx: &sh_ctx,
            portals: &[],
            animated_lights: &animated_lights,
            mutable_descriptors: &ScriptMutableDescriptorSlots::empty(animated_lights.len()),
            embedded_emitters: &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
        };
        let (animated_direct, _) = bake_animated_direct_sh_delta_volumes_controlled_with_tally(
            &animated_inputs,
            &animated_inputs.own_grid(&sh_config),
            &sh_config,
            Some(cache),
            &control(),
        );
        let animated_direct =
            animated_direct.expect("fixture must exercise animated-direct delta memos");

        let (direct_delta, _) = bake_direct_sh_delta_volumes_controlled_with_tally(
            &direct_inputs,
            &direct_inputs.own_grid(&sh_config),
            &sh_config,
            &alpha_lights,
            &selection,
            Some(cache),
            &control(),
        );
        assert!(
            direct_delta.is_some(),
            "fixture must exercise direct-delta memos"
        );

        let scatter_inputs = BillboardDirectScatterBakeInputs {
            sh_ctx: &sh_ctx,
            portals: &[],
            animated_lights: &animated_lights,
            static_embedded_emitters: &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
            animated_embedded_emitters: &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
        };
        assert!(
            bake_billboard_direct_scatter_volume_cached_controlled(
                &scatter_inputs,
                &sh_config,
                true,
                Some(cache),
                &control(),
            )
            .is_some(),
            "fixture must exercise the static scatter memo"
        );
        assert!(
            bake_animated_billboard_direct_scatter_delta_volumes_cached_controlled(
                &scatter_inputs,
                &sh_config,
                &animated_direct,
                Some(cache),
                &control(),
            )
            .is_some(),
            "fixture must exercise the animated scatter memo"
        );

        let chunk_inputs = ChunkLightListInputs {
            bvh: &bvh,
            primitives: &primitives,
            geometry: &geometry,
            lights: &alpha_lights,
            tree: &tree,
            portals: &[],
            exterior_leaves: &exterior,
        };
        bake_chunk_light_list_cached(&chunk_inputs, 8.0, 64, Some(cache))
            .expect("fixture chunk-light-list bake");
    }

    let prepared = lightmap_bake::prepare_atlas(
        &mut geometry,
        &static_lights,
        lightmap_density,
        scale_regions,
    )
    .expect("fixture atlas preparation");
    let args = crate::parse_args_from(
        ["fixture.map", "--verbose", "--soft-shadow-samples", "4"]
            .into_iter()
            .map(str::to_owned),
    )
    .expect("fixture arguments");
    let config = lightmap_bake::LightmapConfig {
        section_codec: postretro_level_format::coded_plane::BlockCodec::Zstd,
        lightmap_density,
        area_sample_count: 4,
        uncompressed_irradiance: true,
        direction_texel_scale: lightmap_bake::DIRECTION_TEXEL_SCALE,
        penumbra_floor: PENUMBRA_FLOOR_DEFAULT,
    };
    let output = lightmap_stage::bake_fused_prepared(
        &args,
        Some(cache),
        &control(),
        &control(),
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
        None,
        None,
    )
    .expect("fixture fused lighting stage");
    // The fixture's one vertical triangle faces away from its lights, so no
    // face admits an owner and id 42 is absent; the memo still resolves.
    assert!(output.shadowmask.is_none());
    assert!(
        cache.test_access("shadowmask_atlas").read_attempts > 0,
        "fixture must traverse the fused shadowmask memo"
    );
}

#[test]
fn delta_bakes_keep_indirect_locality_progress_stats_and_policy_identity() {
    let lights = delta_lights();
    let (dir, cache) = fresh_cache("delta_pipeline_pins");
    let cold = bake_deltas(&lights, None);
    let first = bake_deltas(&lights, Some(&cache));
    let indirect_progress = StageProgress::indeterminate();
    let direct_progress = StageProgress::indeterminate();
    let animated_progress = StageProgress::indeterminate();
    let indirect_control = BakeControl::new(Arc::new(Governor::new(1, false)), &indirect_progress);
    let direct_control = BakeControl::new(Arc::new(Governor::new(1, false)), &direct_progress);
    let animated_control = BakeControl::new(Arc::new(Governor::new(1, false)), &animated_progress);
    let warm = bake_deltas_with_controls(
        &lights,
        &cube_geometry(),
        Some(&cache),
        &indirect_control,
        &direct_control,
        &animated_control,
    );
    assert_eq!(cold.indirect.to_bytes(), first.indirect.to_bytes());
    assert_eq!(cold.direct.to_bytes(), first.direct.to_bytes());
    assert_eq!(
        cold.animated_direct
            .try_to_bytes()
            .expect("cold animated codec"),
        first
            .animated_direct
            .try_to_bytes()
            .expect("warm animated codec")
    );
    assert_eq!(
        first.direct_stats, cold.direct_stats,
        "P3 first-build stats match --no-cache stats"
    );
    assert_eq!(
        warm.direct_stats, cold.direct_stats,
        "P3 warm stats match --no-cache stats"
    );
    assert_eq!(warm.indirect_tally.misses, 0);
    assert_eq!(warm.direct_tally.misses, 0);
    assert_eq!(warm.animated_direct_tally.misses, 0);
    assert_eq!(
        indirect_progress.total(),
        Some(warm.indirect.affinity_lights.len())
    );
    assert_eq!(
        indirect_progress.completed(),
        warm.indirect.affinity_lights.len()
    );
    assert_eq!(
        direct_progress.total(),
        Some(warm.direct.affinity_lights.len())
    );
    assert_eq!(
        direct_progress.completed(),
        warm.direct.affinity_lights.len()
    );
    assert_eq!(
        animated_progress.total(),
        Some(warm.animated_direct.affinity_lights.len())
    );
    assert_eq!(
        animated_progress.completed(),
        warm.animated_direct.affinity_lights.len()
    );

    let mut animated_edit = lights.clone();
    animated_edit[2].color = [0.2, 0.4, 0.6];
    animated_edit[2].intensity = 7.0;
    let recolored = bake_deltas(&animated_edit, Some(&cache));
    assert_eq!(
        recolored.indirect_tally.misses, 0,
        "P14 unitized indirect hit"
    );

    let mut animated_transport_edit = lights.clone();
    animated_transport_edit[2].origin.x -= 0.25;
    let animated_partial = bake_deltas(&animated_transport_edit, Some(&cache));
    let animated_partial_cold = bake_deltas(&animated_transport_edit, None);
    let changed_animated_entries = cold
        .indirect
        .affinity_lights
        .iter()
        .filter(|&&animated_slot| animated_slot == 0)
        .count();
    assert_eq!(
        animated_partial.indirect_tally.misses,
        changed_animated_entries
    );
    assert_eq!(
        animated_partial.indirect_tally.hits + animated_partial.indirect_tally.misses,
        animated_partial.indirect.affinity_lights.len()
    );
    assert_eq!(
        animated_partial.indirect.to_bytes(),
        animated_partial_cold.indirect.to_bytes(),
        "P7 edited indirect pre-drop bytes match --no-cache"
    );
    assert_eq!(
        animated_partial
            .animated_direct
            .try_to_bytes()
            .expect("partial warm animated-direct codec"),
        animated_partial_cold
            .animated_direct
            .try_to_bytes()
            .expect("partial cold animated-direct codec"),
        "P7 edited animated-direct pre-drop bytes match --no-cache"
    );
    assert_eq!(
        finalized_delta_bytes(animated_partial),
        finalized_delta_bytes(animated_partial_cold),
        "P7 animated-light partial hit stays byte-identical through the downstream pipeline"
    );

    let mut static_edit = lights.clone();
    static_edit[0].intensity = 2.0;
    let partial = bake_deltas(&static_edit, Some(&cache));
    let partial_cold = bake_deltas(&static_edit, None);
    assert_eq!(
        partial.direct_tally.misses,
        entries_of(&partial.direct.affinity_lights, 0),
        "P7 a static-light edit re-bakes only its id-41 entries"
    );
    assert_eq!(
        partial.direct.to_bytes(),
        partial_cold.direct.to_bytes(),
        "P7 static-light partial warm direct bytes match --no-cache"
    );
    assert_eq!(
        finalized_delta_bytes(partial),
        finalized_delta_bytes(partial_cold),
        "P7 static-light edit stays byte-identical to --no-cache through the downstream pipeline"
    );
    assert_eq!(
        finalized_delta_bytes(cold),
        finalized_delta_bytes(bake_deltas(&lights, Some(&cache))),
        "P12 exact-zero drop, coarsening, compaction, and cap remain downstream of raw cache"
    );

    // P8: an empty animated namespace returns no section and performs no entry work.
    let static_only = vec![light(DVec3::ZERO, false)];
    let empty = bake_deltas_empty_animated(&static_only, Some(&cache));
    assert_eq!(empty.0, None);
    assert_eq!(empty.1.hits + empty.1.misses, 0);
    let _ = std::fs::remove_dir_all(dir);
}

fn bake_deltas_empty_animated(
    lights: &[MapLight],
    cache: Option<&StageCache>,
) -> (
    Option<DeltaShVolumesSection>,
    crate::delta_sh_cache::ProbeEntryTally,
) {
    let geometry = cube_geometry();
    let (bvh, primitives, _) = build_bvh(&geometry).expect("empty animated BVH");
    let tree = empty_tree();
    let exterior = HashSet::new();
    let animated_lights = AnimatedBakedLights::from_lights(lights);
    let inputs = DeltaBakeInputs {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &primitives,
        geometry: &geometry,
        tree: &tree,
        exterior_leaves: &exterior,
        portals: &[],
        animated_lights: &animated_lights,
    };
    bake_delta_sh_volumes_controlled_with_tally(
        &inputs,
        &inputs.own_flood(&ShConfig { probe_spacing: 1.0 }),
        &ShConfig { probe_spacing: 1.0 },
        cache,
        &control(),
    )
}

/// Lights with at least one CSR entry: what a per-light memo probes.
fn reached_lights(affinity_lights: &[u32]) -> usize {
    affinity_lights.iter().collect::<HashSet<_>>().len()
}

/// The CSR entries of light `light`.
fn entries_of(affinity_lights: &[u32], light: u32) -> usize {
    affinity_lights
        .iter()
        .filter(|&&entry| entry == light)
        .count()
}

/// Ids 41 and 45 memo one entry per light: a first build writes one per
/// reached light, a warm build reads each once, hits every one and writes
/// none, and both emit the --no-cache bytes. Delta SH keeps its per-entry
/// cache beside them.
#[test]
fn direct_and_animated_direct_deltas_memo_per_light_and_warm_equals_cold() {
    let lights = delta_lights();
    let (dir, cache) = fresh_cache("direct_delta_light_memos");
    let cold = bake_deltas(&lights, None);
    let first = bake_deltas(&lights, Some(&cache));
    let first_direct = cache.test_access(DIRECT_SH_DELTA_STAGE.id);
    let first_animated = cache.test_access(ANIMATED_DIRECT_DELTA_SH_STAGE.id);
    cache.clear_test_accesses();
    let warm = bake_deltas(&lights, Some(&cache));
    for (build, snapshot) in [("first", &first), ("warm", &warm)] {
        assert_eq!(
            snapshot.direct.to_bytes(),
            cold.direct.to_bytes(),
            "{build} direct bytes"
        );
        assert_eq!(
            snapshot
                .animated_direct
                .try_to_bytes()
                .expect("animated-direct codec"),
            cold.animated_direct
                .try_to_bytes()
                .expect("cold animated-direct codec"),
            "{build} animated-direct bytes"
        );
    }
    let direct_lights = reached_lights(&cold.direct.affinity_lights);
    let animated_lights = reached_lights(&cold.animated_direct.affinity_lights);
    assert!(
        direct_lights > 1 && animated_lights > 1,
        "fixture reaches two lights each"
    );
    for (stage, filled, lights) in [
        (DIRECT_SH_DELTA_STAGE.id, first_direct, direct_lights),
        (
            ANIMATED_DIRECT_DELTA_SH_STAGE.id,
            first_animated,
            animated_lights,
        ),
    ] {
        assert_eq!(
            (filled.read_attempts, filled.read_hits, filled.writes),
            (lights, 0, lights),
            "{stage} first build: one probe and one write per light"
        );
        let served = cache.test_access(stage);
        assert_eq!(
            (served.read_attempts, served.read_hits, served.writes),
            (lights, lights, 0),
            "{stage} warm build: every light hits"
        );
    }
    assert_eq!(first.direct_tally.hits, 0);
    assert_eq!(first.animated_direct_tally.hits, 0);
    assert_eq!(warm.direct_tally.misses, 0);
    assert_eq!(warm.animated_direct_tally.misses, 0);
    assert_eq!(cold.direct_tally.hits + cold.animated_direct_tally.hits, 0);
    assert_eq!(first.indirect_tally.hits, 0);
    assert_eq!(warm.indirect_tally.misses, 0, "Delta SH keeps its cache");
    let _ = std::fs::remove_dir_all(dir);
}

/// A warm build over memos that all hit traces nothing for ids 27, 41 and
/// 45; the filling build traced.
#[test]
fn warm_delta_bakes_trace_no_ray() {
    let lights = delta_lights();
    let (dir, cache) = fresh_cache("warm_delta_rays");
    let (_, filling) = crate::bake_counters::counted(2, || bake_deltas(&lights, Some(&cache)));
    assert!(filling.shadow_rays > 0, "the filling build traces");
    let (warm, serving) = crate::bake_counters::counted(2, || bake_deltas(&lights, Some(&cache)));
    assert_eq!(
        warm.direct_tally.misses + warm.animated_direct_tally.misses,
        0
    );
    assert_eq!(
        (
            serving.shadow_rays,
            serving.gather_rays,
            serving.bounce_rays
        ),
        (0, 0, 0),
        "a warm delta build traces nothing"
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// Editing one static light's colour re-bakes only that light's id-41
/// entries; editing one animated light's transport re-bakes only its id-45
/// entries, and its colour none. Every edited build equals --no-cache.
#[test]
fn a_light_edit_rebakes_only_that_lights_direct_delta_entries() {
    let lights = delta_lights();
    let (dir, cache) = fresh_cache("direct_delta_light_edits");
    let base = bake_deltas(&lights, Some(&cache));

    let mut recoloured = lights.clone();
    recoloured[0].color = [1.0, 0.5, 0.25];
    let warm = bake_deltas(&recoloured, Some(&cache));
    let cold = bake_deltas(&recoloured, None);
    assert_eq!(warm.direct.to_bytes(), cold.direct.to_bytes());
    assert_ne!(
        warm.direct.to_bytes(),
        base.direct.to_bytes(),
        "the colour reaches id 41"
    );
    assert_eq!(
        warm.direct_tally.misses,
        entries_of(&warm.direct.affinity_lights, 0),
        "only the recoloured light's entries re-bake"
    );
    assert!(warm.direct_tally.hits > 0, "the other light hits");
    assert_eq!(
        warm.animated_direct_tally.misses, 0,
        "id 45 holds no static light"
    );

    let mut animated_recoloured = lights.clone();
    animated_recoloured[2].color = [0.2, 0.4, 0.6];
    animated_recoloured[2].intensity = 7.0;
    let warm = bake_deltas(&animated_recoloured, Some(&cache));
    assert_eq!(
        warm.animated_direct_tally.misses, 0,
        "id 45 bakes unit radiance: an animated colour edit hits"
    );

    let mut animated_moved = lights.clone();
    animated_moved[2].falloff_range = 2.5;
    let warm = bake_deltas(&animated_moved, Some(&cache));
    let cold = bake_deltas(&animated_moved, None);
    assert_eq!(
        warm.animated_direct.try_to_bytes().expect("warm codec"),
        cold.animated_direct.try_to_bytes().expect("cold codec")
    );
    assert_eq!(
        warm.animated_direct_tally.misses,
        entries_of(&warm.animated_direct.affinity_lights, 0),
        "only the edited animated light's entries re-bake"
    );
    assert!(
        warm.animated_direct_tally.hits > 0,
        "the other animated light hits"
    );
    assert_eq!(warm.direct_tally.misses, 0, "id 41 holds no animated light");
    let _ = std::fs::remove_dir_all(dir);
}

/// Retexturing a face moves no occluding vertex or index, so neither direct
/// memo re-bakes; moving a vertex re-bakes both.
#[test]
fn a_retexture_rebakes_no_direct_delta_entry() {
    let lights = delta_lights();
    let (dir, cache) = fresh_cache("direct_delta_retexture");
    bake_deltas_over(&lights, &cube_geometry(), Some(&cache));
    let mut retextured = cube_geometry();
    retextured.geometry.faces[0].texture_index = 3;
    retextured.texture_names.names = vec!["a".into(), "b".into(), "c".into(), "d".into()];
    let warm = bake_deltas_over(&lights, &retextured, Some(&cache));
    assert_eq!(
        (warm.direct_tally.misses, warm.animated_direct_tally.misses),
        (0, 0),
        "a retexture hits both memos"
    );
    let mut moved = cube_geometry();
    moved.geometry.vertices[0].position[1] += 0.25;
    let warm = bake_deltas_over(&lights, &moved, Some(&cache));
    assert_eq!(
        (warm.direct_tally.hits, warm.animated_direct_tally.hits),
        (0, 0),
        "an occluder edit re-bakes both memos"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn p11_direct_stats_observe_raw_zero_entries_before_selection_retention_drop() {
    let mut zero_light = light(DVec3::ZERO, false);
    zero_light.intensity = 0.0;
    let lights = vec![zero_light];
    let selected = EntityShadowLightsSection {
        light_indices: vec![0],
    };
    let (first, _) = bake_direct_delta_only(&lights, &selected, &control());
    let (repeat, _) = bake_direct_delta_only(&lights, &selected, &control());
    let (raw, stats) = repeat.expect("zero-radiance selected light still has reached cells");
    let (_, first_stats) = first.expect("initial zero-radiance direct bake");

    assert_eq!(stats, first_stats, "a repeat bake reproduces the stats");
    assert!(
        raw.affinity_lights.len() > 1,
        "fixture needs entries to drop"
    );
    assert!(
        raw.delta_subblocks
            .as_chunks::<DELTA_TILE_TEXEL_F16_COUNT>()
            .0
            .iter()
            .all(|rgb| rgb.iter().all(|value| *value & 0x7fff == 0)),
        "zero authored intensity must produce zero RGB direct deltas"
    );
    let raw_entry_count = raw.affinity_lights.len();
    let raw_bytes = raw.delta_subblocks.len() * std::mem::size_of::<u16>();
    assert_eq!(stats.rows.len(), 1);
    assert_eq!(stats.rows[0].csr_entry_count, raw_entry_count);
    assert_eq!(stats.rows[0].byte_total, raw_bytes);
    assert_eq!(stats.total_bytes, raw_bytes);

    let mut sections = PostBakeDeltaSections::new(
        DeltaSectionConfig::default(),
        None,
        Some(selected),
        Some(raw),
        None,
    );
    sections
        .apply_exact_zero_drop_policy(&ScriptMutableDescriptorSlots::empty(0))
        .expect("direct zero drop");
    let retained = sections.direct.expect("selected direct section retained");
    assert_eq!(retained.affinity_lights, vec![0]);
    assert!(raw_entry_count > retained.affinity_lights.len());

    let capture = LogCapture::start();
    crate::pipeline::log_direct_sh_delta_stats_for_test(Some(&stats), false);
    capture.assert_logged_once(Level::Info, "DirectShDeltaVolumes:");
}

// A light written ahead of the others shifts every source index but seeds
// no other light: each light seeds on its content
// ([`crate::light_seed_axis::light_seed_axis`]), so every old light's direct
// and animated-direct entry is served, and the warm bake equals the cold.
#[test]
fn source_index_shift_keeps_direct_and_animated_direct_entries() {
    let lights = delta_lights();
    let (dir, cache) = fresh_cache("animated_direct_source_index");
    let base = bake_deltas(&lights, Some(&cache));
    let mut shifted = lights.clone();
    shifted.insert(0, light(DVec3::new(20.0, 0.0, 0.0), false));
    let shifted_result = bake_deltas(&shifted, Some(&cache));
    let shifted_cold = bake_deltas(&shifted, None);
    assert_eq!(
        shifted_result
            .animated_direct
            .try_to_bytes()
            .expect("shifted warm animated-direct codec"),
        shifted_cold
            .animated_direct
            .try_to_bytes()
            .expect("shifted cold animated-direct codec"),
        "P13 a source-index shift keeps animated-direct bytes"
    );
    assert_eq!(
        shifted_result.direct.to_bytes(),
        shifted_cold.direct.to_bytes(),
        "a static-index shift keeps direct-delta bytes"
    );
    assert!(base.animated_direct_tally.misses > 0 && base.direct_tally.misses > 0);
    assert_eq!(
        shifted_result.animated_direct_tally.hits, base.animated_direct_tally.misses,
        "every animated light's seed held, so every animated entry is served"
    );
    // Only the new light's entries miss; every old light's entry the
    // selection still holds is served (under index seeds none was).
    assert_eq!(
        (
            shifted_result.direct_tally.hits,
            shifted_result.direct_tally.misses
        ),
        (8, 4),
        "every old light's seed held, so its direct entries are served"
    );
    let repeat = bake_deltas(&lights, Some(&cache));
    assert_eq!(repeat.indirect_tally.misses, 0);
    assert_eq!(repeat.direct_tally.misses, 0);
    assert_eq!(repeat.animated_direct_tally.misses, 0);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn p15_seed_zero_indirect_and_animated_direct_do_not_cross_serve_one_shared_cache() {
    // Centred inside one world-lattice affinity cell, [0, 4) m on every axis
    // at 1 m spacing; a cube about the origin would straddle eight.
    let lights = vec![light(DVec3::splat(2.0), true)];
    let animated = AnimatedBakedLights::from_lights(&lights);
    assert_eq!(animated.entries()[0].source_index, 0);
    let mut geometry = cube_geometry_with_extent(0.25);
    for vertex in &mut geometry.geometry.vertices {
        vertex.position = vertex.position.map(|c| c + 2.0);
    }
    let (cold_indirect, _, cold_animated, _) = bake_animated_delta_pair(&lights, &geometry, None);

    assert_eq!(cold_indirect.affinity_dims, [1, 1, 1]);
    assert_eq!(cold_animated.affinity_dims, [1, 1, 1]);
    assert_eq!(cold_indirect.affinity_lights, vec![0]);
    assert_eq!(cold_animated.affinity_lights, vec![0]);
    assert_ne!(
        cold_indirect.delta_subblocks, cold_animated.delta_subblocks,
        "fixture must distinguish indirect transport from animated direct transport"
    );

    // Both bakes see the same geometry, one affinity cell, spacing,
    // validity, unitized light and seed zero. Their stage ids differ, so
    // neither may serve the other's payload from the shared cache.
    assert_ne!(
        INDIRECT_DELTA_SH_STAGE_ID,
        ANIMATED_DIRECT_DELTA_SH_STAGE.id
    );
    let (dir, cache) = fresh_cache("seed_zero_cross_bake");
    let (first_indirect, first_indirect_tally, first_animated, first_animated_tally) =
        bake_animated_delta_pair(&lights, &geometry, Some(&cache));
    assert_eq!(first_indirect_tally.hits, 0);
    assert_eq!(first_indirect_tally.misses, 1);
    assert_eq!(first_animated_tally.hits, 0);
    assert_eq!(first_animated_tally.misses, 1);
    assert_eq!(
        first_indirect.delta_subblocks,
        cold_indirect.delta_subblocks
    );
    assert_eq!(
        first_animated.delta_subblocks,
        cold_animated.delta_subblocks
    );

    let (warm_indirect, warm_indirect_tally, warm_animated, warm_animated_tally) =
        bake_animated_delta_pair(&lights, &geometry, Some(&cache));
    assert_eq!(warm_indirect_tally.misses, 0);
    assert_eq!(warm_indirect_tally.hits, 1);
    assert_eq!(warm_animated_tally.misses, 0);
    assert_eq!(warm_animated_tally.hits, 1);
    assert_eq!(warm_indirect.delta_subblocks, cold_indirect.delta_subblocks);
    assert_eq!(warm_animated.delta_subblocks, cold_animated.delta_subblocks);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn five_sections_corruption_is_a_soft_miss_and_stage_versions_change_keys() {
    let lights = delta_lights();
    let (dir, cache) = fresh_cache("all_corruption");
    let baseline = bake_deltas(&lights, Some(&cache));
    corrupt_cache_entries(&dir);
    let rebaked = bake_deltas(&lights, Some(&cache));
    assert_eq!(baseline.indirect.to_bytes(), rebaked.indirect.to_bytes());
    assert_eq!(baseline.direct.to_bytes(), rebaked.direct.to_bytes());
    assert_eq!(
        baseline
            .animated_direct
            .try_to_bytes()
            .expect("baseline codec"),
        rebaked
            .animated_direct
            .try_to_bytes()
            .expect("rebaked codec")
    );
    assert!(rebaked.indirect_tally.misses > 0);
    assert!(rebaked.direct_tally.misses > 0);
    assert!(rebaked.animated_direct_tally.misses > 0);

    let tree = tree_with_leaves(&[DVec3::ZERO]);
    let cell_key = cell_visibility_cache_key(&tree, &[], CELL_VISIBILITY_STAGE_VERSION);
    let bumped_cell_key = cell_visibility_cache_key(&tree, &[], CELL_VISIBILITY_STAGE_VERSION + 1);
    assert_ne!(cell_key.as_filename(), bumped_cell_key.as_filename());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn five_stage_version_bumps_miss_then_hit() {
    let key_light = light(DVec3::ZERO, true);
    let (dir, cache) = fresh_cache("stage_version_contracts");
    let delta_keys = [(INDIRECT_DELTA_SH_STAGE_ID, INDIRECT_DELTA_SH_STAGE_VERSION)];
    for (stage_id, version) in delta_keys {
        let previous = delta_sh_entry_cache_key(&DeltaShEntryKeyInputs {
            stage_id,
            stage_version: version - 1,
            cell: [0; 3],
            probe_spacing: 1.0,
            valid_probe_mask: u64::MAX,
            light: &key_light,
            reach: &[9; 32],
            tracer_epoch: 0,
        });
        let current = delta_sh_entry_cache_key(&DeltaShEntryKeyInputs {
            stage_id,
            stage_version: version,
            cell: [0; 3],
            probe_spacing: 1.0,
            valid_probe_mask: u64::MAX,
            light: &key_light,
            reach: &[9; 32],
            tracer_epoch: 0,
        });
        cache.put(&previous, b"previous-format payload");
        assert_eq!(
            cache.get(&current),
            None,
            "the current key must not serve a previous-format {stage_id} payload"
        );
        cache.put(&current, b"current-format payload");
        assert_eq!(
            cache.get(&current),
            Some(b"current-format payload".to_vec()),
        );
        assert_eq!(
            cache.get(&current),
            Some(b"current-format payload".to_vec()),
            "a second warm lookup must serve the byte-identical current payload",
        );
    }

    let tree = tree_with_leaves(&[DVec3::ZERO]);
    let current_cell = cell_visibility_cache_key(&tree, &[], CELL_VISIBILITY_STAGE_VERSION);
    let bumped_cell = cell_visibility_cache_key(&tree, &[], CELL_VISIBILITY_STAGE_VERSION + 1);
    cache.put(&current_cell, b"current");
    assert_eq!(cache.get(&bumped_cell), None);
    cache.put(&bumped_cell, b"bumped");
    assert_eq!(cache.get(&bumped_cell), Some(b"bumped".to_vec()));

    let geometry = cube_geometry();
    let (bvh, primitives, _) = build_bvh(&geometry).expect("chunk version BVH");
    let tree = empty_tree();
    let exterior = HashSet::new();
    let lights = vec![light(DVec3::ZERO, false)];
    let alpha = AlphaLightsNs::from_lights(&lights);
    let inputs = ChunkLightListInputs {
        bvh: &bvh,
        primitives: &primitives,
        geometry: &geometry,
        lights: &alpha,
        tree: &tree,
        portals: &[],
        exterior_leaves: &exterior,
    };
    let current_chunk = chunk_light_list_cache_key_of(&inputs, 8.0, 64);
    let bumped_chunk = chunk_light_list_cache_key_with_version(
        &inputs,
        &crate::digest::GeometryDigests::of(
            inputs.geometry,
            crate::digest::GeometryState::PreAtlas,
        )
        .unwrap(),
        8.0,
        64,
        CHUNK_LIGHT_LIST_STAGE_VERSION + 1,
        crate::ray_traversal::TRACER_EPOCH,
    );
    cache.put(&current_chunk, b"current");
    assert_eq!(cache.get(&bumped_chunk), None);
    cache.put(&bumped_chunk, b"bumped");
    assert_eq!(cache.get(&bumped_chunk), Some(b"bumped".to_vec()));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn lighting_scale_cache_versions_pin_current_epochs() {
    assert_eq!(DIRECT_SH_STAGE_VERSION, 10);
    assert_eq!(DIRECT_SH_DELTA_STAGE.version, 6);
    assert_eq!(ANIMATED_DIRECT_DELTA_SH_STAGE.version, 6);
    assert_eq!(BILLBOARD_DIRECT_SCATTER_STAGE_VERSION, 8);
    assert_eq!(ANIMATED_BILLBOARD_DIRECT_SCATTER_STAGE_VERSION, 7);
    assert_eq!(INDIRECT_DELTA_SH_STAGE_VERSION, 8);
    assert_eq!(SH_PATCH_LAYER_STAGE_VERSION, 5);
    assert_eq!(SH_BASE_VOLUME_STAGE_VERSION, 10);
    assert_eq!(crate::pipeline::SH_ANALYSIS_STAGE_VERSION, 1);
    assert_eq!(crate::direct_sh_bake::DIRECT_SH_SECTION_STAGE_VERSION, 1);
    assert_eq!(crate::surface_radiance::SH_RAY_CHUNK_STAGE_VERSION, 1);
    assert_eq!(lightmap_stage::INERT_VERDICT_VERSION, 1);
    assert_eq!(lightmap_stage::BLOCK_MEMO_VERSION, 1);
    assert_eq!(crate::shadowmask_bake::SHADOWMASK_LAYER_VERSION, 3);
    // Every SH memo files under its own stage id.
    let sh_stage_ids = [
        SH_PATCH_LAYER_STAGE_ID,
        SH_RAY_CHUNK_STAGE_ID,
        SH_BASE_VOLUME_STAGE_ID,
        INDIRECT_DELTA_SH_STAGE_ID,
        DIRECT_SH_STAGE_ID,
        DIRECT_SH_DELTA_STAGE.id,
        ANIMATED_DIRECT_DELTA_SH_STAGE.id,
        BILLBOARD_DIRECT_SCATTER_STAGE_ID,
        ANIMATED_BILLBOARD_DIRECT_SCATTER_STAGE_ID,
        crate::pipeline::SH_ANALYSIS_STAGE_ID,
        crate::direct_sh_bake::DIRECT_SH_SECTION_STAGE_ID,
    ];
    let distinct: HashSet<&str> = sh_stage_ids.into_iter().collect();
    assert_eq!(distinct.len(), sh_stage_ids.len(), "{sh_stage_ids:?}");

    let (dir, cache) = fresh_cache("cone_reach_billboard_epoch");
    let current = CacheKey::new(
        BILLBOARD_DIRECT_SCATTER_STAGE_ID,
        BILLBOARD_DIRECT_SCATTER_STAGE_VERSION,
        &[0; 32],
    );
    let bumped = CacheKey::new(
        BILLBOARD_DIRECT_SCATTER_STAGE_ID,
        BILLBOARD_DIRECT_SCATTER_STAGE_VERSION + 1,
        &[0; 32],
    );
    assert_ne!(current.as_filename(), bumped.as_filename());
    cache.put(&current, b"current");
    assert_eq!(cache.get(&bumped), None);
    let _ = std::fs::remove_dir_all(dir);
}
