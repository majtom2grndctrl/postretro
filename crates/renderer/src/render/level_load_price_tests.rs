//! What the compiler prices a level's own load at, against the memory ledger
//! of a renderer that loaded it.
//! See: context/lib/resource_management.md; testing_guide.md §3 (GPU tests)

use std::path::PathBuf;

use postretro_level_format::bvh::{BvhLeaf, BvhNode, BvhSection};
use postretro_level_format::geometry::{GeometrySection, Vertex};
use postretro_level_format::level_load_cost::{
    CULL_FIXED_BYTES, CULL_LEAF_BYTES, EMISSIVE_ID_BYTES, GLOW_TABLE_BYTES,
    LIGHTMAP_BLOCK_TABLE_ENTRY_BYTES, LevelLoad, LevelLoadCost, LevelLoadSections, LevelModels,
    LoadAssets, LoadTerm, MODEL_VERTEX_BYTES, ModelLoad, PROBE_MAP_ENTRY_BYTES, PROBE_SUMS_BYTES,
    PROBE_TABLE_HEADER_BYTES, PROBE_TABLE_ROW_BYTES, SPEC_OWNER_BYTES, ShLoad, WORLD_VERTEX_BYTES,
    WholeShLoad, price_level_load,
};
use postretro_level_format::map_entity::MapEntityRecord;
use postretro_level_format::prm::cache_filename_for_key;
use postretro_level_format::reflection_probes::WATER_PROBE_CEILING;
use postretro_memory::Family;
use postretro_render_cpu::emissive_volume;
use postretro_render_cpu::fluid_surface::reflection::{
    FLUID_PROBE_SUMS_BYTES, FLUID_PROBE_TABLE_BYTES,
};
use postretro_render_cpu::lightmap_pool::BLOCK_TABLE_ENTRY_BYTES;
use postretro_render_cpu::reflection_probe_pool::PROBE_SLOT_ENTRY_BYTES;
use postretro_render_data::geometry::WorldVertex;
use postretro_render_data::material::TextureMaterial;

use crate::candidate_cull::CANDIDATE_PARAMS_SIZE;
use crate::compute_cull::{CULL_UNIFORMS_SIZE, DRAW_INDIRECT_SIZE, VISIBLE_CELLS_BYTES};
use crate::render::gpu_test_harness::{live_label_bytes, offscreen_renderer_or_skip};
use crate::render::level_build::tests::{
    LegacyFixture, MODEL, dev_root, legacy_fixture, parsed_model, publish_retire, take,
};
use crate::render::renderer_geometry::SPEC_OWNER_STRIDE;
use crate::render::{LevelSetId, Renderer, level_world_to_geometry};

/// Every buffer of the world and mover meshes and of the BVH culls. The
/// dev-tools readbacks beside them are not priced.
const WORLD_GEOMETRY: [&str; 18] = [
    "World Vertex Buffer",
    "World Spec Owner Buffer",
    "World Emissive Volume Buffer",
    "Emissive Volume Table",
    "World Index Buffer",
    "Wireframe Line Index Buffer",
    "BVH Node Storage",
    "BVH Leaf Storage",
    "Visible Cells Bitmask",
    "Cull Uniforms",
    "Indirect Draw Buffer",
    "Cull Status Buffer",
    "Candidate Cull Uniforms",
    "Candidate Leaves",
    "Candidate Cull Params",
    "Candidate Submitted Counter",
    "Kinematic Brush Vertex Buffer",
    "Kinematic Brush Index Buffer",
];

/// Every SH buffer and texture of a level that streams none.
const WHOLE_SH: [&str; 23] = [
    "SH Base Octahedral Atlas",
    "SH Total Octahedral Atlas",
    "SH Depth Moments",
    "SH Direct Octahedral Atlas",
    "SH Direct Octahedral Atlas Dummy",
    "SH Direct Composed Atlas",
    "SH Direct Promotion Handoff Atlas",
    "SH Direct Compose Intermediate Atlas",
    "SH Compose Delta Subblocks (f16)",
    "SH Compose Affinity Offsets",
    "SH Compose Affinity Lights",
    "SH Compose Probe Indirection",
    "SH Compose Delta Compaction Meta",
    "Direct SH Compose Delta Subblocks (f16)",
    "Direct SH Compose Affinity Offsets",
    "Direct SH Compose Affinity Lights",
    "Direct SH Compose Probe Indirection",
    "Direct SH Compose Delta Compaction Meta",
    "Animated Direct SH Compose Delta Subblocks (f16)",
    "Animated Direct SH Compose Affinity Offsets",
    "Animated Direct SH Compose Affinity Lights",
    "Animated Direct SH Compose Probe Indirection",
    "Animated Direct SH Compose Delta Compaction Meta",
];

/// The fixture model again, under a handle no placement names: a weapon's or
/// an enemy's, as the runtime would read it.
pub(in crate::render) const UNPLACED_MODEL: &str = "unplaced";

/// Bundles read from cache roots, and the fixture model.
pub(crate) struct DiskAssets {
    roots: Vec<PathBuf>,
}

impl LoadAssets for DiskAssets {
    fn material_sidecar(&mut self, key: &[u8; 32]) -> Option<Vec<u8>> {
        let name = format!("{}.prm", cache_filename_for_key(key));
        self.roots
            .iter()
            .find_map(|root| std::fs::read(root.join(&name)).ok())
    }

    fn model(&mut self, handle: &str) -> Option<ModelLoad> {
        [MODEL, UNPLACED_MODEL]
            .contains(&handle)
            .then(|| postretro_model::load_cost::model_load(&parsed_model()))
    }
}

/// For a level that names no texture and no model.
pub(crate) fn no_assets() -> DiskAssets {
    DiskAssets { roots: Vec::new() }
}

fn assert_world_geometry(renderer: &Renderer, id: LevelSetId, price: &LevelLoadCost) {
    assert_eq!(
        live_label_bytes(&renderer.device, Some(id.lifetime()), &WORLD_GEOMETRY),
        price.bytes(LoadTerm::WorldGeometry),
        "{}",
        LoadTerm::WorldGeometry.label()
    );
}

/// For a level with no animated lightmap: the empty table it still binds.
fn assert_animated_block_table(renderer: &Renderer, id: LevelSetId, price: &LevelLoadCost) {
    assert_eq!(
        live_label_bytes(
            &renderer.device,
            Some(id.lifetime()),
            &["Animated LM Block Table"]
        ),
        price.bytes(LoadTerm::AnimatedLightmap)
    );
}

fn family_bytes(renderer: &Renderer, id: LevelSetId, family: Family) -> u64 {
    renderer
        .memory_snapshot()
        .families
        .iter()
        .filter(|row| row.family == family && row.lifetime == id.lifetime())
        .map(|row| row.bytes())
        .sum()
}

/// The sizes of [`legacy_fixture`]'s triangle: a price reads counts alone.
fn one_triangle() -> (GeometrySection, BvhSection) {
    let vertex = Vertex::new(
        [0.0; 3],
        [0.0; 2],
        [0.0, 1.0, 0.0],
        [1.0, 0.0, 0.0],
        true,
        [0.0; 2],
        0,
    );
    let node = BvhNode {
        aabb_min: [0.0; 3],
        skip_index: 2,
        aabb_max: [0.0; 3],
        left_child_or_leaf_index: 0,
        flags: 0,
        _padding: 0,
    };
    let leaf = BvhLeaf {
        aabb_min: [0.0; 3],
        material_bucket_id: 0,
        aabb_max: [0.0; 3],
        index_offset: 0,
        index_count: 3,
        cell_id: 0,
        chunk_range_start: 0,
        chunk_range_count: 0,
    };
    (
        GeometrySection {
            vertices: vec![vertex; 3],
            indices: vec![0, 1, 2],
            faces: Vec::new(),
        },
        BvhSection {
            nodes: vec![node; 2],
            leaves: vec![leaf],
            root_node_index: 0,
        },
    )
}

#[test]
fn priced_strides_are_the_gpu_strides() {
    assert_eq!(WORLD_VERTEX_BYTES, WorldVertex::STRIDE as u64);
    assert_eq!(SPEC_OWNER_BYTES, SPEC_OWNER_STRIDE as u64);
    assert_eq!(EMISSIVE_ID_BYTES, size_of::<u32>() as u64);
    assert_eq!(GLOW_TABLE_BYTES, emissive_volume::GLOW_TABLE_BYTES as u64);
    assert_eq!(
        MODEL_VERTEX_BYTES,
        size_of::<postretro_model::mesh::SkinnedVertex>() as u64
    );
    assert_eq!(CULL_LEAF_BYTES, DRAW_INDIRECT_SIZE + 4 + 4);
    assert_eq!(
        CULL_FIXED_BYTES,
        VISIBLE_CELLS_BYTES + 2 * CULL_UNIFORMS_SIZE as u64 + CANDIDATE_PARAMS_SIZE + 4
    );
    assert_eq!(
        LIGHTMAP_BLOCK_TABLE_ENTRY_BYTES,
        BLOCK_TABLE_ENTRY_BYTES as u64
    );
    assert_eq!(PROBE_MAP_ENTRY_BYTES, PROBE_SLOT_ENTRY_BYTES as u64);
    let rows = WATER_PROBE_CEILING as u64;
    assert_eq!(
        PROBE_TABLE_HEADER_BYTES + rows * PROBE_TABLE_ROW_BYTES,
        FLUID_PROBE_TABLE_BYTES as u64
    );
    assert_eq!(rows * PROBE_SUMS_BYTES, FLUID_PROBE_SUMS_BYTES as u64);
}

// Volumes with a direct atlas and no baked delta, one baked texture and one
// skinned model, built on the upload thread as a load builds them.
#[test]
fn a_whole_load_allocates_what_it_is_priced_at() {
    let test = "a_whole_load_allocates_what_it_is_priced_at";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
        return;
    };
    let fixture = legacy_fixture(0x5A);
    let (builder, mut pending) = renderer.begin_level_set_build(renderer.level_build_tiers());
    fixture.queue(&builder, true);
    builder.finish();
    let id = take(&mut renderer, &mut pending).expect("the off-main build succeeds");
    publish_retire(&mut renderer, id);

    let price = legacy_price(&fixture);
    assert!(!price.is_lower_bound());
    assert_world_geometry(&renderer, id, &price);
    assert_animated_block_table(&renderer, id, &price);
    assert_eq!(
        family_bytes(&renderer, id, Family::Materials),
        price.bytes(LoadTerm::WorldTextures)
    );
    assert_eq!(
        family_bytes(&renderer, id, Family::Models),
        price.bytes(LoadTerm::Models)
    );
    assert_eq!(
        live_label_bytes(&renderer.device, Some(id.lifetime()), &WHOLE_SH),
        price.bytes(LoadTerm::ShVolumes)
    );
}

/// What [`legacy_fixture`]'s level, its model queued with it, is priced at.
pub(in crate::render) fn legacy_price(fixture: &LegacyFixture) -> LevelLoadCost {
    let entities = [MapEntityRecord {
        classname: "prop_mesh".to_owned(),
        key_values: vec![("model".to_owned(), MODEL.to_owned())],
        ..MapEntityRecord::default()
    }];
    legacy_price_with(fixture, LevelModels::Placed(&entities))
}

/// [`legacy_price`] of the level loading `models`.
pub(in crate::render) fn legacy_price_with(
    fixture: &LegacyFixture,
    models: LevelModels<'_>,
) -> LevelLoadCost {
    let (geometry, bvh) = one_triangle();
    let mut assets = DiskAssets {
        roots: vec![fixture.dir.path().to_owned(), dev_root().join("cache")],
    };
    price_level_load(
        &LevelLoad {
            geometry: (&geometry).into(),
            bvh: (&bvh).into(),
            world_textures: fixture.names.len(),
            texture_keys: Some(&fixture.keys),
            models,
            sh: Some(ShLoad::Whole(WholeShLoad::of_sections(
                &fixture.sh,
                Some(&fixture.direct),
                None,
                None,
                None,
            ))),
            ..LevelLoad::default()
        },
        &mut assets,
    )
}

// The whole path the CLI takes: sections read back from the built file.
#[test]
fn a_built_files_load_allocates_what_the_file_is_priced_at() {
    let test = "a_built_files_load_allocates_what_the_file_is_priced_at";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
        return;
    };
    let (_temp, path) = crate::render::sh_streaming::write_nine_cluster_prl();
    let file = std::fs::read(&path).unwrap();
    let meta = postretro_level_format::read_container(&mut &file[..]).unwrap();
    let sections = LevelLoadSections::from_prl(&file, &meta).unwrap();

    let mut world = postretro_level_loader::load_prl(path.to_str().unwrap()).unwrap();
    let root = tempfile::tempdir().unwrap();
    let materials = vec![TextureMaterial::DEFAULT; world.texture_names.len()];
    renderer.install_textures(
        &world.texture_names,
        &world.texture_cache_keys,
        root.path(),
        &materials,
    );
    renderer.normalize_world_uvs(&mut world);
    let payloads = world.take_gpu_lighting_payloads();
    renderer
        .install_level_geometry(&level_world_to_geometry(&world, &materials), payloads)
        .expect("streamed install");
    let id = renderer.level().id;

    let mut assets = DiskAssets {
        roots: vec![root.path().to_owned()],
    };
    let price = price_level_load(&sections.load(), &mut assets);
    assert_eq!(
        price_level_load(
            &world.priced_load(LevelModels::Placed(&world.map_entities)),
            &mut assets
        ),
        price,
        "a loaded level is priced as its file is"
    );
    assert_world_geometry(&renderer, id, &price);
    assert_animated_block_table(&renderer, id, &price);
    assert_eq!(
        family_bytes(&renderer, id, Family::Materials),
        price.bytes(LoadTerm::WorldTextures)
    );
    assert_eq!(
        live_label_bytes(
            &renderer.device,
            Some(id.lifetime()),
            &[
                "Streamed SH Depth Moments",
                "Streamed SH Compose Indirection",
                "Streamed SH Indirect CSR Row Pairs",
            ]
        ),
        // The lattice's moments and indirection, and nine cells' row pairs.
        price.bytes(LoadTerm::ShVolumes) - 9 * 12,
        "all but the cells' share of the compaction table, which holds pool entries too"
    );
}
