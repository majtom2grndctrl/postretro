//! The id-50 chunk memo: one cluster's stored chunk, keyed on the content
//! its encode reads, so an unchanged cluster encodes nothing.
//! See: context/lib/build_pipeline.md §Build Cache

use crate::cache::{CacheKey, StageCache};

/// Stage id of one cluster's chunk memo.
pub(super) const CHUNK_STAGE: &str = "cluster_sh_payload_chunk";

/// Bump when the entry's layout changes. The key folds
/// [`super::ENCODE_VERSION`], which covers the encode itself.
///
/// v1: stored chunk, decoded length, dense-node tile hashes.
pub(super) const CHUNK_VERSION: u32 = 1;

const MAGIC: &[u8; 4] = b"C50M";

/// What a hit serves: the chunk as stored, its decoded length, and each
/// dense node's tile hash as its encode found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct StoredChunk {
    pub(super) stored: Vec<u8>,
    pub(super) decoded_bytes: u64,
    pub(super) node_hashes: Vec<(usize, blake3::Hash)>,
}

pub(super) fn chunk_key(digest: &[u8; 32]) -> CacheKey {
    CacheKey::new(CHUNK_STAGE, CHUNK_VERSION, digest)
}

/// The entry under `key`, or `None` on a miss or an entry that does not
/// parse (warned, then re-encoded).
pub(super) fn serve(cache: &StageCache, key: &CacheKey) -> Option<StoredChunk> {
    let bytes = cache.get(key)?;
    decode(&bytes)
        .map_err(|error| log::warn!("[cache] corrupt {CHUNK_STAGE} entry, re-encoding: {error}"))
        .ok()
}

pub(super) fn store(cache: &StageCache, key: &CacheKey, chunk: &StoredChunk) {
    let mut out =
        Vec::with_capacity(4 + 8 + chunk.stored.len() + 12 + chunk.node_hashes.len() * 40);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(chunk.stored.len() as u64).to_le_bytes());
    out.extend_from_slice(&chunk.stored);
    out.extend_from_slice(&chunk.decoded_bytes.to_le_bytes());
    out.extend_from_slice(&(chunk.node_hashes.len() as u32).to_le_bytes());
    for (node, hash) in &chunk.node_hashes {
        out.extend_from_slice(&(*node as u64).to_le_bytes());
        out.extend_from_slice(hash.as_bytes());
    }
    cache.put(key, &out);
}

fn decode(bytes: &[u8]) -> anyhow::Result<StoredChunk> {
    let mut at = 0usize;
    let mut take = |len: usize| -> anyhow::Result<&[u8]> {
        let end = at
            .checked_add(len)
            .filter(|&end| end <= bytes.len())
            .ok_or_else(|| anyhow::anyhow!("truncated entry"))?;
        let out = &bytes[at..end];
        at = end;
        Ok(out)
    };
    anyhow::ensure!(take(4)? == MAGIC, "not a chunk entry");
    let u64_of = |slice: &[u8]| u64::from_le_bytes(slice.try_into().expect("eight bytes"));
    let stored_len = usize::try_from(u64_of(take(8)?))?;
    let stored = take(stored_len)?.to_vec();
    let decoded_bytes = u64_of(take(8)?);
    let count = u32::from_le_bytes(take(4)?.try_into().expect("four bytes"));
    let mut node_hashes = Vec::new();
    for _ in 0..count {
        let node = usize::try_from(u64_of(take(8)?))?;
        let hash = blake3::Hash::from_bytes(take(32)?.try_into().expect("32 bytes"));
        node_hashes.push((node, hash));
    }
    anyhow::ensure!(at == bytes.len(), "trailing bytes");
    Ok(StoredChunk {
        stored,
        decoded_bytes,
        node_hashes,
    })
}
