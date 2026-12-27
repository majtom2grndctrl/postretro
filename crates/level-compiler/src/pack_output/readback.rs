//! Same-handle validation for staged PRL output.
//! See: context/lib/build_pipeline.md §PRL Compilation

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

use postretro_level_format::cluster_directory::{
    ClusterDirectorySection, ClusterDirectoryValidationInputs,
};
use postretro_level_format::cluster_sh_payloads::{
    CLUSTER_SH_PAYLOADS_CONTAINER_VERSION, CLUSTER_SH_PAYLOADS_HEADER_SIZE,
    ClusterShPayloadsSection,
};
use postretro_level_format::lightmap::{LIGHTMAP_HEADER_BYTES, LightmapBlockIndex, LightmapHeader};
use postretro_level_format::lightmap_pool_bound::LightmapPoolBoundSection;
use postretro_level_format::probe_depth_tiles::ProbeDepthTilesSection;
use postretro_level_format::seam_windows::SeamWindowsSection;
use postretro_level_format::shadowmask_atlas::{
    SHADOWMASK_BLOCK_RECORD_BYTES, ShadowmaskBlockIndex, ShadowmaskOwnerBounds,
    shadowmask_prefix_len_through_block_count,
};
use postretro_level_format::{
    SectionDescriptor, SectionEntry, SectionId, read_container, read_section_data,
};

/// Validate the flushed PRL through the handle that received the bytes.
pub(super) fn validate_readback(
    file: &mut File,
    expected_sections: &[SectionDescriptor],
    cluster_directory_validation: Option<ClusterDirectoryValidationInputs<'_>>,
) -> anyhow::Result<()> {
    file.seek(SeekFrom::Start(0))?;
    let meta = read_container(&mut *file)?;
    let file_len = file.metadata()?.len();

    anyhow::ensure!(
        meta.header.section_count as usize == expected_sections.len(),
        "expected {} sections, got {}",
        expected_sections.len(),
        meta.header.section_count
    );

    let mut expected_offset = 8 + expected_sections.len() as u64 * 22;
    let mut lightmap_index = None;
    for (index, expected) in expected_sections.iter().enumerate() {
        let entry = meta.sections.get(index).ok_or_else(|| {
            anyhow::anyhow!("section ID {} missing from read-back", expected.section_id)
        })?;
        anyhow::ensure!(
            entry.section_id == expected.section_id,
            "section table order differs at index {index}: expected ID {}, got {}",
            expected.section_id,
            entry.section_id,
        );
        anyhow::ensure!(
            entry.offset == expected_offset,
            "section ID {} offset {} does not match expected {}",
            expected.section_id,
            entry.offset,
            expected_offset,
        );
        anyhow::ensure!(
            entry.size == expected.byte_len && entry.version == expected.version,
            "section ID {} table entry differs from the declared length or version",
            expected.section_id,
        );
        if expected.section_id == SectionId::Lightmap as u32 {
            lightmap_index = Some(validate_lightmap_readback(file, entry, file_len)?);
        } else if expected.section_id == SectionId::ShadowmaskAtlas as u32 {
            let lightmap = lightmap_index.as_ref().ok_or_else(|| {
                anyhow::anyhow!("section 42 requires section 22 before it in the staged PRL")
            })?;
            validate_shadowmask_readback(file, entry, file_len, lightmap)?;
        } else if expected.section_id == SectionId::ClusterShPayloads as u32 {
            validate_cluster_sh_payloads_readback(file, entry, file_len)?;
        } else {
            let actual =
                read_section_data(&mut *file, &meta, expected.section_id)?.ok_or_else(|| {
                    anyhow::anyhow!(
                        "section ID {} data missing from read-back",
                        expected.section_id
                    )
                })?;
            anyhow::ensure!(
                actual.len() as u64 == expected.byte_len,
                "section ID {} framed payload length {} does not match expected {}",
                expected.section_id,
                actual.len(),
                expected.byte_len,
            );
            if expected.section_id == SectionId::ClusterDirectory as u32 {
                ClusterDirectorySection::from_bytes(&actual).map_err(|error| {
                    anyhow::anyhow!("section 49 failed same-handle structural read-back: {error}")
                })?;
            } else if expected.section_id == SectionId::LightmapPoolBound as u32 {
                LightmapPoolBoundSection::from_bytes(&actual).map_err(|error| {
                    anyhow::anyhow!("section 58 failed same-handle structural read-back: {error}")
                })?;
            } else if expected.section_id == SectionId::ProbeDepthTiles as u32 {
                ProbeDepthTilesSection::from_bytes(&actual).map_err(|error| {
                    anyhow::anyhow!("section 59 failed same-handle structural read-back: {error}")
                })?;
            } else if expected.section_id == SectionId::SeamWindows as u32 {
                SeamWindowsSection::from_bytes(&actual).map_err(|error| {
                    anyhow::anyhow!("section 63 failed same-handle structural read-back: {error}")
                })?;
            }
        }
        expected_offset += expected.byte_len;
    }
    anyhow::ensure!(
        expected_offset == file_len,
        "section table ends at {expected_offset}, but the file is {file_len} bytes",
    );
    if let Some(inputs) = cluster_directory_validation {
        validate_cluster_directory_semantics_readback(file, &meta, inputs)?;
    }

    Ok(())
}

/// Read only metadata into dynamic buffers; every body read uses fixed scratch.
fn validate_lightmap_readback(
    reader: &mut (impl Read + Seek),
    entry: &SectionEntry,
    file_len: u64,
) -> anyhow::Result<LightmapBlockIndex> {
    validate_frame(entry, file_len)?;
    let mut prefix = Vec::new();
    extend_index_prefix(reader, entry, &mut prefix, LIGHTMAP_HEADER_BYTES as u64)?;
    let header = LightmapHeader::from_bytes(&prefix)?;
    let index_len = header
        .index_byte_len()
        .ok_or_else(|| anyhow::anyhow!("section 22 index length overflows"))?;
    extend_index_prefix(reader, entry, &mut prefix, index_len)?;
    let index = LightmapBlockIndex::from_prefix(&prefix, entry.size)?;
    scan_section_body(reader, entry, index_len)?;
    Ok(index)
}

fn validate_shadowmask_readback(
    reader: &mut (impl Read + Seek),
    entry: &SectionEntry,
    file_len: u64,
    lightmap: &LightmapBlockIndex,
) -> anyhow::Result<()> {
    validate_frame(entry, file_len)?;
    let mut prefix = Vec::new();
    extend_index_prefix(reader, entry, &mut prefix, 8)?;
    // Real face/light namespace bounds are checked before section planning.
    // Same-handle read-back checks wire framing, owner shape, and blob ranges.
    let bounds = ShadowmaskOwnerBounds::from_section_header(&prefix)?;
    let through_count =
        shadowmask_prefix_len_through_block_count(&prefix, entry.size, lightmap, None)?;
    extend_index_prefix(reader, entry, &mut prefix, through_count as u64)?;
    let block_count = u32::from_le_bytes(prefix[through_count - 4..].try_into()?);
    anyhow::ensure!(
        block_count as usize == lightmap.records.len(),
        "section 42 block count {block_count} differs from section 22"
    );
    let index_len = (through_count as u64)
        .checked_add(u64::from(block_count) * SHADOWMASK_BLOCK_RECORD_BYTES as u64)
        .ok_or_else(|| anyhow::anyhow!("section 42 index length overflows"))?;
    extend_index_prefix(reader, entry, &mut prefix, index_len)?;
    ShadowmaskBlockIndex::from_prefix(&prefix, entry.size, lightmap, bounds)?;
    scan_section_body(reader, entry, index_len)
}

fn validate_frame(entry: &SectionEntry, file_len: u64) -> anyhow::Result<()> {
    let end = entry
        .offset
        .checked_add(entry.size)
        .ok_or_else(|| anyhow::anyhow!("section {} framed range overflows", entry.section_id))?;
    anyhow::ensure!(
        end <= file_len,
        "section {} framed range ends at {end}, beyond staged PRL length {file_len}",
        entry.section_id
    );
    Ok(())
}

fn extend_index_prefix(
    reader: &mut (impl Read + Seek),
    entry: &SectionEntry,
    prefix: &mut Vec<u8>,
    want: u64,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        want <= entry.size,
        "section {} index prefix {want} exceeds framed length {}",
        entry.section_id,
        entry.size
    );
    let have = prefix.len();
    let want = usize::try_from(want)?;
    if want > have {
        prefix.try_reserve_exact(want - have)?;
        prefix.resize(want, 0);
        reader.seek(SeekFrom::Start(entry.offset + have as u64))?;
        reader.read_exact(&mut prefix[have..])?;
    }
    Ok(())
}

const SECTION_READBACK_SCRATCH_BYTES: usize = 8192;

fn scan_section_body(
    reader: &mut (impl Read + Seek),
    entry: &SectionEntry,
    index_len: u64,
) -> anyhow::Result<()> {
    reader.seek(SeekFrom::Start(entry.offset + index_len))?;
    let mut remaining = entry.size - index_len;
    let mut scratch = [0; SECTION_READBACK_SCRATCH_BYTES];
    while remaining > 0 {
        let count = remaining.min(scratch.len() as u64) as usize;
        reader.read_exact(&mut scratch[..count])?;
        remaining -= count as u64;
    }
    Ok(())
}

/// Validate staged id 49 with the finalized metadata that produced it.
///
/// Structural decode alone cannot prove canonical cell membership, seam
/// endpoint cuts, or resource ranges. The compiler already retains those
/// finalized sections through publication, so borrow them instead of decoding
/// duplicate SH payloads from the staged file.
fn validate_cluster_directory_semantics_readback(
    file: &mut File,
    meta: &postretro_level_format::ContainerMeta,
    inputs: ClusterDirectoryValidationInputs<'_>,
) -> anyhow::Result<()> {
    let directory_bytes = read_section_data(file, meta, SectionId::ClusterDirectory as u32)?
        .ok_or_else(|| {
            anyhow::anyhow!(
                "section 49 is required when finalized ClusterDirectory metadata is supplied"
            )
        })?;
    let directory = ClusterDirectorySection::from_bytes(&directory_bytes).map_err(|error| {
        anyhow::anyhow!("section 49 failed same-handle structural read-back: {error}")
    })?;
    directory.validate_semantics(inputs).map_err(|error| {
        anyhow::anyhow!("section 49 failed same-handle semantic read-back: {error}")
    })
}

/// Validate id 50 while retaining at most its metadata prefix and one chunk.
///
/// The compiler validates id-50's shared metadata and index contract before
/// publishing its spool. This same-handle pass confirms that the staged writer
/// copied every exact indexed chunk without constructing a whole-payload buffer.
fn validate_cluster_sh_payloads_readback(
    file: &mut File,
    entry: &SectionEntry,
    file_len: u64,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        entry.version == CLUSTER_SH_PAYLOADS_CONTAINER_VERSION,
        "section 50 container version {} is not {}",
        entry.version,
        CLUSTER_SH_PAYLOADS_CONTAINER_VERSION,
    );
    anyhow::ensure!(
        entry.size >= CLUSTER_SH_PAYLOADS_HEADER_SIZE as u64,
        "section 50 is shorter than its fixed metadata header",
    );
    let entry_end = entry
        .offset
        .checked_add(entry.size)
        .ok_or_else(|| anyhow::anyhow!("section 50 framed range overflows u64"))?;
    anyhow::ensure!(
        entry_end <= file_len,
        "section 50 framed range ends at {entry_end}, beyond staged PRL length {file_len}",
    );

    let mut header = [0u8; CLUSTER_SH_PAYLOADS_HEADER_SIZE];
    file.seek(SeekFrom::Start(entry.offset))?;
    file.read_exact(&mut header)?;
    let metadata_len =
        ClusterShPayloadsSection::metadata_len_from_header(&header).map_err(|error| {
            anyhow::anyhow!("section 50 header failed same-handle read-back: {error}")
        })?;
    let metadata_len_u64 = u64::try_from(metadata_len)?;
    anyhow::ensure!(
        metadata_len_u64 <= entry.size,
        "section 50 metadata prefix {} exceeds its framed length {}",
        metadata_len,
        entry.size,
    );
    let mut metadata = Vec::new();
    metadata
        .try_reserve_exact(metadata_len)
        .map_err(|_| anyhow::anyhow!("section 50 metadata allocation failed"))?;
    metadata.resize(metadata_len, 0);
    metadata[..CLUSTER_SH_PAYLOADS_HEADER_SIZE].copy_from_slice(&header);
    if metadata_len > CLUSTER_SH_PAYLOADS_HEADER_SIZE {
        file.read_exact(&mut metadata[CLUSTER_SH_PAYLOADS_HEADER_SIZE..])?;
    }
    let section =
        ClusterShPayloadsSection::from_metadata_bytes(&metadata, entry.size).map_err(|error| {
            anyhow::anyhow!("section 50 metadata failed same-handle read-back: {error}")
        })?;
    let payload_start = entry
        .offset
        .checked_add(metadata_len_u64)
        .ok_or_else(|| anyhow::anyhow!("section 50 payload start overflows u64"))?;
    for (cluster_id, index) in section.index.iter().enumerate() {
        let range = section
            .payload_range(u32::try_from(cluster_id)?)
            .map_err(|error| anyhow::anyhow!("section 50 chunk range is invalid: {error}"))?;
        let chunk_offset = payload_start
            .checked_add(range.start)
            .ok_or_else(|| anyhow::anyhow!("section 50 chunk offset overflows u64"))?;
        let chunk_len = usize::try_from(index.payload_len)
            .map_err(|_| anyhow::anyhow!("section 50 chunk {cluster_id} length exceeds usize"))?;
        let mut chunk = Vec::new();
        chunk
            .try_reserve_exact(chunk_len)
            .map_err(|_| anyhow::anyhow!("section 50 chunk {cluster_id} allocation failed"))?;
        chunk.resize(chunk_len, 0);
        file.seek(SeekFrom::Start(chunk_offset))?;
        file.read_exact(&mut chunk)?;
        anyhow::ensure!(
            *blake3::hash(&chunk).as_bytes() == index.hash,
            "section 50 chunk {cluster_id} hash failed same-handle read-back",
        );
    }
    Ok(())
}

#[cfg(test)]
#[path = "readback/lightmap_tests.rs"]
mod lightmap_tests;

#[cfg(test)]
mod tests {
    use std::io::Write;

    use postretro_level_format::bvh::BvhSection;
    use postretro_level_format::cell_locator::{CellLocatorChild, CellLocatorSection};
    use postretro_level_format::cells::{CellRecord, CellsSection};
    use postretro_level_format::cluster_directory::{
        CLUSTER_DIRECTORY_CONTAINER_VERSION, ClusterDirectoryShInventory,
    };
    use postretro_level_format::portals::PortalsSection;
    use postretro_level_format::{SectionBlob, write_prl};
    use tempfile::NamedTempFile;

    use super::*;

    #[test]
    fn cluster_directory_semantics_borrow_finalized_metadata() {
        let directory = ClusterDirectorySection {
            runtime_cell_count: 0,
            primitive_limit: 1,
            cell_limit: 1,
            clusters: Vec::new(),
            resources: Vec::new(),
            members: Vec::new(),
            ranges: Vec::new(),
            seam_portal_ids: Vec::new(),
            cluster_hints: Vec::new(),
            mandatory_bound: Vec::new(),
        };
        let directory_bytes = directory
            .try_to_bytes()
            .expect("empty directory should encode");
        let descriptors = [SectionDescriptor {
            section_id: SectionId::ClusterDirectory as u32,
            version: CLUSTER_DIRECTORY_CONTAINER_VERSION,
            byte_len: u64::try_from(directory_bytes.len()).expect("directory length fits u64"),
        }];
        let mut staged = NamedTempFile::new().expect("staged PRL should open");
        write_prl(
            staged.as_file_mut(),
            &[SectionBlob {
                section_id: SectionId::ClusterDirectory as u32,
                version: CLUSTER_DIRECTORY_CONTAINER_VERSION,
                data: directory_bytes,
            }],
        )
        .expect("directory-only PRL should encode");
        staged
            .as_file_mut()
            .flush()
            .expect("staged PRL should flush");

        let empty_cells = CellsSection {
            cells: Vec::new(),
            portal_refs: Vec::new(),
        };
        let portals = PortalsSection {
            vertices: Vec::new(),
            portals: Vec::new(),
        };
        let bvh = BvhSection {
            nodes: Vec::new(),
            leaves: Vec::new(),
            root_node_index: 0,
        };
        let locator = CellLocatorSection {
            root: CellLocatorChild::Cell(0),
            nodes: Vec::new(),
        };
        let empty_inputs = ClusterDirectoryValidationInputs {
            cells: &empty_cells,
            portals: &portals,
            bvh: &bvh,
            cell_locator: &locator,
            sh: ClusterDirectoryShInventory::default(),
        };
        validate_readback(staged.as_file_mut(), &descriptors, Some(empty_inputs))
            .expect("borrowed metadata validates without staged SH companion sections");

        let mut missing_directory = NamedTempFile::new().expect("staged PRL should open");
        write_prl(missing_directory.as_file_mut(), &[])
            .expect("empty PRL should encode for missing-directory coverage");
        let missing_error =
            validate_readback(missing_directory.as_file_mut(), &[], Some(empty_inputs))
                .expect_err("finalized ClusterDirectory metadata requires staged id 49");
        assert!(
            missing_error.to_string().contains(
                "section 49 is required when finalized ClusterDirectory metadata is supplied"
            ),
            "unexpected missing-directory error: {missing_error:#}",
        );

        let cells_with_one_runtime_cell = CellsSection {
            cells: vec![CellRecord {
                bounds_min: [0.0, 0.0, 0.0],
                bounds_max: [1.0, 1.0, 1.0],
                flags: 0,
                face_start: 0,
                face_count: 0,
                portal_ref_start: 0,
                portal_ref_count: 0,
            }],
            portal_refs: Vec::new(),
        };
        let mismatched_inputs = ClusterDirectoryValidationInputs {
            cells: &cells_with_one_runtime_cell,
            portals: &portals,
            bvh: &bvh,
            cell_locator: &locator,
            sh: ClusterDirectoryShInventory::default(),
        };
        let error = validate_readback(staged.as_file_mut(), &descriptors, Some(mismatched_inputs))
            .expect_err("same-handle id 49 validation must use borrowed finalized cells");
        assert!(
            error
                .to_string()
                .contains("runtime_cell_count 0 disagrees with Cells count 1"),
            "unexpected semantic read-back error: {error:#}",
        );
    }
}
