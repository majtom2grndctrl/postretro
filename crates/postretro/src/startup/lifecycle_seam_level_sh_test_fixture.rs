//! The SH half of the seam level: one cluster a cell with its own chunk, every
//! probe's tile and every sparse row's a value of its own, and the bounds over
//! them.
//! See: context/lib/testing_guide.md · context/lib/build_pipeline.md §PRL section IDs

use std::collections::BTreeSet;

use postretro_level_format::SectionId;
use postretro_level_format::bvh::BvhSection;
use postretro_level_format::cell_residency_set::DEFAULT_LEAD;
use postretro_level_format::cluster_directory::{
    ClusterDirectorySection, ClusterDirectoryShInventory, ClusterDirectoryValidationInputs,
    ShMandatoryBoundEntry, ShMandatoryBoundFamily, canonical_cell_partition,
    populate_canonical_resource_ranges,
};
use postretro_level_format::cluster_sh_payloads::{
    CLUSTER_SH_PAYLOADS_VERSION, ClusterShPayloadsHeader, ClusterShPayloadsIndexRecord,
    ClusterShPayloadsSection, ClusterShPayloadsSourceRecord, ClusterShPayloadsValidationInputs,
    cluster_sh_isolated_atlas_array_layout, source_metadata_from_sections,
};
use postretro_level_format::delta_sh_volumes::{
    AFFINITY_FACTOR, DEFAULT_DELTA_PROBE_F16_STRIDE, DeltaShVolumesSection,
};
use postretro_level_format::lightmap::{IRRADIANCE_FORMAT_RGBA16F, f32_to_f16_bits};
use postretro_level_format::octahedral::{MAX_SH_ATLAS_DIMENSION, irradiance_atlas_array_layout};
use postretro_level_format::sh_volume::{
    AnimationDescriptor, OCTAHEDRAL_PROBE_STRIDE, OctahedralShProbe, OctahedralShVolumeSection,
};

use super::{BRICKS, CELLS, MAX_LEAD, cells, cells_within, locator, portals};

/// Probes of one brick, one metre apart.
pub(in super::super) const BRICK_PROBES: u32 = 64;
const PROBE_GRID: [u32; 3] = [4 * BRICKS, 4, 4];
const DELTA_TILE_F16: u32 = DEFAULT_DELTA_PROBE_F16_STRIDE as u32;

/// The red and green of probe `probe`'s composed tile, as its base and its
/// brick's animated row add up. No two probes share both.
pub(in super::super) fn composed_texel(probe: u32) -> [u16; 2] {
    let (brick, local) = brick_of(probe);
    let [base_red, base_green] = base_texel(probe);
    let [red, green] = delta_texel(brick, local);
    [
        f32_to_f16_bits(base_red + red),
        f32_to_f16_bits(base_green + green),
    ]
}

// Sums stay under 4 in steps of 1/256, which an f16 holds exactly.
fn base_texel(probe: u32) -> [f32; 2] {
    [
        1.0 + (probe % 256) as f32 / 256.0,
        1.0 + (probe / 256) as f32 / 256.0,
    ]
}

fn delta_texel(brick: u32, local: u32) -> [f32; 2] {
    [0.5 + local as f32 / 256.0, 0.5 + brick as f32 / 256.0]
}

/// A probe's brick, and its place there.
pub(in super::super) fn brick_of(probe: u32) -> (u32, u32) {
    let [width, height, _] = PROBE_GRID;
    let (x, y, z) = (
        probe % width,
        probe / width % height,
        probe / width / height,
    );
    (x / 4, x % 4 + 4 * y + 16 * z)
}

/// The worst demand of any of `cells`, at the default lead and at the most the
/// level was baked for. Every probe stands at the finest level, a slot each,
/// and every sparse row holds the one light.
pub(super) fn sh_bound(
    directory: &ClusterDirectorySection,
    cells: &[u32],
) -> Vec<ShMandatoryBoundEntry> {
    [DEFAULT_LEAD, MAX_LEAD]
        .into_iter()
        .map(|lead| {
            let demand = |id, cell| {
                let named = cells_within(cell, lead).flat_map(|cell| units(directory, cell, id));
                named.collect::<BTreeSet<u32>>().len() as u32
            };
            // The first of the cells that need the most.
            let (slots, worst_cell) = cells
                .iter()
                .rev()
                .map(|&cell| (demand(SectionId::OctahedralShVolume, cell), cell))
                .max_by_key(|&(slots, _)| slots)
                .expect("a bound is over cells");
            let rows = cells
                .iter()
                .map(|&cell| demand(SectionId::DeltaShVolumes, cell))
                .max();
            let rows = rows.expect("a bound is over cells");
            ShMandatoryBoundEntry {
                lead,
                worst_dense_slots: slots,
                worst_cell,
                families: vec![ShMandatoryBoundFamily {
                    resource_index: resource_index(directory, SectionId::DeltaShVolumes),
                    worst_entries: rows,
                    worst_tile_f16: rows * BRICK_PROBES * DELTA_TILE_F16,
                }],
            }
        })
        .collect()
}

fn resource_index(directory: &ClusterDirectorySection, id: SectionId) -> u32 {
    let mut resources = directory.resources.iter();
    let index = resources.position(|resource| resource.section_id == id as u32);
    index.expect("the level has it") as u32
}

/// Every probe valid, at the finest level, under one light that never changes.
/// Its atlas is read from the clusters alone.
pub(super) fn base_sh() -> OctahedralShVolumeSection {
    let probes = PROBE_GRID.iter().product::<u32>();
    let atlas = irradiance_atlas_array_layout([probes, 1, 1], 6, MAX_SH_ATLAS_DIMENSION).unwrap();
    let texels = atlas.layer_count * atlas.atlas_width * atlas.atlas_height;
    OctahedralShVolumeSection {
        grid_origin: [0.5; 3],
        cell_size: [1.0; 3],
        grid_dimensions: PROBE_GRID,
        probe_stride: OCTAHEDRAL_PROBE_STRIDE,
        tile_dimension: 6,
        tile_border: 1,
        atlas_dimensions: [atlas.atlas_width, atlas.atlas_height],
        layer_count: atlas.layer_count,
        tiles_per_layer: atlas.tiles_per_layer,
        atlas_tiles_per_row: atlas.atlas_tiles_per_row,
        probes: vec![
            OctahedralShProbe {
                validity: 1,
                mean_distance: MEAN_DISTANCE,
                mean_sq_distance: MEAN_SQ_DISTANCE,
                density_level: 0,
                node_scale: 0,
            };
            probes as usize
        ],
        irradiance_format: IRRADIANCE_FORMAT_RGBA16F,
        compact_atlas: vec![0; texels as usize * 8],
        animation_descriptors: vec![AnimationDescriptor {
            period: 1.0,
            base_color: [1.0; 3],
            brightness: vec![1.0],
            ..AnimationDescriptor::default()
        }],
        slot_for_map_light: vec![0],
    }
}

const MEAN_DISTANCE: u16 = 0x3c00;
const MEAN_SQ_DISTANCE: u16 = 0x4000;

/// Map light 0's baked delta: a sparse row for every brick.
pub(super) fn animated_light() -> DeltaShVolumesSection {
    let tiles = (0..BRICKS).flat_map(delta_tiles);
    DeltaShVolumesSection {
        affinity_factor: AFFINITY_FACTOR,
        affinity_dims: [BRICKS, 1, 1],
        tile_dimension: 6,
        tile_border: 1,
        animation_descriptor_indices: vec![0],
        valid_probe_masks: vec![u64::MAX; BRICKS as usize],
        cell_levels: vec![0; BRICKS as usize],
        affinity_offsets: (0..=BRICKS).collect(),
        affinity_lights: vec![0; BRICKS as usize],
        delta_subblocks: tiles.collect(),
    }
}

fn delta_tiles(brick: u32) -> impl Iterator<Item = u16> {
    (0..BRICK_PROBES).flat_map(move |local| {
        let [red, green] = delta_texel(brick, local).map(f32_to_f16_bits);
        std::iter::repeat_n([red, green, 0], DELTA_TILE_F16 as usize / 3).flatten()
    })
}

/// One cluster a cell, each with its own chunk.
pub(super) fn clusters(
    base: &OctahedralShVolumeSection,
    delta: &DeltaShVolumesSection,
) -> (ClusterDirectorySection, ClusterShPayloadsSection, Vec<u8>) {
    let (cells, portals, locator) = (cells(), portals(), locator());
    let bvh = BvhSection {
        nodes: Vec::new(),
        leaves: Vec::new(),
        root_node_index: 0,
    };
    let partition = canonical_cell_partition(&cells, &portals, &bvh, 64, 1, &[]).unwrap();
    assert!(
        partition.members.iter().copied().eq(0..CELLS),
        "cluster c holds cell c"
    );
    let mut directory = ClusterDirectorySection {
        runtime_cell_count: CELLS,
        primitive_limit: 64,
        cell_limit: 1,
        clusters: partition.clusters,
        resources: Vec::new(),
        members: partition.members,
        ranges: Vec::new(),
        seam_portal_ids: Vec::new(),
        cluster_hints: Vec::new(),
        mandatory_bound: Vec::new(),
    };
    let inputs = ClusterDirectoryValidationInputs {
        cells: &cells,
        portals: &portals,
        bvh: &bvh,
        cell_locator: &locator,
        sh: ClusterDirectoryShInventory {
            octahedral: Some(base),
            delta: Some(delta),
            ..Default::default()
        },
    };
    populate_canonical_resource_ranges(&mut directory, inputs).unwrap();
    let whole_map: Vec<u32> = (0..CELLS).collect();
    directory.mandatory_bound = sh_bound(&directory, &whole_map);
    directory.validate_semantics(inputs).unwrap();

    let mut payload = Vec::new();
    let mut index = Vec::new();
    for cluster in 0..CELLS {
        let mut record = write_chunk(&directory, cluster, &mut payload);
        let start = record.payload_offset as usize;
        record.payload_len = (payload.len() - start) as u64;
        record.hash = *blake3::hash(&payload[start..]).as_bytes();
        index.push(record);
    }
    let sources = source_metadata_from_sections(base, None, Some(delta), None, None, None);
    let payloads = ClusterShPayloadsSection {
        header: ClusterShPayloadsHeader {
            cluster_count: CELLS,
            source_count: sources.len() as u32,
            grid_dimensions: PROBE_GRID,
            affinity_dimensions: [BRICKS, 1, 1],
            payload_bytes: payload.len() as u64,
        },
        sources: sources
            .iter()
            .map(|source| ClusterShPayloadsSourceRecord {
                section_id: source.section_id(),
                internal_version: source.internal_version(),
                kind: source.kind(),
            })
            .collect(),
        index,
    };
    payloads
        .validate_against(ClusterShPayloadsValidationInputs {
            directory: &directory,
            base: base.into(),
            sources: &sources,
        })
        .unwrap();
    (directory, payloads, payload)
}

/// The units of `id` that `cluster` names, ascending.
fn units(directory: &ClusterDirectorySection, cluster: u32, id: SectionId) -> Vec<u32> {
    let resource = resource_index(directory, id);
    let cluster = &directory.clusters[cluster as usize];
    let start = cluster.range_start as usize;
    let ranges = &directory.ranges[start..start + cluster.range_count as usize];
    let ranges = ranges.iter().filter(|r| r.resource_index == resource);
    let units: BTreeSet<u32> = ranges.flat_map(|r| r.start..r.start + r.count).collect();
    units.into_iter().collect()
}

/// `cluster`'s chunk at the end of `payload`: its light's rows, its probes'
/// patches, and their tiles brick by brick. The record lacks what the chunk's
/// own bytes say.
fn write_chunk(
    directory: &ClusterDirectorySection,
    cluster: u32,
    payload: &mut Vec<u8>,
) -> ClusterShPayloadsIndexRecord {
    let rows = units(directory, cluster, SectionId::DeltaShVolumes);
    let probes = units(directory, cluster, SectionId::OctahedralShVolume);
    let bricks: Vec<u32> = {
        let named: BTreeSet<u32> = probes.iter().map(|&probe| brick_of(probe).0).collect();
        named.into_iter().collect()
    };
    let slots = bricks.len() as u32 * BRICK_PROBES;
    let slot_of = |probe: u32| {
        let (brick, local) = brick_of(probe);
        bricks.binary_search(&brick).unwrap() as u32 * BRICK_PROBES + local
    };
    assert_eq!(slots as usize, probes.len(), "whole bricks");

    let row_f16 = BRICK_PROBES * DELTA_TILE_F16;
    let row_count = rows.len() as u32;
    let mut sparse = Vec::new();
    push_u32s(&mut sparse, [row_count, row_count, row_count * row_f16, 0]);
    for (entry, &row) in (0..).zip(&rows) {
        push_u32s(&mut sparse, [row, entry, 1]);
    }
    for entry in 0..row_count {
        push_u32s(&mut sparse, [0, entry * row_f16, row_f16, 0]);
    }
    for half in rows.iter().flat_map(|&row| delta_tiles(row)) {
        sparse.extend_from_slice(&half.to_le_bytes());
    }

    let mut patches = Vec::new();
    let means = u32::from(MEAN_DISTANCE) | u32::from(MEAN_SQ_DISTANCE) << 16;
    for &probe in &probes {
        // Valid, at the finest level, in the chunk's own slot.
        push_u32s(&mut patches, [probe, 4 | slot_of(probe) << 5, means, 0]);
    }

    let atlas = cluster_sh_isolated_atlas_array_layout(slots).unwrap();
    let mut tiles = Vec::new();
    push_u32s(
        &mut tiles,
        [
            IRRADIANCE_FORMAT_RGBA16F,
            slots,
            atlas.atlas_width,
            atlas.atlas_height,
            atlas.layer_count,
        ],
    );
    let texels = tiles.len();
    let layer_texels = atlas.atlas_width * atlas.atlas_height;
    tiles.resize(texels + (atlas.layer_count * layer_texels) as usize * 8, 0);
    for &probe in &probes {
        let [red, green] = base_texel(probe).map(f32_to_f16_bits);
        let mut texel = [0; 8];
        texel[..2].copy_from_slice(&red.to_le_bytes());
        texel[2..4].copy_from_slice(&green.to_le_bytes());
        let slot = slot_of(probe);
        let within = slot % atlas.tiles_per_layer;
        let left = within % atlas.atlas_tiles_per_row * 8;
        let top = within / atlas.atlas_tiles_per_row * 8;
        for line in top..top + 8 {
            let at = slot / atlas.tiles_per_layer * layer_texels + line * atlas.atlas_width + left;
            let at = texels + at as usize * 8;
            for place in tiles[at..at + 8 * 8].as_chunks_mut::<8>().0 {
                *place = texel;
            }
        }
    }

    let blocks = [
        (SectionId::DeltaShVolumes, 3, row_count, sparse),
        (SectionId::OctahedralShVolume, 0, slots, patches),
        (SectionId::OctahedralShVolume, 1, slots, tiles),
    ];
    let record = ClusterShPayloadsIndexRecord {
        payload_offset: payload.len() as u64,
        payload_len: 0,
        decoded_bytes: blocks.iter().map(|(.., bytes)| bytes.len() as u64).sum(),
        requested_resident_bytes: u64::from(slots) * 512
            + u64::from(row_count) * u64::from(16 + 2 * row_f16),
        stored_tile_count: slots,
        dense_patch_count: slots,
        affinity_patch_count: row_count,
        hash: [0; 32],
    };
    let header = [CLUSTER_SH_PAYLOADS_VERSION, cluster, blocks.len() as u32, 0];
    push_u32s(payload, header);
    let mut offset = 16 + 32 * blocks.len() as u64;
    for (id, kind, count, bytes) in &blocks {
        push_u32s(payload, [*id as u32, *kind, *count, 0]);
        payload.extend_from_slice(&offset.to_le_bytes());
        payload.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        offset += bytes.len() as u64;
    }
    for (.., bytes) in &blocks {
        payload.extend_from_slice(bytes);
    }
    record
}

fn push_u32s<const N: usize>(bytes: &mut Vec<u8>, words: [u32; N]) {
    for word in words {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
}
