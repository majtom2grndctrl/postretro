// The entry that references ray-record chunks: written whole, chunks referenced by digest.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::super::entry_file::{publish_file, read_entry_file, write_entry_file};
use super::super::identity::{Baseline, EntryIdentity};
use super::super::{CacheKey, HASH_BYTES, StageCache, hex_encode};
use super::RAY_RECORDS_DIR;
use super::chunk::{ChunkRef, chunk_dir};

/// Manifest format marker; a new layout takes a new marker.
const MANIFEST_MAGIC: &[u8; 8] = b"PRRMAN01";
/// One chunk reference: digest, raw bytes, stored bytes.
const REF_BYTES: usize = HASH_BYTES + 16;

/// Where the sweep's copy of each manifest's chunk references lives.
pub(in super::super) fn refs_dir(cache_dir: &Path) -> PathBuf {
    cache_dir.join(RAY_RECORDS_DIR).join("refs")
}

/// An entry that holds ray records by reference: the chunks, in the stage's
/// order, and the stage's own body (what it needs to diff against the next
/// build, such as the geometry the records were traced against). A patched
/// manifest references each unchanged chunk by its own digest and rewrites
/// none of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RayRecordManifest {
    pub chunks: Vec<ChunkRef>,
    pub body: Vec<u8>,
}

impl RayRecordManifest {
    /// The payload a manifest of `chunks` references and `body_bytes` of
    /// body stores: what a stage prices a baseline's read at.
    pub fn payload_bytes(chunks: u64, body_bytes: u64) -> Option<u64> {
        (MANIFEST_MAGIC.len() as u64 + 16)
            .checked_add(chunks.checked_mul(REF_BYTES as u64)?)?
            .checked_add(body_bytes)
    }

    fn encode(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(
            MANIFEST_MAGIC.len() + 16 + self.chunks.len() * REF_BYTES + self.body.len(),
        );
        bytes.extend_from_slice(MANIFEST_MAGIC);
        bytes.extend_from_slice(&(self.chunks.len() as u64).to_le_bytes());
        bytes.extend_from_slice(&encode_refs(&self.chunks));
        bytes.extend_from_slice(&(self.body.len() as u64).to_le_bytes());
        bytes.extend_from_slice(&self.body);
        bytes
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        let rest = bytes.strip_prefix(MANIFEST_MAGIC)?;
        let (count, rest) = rest.split_first_chunk::<8>()?;
        let ref_bytes = usize::try_from(u64::from_le_bytes(*count))
            .ok()?
            .checked_mul(REF_BYTES)?;
        let (refs, rest) = rest.split_at_checked(ref_bytes)?;
        let (body_len, body) = rest.split_first_chunk::<8>()?;
        if body.len() as u64 != u64::from_le_bytes(*body_len) {
            return None;
        }
        Some(Self {
            chunks: decode_refs(refs)?,
            body: body.to_vec(),
        })
    }
}

fn encode_refs(chunks: &[ChunkRef]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(chunks.len() * REF_BYTES);
    for chunk in chunks {
        bytes.extend_from_slice(&chunk.digest);
        bytes.extend_from_slice(&chunk.raw_bytes.to_le_bytes());
        bytes.extend_from_slice(&chunk.stored_bytes.to_le_bytes());
    }
    bytes
}

fn decode_refs(bytes: &[u8]) -> Option<Vec<ChunkRef>> {
    let (refs, rest) = bytes.as_chunks::<REF_BYTES>();
    if !rest.is_empty() {
        return None;
    }
    Some(
        refs.iter()
            .map(|r| ChunkRef {
                digest: r[..HASH_BYTES].try_into().expect("digest"),
                raw_bytes: u64::from_le_bytes(
                    r[HASH_BYTES..HASH_BYTES + 8].try_into().expect("u64"),
                ),
                stored_bytes: u64::from_le_bytes(r[HASH_BYTES + 8..].try_into().expect("u64")),
            })
            .collect(),
    )
}

/// The chunks the manifest stored under `manifest` references: its sidecar,
/// or, when that is missing or torn, the manifest itself. `None` when
/// neither reads: a manifest that does not read is a miss, so its chunks
/// serve no one.
pub(in super::super) fn read_refs(
    cache_dir: &Path,
    manifest: &[u8; HASH_BYTES],
) -> Option<Vec<ChunkRef>> {
    let name = hex_encode(manifest);
    read_entry_file(&refs_dir(cache_dir).join(&name))
        .and_then(|bytes| decode_refs(&bytes))
        .or_else(|| {
            read_entry_file(&cache_dir.join(&name))
                .and_then(|bytes| RayRecordManifest::decode(&bytes))
                .map(|manifest| manifest.chunks)
        })
}

impl StageCache {
    /// Write a manifest under its full content key, filed under `identity` as
    /// its nearest baseline. Every chunk it references takes this write as
    /// its last reference, so the sweep ages it from now.
    ///
    /// The sweep's sidecar is written first: a build killed between the two
    /// leaves a sidecar naming no manifest, which spares nothing, never a
    /// spared manifest whose chunks the sweep would take for orphans.
    pub fn put_manifest(
        &self,
        key: &CacheKey,
        identity: &EntryIdentity,
        manifest: &RayRecordManifest,
    ) {
        let stored = self.stored_digest(key);
        self.write_refs(&stored, &manifest.chunks);
        if !self.put_reporting(key, &manifest.encode()) {
            return;
        }
        self.note_identity_use(key, identity);
        self.refresh_chunk_ages(&manifest.chunks);
        self.ray_records.reference(&manifest.chunks, true);
    }

    /// Read the manifest under `key`, filed under `identity`. A hit is this
    /// build's use, like [`Self::get_identified`], and a read of every chunk
    /// it references: the sweep ages each from now.
    pub fn get_manifest(
        &self,
        key: &CacheKey,
        identity: &EntryIdentity,
    ) -> Option<RayRecordManifest> {
        let manifest = RayRecordManifest::decode(&self.get_identified(key, identity)?)?;
        self.restore_refs(&self.stored_digest(key), &manifest.chunks);
        self.refresh_chunk_ages(&manifest.chunks);
        self.ray_records.reference(&manifest.chunks, false);
        Some(manifest)
    }

    /// The nearest manifest filed under `identity` to diff against.
    pub fn find_baseline_manifest(
        &self,
        identity: &EntryIdentity,
    ) -> Option<Baseline<RayRecordManifest>> {
        self.find_baseline_manifest_within(identity, u64::MAX)
    }

    /// [`Self::find_baseline_manifest`] reading no manifest whose payload
    /// exceeds `max_payload` bytes, as a stage that priced its baseline's
    /// read asks. A baseline whose sidecar is gone gets it back.
    pub fn find_baseline_manifest_within(
        &self,
        identity: &EntryIdentity,
        max_payload: u64,
    ) -> Option<Baseline<RayRecordManifest>> {
        let baseline = self.find_baseline_within(identity, max_payload, |bytes| {
            RayRecordManifest::decode(&bytes)
        })?;
        self.restore_refs(&baseline.digest, &baseline.value.chunks);
        Some(baseline)
    }

    /// Count the manifest under `key` as this build's use without reading
    /// it, as a stage does when a memo downstream of the records hits: its
    /// chunks stay the map's newest references, each aged from now, and it
    /// stays `identity`'s nearest baseline. `false` when it is gone.
    pub fn mark_manifest_used(&self, key: &CacheKey, identity: &EntryIdentity) -> bool {
        let stored = self.stored_digest(key);
        let Some(chunks) = read_refs(&self.dir, &stored) else {
            return false;
        };
        self.restore_refs(&stored, &chunks);
        self.mark_used(key);
        self.note_identity_use(key, identity);
        self.refresh_chunk_ages(&chunks);
        self.ray_records.reference(&chunks, false);
        true
    }

    /// Write the sidecar of the manifest stored under `manifest` when it is
    /// missing: the sweep counts a spared manifest's chunks as referenced
    /// only through its sidecar. A torn one still reads, through the
    /// manifest ([`read_refs`]).
    fn restore_refs(&self, manifest: &[u8; HASH_BYTES], chunks: &[ChunkRef]) {
        if !refs_dir(&self.dir).join(hex_encode(manifest)).is_file() {
            self.write_refs(manifest, chunks);
        }
    }

    /// The sweep's copy of a manifest's references. Best effort: a manifest
    /// left without one gets it back on its next read or mark
    /// ([`Self::restore_refs`]).
    fn write_refs(&self, manifest: &[u8; HASH_BYTES], chunks: &[ChunkRef]) {
        let dir = refs_dir(&self.dir);
        if fs::create_dir_all(&dir).is_err() {
            return;
        }
        let bytes = encode_refs(chunks);
        publish_file(&dir.join(hex_encode(manifest)), |tmp| {
            write_entry_file(tmp, &bytes).map(drop)
        });
    }

    /// Age every referenced chunk from now: a build wrote or read a manifest
    /// that references it. A chunk already gone stays gone: a read of it
    /// misses and re-traces its rays.
    fn refresh_chunk_ages(&self, chunks: &[ChunkRef]) {
        let dir = chunk_dir(&self.dir);
        let now = SystemTime::now();
        let gone = chunks
            .iter()
            .filter(|chunk| {
                // Opened for writing: Windows refuses to set a file time
                // through a read-only handle.
                fs::OpenOptions::new()
                    .write(true)
                    .open(dir.join(hex_encode(&chunk.digest)))
                    .and_then(|file| file.set_modified(now))
                    .is_err()
            })
            .count();
        if gone > 0 {
            log::info!(
                "[cache] {gone} of {} referenced ray-record chunks are gone; their rays re-trace when read",
                chunks.len()
            );
        }
    }
}
