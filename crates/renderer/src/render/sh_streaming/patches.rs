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

/// The nodes a chunk's probe patches name, in `StoredNode` order.
#[derive(Debug, Default)]
pub(super) struct ChunkNodes {
    pub(super) referenced: Vec<StoredNode>,
    /// The nodes nothing held until this install, whose tiles it uploads.
    pub(super) first_written: BTreeSet<StoredNode>,
}

/// A chunk's probes after rewriting their addresses.
#[derive(Debug, Default)]
pub(super) struct ChunkPatches {
    /// Every probe the chunk names; each one holds a word reference.
    pub(super) probes: Vec<InstalledProbe>,
    /// The dense indices whose words this install wrote first.
    pub(super) first_written: Vec<u32>,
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
