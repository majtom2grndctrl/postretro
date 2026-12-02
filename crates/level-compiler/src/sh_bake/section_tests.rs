// Tests for SH section assembly: compact atlas, layer-major spill, atlas cap.
// See: context/lib/build_pipeline.md §Compiler pipeline

use postretro_level_format::lightmap::{IRRADIANCE_FORMAT_BC6H, IRRADIANCE_FORMAT_RGBA16F};
use postretro_level_format::octahedral::{
    DEFAULT_IRRADIANCE_TILE_BORDER, DEFAULT_IRRADIANCE_TILE_DIMENSION, MAX_SH_ATLAS_DIMENSION,
    MAX_SH_ATLAS_LAYERS, irradiance_array_tile_location, irradiance_atlas_array_layout,
};
use postretro_level_format::sh_volume::{
    OCTAHEDRAL_PROBE_STRIDE, OctahedralAtlasTexel, OctahedralShProbe, OctahedralShVolumeSection,
};

use super::section::*;
use super::*;

#[test]
fn compact_atlas_excludes_invalid_tiles_in_x_fastest_order() {
    let dense_layout = sh_atlas_array_layout([3, 1, 1], DEFAULT_IRRADIANCE_TILE_DIMENSION)
        .expect("three-probe dense layout");
    let dense_texel_count = dense_layout.layer_count as usize
        * dense_layout.atlas_width as usize
        * dense_layout.atlas_height as usize;
    let mut dense_atlas = vec![OctahedralAtlasTexel::default(); dense_texel_count];
    let dense_width = dense_layout.atlas_width as usize;
    let dense_layer_texels = dense_width * dense_layout.atlas_height as usize;
    let tile_dimension = DEFAULT_IRRADIANCE_TILE_DIMENSION as usize;

    for probe_index in 0..3usize {
        let [layer, tile_x, tile_y] = irradiance_array_tile_location(
            probe_index,
            dense_layout.tiles_per_layer,
            dense_layout.atlas_tiles_per_row,
        );
        let value = (probe_index as u16) + 10;
        let layer_offset = layer as usize * dense_layer_texels;
        for tile_y_offset in 0..tile_dimension {
            let row = layer_offset
                + (tile_y as usize * tile_dimension + tile_y_offset) * dense_width
                + tile_x as usize * tile_dimension;
            dense_atlas[row..row + tile_dimension].fill(OctahedralAtlasTexel {
                rgba: [value, value, value, value],
            });
        }
    }

    let section = OctahedralShVolumeSection {
        grid_origin: [0.0; 3],
        cell_size: [1.0; 3],
        grid_dimensions: [3, 1, 1],
        probe_stride: OCTAHEDRAL_PROBE_STRIDE,
        tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
        tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
        atlas_dimensions: [dense_layout.atlas_width, dense_layout.atlas_height],
        layer_count: dense_layout.layer_count,
        tiles_per_layer: dense_layout.tiles_per_layer,
        atlas_tiles_per_row: dense_layout.atlas_tiles_per_row,
        probes: vec![
            OctahedralShProbe {
                validity: 1,
                mean_distance: 0,
                mean_sq_distance: 0,
                density_level: 0,
                node_scale: 0,
            },
            OctahedralShProbe {
                validity: 0,
                mean_distance: 0,
                mean_sq_distance: 0,
                density_level: 0,
                node_scale: 0,
            },
            OctahedralShProbe {
                validity: 1,
                mean_distance: 0,
                mean_sq_distance: 0,
                density_level: 0,
                node_scale: 0,
            },
        ],
        irradiance_format: IRRADIANCE_FORMAT_RGBA16F,
        compact_atlas: Vec::new(),
        animation_descriptors: Vec::new(),
        slot_for_map_light: Vec::new(),
    };

    let compact = compact_section_from_dense_atlas(section, &dense_atlas);
    let tile_bytes = tile_dimension * tile_dimension * 8;
    assert_eq!(
        compact.compact_atlas.len(),
        2 * tile_bytes,
        "two valid probes must contribute exactly two 288-byte tiles before encoding",
    );
    assert_eq!(compact.atlas_dimensions, [12, 6]);
    assert_eq!(compact.atlas_tiles_per_row, 2);
    assert_eq!(compact.tiles_per_layer, 2);
    assert_eq!(compact.layer_count, 1);
    assert_eq!(
        u16::from_le_bytes([compact.compact_atlas[0], compact.compact_atlas[1]]),
        10,
        "first compact slot must retain global probe 0",
    );
    assert_eq!(
        u16::from_le_bytes([
            compact.compact_atlas[tile_dimension * 8],
            compact.compact_atlas[tile_dimension * 8 + 1],
        ]),
        12,
        "second compact slot must skip invalid global probe 1 and retain probe 2",
    );

    let bc6h =
        encode_sh_volume_section_bc6h(&compact, false, &crate::governor::Governor::new(1, false));
    assert_eq!(bc6h.irradiance_format, IRRADIANCE_FORMAT_BC6H);
    assert_eq!(bc6h.compact_atlas.len(), 3 * 2 * 16);
    assert_eq!(
        encode_sh_volume_section_bc6h(&compact, true, &crate::governor::Governor::new(1, false)),
        compact
    );
}

#[test]
fn synthetic_probe_grid_spills_to_deterministic_layer_major_atlas() {
    let grid = [1_900_000, 1, 1];
    let tile_dimension = DEFAULT_IRRADIANCE_TILE_DIMENSION;
    let layout = sh_atlas_array_layout(grid, tile_dimension).unwrap();
    let direct_layout =
        irradiance_atlas_array_layout(grid, tile_dimension, MAX_SH_ATLAS_DIMENSION).unwrap();

    assert_eq!(layout, direct_layout);
    assert!(layout.layer_count > 1);
    assert!(layout.atlas_width <= MAX_SH_ATLAS_DIMENSION);
    assert!(layout.atlas_height <= MAX_SH_ATLAS_DIMENSION);

    let total = grid[0] as usize * grid[1] as usize * grid[2] as usize;
    let mut seen = vec![false; layout.layer_count as usize * layout.tiles_per_layer as usize];
    for probe_index in 0..total {
        let [layer, tile_x, tile_y] = irradiance_array_tile_location(
            probe_index,
            layout.tiles_per_layer,
            layout.atlas_tiles_per_row,
        );
        assert!(layer < layout.layer_count);
        assert!(tile_x * tile_dimension + tile_dimension <= layout.atlas_width);
        assert!(tile_y * tile_dimension + tile_dimension <= layout.atlas_height);

        let flat_tile = layer as usize * layout.tiles_per_layer as usize
            + tile_y as usize * layout.atlas_tiles_per_row as usize
            + tile_x as usize;
        assert!(
            !seen[flat_tile],
            "probe {probe_index} reused atlas tile {flat_tile}"
        );
        seen[flat_tile] = true;
    }

    let second = sh_atlas_array_layout(grid, tile_dimension).unwrap();
    assert_eq!(layout, second);
    assert_eq!(seen.into_iter().filter(|&used| used).count(), total);
}

#[test]
fn compiler_and_streaming_codec_share_the_format_owned_atlas_cap() {
    assert_eq!(
        MAX_SH_ATLAS_DIMENSION,
        postretro_level_format::octahedral::MAX_SH_ATLAS_DIMENSION
    );
    let slots = [257, 1, 1];
    assert_eq!(
        sh_atlas_array_layout(slots, 8).unwrap(),
        postretro_level_format::cluster_sh_payloads::cluster_sh_isolated_atlas_array_layout(
            slots[0]
        )
        .unwrap()
    );
}

#[test]
fn sh_atlas_array_layout_rejects_grids_above_layer_cap() {
    let max_tiles_per_axis = MAX_SH_ATLAS_DIMENSION / DEFAULT_IRRADIANCE_TILE_DIMENSION;
    let tiles_per_layer = max_tiles_per_axis * max_tiles_per_axis;
    let grid = [tiles_per_layer * MAX_SH_ATLAS_LAYERS + 1, 1, 1];

    let err = sh_atlas_array_layout(grid, DEFAULT_IRRADIANCE_TILE_DIMENSION).unwrap_err();
    match err {
        ShAtlasBakeError::LayerOverflow {
            grid_dimensions,
            max_dim,
            max_layers,
        } => {
            assert_eq!(grid_dimensions, grid);
            assert_eq!(max_dim, MAX_SH_ATLAS_DIMENSION);
            assert_eq!(max_layers, MAX_SH_ATLAS_LAYERS);
        }
    }
}

/// A dense section over `dims` probes starting at lattice coordinate
/// `lattice_min`, each probe's tile filled with its coordinate's tag, and
/// validity from `valid`.
fn tagged_section(
    lattice_min: [i32; 3],
    dims: [u32; 3],
    valid: impl Fn(ProbeLatticeCoord) -> bool,
) -> (OctahedralShVolumeSection, Vec<OctahedralAtlasTexel>) {
    let tile_dimension = DEFAULT_IRRADIANCE_TILE_DIMENSION;
    let layout = sh_atlas_array_layout(dims, tile_dimension).expect("a small dense layout");
    let width = layout.atlas_width as usize;
    let layer_texels = width * layout.atlas_height as usize;
    let mut atlas =
        vec![OctahedralAtlasTexel::default(); layout.layer_count as usize * layer_texels];
    let total = dims.iter().map(|&d| d as usize).product::<usize>();
    let mut probes = Vec::with_capacity(total);
    for probe in 0..total {
        let coord = super::lattice::coord_of(lattice_min, dims, probe);
        let [layer, tile_x, tile_y] = irradiance_array_tile_location(
            probe,
            layout.tiles_per_layer,
            layout.atlas_tiles_per_row,
        );
        let tag = coordinate_tag(coord);
        let edge = tile_dimension as usize;
        for row in 0..edge {
            let start = layer as usize * layer_texels
                + (tile_y as usize * edge + row) * width
                + tile_x as usize * edge;
            atlas[start..start + edge].fill(OctahedralAtlasTexel { rgba: [tag; 4] });
        }
        probes.push(OctahedralShProbe {
            validity: u8::from(valid(coord)),
            mean_distance: 0,
            mean_sq_distance: 0,
            density_level: 0,
            node_scale: 0,
        });
    }
    let section = OctahedralShVolumeSection {
        grid_origin: [0.0; 3],
        cell_size: [1.0; 3],
        grid_dimensions: dims,
        probe_stride: OCTAHEDRAL_PROBE_STRIDE,
        tile_dimension,
        tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
        atlas_dimensions: [layout.atlas_width, layout.atlas_height],
        layer_count: layout.layer_count,
        tiles_per_layer: layout.tiles_per_layer,
        atlas_tiles_per_row: layout.atlas_tiles_per_row,
        probes,
        irradiance_format: IRRADIANCE_FORMAT_RGBA16F,
        compact_atlas: Vec::new(),
        animation_descriptors: Vec::new(),
        slot_for_map_light: Vec::new(),
    };
    (section, atlas)
}

/// A distinct `u16` per coordinate in the small range these tests use.
fn coordinate_tag(coord: ProbeLatticeCoord) -> u16 {
    let [x, y, z] = coord.0.map(|c| (c + 8) as u16);
    x | (y << 5) | (z << 10)
}

/// The tag of every compact slot's tile, in slot order.
fn compact_tags(section: &OctahedralShVolumeSection) -> Vec<u16> {
    let edge = section.tile_dimension as usize;
    let width = section.atlas_dimensions[0] as usize;
    let layer_texels = width * section.atlas_dimensions[1] as usize;
    let slots = section.probes.iter().filter(|p| p.validity != 0).count();
    (0..slots)
        .map(|slot| {
            let [layer, tile_x, tile_y] = irradiance_array_tile_location(
                slot,
                section.tiles_per_layer,
                section.atlas_tiles_per_row,
            );
            let texel = layer as usize * layer_texels
                + tile_y as usize * edge * width
                + tile_x as usize * edge;
            u16::from_le_bytes([
                section.compact_atlas[texel * 8],
                section.compact_atlas[texel * 8 + 1],
            ])
        })
        .collect()
}

// Compaction assigns slots in ascending lattice coordinate. A bounds change
// that shifts every index and changes the row stride adds and removes slots
// around the shared probes but never reorders them.
#[test]
fn compaction_keeps_shared_probes_in_lattice_order_under_an_index_shift() {
    let shared_valid = |c: ProbeLatticeCoord| (c.0[0] + c.0[1]) % 3 != 0;
    let (small, small_atlas) = tagged_section([0, 0, 0], [3, 2, 2], shared_valid);
    // Grown on the min side of x and z and the max side of y; its own new
    // probes alternate validity.
    let in_small = |c: ProbeLatticeCoord| {
        (0..3).contains(&c.0[0]) && (0..2).contains(&c.0[1]) && (0..2).contains(&c.0[2])
    };
    let (grown, grown_atlas) = tagged_section([-4, 0, -4], [7, 4, 6], |c| {
        if in_small(c) {
            shared_valid(c)
        } else {
            (c.0[0] + c.0[2]) % 2 == 0
        }
    });
    let small_tags = compact_tags(&compact_section_from_dense_atlas(small, &small_atlas));
    let grown_tags = compact_tags(&compact_section_from_dense_atlas(grown, &grown_atlas));

    let mut ascending: Vec<ProbeLatticeCoord> = (0..12)
        .map(|probe| super::lattice::coord_of([0, 0, 0], [3, 2, 2], probe))
        .filter(|&c| shared_valid(c))
        .collect();
    ascending.sort_unstable();
    let expected: Vec<u16> = ascending.into_iter().map(coordinate_tag).collect();
    assert!(expected.len() > 2);
    assert_eq!(small_tags, expected);
    let shared: std::collections::HashSet<u16> = expected.iter().copied().collect();
    let grown_shared: Vec<u16> = grown_tags
        .into_iter()
        .filter(|t| shared.contains(t))
        .collect();
    assert_eq!(grown_shared, expected);
}
