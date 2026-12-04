//! One id-50 chunk gathered from the final SH sources, before its atlases
//! encode: the content the chunk memo keys, and the encode a miss runs.
//! See: context/lib/build_pipeline.md §Build Cache · §PRL section IDs

use postretro_level_format::cluster_sh_payloads::CLUSTER_SH_PAYLOADS_VERSION;
use postretro_level_format::coded_plane::{BlockCodec, CodecIdentity};

use super::atlas::PendingAtlas;
use super::shared_bytes::{SparseRowHashes, node_hashes};
use super::wire::{BLOCK_KIND_ISOLATED_ATLAS, EncodedBlock, encode_chunk_wire};
use super::{DenseNode, ENCODE_VERSION};
use crate::bc6h::BC6H_CODEC_VERSION;

/// A chunk block: ready as gathered, or an atlas still to encode.
pub(super) enum PendingBlock {
    Ready(EncodedBlock),
    Atlas(PendingAtlas),
}

impl PendingBlock {
    /// A chunk's blocks sort by this, as the wire stores them.
    pub(super) fn order(&self) -> (u32, u32) {
        match self {
            Self::Ready(block) => (block.section_id, block.kind),
            Self::Atlas(atlas) => (atlas.section_id, BLOCK_KIND_ISOLATED_ATLAS),
        }
    }
}

/// What the index records of a chunk besides its stored bytes and their
/// decoded length: all known before any atlas encodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ChunkCounts {
    pub(super) requested_resident_bytes: u64,
    pub(super) stored_tile_count: u32,
    pub(super) dense_patch_count: u32,
    pub(super) affinity_patch_count: u32,
}

pub(super) struct GatheredChunk {
    pub(super) cluster_id: u32,
    /// In wire order.
    pub(super) blocks: Vec<PendingBlock>,
    pub(super) dense_nodes: Vec<DenseNode>,
    pub(super) sparse_rows: Vec<SparseRowHashes>,
    pub(super) counts: ChunkCounts,
}

/// A gathered chunk encoded: its wire bytes before storage, their decoded
/// length, and each dense node's tile hash for the shared-bytes check.
pub(super) struct EncodedWire {
    pub(super) wire: Vec<u8>,
    pub(super) decoded_bytes: u64,
    pub(super) node_hashes: Vec<(usize, blake3::Hash)>,
}

impl GatheredChunk {
    /// Every byte the encoded chunk and its stored frame read: the cluster id
    /// (the chunk header carries it), each block's identity and body or, for
    /// an atlas, its header and the RGBA16F tiles its encode reads, the
    /// encoder, wire-format and BC6H codec versions and the storage codec's
    /// identity.
    pub(super) fn digest(&self, codec: BlockCodec) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"postretro id-50 chunk\0");
        for version in [
            ENCODE_VERSION,
            CLUSTER_SH_PAYLOADS_VERSION,
            BC6H_CODEC_VERSION,
        ] {
            hasher.update(&version.to_le_bytes());
        }
        CodecIdentity::current(codec).fold_into(&mut hasher);
        hasher.update(&self.cluster_id.to_le_bytes());
        hasher.update(&(self.blocks.len() as u64).to_le_bytes());
        for block in &self.blocks {
            match block {
                PendingBlock::Ready(block) => {
                    hasher.update(&[0]);
                    for word in [block.section_id, block.kind, block.element_count] {
                        hasher.update(&word.to_le_bytes());
                    }
                    hasher.update(&(block.body.len() as u64).to_le_bytes());
                    hasher.update(&block.body);
                }
                PendingBlock::Atlas(atlas) => {
                    hasher.update(&[1]);
                    hasher.update(&atlas.section_id.to_le_bytes());
                    atlas.fold_into(&mut hasher);
                }
            }
        }
        *hasher.finalize().as_bytes()
    }

    /// Encode the atlases and lay out the wire.
    pub(super) fn encode(self) -> anyhow::Result<EncodedWire> {
        let blocks = self
            .blocks
            .into_iter()
            .map(|block| match block {
                PendingBlock::Ready(block) => Ok(block),
                PendingBlock::Atlas(atlas) => atlas.encode(),
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        let node_hashes = node_hashes(&self.dense_nodes, &blocks)?;
        let decoded_bytes = blocks.iter().try_fold(0u64, |total, block| {
            total
                .checked_add(u64::try_from(block.body.len())?)
                .ok_or_else(|| anyhow::anyhow!("id-50 decoded block byte count overflow"))
        })?;
        Ok(EncodedWire {
            wire: encode_chunk_wire(self.cluster_id, &blocks)?,
            decoded_bytes,
            node_hashes,
        })
    }
}
