//! Small on-disk PRL for the controller's retained-manifest lifecycle test.

use postretro_level_format::bvh::BvhSection;
use postretro_level_format::cell_locator::{CellLocatorChild, CellLocatorSection};
use postretro_level_format::cells::{CellRecord, CellsSection};
use postretro_level_format::cluster_directory::{
    CLUSTER_DIRECTORY_CONTAINER_VERSION, ClusterDirectorySection, ClusterDirectoryShInventory,
    ClusterDirectoryValidationInputs, ShMandatoryBoundEntry, ShMandatoryBoundFamily,
    WHOLE_MAP_WORST_CELL, canonical_cell_partition, populate_canonical_resource_ranges,
};
use postretro_level_format::cluster_sh_payloads::{
    CLUSTER_SH_PAYLOADS_CONTAINER_VERSION, CLUSTER_SH_PAYLOADS_VERSION, ClusterShPayloadsHeader,
    ClusterShPayloadsIndexRecord, ClusterShPayloadsSection, ClusterShPayloadsSourceRecord,
    ClusterShPayloadsValidationInputs, cluster_sh_isolated_atlas_array_layout,
    source_metadata_from_sections, store_chunk,
};
use postretro_level_format::coded_plane::BlockCodec;
use postretro_level_format::delta_sh_volumes::{
    AFFINITY_FACTOR, DEFAULT_DELTA_PROBE_F16_STRIDE, DeltaShVolumesSection,
};
use postretro_level_format::environment_volumes::EnvironmentVolumesSection;
use postretro_level_format::fog_volumes::FogVolumesSection;
use postretro_level_format::geometry::{GEOMETRY_CONTAINER_VERSION, GeometrySection};
use postretro_level_format::lightmap::IRRADIANCE_FORMAT_RGBA16F;
use postretro_level_format::octahedral::{MAX_SH_ATLAS_DIMENSION, irradiance_atlas_array_layout};
use postretro_level_format::sh_volume::{
    AnimationDescriptor, OCTAHEDRAL_PROBE_STRIDE, OctahedralShProbe, OctahedralShVolumeSection,
};
use postretro_level_format::texture_cache_keys::TextureCacheKeysSection;
use postretro_level_format::{SectionBlob, SectionId, write_prl};

/// How [`write_one_cluster_prl_stored`] stores its one chunk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StoredChunk {
    Raw,
    Coded,
    /// One zstd frame whose content checksum fails, the index's length and
    /// hash stamped over those stored bytes, so only the decode can tell.
    CorruptFrame,
}

pub(crate) fn write_one_cluster_prl() -> (tempfile::TempDir, std::path::PathBuf) {
    write_one_cluster_prl_stored(StoredChunk::Raw)
}

pub(crate) fn write_one_cluster_prl_stored(
    stored: StoredChunk,
) -> (tempfile::TempDir, std::path::PathBuf) {
    write_prl_with(stored, None, &[])
}

/// The one cluster under one animated light, map light 0, whose baked delta
/// is 1.0 in every texel at full brightness: `brightness` is its curve over
/// [`LIGHT_PERIOD_SECONDS`], one value a steady light.
pub(crate) fn write_animated_one_cluster_prl(
    brightness: &[f32],
) -> (tempfile::TempDir, std::path::PathBuf) {
    write_prl_with(StoredChunk::Raw, Some(&one_light_delta()), brightness)
}

/// Long enough that a load beside does not see the light change.
pub(crate) const LIGHT_PERIOD_SECONDS: f32 = 1.0e6;

/// Halves in the one probe's delta tile.
const DELTA_TILE_F16: usize = DEFAULT_DELTA_PROBE_F16_STRIDE;

fn one_light_delta() -> DeltaShVolumesSection {
    DeltaShVolumesSection {
        affinity_factor: AFFINITY_FACTOR,
        affinity_dims: [1, 1, 1],
        tile_dimension: 6,
        tile_border: 1,
        animation_descriptor_indices: vec![0],
        valid_probe_masks: vec![1],
        cell_levels: vec![0],
        affinity_offsets: vec![0, 1],
        affinity_lights: vec![0],
        delta_subblocks: vec![0x3c00; DELTA_TILE_F16],
    }
}

/// Row 0's sparse block, its one entry [`one_light_delta`]'s tile.
fn delta_block(delta: &DeltaShVolumesSection) -> Vec<u8> {
    let mut block = Vec::new();
    let tile = DELTA_TILE_F16 as u32;
    // Counts, then the row (index, first entry, entries), then the entry
    // (light, first half, halves).
    for word in [1, 1, tile, 0, 0, 0, 1, 0, 0, tile, 0] {
        push_u32(&mut block, word);
    }
    for half in &delta.delta_subblocks {
        block.extend_from_slice(&half.to_le_bytes());
    }
    block
}

fn write_prl_with(
    stored: StoredChunk,
    delta: Option<&DeltaShVolumesSection>,
    brightness: &[f32],
) -> (tempfile::TempDir, std::path::PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("sync-proof.prl");
    let cells = CellsSection {
        cells: vec![CellRecord {
            bounds_min: [-1.0; 3],
            bounds_max: [1.0; 3],
            flags: 0,
            face_start: 0,
            face_count: 0,
            portal_ref_start: 0,
            portal_ref_count: 0,
        }],
        portal_refs: Vec::new(),
    };
    let bvh = BvhSection {
        nodes: Vec::new(),
        leaves: Vec::new(),
        root_node_index: 0,
    };
    let portals = postretro_level_format::portals::PortalsSection {
        vertices: Vec::new(),
        portals: Vec::new(),
    };
    let locator = CellLocatorSection {
        root: CellLocatorChild::Cell(0),
        nodes: Vec::new(),
    };
    let legacy_layout =
        irradiance_atlas_array_layout([1, 1, 1], 6, MAX_SH_ATLAS_DIMENSION).unwrap();
    let base = OctahedralShVolumeSection {
        grid_origin: [0.0; 3],
        cell_size: [1.0; 3],
        grid_dimensions: [1, 1, 1],
        probe_stride: OCTAHEDRAL_PROBE_STRIDE,
        tile_dimension: 6,
        tile_border: 1,
        atlas_dimensions: [legacy_layout.atlas_width, legacy_layout.atlas_height],
        layer_count: legacy_layout.layer_count,
        tiles_per_layer: legacy_layout.tiles_per_layer,
        atlas_tiles_per_row: legacy_layout.atlas_tiles_per_row,
        probes: vec![OctahedralShProbe {
            validity: 1,
            mean_distance: 0x3c00,
            mean_sq_distance: 0x4000,
            density_level: 0,
            node_scale: 0,
        }],
        irradiance_format: IRRADIANCE_FORMAT_RGBA16F,
        compact_atlas: vec![
            0;
            legacy_layout.layer_count as usize
                * legacy_layout.atlas_width as usize
                * legacy_layout.atlas_height as usize
                * 8
        ],
        animation_descriptors: delta
            .iter()
            .map(|_| AnimationDescriptor {
                period: LIGHT_PERIOD_SECONDS,
                base_color: [1.0; 3],
                brightness: brightness.to_vec(),
                ..AnimationDescriptor::default()
            })
            .collect(),
        slot_for_map_light: delta.iter().map(|_| 0).collect(),
    };
    let mut directory = ClusterDirectorySection {
        runtime_cell_count: 1,
        primitive_limit: 64,
        cell_limit: 32,
        clusters: canonical_cell_partition(&cells, &portals, &bvh, 64, 32, &[])
            .unwrap()
            .clusters,
        resources: Vec::new(),
        members: vec![0],
        ranges: Vec::new(),
        seam_portal_ids: Vec::new(),
        cluster_hints: Vec::new(),
        mandatory_bound: vec![ShMandatoryBoundEntry {
            lead: 0,
            worst_dense_slots: 1,
            worst_cell: WHOLE_MAP_WORST_CELL,
            families: Vec::new(),
        }],
    };
    let directory_inputs = ClusterDirectoryValidationInputs {
        cells: &cells,
        portals: &portals,
        bvh: &bvh,
        cell_locator: &locator,
        sh: ClusterDirectoryShInventory {
            octahedral: Some(&base),
            delta,
            ..Default::default()
        },
    };
    populate_canonical_resource_ranges(&mut directory, directory_inputs).unwrap();
    let sparse = directory
        .resources
        .iter()
        .position(|resource| resource.section_id == SectionId::DeltaShVolumes as u32);
    directory.mandatory_bound[0].families = sparse
        .map(|index| ShMandatoryBoundFamily {
            resource_index: index as u32,
            worst_entries: 1,
            worst_tile_f16: DELTA_TILE_F16 as u32,
        })
        .into_iter()
        .collect();
    directory.validate_semantics(directory_inputs).unwrap();

    let isolated = cluster_sh_isolated_atlas_array_layout(1).unwrap();
    let atlas_bytes = isolated.layer_count as usize
        * isolated.atlas_width as usize
        * isolated.atlas_height as usize
        * 8;
    let sparse = delta.map(delta_block).unwrap_or_default();
    let atlas_block = 20 + atlas_bytes;
    // The light's rows, the probe patches, then one independently
    // addressable 8x8 atlas cell, each at the end of the one before it.
    let mut blocks = vec![
        (SectionId::OctahedralShVolume, 0, 16),
        (SectionId::OctahedralShVolume, 1, atlas_block),
    ];
    if delta.is_some() {
        blocks.insert(0, (SectionId::DeltaShVolumes, 3, sparse.len()));
    }
    let mut chunk = Vec::new();
    for word in [CLUSTER_SH_PAYLOADS_VERSION, 0, blocks.len() as u32, 0] {
        push_u32(&mut chunk, word);
    }
    let mut offset = 16 + blocks.len() * 32;
    for (section, kind, len) in blocks {
        for word in [section as u32, kind, 1, 0] {
            push_u32(&mut chunk, word);
        }
        push_u64(&mut chunk, offset as u64);
        push_u64(&mut chunk, len as u64);
        offset += len;
    }
    chunk.extend_from_slice(&sparse);
    push_u32(&mut chunk, 0);
    push_u32(&mut chunk, 4);
    chunk.extend_from_slice(&0x3c00u16.to_le_bytes());
    chunk.extend_from_slice(&0x4000u16.to_le_bytes());
    push_u32(&mut chunk, 0);
    for word in [
        IRRADIANCE_FORMAT_RGBA16F,
        1,
        isolated.atlas_width,
        isolated.atlas_height,
        isolated.layer_count,
    ] {
        push_u32(&mut chunk, word);
    }
    chunk.resize(chunk.len() + atlas_bytes, 0);
    let mut chunk = match stored {
        StoredChunk::Raw => chunk,
        StoredChunk::Coded | StoredChunk::CorruptFrame => store_chunk(BlockCodec::Zstd, chunk),
    };
    if stored == StoredChunk::CorruptFrame {
        // The frame's last byte is its content checksum's.
        *chunk.last_mut().unwrap() ^= 0x5a;
    }

    let sources = source_metadata_from_sections(&base, None, delta, None, None, None);
    let payloads = ClusterShPayloadsSection {
        header: ClusterShPayloadsHeader {
            cluster_count: 1,
            source_count: sources.len() as u32,
            grid_dimensions: [1, 1, 1],
            affinity_dimensions: [1, 1, 1],
            payload_bytes: chunk.len() as u64,
        },
        sources: sources
            .iter()
            .map(|source| ClusterShPayloadsSourceRecord {
                section_id: source.section_id(),
                internal_version: source.internal_version(),
                kind: source.kind(),
            })
            .collect(),
        index: vec![ClusterShPayloadsIndexRecord {
            payload_offset: 0,
            payload_len: chunk.len() as u64,
            decoded_bytes: (16 + atlas_block + sparse.len()) as u64,
            requested_resident_bytes: (atlas_bytes + delta.map_or(0, |_| 16 + 2 * DELTA_TILE_F16))
                as u64,
            stored_tile_count: 1,
            dense_patch_count: 1,
            affinity_patch_count: u32::from(delta.is_some()),
            hash: *blake3::hash(&chunk).as_bytes(),
        }],
    };
    payloads
        .validate_against(ClusterShPayloadsValidationInputs {
            directory: &directory,
            base: (&base).into(),
            sources: &sources,
        })
        .unwrap();
    let blob = |section_id: SectionId, version, data| SectionBlob {
        section_id: section_id as u32,
        version,
        data,
    };
    let mut sections = vec![
        blob(
            SectionId::Geometry,
            GEOMETRY_CONTAINER_VERSION,
            GeometrySection {
                vertices: Vec::new(),
                indices: Vec::new(),
                faces: Vec::new(),
            }
            .to_bytes(),
        ),
        blob(SectionId::Bvh, 1, bvh.to_bytes()),
        blob(SectionId::Cells, 1, cells.to_bytes()),
        blob(SectionId::CellLocator, 1, locator.to_bytes()),
        blob(
            SectionId::FogVolumes,
            1,
            FogVolumesSection::default().to_bytes(),
        ),
        blob(
            SectionId::EnvironmentVolumes,
            1,
            EnvironmentVolumesSection::default().to_bytes(),
        ),
        blob(SectionId::OctahedralShVolume, 1, base.to_bytes()),
        blob(
            SectionId::ClusterDirectory,
            CLUSTER_DIRECTORY_CONTAINER_VERSION,
            directory.try_to_bytes().unwrap(),
        ),
        blob(
            SectionId::ClusterShPayloads,
            CLUSTER_SH_PAYLOADS_CONTAINER_VERSION,
            payloads.try_to_bytes(&chunk).unwrap(),
        ),
        blob(
            SectionId::TextureCacheKeys,
            1,
            TextureCacheKeysSection::default().to_bytes(),
        ),
        // No TextureNames: per-texture tables with no texture record.
        blob(
            SectionId::Emissive,
            postretro_level_format::emissive::EMISSIVE_VERSION,
            postretro_level_format::emissive::EmissiveSection::default().to_bytes(),
        ),
        blob(
            SectionId::SurfaceClass,
            postretro_level_format::surface_class::SURFACE_CLASS_VERSION,
            postretro_level_format::surface_class::SurfaceClassSection::default().to_bytes(),
        ),
    ];
    if let Some(delta) = delta {
        sections.push(blob(SectionId::DeltaShVolumes, 1, delta.to_bytes()));
    }
    write_prl(&mut std::fs::File::create(&path).unwrap(), &sections).unwrap();
    (temp, path)
}

fn push_u32(bytes: &mut Vec<u8>, value: u32) {
    bytes.extend_from_slice(&value.to_le_bytes());
}
fn push_u64(bytes: &mut Vec<u8>, value: u64) {
    bytes.extend_from_slice(&value.to_le_bytes());
}
