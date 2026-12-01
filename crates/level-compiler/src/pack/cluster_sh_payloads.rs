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
use super::{FinalizedShEmissionView, FinalizedShPackSources, PackWork, PlannedSection};

/// Bump when a chunk's gather or encode can change its bytes for the same
/// gathered content: the BC6H encoder, the wire layout. Every chunk memo key
/// folds it.
pub(super) const ENCODE_VERSION: u32 = 1;

#[path = "cluster_sh_payloads/atlas.rs"]
mod atlas;
#[path = "cluster_sh_payloads/chunk_memo.rs"]
mod chunk_memo;
#[path = "cluster_sh_payloads/dense.rs"]
mod dense;
#[path = "cluster_sh_payloads/gathered.rs"]
mod gathered;
#[path = "cluster_sh_payloads/mover_rows.rs"]
mod mover_rows;
#[path = "cluster_sh_payloads/shared_bytes.rs"]
mod shared_bytes;
#[path = "cluster_sh_payloads/sparse.rs"]
mod sparse;
#[path = "cluster_sh_payloads/wire.rs"]
mod wire;

use chunk_memo::{CHUNK_STAGE, StoredChunk, chunk_key};
use dense::ChunkPlan;
use dense::DenseNode;
use gathered::ChunkCounts;
use mover_rows::MoverRows;
use rayon::prelude::*;
use shared_bytes::{SharedBytesCheck, SparseRowHashes};
use sparse::SparseSources;
use wire::{
    BLOCK_KIND_ISOLATED_ATLAS, BLOCK_KIND_PROBE_PATCHES, EncodedBlock, EncodedSparse, push_u32,
};

/// An id-50 prefix and its payload spool. Dropping this value removes the
/// spool on every path; its writer moves the exact bytes directly to the
/// staged PRL without materializing a full payload vector.
pub(super) struct ClusterPayloadSpool {
    section: ClusterShPayloadsSection,
    payload_len: u64,
    spool: NamedTempFile,
    storage_demand: ClusterStorageDemand,
    memo: ChunkMemoCounts,
}

impl ClusterPayloadSpool {
    /// How the chunk memo served this spool's chunks.
    pub(super) fn memo(&self) -> ChunkMemoCounts {
        self.memo
    }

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
/// length and the hash of its stored bytes. A chunk whose gathered content
/// keys a memo entry in `work`'s cache is served from it, else it encodes on
/// `work`'s governor.
pub(super) fn build_cluster_payload_spool(
    output: &Path,
    directory: &ClusterDirectorySection,
    emission: FinalizedShEmissionView<'_>,
    sources: FinalizedShPackSources<'_>,
    codec: BlockCodec,
    work: &PackWork<'_>,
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
    let mut memo = ChunkMemoCounts::default();
    let clusters: Vec<u32> = (0..u32::try_from(directory.clusters.len())?).collect();
    // Chunks are produced in parallel a batch at a time and spooled in cluster
    // order, so the bytes and the first shared-storage disagreement reported
    // never depend on the worker count, and one batch is resident at once.
    let batch = work.governor.permits().max(1) * CHUNKS_PER_PERMIT;
    for ids in clusters.chunks(batch) {
        let produced: Vec<anyhow::Result<ProducedChunk>> = ids
            .par_iter()
            .map(|&cluster_id| produce_chunk(&plan, cluster_id, sources, codec, work))
            .collect();
        for produced in produced {
            let chunk = produced?;
            for rows in &chunk.sparse_rows {
                shared_bytes.record_rows(chunk.cluster_id, rows)?;
            }
            shared_bytes.record_nodes(chunk.cluster_id, &chunk.stored.node_hashes)?;
            let stored = &chunk.stored.stored;
            let chunk_len = u64::try_from(stored.len())?;
            spool.as_file_mut().write_all(stored)?;
            index.push(ClusterShPayloadsIndexRecord {
                payload_offset: payload_len,
                payload_len: chunk_len,
                decoded_bytes: chunk.stored.decoded_bytes,
                requested_resident_bytes: chunk.counts.requested_resident_bytes,
                stored_tile_count: chunk.counts.stored_tile_count,
                dense_patch_count: chunk.counts.dense_patch_count,
                affinity_patch_count: chunk.counts.affinity_patch_count,
                hash: *blake3::hash(stored).as_bytes(),
            });
            payload_len = payload_len
                .checked_add(chunk_len)
                .ok_or_else(|| anyhow::anyhow!("id-50 payload byte count overflow"))?;
            match chunk.source {
                ChunkSource::Served => memo.served += 1,
                ChunkSource::Encoded => memo.encoded += 1,
                ChunkSource::Empty => {}
            }
        }
    }
    spool.as_file_mut().flush()?;
    if work.cache.is_some() {
        log::info!(
            "[cache] {CHUNK_STAGE} {} of {} chunk(s) served, {} encoded ({} empty, never keyed)",
            memo.served,
            memo.served + memo.encoded,
            memo.encoded,
            clusters.len() as u32 - memo.served - memo.encoded,
        );
    }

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
        memo,
    })
}

/// Clusters each worker permit takes per batch: enough to keep workers busy
/// past uneven chunk sizes, few enough to bound the resident stored chunks.
const CHUNKS_PER_PERMIT: usize = 64;

/// Whether a chunk's bytes came from its memo or its encode; an empty
/// cluster's chunk holds no block and is never keyed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChunkSource {
    Served,
    Encoded,
    Empty,
}

/// One cluster's chunk, ready to spool and check.
struct ProducedChunk {
    cluster_id: u32,
    stored: StoredChunk,
    counts: ChunkCounts,
    sparse_rows: Vec<SparseRowHashes>,
    source: ChunkSource,
}

/// How many non-empty chunks the memo served and how many encoded.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ChunkMemoCounts {
    pub(crate) served: u32,
    pub(crate) encoded: u32,
}

/// Gather cluster `cluster_id`'s chunk, then serve it from the memo or encode
/// and store it. Gather and encode each hold one permit; the cache read and
/// write hold none.
fn produce_chunk(
    plan: &ChunkPlan<'_>,
    cluster_id: u32,
    sources: FinalizedShPackSources<'_>,
    codec: BlockCodec,
    work: &PackWork<'_>,
) -> anyhow::Result<ProducedChunk> {
    let (mut gathered, memo) = {
        let _permit = work.governor.enter();
        let gathered = plan.gather_chunk(cluster_id, sources.octahedral, sources.direct)?;
        let memo = work
            .cache
            .filter(|_| !gathered.blocks.is_empty())
            .map(|cache| (cache, chunk_key(&gathered.digest(codec))));
        (gathered, memo)
    };
    let counts_as_empty = gathered.blocks.is_empty();
    let sparse_rows = std::mem::take(&mut gathered.sparse_rows);
    let counts = gathered.counts;
    let produced = |stored, source| ProducedChunk {
        cluster_id,
        stored,
        counts,
        sparse_rows,
        source,
    };
    if let Some(mut stored) = memo
        .as_ref()
        .and_then(|(cache, key)| chunk_memo::serve(cache, key))
    {
        // The stored node indices are those of the build that wrote the entry;
        // the hashes are positional, so pair them with the current indices.
        anyhow::ensure!(
            stored.node_hashes.len() == gathered.dense_nodes.len(),
            "id-50 chunk memo holds {} node hashes for {} dense nodes",
            stored.node_hashes.len(),
            gathered.dense_nodes.len()
        );
        for ((index, _), node) in stored.node_hashes.iter_mut().zip(&gathered.dense_nodes) {
            *index = node.index;
        }
        return Ok(produced(stored, ChunkSource::Served));
    }
    let stored = {
        let _permit = work.governor.enter();
        let encoded = gathered.encode()?;
        StoredChunk {
            stored: store_chunk(codec, encoded.wire),
            decoded_bytes: encoded.decoded_bytes,
            node_hashes: encoded.node_hashes,
        }
    };
    let source = match &memo {
        Some((cache, key)) => {
            chunk_memo::store(cache, key, &stored);
            ChunkSource::Encoded
        }
        None if counts_as_empty => ChunkSource::Empty,
        None => ChunkSource::Encoded,
    };
    Ok(produced(stored, source))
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
