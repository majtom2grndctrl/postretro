//! Dense-patch rewrites over the shared slot pool. "Closure" here means a
//! chunk's own stored node set, with no dependency on any other cluster.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency)

use super::*;

/// One stored node's tiles: `len` consecutive closure-local slots of an
/// id-50 isolated atlas that land on `len` consecutive live pool slots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SlotRun {
    pub(super) local: u32,
    pub(super) live: u32,
    pub(super) len: u32,
}

/// A chunk's probes after rewriting their addresses.
#[derive(Debug, Default)]
pub(super) struct ChunkPatches {
    /// Every probe the chunk names, gathered a run at a time; each one holds
    /// a word reference.
    pub(super) probes: super::installed_probes::ProbeRuns,
    /// The half-open runs of dense indices whose words this install wrote
    /// first, in the chunk's order.
    pub(super) first_written: Vec<(u32, u32)>,
    /// The per-patch reference's first-written words, one at a time
    /// (`placement_reference.rs`).
    #[cfg(test)]
    pub(super) reference_words: Option<Vec<u32>>,
}

impl ChunkPatches {
    /// This install wrote some probe word first.
    pub(super) fn wrote_dense(&self) -> bool {
        #[cfg(test)]
        if let Some(words) = &self.reference_words {
            return !words.is_empty();
        }
        !self.first_written.is_empty()
    }
}

/// A chunk's probe-patch block, length-checked.
pub(super) fn probe_patch_bytes(
    cluster_id: u32,
    chunk: &DecodedClusterShPayload,
) -> Result<&[u8], ShResidencyDrainError> {
    let block = chunk
        .blocks
        .iter()
        .find(|block| block.kind == PROBE_PATCH_BLOCK)
        .ok_or(malformed(cluster_id, "chunk has no probe-patch block"))?;
    let bytes = chunk.block_bytes(block);
    if bytes.len() != block.element_count as usize * 16 {
        return Err(malformed(cluster_id, "probe-patch block length is invalid"));
    }
    Ok(bytes)
}
