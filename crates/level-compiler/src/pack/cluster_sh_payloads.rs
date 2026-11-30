//! Compiler-side id-50 chunk publication.
//!
//! The format crate owns the persistent wire contract and validates the result.
//! This module only gathers final compiler products into that contract.  In
//! particular, it keeps the legacy id-34/id-35 bodies out of the calculation:
//! isolated cells are built from the borrowed pre-BC6H sources retained by
//! [`super::FinalizedShPackSources`].

use std::ffi::OsString;
use std::io::Write;
use std::path::Path;

use postretro_level_format::SectionId;
use postretro_level_format::cluster_directory::ClusterDirectorySection;
use postretro_level_format::cluster_sh_payloads::{
    CLUSTER_SH_PAYLOADS_CONTAINER_VERSION, ClusterShPayloadsBaseMetadata, ClusterShPayloadsHeader,
    ClusterShPayloadsIndexRecord, ClusterShPayloadsSection, ClusterShPayloadsSourceRecord,
    ClusterShPayloadsValidationInputs, source_metadata_from_sections, store_chunk,
};
use postretro_level_format::coded_plane::BlockCodec;
use tempfile::{Builder as TempFileBuilder, NamedTempFile};

use super::sh_mandatory_bound::ClusterStorageDemand;
use super::{FinalizedShEmissionView, FinalizedShPackSources, PlannedSection};

#[path = "cluster_sh_payloads/atlas.rs"]
mod atlas;
#[path = "cluster_sh_payloads/dense.rs"]
mod dense;
#[path = "cluster_sh_payloads/mover_rows.rs"]
mod mover_rows;
#[path = "cluster_sh_payloads/shared_bytes.rs"]
mod shared_bytes;
#[path = "cluster_sh_payloads/sparse.rs"]
mod sparse;
#[path = "cluster_sh_payloads/wire.rs"]
mod wire;

use dense::ChunkPlan;
use dense::DenseNode;
use mover_rows::MoverRows;
use shared_bytes::SharedBytesCheck;
use sparse::SparseSources;
use wire::{
    BLOCK_KIND_ISOLATED_ATLAS, BLOCK_KIND_PROBE_PATCHES, EncodedBlock, EncodedSparse,
    encode_chunk_wire, push_u32,
};

/// An id-50 prefix and its payload spool. Dropping this value removes the
/// spool on every path; its writer moves the exact bytes directly to the
/// staged PRL without materializing a full payload vector.
pub(super) struct ClusterPayloadSpool {
    section: ClusterShPayloadsSection,
    payload_len: u64,
    spool: NamedTempFile,
    storage_demand: ClusterStorageDemand,
}

impl ClusterPayloadSpool {
    /// What each cluster's chunk stores, for the mandatory bound.
    pub(super) fn storage_demand(&self) -> &ClusterStorageDemand {
        &self.storage_demand
    }

    pub(super) fn into_planned_section(self) -> anyhow::Result<PlannedSection<'static>> {
        let metadata = self
            .section
            .metadata_bytes()
            .map_err(|error| anyhow::anyhow!("id-50 metadata encode failed: {error}"))?;
        let expected_len = u64::try_from(metadata.len())
            .map_err(|_| anyhow::anyhow!("id-50 metadata length exceeds u64"))?
            .checked_add(self.payload_len)
            .ok_or_else(|| anyhow::anyhow!("id-50 section length overflow"))?;
        Ok(PlannedSection::with_writer(
            SectionId::ClusterShPayloads as u32,
            CLUSTER_SH_PAYLOADS_CONTAINER_VERSION,
            expected_len,
            move |writer| {
                writer.write_all(&metadata)?;
                let mut spool = self.spool.reopen()?;
                std::io::copy(&mut spool, writer)?;
                Ok(())
            },
        ))
    }
}

/// Gathers every cluster's chunk, stores each under `codec` (one zstd frame
/// per chunk by default) and spools it; the index records each chunk's stored
/// length and the hash of its stored bytes.
pub(super) fn build_cluster_payload_spool(
    output: &Path,
    directory: &ClusterDirectorySection,
    emission: FinalizedShEmissionView<'_>,
    sources: FinalizedShPackSources<'_>,
    codec: BlockCodec,
) -> anyhow::Result<ClusterPayloadSpool> {
    let metadata_sources = source_metadata_from_sections(
        emission.octahedral,
        emission.direct,
        emission.delta,
        emission.direct_delta,
        emission.animated_direct_delta,
        emission.mover_channel,
    );
    let validation_inputs = ClusterShPayloadsValidationInputs {
        directory,
        base: ClusterShPayloadsBaseMetadata::from(emission.octahedral),
        sources: &metadata_sources,
    };
    let sparse_sources = SparseSources::from_sections(
        emission.delta,
        emission.direct_delta,
        emission.animated_direct_delta,
    )?;
    let plan = ChunkPlan::new(
        validation_inputs,
        sparse_sources,
        MoverRows::of(emission.mover_channel)?,
    )?;
    let storage_demand = plan.storage_demand()?;
    let mut spool = create_spool(output)?;
    let mut index = Vec::with_capacity(directory.clusters.len());
    let mut payload_len = 0u64;
    let mut shared_bytes = SharedBytesCheck::default();

    for cluster_id in 0..u32::try_from(directory.clusters.len())? {
        let chunk = plan.encode_chunk(
            cluster_id,
            sources.octahedral,
            sources.direct,
            &mut shared_bytes,
        )?;
        let stored = store_chunk(codec, chunk.bytes);
        let chunk_len = u64::try_from(stored.len())?;
        spool.as_file_mut().write_all(&stored)?;
        index.push(ClusterShPayloadsIndexRecord {
            payload_offset: payload_len,
            payload_len: chunk_len,
            decoded_bytes: chunk.decoded_bytes,
            requested_resident_bytes: chunk.requested_resident_bytes,
            stored_tile_count: chunk.stored_tile_count,
            dense_patch_count: chunk.dense_patch_count,
            affinity_patch_count: chunk.affinity_patch_count,
            hash: *blake3::hash(&stored).as_bytes(),
        });
        payload_len = payload_len
            .checked_add(chunk_len)
            .ok_or_else(|| anyhow::anyhow!("id-50 payload byte count overflow"))?;
    }
    spool.as_file_mut().flush()?;

    let section = ClusterShPayloadsSection {
        header: ClusterShPayloadsHeader {
            cluster_count: u32::try_from(directory.clusters.len())?,
            source_count: u32::try_from(metadata_sources.len())?,
            grid_dimensions: emission.octahedral.grid_dimensions,
            affinity_dimensions: plan.affinity_dimensions,
            payload_bytes: payload_len,
        },
        sources: metadata_sources
            .iter()
            .map(|source| ClusterShPayloadsSourceRecord {
                section_id: source.section_id(),
                internal_version: source.internal_version(),
                kind: source.kind(),
            })
            .collect(),
        index,
    };
    section
        .validate_against(validation_inputs)
        .map_err(|error| {
            anyhow::anyhow!("id-50 metadata disagrees with final SH sources: {error}")
        })?;

    Ok(ClusterPayloadSpool {
        section,
        payload_len,
        spool,
        storage_demand,
    })
}

fn create_spool(output: &Path) -> anyhow::Result<NamedTempFile> {
    let parent = output
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let file_name = output
        .file_name()
        .ok_or_else(|| anyhow::anyhow!("output path has no file name: {}", output.display()))?;
    let mut prefix = OsString::from(".");
    prefix.push(file_name);
    prefix.push(".cluster-sh-");
    TempFileBuilder::new()
        .prefix(&prefix)
        .suffix(".spool")
        .tempfile_in(parent)
        .map_err(|error| {
            anyhow::anyhow!(
                "failed to create session-owned cluster SH spool beside {}: {error}",
                output.display()
            )
        })
}

#[cfg(test)]
#[path = "cluster_sh_payloads/shared_storage_tests.rs"]
mod shared_storage_tests;

#[cfg(test)]
#[path = "cluster_sh_payloads/tests.rs"]
mod tests;
