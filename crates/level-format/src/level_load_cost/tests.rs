use std::collections::HashMap;

use super::*;
use crate::bvh::BvhSection;
use crate::geometry::{GeometrySection, Vertex};
use crate::kinematic_geometry::{KinematicGeometrySection, KinematicMoverRecord};
use crate::map_entity::MapEntityRecord;
use crate::prm::{PrmFile, PrmFormat, PrmHeader, PrmSlot, PrmSlots, STAGE_VERSION};

mod lighting;
mod section_reads;

/// A bundle holding an 8×4 diffuse and an 8×8 normal map.
const BUNDLE_KEY: [u8; 32] = [7; 32];
/// Diffuse mips 128 + 32 + 8 + 4, normal mips 64 + 16, and the specular and
/// emissive placeholders.
const BUNDLE_BYTES: u64 = 172 + 1 + 80 + 4;
const PLACEHOLDER_BYTES: u64 = 16_384 + 1 + 4 + 4;
/// The emissive glow table and the animated-lightmap block table each take one
/// whole uniform binding.
const UNIFORM_TABLE_BYTES: u64 = 65_536;

#[derive(Default)]
struct Assets {
    sidecars: HashMap<[u8; 32], Vec<u8>>,
    models: HashMap<&'static str, ModelLoad>,
    sidecar_reads: usize,
}

impl LoadAssets for Assets {
    fn material_sidecar(&mut self, key: &[u8; 32]) -> Option<Vec<u8>> {
        self.sidecar_reads += 1;
        self.sidecars.get(key).cloned()
    }

    fn model(&mut self, handle: &str) -> Option<ModelLoad> {
        self.models.get(handle).cloned()
    }
}

fn assets() -> Assets {
    Assets {
        sidecars: HashMap::from([(BUNDLE_KEY, sidecar(1))]),
        ..Assets::default()
    }
}

fn sidecar(layer_count: u16) -> Vec<u8> {
    let slot = |format, width, height, level_count, layer_bytes: usize| PrmSlot {
        format,
        width,
        height,
        level_count,
        payload: vec![0; layer_bytes * usize::from(layer_count)],
    };
    PrmFile {
        header: PrmHeader {
            stage_version: STAGE_VERSION,
            slot_mask: PrmSlots::DIFFUSE | PrmSlots::NORMAL,
            bundle_hash: [0; 32],
            total_body_bytes: 0,
            layer_count,
        },
        slots: [
            Some(slot(PrmFormat::Rgba8UnormSrgb, 8, 4, 4, 172)),
            None,
            Some(slot(PrmFormat::Bc5RgUnorm, 8, 8, 2, 80)),
            None,
        ],
    }
    .to_bytes()
    .unwrap()
}

fn vertices(count: usize) -> Vec<Vertex> {
    let vertex = Vertex::new(
        [0.0; 3],
        [0.0; 2],
        [0.0, 1.0, 0.0],
        [1.0, 0.0, 0.0],
        true,
        [0.0; 2],
        0,
    );
    vec![vertex; count]
}

fn geometry(vertex_count: usize, index_count: usize) -> GeometrySection {
    GeometrySection {
        vertices: vertices(vertex_count),
        indices: vec![0; index_count],
        faces: Vec::new(),
    }
}

fn mover(mover_id: u32, vertex_count: usize, index_count: usize) -> KinematicMoverRecord {
    KinematicMoverRecord {
        mover_id,
        name: String::new(),
        tags: Vec::new(),
        origin: [0.0; 3],
        nodes: Vec::new(),
        speed: 1.0,
        wait_ms: 0.0,
        move_mode: 0,
        start_on_spawn: false,
        vertices: vertices(vertex_count),
        indices: vec![0; index_count],
        face_meta: Vec::new(),
        spin_axis: [0.0, 1.0, 0.0],
        spin_speed_deg_s: 0.0,
        spin_accel_deg_s2: 0.0,
        carry_yaw: false,
        block_policy: "stop".to_owned(),
        crush_damage: 0.0,
        crush_damage_type: None,
        crush_interval_ms: 0.0,
        auto_close_ms: None,
        open_event: None,
        close_event: None,
        blocked_event: None,
        crush_event: None,
        sealed_portal_ids: Vec::new(),
        carried_lights: Vec::new(),
        open_sound: None,
        close_sound: None,
        blocked_sound: None,
        crush_sound: None,
    }
}

fn entity(classname: &str, key_values: &[(&str, &str)]) -> MapEntityRecord {
    MapEntityRecord {
        classname: classname.to_owned(),
        key_values: key_values
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect(),
        ..MapEntityRecord::default()
    }
}

fn price(level: &LevelLoad<'_>) -> LevelLoadCost {
    price_level_load(level, &mut assets())
}

fn models_cost(entries: Vec<MapEntityRecord>, assets: &mut Assets) -> LevelLoadCost {
    let level = LevelLoad {
        models: LevelModels::Placed(&entries),
        ..LevelLoad::default()
    };
    price_level_load(&level, assets)
}

#[test]
fn terms_index_their_own_figures_and_sum_to_the_total() {
    for (index, term) in LoadTerm::ALL.into_iter().enumerate() {
        assert_eq!(term as usize, index, "{}", term.label());
    }
    let geometry = geometry(3, 3);
    let cost = price(&LevelLoad {
        geometry: (&geometry).into(),
        ..LevelLoad::default()
    });
    assert_eq!(cost.terms().count(), LoadTerm::ALL.len());
    assert_eq!(
        cost.total(),
        cost.terms().map(|(_, bytes)| bytes).sum::<u64>()
    );
}

// Four vertices of 36 + 12 + 4 bytes, six indices of 4, twelve wireframe
// indices of 4, the movers' placeholder pair and the glow table.
#[test]
fn world_geometry_counts_every_vertex_stream_and_both_index_lists() {
    let geometry = geometry(4, 6);
    let level = LevelLoad {
        geometry: (&geometry).into(),
        ..LevelLoad::default()
    };
    assert_eq!(
        price(&level).bytes(LoadTerm::WorldGeometry),
        208 + 24 + 48 + 40 + UNIFORM_TABLE_BYTES
    );
}

#[test]
fn a_level_with_no_geometry_still_binds_one_vertex_of_each_stream() {
    let cost = price(&LevelLoad::default());
    assert_eq!(
        cost.bytes(LoadTerm::WorldGeometry),
        (36 + 12 + 4) + 8 + 40 + UNIFORM_TABLE_BYTES
    );
}

#[test]
fn movers_add_their_meshes_in_place_of_the_placeholder_pair() {
    let movers = KinematicGeometrySection {
        movers: vec![mover(0, 3, 6), mover(1, 5, 0)],
    };
    let bare = price(&LevelLoad::default()).bytes(LoadTerm::WorldGeometry);
    let level = LevelLoad {
        movers: (&movers).into(),
        ..LevelLoad::default()
    };
    assert_eq!(
        price(&level).bytes(LoadTerm::WorldGeometry) + 40,
        bare + 3 * 36 + 6 * 4,
        "the mover with no indices draws nothing"
    );
}

#[test]
fn a_bvh_adds_its_tables_and_the_culls_per_leaf_buffers() {
    let node = crate::bvh::BvhNode {
        aabb_min: [0.0; 3],
        skip_index: 0,
        aabb_max: [0.0; 3],
        left_child_or_leaf_index: 0,
        flags: 0,
        _padding: 0,
    };
    let leaf = crate::bvh::BvhLeaf {
        aabb_min: [0.0; 3],
        material_bucket_id: 0,
        aabb_max: [0.0; 3],
        index_offset: 0,
        index_count: 0,
        cell_id: 0,
        chunk_range_start: 0,
        chunk_range_count: 0,
    };
    let bvh = BvhSection {
        nodes: vec![node; 3],
        leaves: vec![leaf; 2],
        root_node_index: 0,
    };
    let bare = price(&LevelLoad::default()).bytes(LoadTerm::WorldGeometry);
    let level = LevelLoad {
        bvh: (&bvh).into(),
        ..LevelLoad::default()
    };
    assert_eq!(
        price(&level).bytes(LoadTerm::WorldGeometry) - bare,
        3 * 40 + 2 * (48 + 20 + 4 + 4) + 16_384 + 96 + 96 + 16 + 4
    );
}

// Two names of one bundle, one with no source image, and one whose bundle is
// missing: each uploads its own textures and uniform.
#[test]
fn every_world_texture_uploads_its_mips_or_its_placeholder() {
    let keys = TextureCacheKeysSection {
        keys: vec![BUNDLE_KEY, BUNDLE_KEY, [0; 32], [9; 32]],
    };
    let level = LevelLoad {
        world_textures: 4,
        texture_keys: Some(&keys),
        ..LevelLoad::default()
    };
    let mut assets = assets();
    assert_eq!(
        price_level_load(&level, &mut assets).bytes(LoadTerm::WorldTextures),
        2 * BUNDLE_BYTES + 2 * PLACEHOLDER_BYTES + 4 * 32
    );
    assert_eq!(assets.sidecar_reads, 2, "each key is read once");
}

#[test]
fn a_level_with_no_texture_names_binds_one_placeholder_material() {
    let cost = price(&LevelLoad::default());
    assert_eq!(cost.bytes(LoadTerm::WorldTextures), PLACEHOLDER_BYTES + 32);
}

#[test]
fn a_bundle_the_runtime_refuses_whole_is_priced_as_its_placeholder() {
    let keys = TextureCacheKeysSection {
        keys: vec![[1; 32], [2; 32]],
    };
    let mut assets = Assets {
        sidecars: HashMap::from([([1; 32], sidecar(2)), ([2; 32], vec![0; 10])]),
        ..Assets::default()
    };
    let level = LevelLoad {
        world_textures: 2,
        texture_keys: Some(&keys),
        ..LevelLoad::default()
    };
    assert_eq!(
        price_level_load(&level, &mut assets).bytes(LoadTerm::WorldTextures),
        2 * (PLACEHOLDER_BYTES + 32)
    );
}

#[test]
fn a_placed_model_is_priced_once_with_its_mesh_and_each_distinct_material() {
    let mut assets = assets();
    assets.models.insert(
        "crate.gltf",
        ModelLoad {
            vertices: 10,
            indices: 12,
            material_keys: vec![BUNDLE_KEY, [0; 32]],
            materials: 3,
        },
    );
    let prop = || {
        entity(
            "prop_mesh",
            &[("model", "overridden.gltf"), ("model", "crate.gltf")],
        )
    };
    let cost = models_cost(vec![prop(), prop()], &mut assets);
    assert_eq!(
        cost.bytes(LoadTerm::Models),
        10 * 32 + 12 * 4 + BUNDLE_BYTES + PLACEHOLDER_BYTES + 3 * 32
    );
    assert!(!cost.is_lower_bound());
}

#[test]
fn a_price_is_a_lower_bound_when_a_descriptor_may_name_a_model() {
    for classname in [
        "player_spawn",
        "entity_spawner",
        "projectile_trap",
        "a_mods_monster",
    ] {
        let cost = models_cost(vec![entity(classname, &[])], &mut assets());
        assert!(cost.is_lower_bound(), "{classname}");
        assert_eq!(cost.bytes(LoadTerm::Models), 0, "{classname}");
    }
    let cost = models_cost(
        vec![
            entity("billboard_emitter", &[]),
            entity("trigger_teleport", &[]),
            entity("prop_mesh", &[("model", " ")]),
        ],
        &mut assets(),
    );
    assert!(!cost.is_lower_bound());
}

#[test]
fn a_model_that_cannot_be_read_makes_the_price_a_lower_bound() {
    let cost = models_cost(
        vec![entity("prop_mesh", &[("model", "missing.gltf")])],
        &mut assets(),
    );
    assert!(cost.is_lower_bound());
}

#[test]
fn a_list_of_every_model_is_priced_each_once_whatever_the_placements_say() {
    let mut assets = assets();
    let model = |vertices| ModelLoad {
        vertices,
        ..ModelLoad::default()
    };
    assets.models.insert("guard.gltf", model(10));
    assets.models.insert("rifle.gltf", model(3));
    let handles = ["guard.gltf", "rifle.gltf", "guard.gltf"].map(str::to_owned);
    let level = LevelLoad {
        models: LevelModels::All(&handles),
        ..LevelLoad::default()
    };
    let cost = price_level_load(&level, &mut assets);
    assert_eq!(cost.bytes(LoadTerm::Models), 13 * 32);
    assert!(!cost.is_lower_bound());

    assets.models.remove("rifle.gltf");
    let cost = price_level_load(&level, &mut assets);
    assert_eq!(cost.bytes(LoadTerm::Models), 10 * 32);
    assert!(cost.is_lower_bound(), "one could not be read");
}

// The grids a file may claim, whose bytes do not fit 64 bits.
#[test]
fn a_damaged_files_sizes_never_wrap_to_a_small_price() {
    let huge = [u32::MAX; 3];
    let atlas = ShAtlasLoad {
        format: crate::lightmap::IRRADIANCE_FORMAT_BC6H,
        dimensions: [u32::MAX; 2],
        layers: u32::MAX,
    };
    let delta = ShDeltaLoad {
        entries: u64::MAX,
        tile_f16: u64::MAX,
    };
    let streamed = ShLoad::Streamed(StreamedShLoad {
        grid_dimensions: huge,
        direct: true,
        animated_direct: true,
    });
    let whole = ShLoad::Whole(WholeShLoad {
        grid_dimensions: huge,
        base: atlas,
        direct: Some(atlas),
        indirect_delta: delta,
        direct_delta: delta,
        animated_direct_delta: Some(delta),
    });
    for sh in [streamed, whole] {
        let cost = price(&LevelLoad {
            sh: Some(sh),
            ..LevelLoad::default()
        });
        assert_eq!(cost.bytes(LoadTerm::ShVolumes), u64::MAX, "{sh:?}");
        assert_eq!(cost.total(), u64::MAX, "{sh:?}");
    }
}
