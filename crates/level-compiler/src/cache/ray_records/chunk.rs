// One ray-record chunk: its format, its digest name, and one-at-a-time reads and writes.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::Arc;
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};

use postretro_level_format::coded_plane::{BlockCodec, decode_plane_from, encode_plane};

use super::super::entry_file::{EntryCodec, publish_file, read_entry_file, write_entry_file_as};
use super::super::{HASH_BYTES, HEADER_BYTES, StageCache, hex_encode};
use super::RAY_RECORDS_DIR;

/// Raw chunk format marker; a new layout takes a new marker.
const CHUNK_MAGIC: &[u8; 8] = b"PRRCHK01";
/// Raw header: marker, baseline geometry digest, key width, rays per sample,
/// sample count.
const RAW_HEADER_BYTES: usize = CHUNK_MAGIC.len() + HASH_BYTES + 3 * 4;
/// Stored payload: the raw length (`u64` little endian), then one zstd frame.
const RAW_LEN_BYTES: usize = 8;

/// Where chunks live under the cache directory.
pub(in super::super) fn chunk_dir(cache_dir: &Path) -> PathBuf {
    cache_dir.join(RAY_RECORDS_DIR).join("chunks")
}

/// The ray records of a run of samples, traced against one geometry.
///
/// Each sample carries its stable key (`key_width` bytes, the stage's own
/// encoding of a patch or probe identity) and exactly `rays_per_sample`
/// records, one per fixed ray in the cold bake's order: a 32-bit hit-triangle
/// identity, or the stage's miss value. Nothing else: no sample or patch
/// index, no hit-sample list, no light value (IP guard, module header).
pub struct RayRecordChunk {
    /// The geometry its records answer for at write time: the digest of the
    /// geometry they were last traced or re-evaluated against.
    pub baseline_geometry: [u8; HASH_BYTES],
    key_width: u32,
    rays_per_sample: u32,
    keys: Vec<u8>,
    records: Vec<u32>,
    #[cfg(test)]
    _resident: Option<ResidentChunk>,
}

impl PartialEq for RayRecordChunk {
    fn eq(&self, other: &Self) -> bool {
        self.baseline_geometry == other.baseline_geometry
            && self.key_width == other.key_width
            && self.rays_per_sample == other.rays_per_sample
            && self.keys == other.keys
            && self.records == other.records
    }
}

impl std::fmt::Debug for RayRecordChunk {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RayRecordChunk")
            .field("baseline_geometry", &hex_encode(&self.baseline_geometry))
            .field("samples", &self.sample_count())
            .field("rays_per_sample", &self.rays_per_sample)
            .finish()
    }
}

impl RayRecordChunk {
    pub fn new(baseline_geometry: [u8; HASH_BYTES], key_width: u32, rays_per_sample: u32) -> Self {
        Self {
            baseline_geometry,
            key_width,
            rays_per_sample,
            keys: Vec::new(),
            records: Vec::new(),
            #[cfg(test)]
            _resident: None,
        }
    }

    /// Append one sample: its key and one record per fixed ray, in ray order.
    ///
    /// # Panics
    /// When `key` or `records` is not exactly the chunk's width: a caller
    /// bug, never data.
    pub fn push_sample(&mut self, key: &[u8], records: &[u32]) {
        assert_eq!(key.len(), self.key_width as usize, "sample key width");
        assert_eq!(
            records.len(),
            self.rays_per_sample as usize,
            "one record per fixed ray"
        );
        self.keys.extend_from_slice(key);
        self.records.extend_from_slice(records);
    }

    pub fn sample_count(&self) -> usize {
        self.keys
            .len()
            .checked_div(self.key_width as usize)
            .unwrap_or(self.records.len() / self.rays_per_sample.max(1) as usize)
    }

    pub fn rays_per_sample(&self) -> u32 {
        self.rays_per_sample
    }

    pub fn key_width(&self) -> u32 {
        self.key_width
    }

    pub fn ray_count(&self) -> u64 {
        self.records.len() as u64
    }

    /// Sample `index`'s key and records.
    pub fn sample(&self, index: usize) -> (&[u8], &[u32]) {
        let key_width = self.key_width as usize;
        let rays = self.rays_per_sample as usize;
        (
            &self.keys[index * key_width..(index + 1) * key_width],
            &self.records[index * rays..(index + 1) * rays],
        )
    }

    pub fn samples(&self) -> impl Iterator<Item = (&[u8], &[u32])> {
        (0..self.sample_count()).map(|index| self.sample(index))
    }

    /// The raw encoding's length: what the footprint prices before
    /// compression, plus the header and keys.
    pub fn raw_bytes(&self) -> u64 {
        (RAW_HEADER_BYTES + self.keys.len() + self.records.len() * 4) as u64
    }

    /// The most a read or write of one chunk of this shape holds at once:
    /// the stored entry, the raw encoding decoded from it, and the decoded
    /// keys and records. What a worker streaming records keeps resident.
    pub fn resident_bytes_bound(samples: u64, key_width: u32, rays_per_sample: u32) -> u64 {
        let keys = samples.saturating_mul(u64::from(key_width));
        let records = samples
            .saturating_mul(u64::from(rays_per_sample))
            .saturating_mul(4);
        let raw = (RAW_HEADER_BYTES as u64)
            .saturating_add(keys)
            .saturating_add(records);
        let stored = ((HEADER_BYTES + RAW_LEN_BYTES + ZSTD_FRAME_OVERHEAD) as u64)
            .saturating_add(zstd_bound(raw));
        stored
            .saturating_add(raw)
            .saturating_add(keys)
            .saturating_add(records)
    }

    fn encode(&self) -> Vec<u8> {
        let mut raw = Vec::with_capacity(self.raw_bytes() as usize);
        raw.extend_from_slice(CHUNK_MAGIC);
        raw.extend_from_slice(&self.baseline_geometry);
        raw.extend_from_slice(&self.key_width.to_le_bytes());
        raw.extend_from_slice(&self.rays_per_sample.to_le_bytes());
        raw.extend_from_slice(&(self.sample_count() as u32).to_le_bytes());
        raw.extend_from_slice(&self.keys);
        for record in &self.records {
            raw.extend_from_slice(&record.to_le_bytes());
        }
        raw
    }

    fn decode(raw: &[u8]) -> Option<Self> {
        let header = raw.get(..RAW_HEADER_BYTES)?;
        if &header[..CHUNK_MAGIC.len()] != CHUNK_MAGIC {
            return None;
        }
        let word = |at: usize| u32::from_le_bytes(header[at..at + 4].try_into().expect("u32"));
        let at = CHUNK_MAGIC.len();
        let baseline_geometry: [u8; HASH_BYTES] =
            header[at..at + HASH_BYTES].try_into().expect("digest");
        let at = at + HASH_BYTES;
        let (key_width, rays_per_sample, samples) = (word(at), word(at + 4), word(at + 8));
        let key_bytes = (samples as usize).checked_mul(key_width as usize)?;
        let record_count = (samples as usize).checked_mul(rays_per_sample as usize)?;
        let body = &raw[RAW_HEADER_BYTES..];
        if body.len() != key_bytes.checked_add(record_count.checked_mul(4)?)? {
            return None;
        }
        let (keys, records) = body.split_at(key_bytes);
        Some(Self {
            baseline_geometry,
            key_width,
            rays_per_sample,
            keys: keys.to_vec(),
            records: records
                .as_chunks::<4>()
                .0
                .iter()
                .map(|&word| u32::from_le_bytes(word))
                .collect(),
            #[cfg(test)]
            _resident: None,
        })
    }
}

/// A zstd frame's header and content checksum, beyond its blocks.
const ZSTD_FRAME_OVERHEAD: usize = 18 + 4;

/// zstd's documented worst-case block bytes (`ZSTD_COMPRESSBOUND`) for `raw`
/// input bytes.
fn zstd_bound(raw: u64) -> u64 {
    raw.saturating_add(raw >> 8)
        .saturating_add(if raw < 128 << 10 {
            ((128 << 10) - raw) >> 11
        } else {
            0
        })
}

/// A manifest's reference to one chunk: its digest, which names its file,
/// and its raw and stored sizes for the footprint.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ChunkRef {
    /// blake3 of the chunk's raw encoding.
    pub digest: [u8; HASH_BYTES],
    pub raw_bytes: u64,
    /// The chunk file's size on disk.
    pub stored_bytes: u64,
}

/// What a chunk read found. Anything but `Served` is a miss: the chunk's rays
/// re-trace.
#[derive(Debug)]
pub enum ChunkRead {
    Served(RayRecordChunk),
    /// No chunk file under the digest, and no sweep reported evicting it.
    Missing,
    /// A sweep evicted it while this map's newest build referenced it.
    Evicted,
    /// The file is whole, but its contents' digest disagrees with the
    /// reference.
    Mismatch,
    /// Truncated, torn, or not a chunk.
    Corrupt,
}

impl ChunkRead {
    pub fn served(self) -> Option<RayRecordChunk> {
        match self {
            Self::Served(chunk) => Some(chunk),
            _ => None,
        }
    }
}

impl StageCache {
    /// Write one chunk under the digest of its raw encoding and return the
    /// reference a manifest stores. Writes only this chunk: a warm build
    /// carries every unchanged chunk forward by reference instead. `None` when
    /// the write fails; the caller then records nothing for those rays, and
    /// a later build re-traces them.
    pub fn write_chunk(&self, chunk: &RayRecordChunk) -> Option<ChunkRef> {
        let raw = chunk.encode();
        let digest = *blake3::hash(&raw).as_bytes();
        let mut payload = Vec::with_capacity(RAW_LEN_BYTES + raw.len() / 2);
        payload.extend_from_slice(&(raw.len() as u64).to_le_bytes());
        payload.extend_from_slice(&encode_plane(BlockCodec::Zstd, &raw));
        let dir = chunk_dir(&self.dir);
        if let Err(err) = fs::create_dir_all(&dir) {
            log::warn!("[cache] cannot create {} ({err})", dir.display());
            return None;
        }
        let path = dir.join(hex_encode(&digest));
        // Already zstd-coded per chunk: stored raw, never coded twice.
        if !publish_file(&path, |tmp| {
            write_entry_file_as(tmp, EntryCodec::Raw, &payload).map(drop)
        }) {
            return None;
        }
        #[cfg(test)]
        self.test_seams
            .chunk_writes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(digest);
        Some(ChunkRef {
            digest,
            raw_bytes: raw.len() as u64,
            stored_bytes: (HEADER_BYTES + payload.len()) as u64,
        })
    }

    /// Read the one chunk `chunk` references, decoded, or why it misses. A
    /// chunk carried forward from an older baseline serves when its digest
    /// matches. Holds one chunk's stored and raw bytes at a time.
    pub fn read_chunk(&self, chunk: &ChunkRef) -> ChunkRead {
        #[cfg(test)]
        if let Some(hook) = &self.test_seams.before_chunk_read {
            hook(chunk);
        }
        let path = chunk_dir(&self.dir).join(hex_encode(&chunk.digest));
        let Some(payload) = read_entry_file(&path) else {
            // Gone (a sweep may have taken it since the baseline was read),
            // or present and torn.
            return match fs::metadata(&path) {
                Err(err) if err.kind() == io::ErrorKind::NotFound => {
                    if self.ray_records.was_evicted(&chunk.digest) {
                        ChunkRead::Evicted
                    } else {
                        ChunkRead::Missing
                    }
                }
                _ => ChunkRead::Corrupt,
            };
        };
        let Some((raw_len, frame)) = payload.split_first_chunk::<RAW_LEN_BYTES>() else {
            return ChunkRead::Corrupt;
        };
        // A stored length other than the reference's is another chunk under
        // this name; checking it first also bounds what the decode allocates.
        let raw_len = u64::from_le_bytes(*raw_len);
        if raw_len != chunk.raw_bytes {
            return ChunkRead::Mismatch;
        }
        let Ok(raw_len) = usize::try_from(raw_len) else {
            return ChunkRead::Corrupt;
        };
        let Ok(raw) = decode_plane_from(BlockCodec::Zstd, frame, raw_len) else {
            return ChunkRead::Corrupt;
        };
        drop(payload);
        if blake3::hash(&raw).as_bytes() != &chunk.digest {
            return ChunkRead::Mismatch;
        }
        match RayRecordChunk::decode(&raw) {
            Some(decoded) => {
                #[cfg(test)]
                let decoded = RayRecordChunk {
                    _resident: Some(ResidentChunk::enter(&self.test_seams.chunk_residency)),
                    ..decoded
                };
                ChunkRead::Served(decoded)
            }
            None => ChunkRead::Corrupt,
        }
    }

    /// Test only: every chunk this cache handle wrote, in order.
    #[cfg(test)]
    #[allow(dead_code)] // Consumed by binary-only cache tests, not the library test target.
    pub(crate) fn test_chunk_writes(&self) -> Vec<[u8; HASH_BYTES]> {
        self.test_seams
            .chunk_writes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// Test only: the most chunks this cache handle's reads held decoded at
    /// once.
    #[cfg(test)]
    #[allow(dead_code)] // Consumed by binary-only cache tests, not the library test target.
    pub(crate) fn test_peak_resident_chunks(&self) -> usize {
        self.test_seams.chunk_residency.peak.load(Ordering::Acquire)
    }
}

/// Chunks read and not yet dropped, and the most ever at once (test only).
#[cfg(test)]
#[derive(Default)]
pub(in super::super) struct ChunkResidency {
    live: AtomicUsize,
    peak: AtomicUsize,
}

/// Counts one served chunk as resident until it drops (test only).
#[cfg(test)]
struct ResidentChunk(Arc<ChunkResidency>);

#[cfg(test)]
impl ResidentChunk {
    fn enter(residency: &Arc<ChunkResidency>) -> Self {
        let live = residency.live.fetch_add(1, Ordering::AcqRel) + 1;
        residency.peak.fetch_max(live, Ordering::AcqRel);
        Self(Arc::clone(residency))
    }
}

#[cfg(test)]
impl Drop for ResidentChunk {
    fn drop(&mut self) {
        self.0.live.fetch_sub(1, Ordering::AcqRel);
    }
}
