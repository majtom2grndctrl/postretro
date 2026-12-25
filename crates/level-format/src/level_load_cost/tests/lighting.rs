//! The SH, lightmap, probe and distance-field terms.

use super::*;
use crate::animated_light_weight_maps::{ChunkAtlasRect, TexelLight, TexelLightEntry};
use crate::coded_plane::BlockCodec;
use crate::lightmap::{
    IRRADIANCE_FORMAT_BC6H, IRRADIANCE_FORMAT_RGBA16F, LightmapBlock, LightmapBlockIndex,
    LightmapSection,
};
use crate::reflection_probes::{
    REFLECTION_DISTANCE_METRES, REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1,
    REFLECTION_PROBE_LIGHTS_PER_PROBE, REFLECTION_PROBE_NO_TILE, REFLECTION_PROBE_TILE_BORDER,
    ReflectionProbeClassTiles, ReflectionProbeLightShare, ReflectionProbeRecord,
    ReflectionProbeRelation, ReflectionProbeWorldBinding,
};
use crate::shadowmask_atlas::ShadowmaskAtlasSection;

const MIB: u64 = 1024 * 1024;

/// 60 probes in two affinity cells.
const GRID: [u32; 3] = [5, 4, 3];
const MOMENTS: u64 = 60 * 8;
const INDIRECTION: u64 = 60 * 4;
const CELL_TABLES: u64 = 2 * 20;

fn bare_volumes() -> WholeShLoad {
    WholeShLoad {
        grid_dimensions: GRID,
        base: ShAtlasLoad {
            format: IRRADIANCE_FORMAT_BC6H,
            dimensions: [18, 10],
            layers: 2,
        },
        direct: None,
        indirect_delta: ShDeltaLoad {
            entries: 3,
            tile_f16: 5,
        },
        direct_delta: ShDeltaLoad::default(),
        animated_direct_delta: None,
    }
}

/// The base atlas stored in blocks and composed in texels, the moments, and
/// the indirect pass's storage.
const BARE_VOLUMES: u64 =
    MOMENTS + 5 * 3 * 2 * 16 + 18 * 10 * 2 * 8 + (12 + 12 + 12 + CELL_TABLES) + INDIRECTION;

fn sh_bytes(sh: ShLoad) -> u64 {
    price(&LevelLoad {
        sh: Some(sh),
        ..LevelLoad::default()
    })
    .bytes(LoadTerm::ShVolumes)
}

#[test]
fn whole_volumes_with_no_direct_light_bind_one_block_in_its_place() {
    assert_eq!(sh_bytes(ShLoad::Whole(bare_volumes())), BARE_VOLUMES + 16);
}

#[test]
fn whole_direct_volumes_add_an_atlas_for_each_compose_stage() {
    let atlas = 12 * 12 * 8;
    let empty_family = 4 + 4 + CELL_TABLES;
    let direct = WholeShLoad {
        direct: Some(ShAtlasLoad {
            format: IRRADIANCE_FORMAT_RGBA16F,
            dimensions: [12, 12],
            layers: 1,
        }),
        ..bare_volumes()
    };
    let composed = BARE_VOLUMES + atlas + 2 * atlas + empty_family + INDIRECTION;
    assert_eq!(sh_bytes(ShLoad::Whole(direct)), composed);

    let animated = WholeShLoad {
        animated_direct_delta: Some(ShDeltaLoad {
            entries: 1,
            tile_f16: 2,
        }),
        ..direct
    };
    assert_eq!(
        sh_bytes(ShLoad::Whole(animated)),
        composed + atlas + (4 + 4 + 4 + CELL_TABLES) + INDIRECTION
    );
}

// The atlases and tiles are the pool's; what is left scales with the lattice.
#[test]
fn a_streamed_level_pays_only_for_the_tables_its_pool_leaves_out() {
    let bytes = |direct, animated_direct| {
        sh_bytes(ShLoad::Streamed(StreamedShLoad {
            grid_dimensions: GRID,
            direct,
            animated_direct,
        }))
    };
    let shared = MOMENTS + INDIRECTION;
    assert_eq!(bytes(false, false), shared + CELL_TABLES);
    assert_eq!(bytes(true, false), shared + 2 * CELL_TABLES);
    assert_eq!(bytes(false, true), shared + 3 * CELL_TABLES);
}

#[test]
fn depth_tiles_and_scatter_volumes_count_beside_either_kind_of_load() {
    let depth_tiles = ProbeDepthTilesSection {
        probe_indices: vec![0, 1, 2, 3, 4],
        texels: Vec::new(),
    };
    let scatter = BillboardDirectScatterVolumeSection {
        grid_origin: [0.0; 3],
        cell_size: [1.0; 3],
        grid_dimensions: [2, 3, 4],
        scatter_rgba: Vec::new(),
    };
    let animated = AnimatedBillboardDirectScatterDeltaVolumesSection {
        animation_descriptor_indices: vec![0, 1],
        affinity_factor: 4,
        affinity_dims: [1, 1, 1],
        affinity_offsets: vec![0, 1],
        affinity_lights: Vec::new(),
        delta_rgba: vec![0; 3],
    };
    let streamed = ShLoad::Streamed(StreamedShLoad {
        grid_dimensions: GRID,
        direct: false,
        animated_direct: false,
    });
    let level = LevelLoad {
        sh: Some(streamed),
        probe_depth_tiles: Some(&depth_tiles),
        billboard_scatter: Some(&scatter),
        ..LevelLoad::default()
    };
    // Five 10×10 tiles in rows of four, at 4 bytes a texel.
    let still = sh_bytes(streamed) + 40 * 20 * 4 + 24 * 8;
    assert_eq!(price(&level).bytes(LoadTerm::ShVolumes), still);
    let animated_level = LevelLoad {
        animated_billboard_scatter: Some(&animated),
        ..level
    };
    assert_eq!(
        price(&animated_level).bytes(LoadTerm::ShVolumes),
        still + 24 * 8 + 8 + 8 + 4 + 8
    );
}

/// Two blocks that fill a layer each.
fn lightmap_index() -> LightmapBlockIndex {
    let block = |cell_id| LightmapBlock {
        cell_id,
        width: 2048,
        height: 2048,
        codec: BlockCodec::Raw,
        irradiance: Vec::new(),
        direction: Vec::new(),
    };
    LightmapSection {
        direction_texel_scale: 2,
        irradiance_format: IRRADIANCE_FORMAT_BC6H,
        mode: Default::default(),
        blocks: vec![block(0), block(1)],
    }
    .index()
}

#[test]
fn a_lightmap_that_does_not_stream_is_priced_whole_with_no_spare_layer() {
    let lightmap = lightmap_index();
    let shadowmask = ShadowmaskAtlasSection::whole_block(
        Vec::new(),
        vec![[vec![0; 16], Vec::new()], [Vec::new(), Vec::new()]],
        [(2048, 2048), (2048, 2048)],
    )
    .index();
    let cost = |streamed| {
        price(&LevelLoad {
            lightmap: Some(LightmapLoad {
                lightmap: &lightmap,
                shadowmask: Some(&shadowmask),
                streamed,
            }),
            ..LevelLoad::default()
        })
    };
    // Two blocks and "no lightmap".
    let table = 3 * 32;
    assert_eq!(cost(false).bytes(LoadTerm::Lightmap), table + 2 * 6 * MIB);
    assert_eq!(cost(false).bytes(LoadTerm::Shadowmask), 4 * MIB);
    assert_eq!(cost(true).bytes(LoadTerm::Lightmap), table);
    assert_eq!(cost(true).bytes(LoadTerm::Shadowmask), 0);
}

#[test]
fn an_animated_lightmap_counts_its_atlases_and_compose_inputs() {
    let lightmap = lightmap_index();
    let section = AnimatedLightWeightMapsSection {
        page_size: 1024,
        compact_layers: 1,
        blocks: Vec::new(),
        chunk_rects: vec![ChunkAtlasRect {
            compact_x: 0,
            compact_y: 0,
            width: 20,
            height: 9,
            texel_offset: 0,
            block: 0,
        }],
        offset_counts: vec![
            TexelLightEntry {
                offset: 0,
                count: 0
            };
            2
        ],
        texel_lights: vec![TexelLight {
            light_index: 0,
            weight: 1.0,
            direction_oct: [0; 2],
        }],
    };
    let level = LevelLoad {
        lightmap: Some(LightmapLoad {
            lightmap: &lightmap,
            shadowmask: None,
            streamed: true,
        }),
        animated_lightmap: Some(&section),
        ..LevelLoad::default()
    };
    // Six 8×8 workgroups and the dispatch row's padding.
    assert_eq!(
        price(&level).bytes(LoadTerm::AnimatedLightmap),
        12 * MIB + 20 + 2 * 8 + 12 + 7 * 16 + UNIFORM_TABLE_BYTES
    );
    let without_static_blocks = LevelLoad {
        lightmap: None,
        ..level
    };
    assert_eq!(
        price(&without_static_blocks).bytes(LoadTerm::AnimatedLightmap),
        UNIFORM_TABLE_BYTES,
        "the forward pass still binds a table"
    );
}

/// Two water probes with one 8-texel mip and five world probes with two mips.
fn probes(
    water_pool_bound: u32,
    world_pool_bound: u32,
    cells: Vec<u32>,
) -> ReflectionProbesSection {
    let tiles = |colour_mip_count| ReflectionProbeClassTiles {
        tile_dimension: 8,
        colour_mip_count,
        colour: Vec::new(),
        distances: Vec::new(),
    };
    let probe = |water_tile, world_tile| ReflectionProbeRecord {
        source_entity: 0,
        box_min: [0.0; 3],
        box_max: [1.0; 3],
        capture_point: [0.5; 3],
        water_tile,
        world_tile,
        lights: [ReflectionProbeLightShare::UNUSED; REFLECTION_PROBE_LIGHTS_PER_PROBE],
    };
    let water = (0..2).map(|tile| probe(tile, REFLECTION_PROBE_NO_TILE));
    let world = (0..5).map(|tile| probe(REFLECTION_PROBE_NO_TILE, tile));
    ReflectionProbesSection {
        tile_border: REFLECTION_PROBE_TILE_BORDER,
        atlas_format: IRRADIANCE_FORMAT_BC6H,
        distance_format: REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1,
        water: tiles(1),
        world: tiles(2),
        water_pool_bound,
        world_pool_bound,
        reflection_distance: REFLECTION_DISTANCE_METRES,
        probes: water.chain(world).collect(),
        fluid_bindings: Vec::new(),
        world_bindings: vec![ReflectionProbeWorldBinding { face: 0, probe: 2 }],
        relation: ReflectionProbeRelation {
            offsets: Vec::new(),
            cells,
        },
    }
}

fn probe_bytes(section: &ReflectionProbesSection) -> u64 {
    price(&LevelLoad {
        reflection_probes: Some(section),
        ..LevelLoad::default()
    })
    .bytes(LoadTerm::ReflectionProbes)
}

const WATER_SLOT: u64 = 64 + 128;
const WORLD_SLOT: u64 = 64 + 16 + 128;
/// Each class's slot map, water's table and sums at the ceiling, and both
/// table headers.
const PROBE_FIXED: u64 = 2 * 7 * 8 + 256 * (240 + 96) + 2 * 32;

// A world layer holds four slots, so five need two layers.
#[test]
fn a_level_with_no_cell_relation_holds_every_probe() {
    assert_eq!(
        probe_bytes(&probes(0, 0, Vec::new())),
        PROBE_FIXED + 2 * WATER_SLOT + 8 * WORLD_SLOT + 5 * (240 + 96)
    );
}

#[test]
fn a_streamed_probe_pool_is_priced_at_its_whole_map_bound() {
    assert_eq!(
        probe_bytes(&probes(1, 3, vec![0])),
        PROBE_FIXED + 2 * WATER_SLOT + 4 * WORLD_SLOT + 4 * (240 + 96),
        "a bound of 1 is 2 slots and of 3 is 4, with the margin"
    );
    assert_eq!(
        probe_bytes(&probes(0, 1, vec![0])),
        PROBE_FIXED + 10 + 4 * WORLD_SLOT + 2 * (240 + 96),
        "no water slot binds the stand-in"
    );
}

#[test]
fn probes_no_face_uses_cost_nothing() {
    let mut section = probes(1, 1, vec![0]);
    section.world_bindings.clear();
    assert_eq!(probe_bytes(&section), 0);
}

#[test]
fn an_sdf_atlas_stores_each_bricks_apron_and_two_words_a_cell() {
    let mut section = SdfAtlasSection {
        world_min: [0.0; 3],
        world_max: [1.0; 3],
        voxel_size_m: 0.1,
        brick_size_voxels: 8,
        grid_dims: [3, 1, 1],
        atlas_bricks_per_axis: [2, 1, 1],
        surface_brick_count: 2,
        top_level: Vec::new(),
        atlas: Vec::new(),
        coarse_distances: Vec::new(),
    };
    let bytes = |section: &SdfAtlasSection| {
        price(&LevelLoad {
            sdf_atlas: Some(section),
            ..LevelLoad::default()
        })
        .bytes(LoadTerm::SdfAtlas)
    };
    assert_eq!(bytes(&section), 20 * 10 * 10 * 2 + 3 * 8);
    section.grid_dims = [0; 3];
    assert_eq!(bytes(&section), 0);
}
