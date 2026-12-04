// Entry identity beside the content key: the baseline a miss diffs against.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)
//
// A content key names exactly what an entry holds, so an exact match hits and
// a revert is free. An identity names what the entry is *for*: a stage-chosen
// stable id (a light's identity, a map's SH base) under one stage version and
// one tracer epoch. On a miss the stage asks for the nearest baseline with the
// same identity, diffs against it, and writes a new entry under its own content
// key; the baseline is never rewritten. The identity is a locality hint, never
// a correctness input: a diff against any baseline is exact, so the worst a
// shared identity costs is a wider re-trace.
//
// "Nearest" is the entry this identity was most recently written or hit under:
// a chained edit diffs against the build before it, and two worktrees building
// one map alternately each diff against the other's last build, so either
// re-traces at most the union of both edits.

use std::collections::HashMap;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::entry_file::{entry_file_raw_len, publish_file, read_entry_file};
use super::{CacheKey, HASH_BYTES, StageCache, hex_encode};

/// Directory of baseline index files, one per identity.
pub(super) const BASELINES_DIR: &str = "baselines";
/// One index record: the entry's stored digest, then when it was written or
/// hit, as nanoseconds since the Unix epoch, little endian. A trailing partial
/// record (a build killed mid-append) is ignored.
const INDEX_RECORD_BYTES: usize = HASH_BYTES + 8;
/// An index longer than this many records is rewritten on its next append,
/// keeping [`INDEX_KEEP`] distinct entries, newest first. Hits append, so an
/// identity hit every build would otherwise grow its index without bound.
const INDEX_COMPACT_AT: u64 = 64;
/// Distinct entries a compacted index keeps: the newest, and fallbacks for
/// when it is corrupt or evicted.
const INDEX_KEEP: usize = 16;

/// What an entry is for, beside what it holds: the stage, its version, the
/// tracer epoch its answers came from, and a stage-chosen stable id. A
/// stale stage version or another tracer epoch is another identity, so an
/// entry written under either never serves as a baseline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryIdentity {
    stage_id: &'static str,
    stage_version: u32,
    tracer_epoch: u32,
    stable_id: [u8; HASH_BYTES],
}

impl EntryIdentity {
    /// `stable_id` is whatever the stage identifies the entry by: a light's
    /// stable identity, or [`StageCache::map_identity`] for a map-scoped entry
    /// such as the SH base's ray records. Never a traversal-order index.
    pub fn new(
        stage_id: &'static str,
        stage_version: u32,
        tracer_epoch: u32,
        stable_id: &[u8],
    ) -> Self {
        Self {
            stage_id,
            stage_version,
            tracer_epoch,
            stable_id: *blake3::hash(stable_id).as_bytes(),
        }
    }

    /// The index file name under `epoch`.
    fn digest(&self, epoch: u32) -> [u8; HASH_BYTES] {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"postretro cache entry identity v1\0");
        hasher.update(self.stage_id.as_bytes());
        hasher.update(&[0]);
        hasher.update(&self.stage_version.to_le_bytes());
        hasher.update(&epoch.to_le_bytes());
        hasher.update(&self.stable_id);
        *hasher.finalize().as_bytes()
    }
}

/// A baseline a miss diffs against: the entry it was read from, and its
/// decoded value. Read-only: the stage writes its result as a new entry.
#[derive(Debug)]
pub struct Baseline<T> {
    /// The baseline entry's stored digest.
    pub digest: [u8; HASH_BYTES],
    pub value: T,
}

impl StageCache {
    /// [`Self::get`] for an entry filed under `identity`: a hit also makes
    /// this entry the identity's nearest baseline, so a later miss diffs
    /// against what this build used.
    pub fn get_identified(&self, key: &CacheKey, identity: &EntryIdentity) -> Option<Vec<u8>> {
        let payload = self.get(key)?;
        self.note_identity_use(key, identity);
        Some(payload)
    }

    /// [`Self::put`], filing the entry under `identity` as its nearest
    /// baseline. Written under its own full content key, patched or fresh.
    pub fn put_identified(&self, key: &CacheKey, identity: &EntryIdentity, bytes: &[u8]) {
        if self.put_reporting(key, bytes) {
            self.note_identity_use(key, identity);
        }
    }

    /// [`Self::put_streamed`], filing the entry under `identity`.
    pub fn put_streamed_identified(
        &self,
        key: &CacheKey,
        identity: &EntryIdentity,
        payload_len: u64,
        write_payload: impl FnOnce(&mut dyn Write) -> io::Result<()>,
    ) {
        if self.put_streamed_reporting(key, payload_len, write_payload) {
            self.note_identity_use(key, identity);
        }
    }

    /// [`Self::mark_used`] for an entry filed under `identity`, without
    /// reading it: when it exists, this build counts it used and it becomes
    /// the identity's nearest baseline, as a [`Self::get_identified`] hit
    /// would. Returns whether it exists with a current entry header; a
    /// missing file, or one of an older format or with a torn header, is
    /// left alone and reads absent, so a caller that writes on `false`
    /// replaces it.
    pub fn mark_used_identified(&self, key: &CacheKey, identity: &EntryIdentity) -> bool {
        let path = self.entry_path(key);
        if entry_file_raw_len(&path).is_none() {
            return false;
        }
        let Ok(metadata) = fs::metadata(&path) else {
            return false;
        };
        self.record_live_entry(key, metadata.len());
        self.note_identity_use(key, identity);
        true
    }

    /// Whether `key` names the entry stored under `digest` (a
    /// [`Baseline::digest`]): a stage that derives its key from its baseline
    /// can then serve the baseline it already decoded instead of reading the
    /// entry again.
    pub fn names_entry(&self, key: &CacheKey, digest: &[u8; HASH_BYTES]) -> bool {
        self.stored_digest(key) == *digest
    }

    /// Read an entry a baseline names, for a diff: validated like
    /// [`Self::get`], but never recorded as this build's use, so it ages out
    /// once nothing newer refers to it. A missing or corrupt entry is `None`.
    pub fn read_baseline_entry(&self, key: &CacheKey) -> Option<Vec<u8>> {
        read_entry_file(&self.entry_path(key))
    }

    /// The nearest baseline filed under `identity`: the entry most recently
    /// written or hit under it whose bytes validate and `decode` accepts.
    /// A missing, truncated or corrupt candidate is skipped for the next
    /// newest; `None` when none serves. The read is not recorded as this
    /// build's use: the baseline is an input to a diff, not part of the
    /// build's output, so it ages out once nothing newer refers to it.
    pub fn find_baseline<T>(
        &self,
        identity: &EntryIdentity,
        decode: impl FnMut(Vec<u8>) -> Option<T>,
    ) -> Option<Baseline<T>> {
        self.find_baseline_within(identity, u64::MAX, decode)
    }

    /// [`Self::find_baseline`] reading no candidate whose payload exceeds
    /// `max_payload` bytes: a stage that prices a baseline's read skips one
    /// past its price for the next newest, unread.
    pub fn find_baseline_within<T>(
        &self,
        identity: &EntryIdentity,
        max_payload: u64,
        mut decode: impl FnMut(Vec<u8>) -> Option<T>,
    ) -> Option<Baseline<T>> {
        let index = self.index_path(identity);
        for digest in newest_first(&read_index(&index)) {
            let path = self.dir.join(hex_encode(&digest));
            let too_large = entry_file_raw_len(&path).is_some_and(|raw| raw > max_payload);
            if too_large {
                log::info!(
                    "[cache] baseline {} for {} exceeds its priced {max_payload} bytes; trying an older one",
                    hex_encode(&digest),
                    identity.stage_id
                );
                continue;
            }
            let Some(payload) = read_entry_file(&path) else {
                continue;
            };
            if let Some(value) = decode(payload) {
                return Some(Baseline { digest, value });
            }
            log::warn!(
                "[cache] baseline {} for {} does not decode; trying an older one",
                hex_encode(&digest),
                identity.stage_id
            );
        }
        None
    }

    /// The identity's index file, under this cache's effective epoch.
    fn index_path(&self, identity: &EntryIdentity) -> PathBuf {
        #[cfg(test)]
        let epoch = self
            .test_seams
            .epoch_override
            .unwrap_or(identity.tracer_epoch);
        #[cfg(not(test))]
        let epoch = identity.tracer_epoch;
        self.dir
            .join(BASELINES_DIR)
            .join(hex_encode(&identity.digest(epoch)))
    }

    /// Append `key` to `identity`'s index, now. Best effort: a lost record
    /// costs a later miss its nearest baseline, never correctness.
    pub(super) fn note_identity_use(&self, key: &CacheKey, identity: &EntryIdentity) {
        let path = self.index_path(identity);
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos() as u64);
        let mut record = [0u8; INDEX_RECORD_BYTES];
        record[..HASH_BYTES].copy_from_slice(&self.stored_digest(key));
        record[HASH_BYTES..].copy_from_slice(&stamp.to_le_bytes());
        let appended = path
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| {
                // A torn tail from an interrupted append would shift every
                // later record off its 40-byte boundary.
                if let Ok(metadata) = fs::metadata(&path) {
                    let record_bytes = INDEX_RECORD_BYTES as u64;
                    let aligned = metadata.len() / record_bytes * record_bytes;
                    if aligned != metadata.len() {
                        fs::OpenOptions::new()
                            .write(true)
                            .open(&path)?
                            .set_len(aligned)?;
                    }
                }
                fs::OpenOptions::new().create(true).append(true).open(&path)
            })
            .and_then(|mut file| {
                file.write_all(&record)?;
                file.metadata()
            });
        match appended {
            Ok(metadata) if metadata.len() >= INDEX_COMPACT_AT * INDEX_RECORD_BYTES as u64 => {
                compact_index(&path, |_| true);
            }
            Ok(_) => {}
            Err(err) => log::info!(
                "[cache] cannot file a baseline in {} ({err}); a later miss of {} may diff against an older one",
                path.display(),
                identity.stage_id
            ),
        }
    }
}

/// Every record in an index; an unreadable or missing index has none.
fn read_index(path: &Path) -> Vec<([u8; HASH_BYTES], u64)> {
    let mut bytes = Vec::new();
    if fs::File::open(path)
        .and_then(|mut file| file.read_to_end(&mut bytes))
        .is_err()
    {
        return Vec::new();
    }
    bytes
        .as_chunks::<INDEX_RECORD_BYTES>()
        .0
        .iter()
        .map(|record| {
            (
                record[..HASH_BYTES].try_into().expect("digest width"),
                u64::from_le_bytes(record[HASH_BYTES..].try_into().expect("stamp width")),
            )
        })
        .collect()
}

/// Each distinct digest once, most recently used first; equal times order
/// by digest, so the choice never depends on file order.
fn newest_first(records: &[([u8; HASH_BYTES], u64)]) -> Vec<[u8; HASH_BYTES]> {
    let mut latest: HashMap<[u8; HASH_BYTES], u64> = HashMap::new();
    for &(digest, stamp) in records {
        let at = latest.entry(digest).or_insert(stamp);
        *at = (*at).max(stamp);
    }
    let mut ordered: Vec<_> = latest.into_iter().collect();
    ordered.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    ordered.into_iter().map(|(digest, _)| digest).collect()
}

/// Rewrite the index at `path` with at most [`INDEX_KEEP`] distinct entries
/// `keep` accepts, newest first, or delete it when none remain. A concurrent
/// append racing the rewrite is lost: a locality cost only.
pub(super) fn compact_index(path: &Path, keep: impl Fn(&[u8; HASH_BYTES]) -> bool) {
    let records = read_index(path);
    let mut latest: HashMap<[u8; HASH_BYTES], u64> = HashMap::new();
    for &(digest, stamp) in &records {
        let at = latest.entry(digest).or_insert(stamp);
        *at = (*at).max(stamp);
    }
    let mut kept: Vec<_> = newest_first(&records)
        .into_iter()
        .filter(|digest| keep(digest))
        .take(INDEX_KEEP)
        .map(|digest| (digest, latest[&digest]))
        .collect();
    if kept.is_empty() {
        let _ = fs::remove_file(path);
        return;
    }
    if kept.len() == records.len() {
        return;
    }
    // Oldest first, as appends leave it.
    kept.reverse();
    let mut bytes = Vec::with_capacity(kept.len() * INDEX_RECORD_BYTES);
    for (digest, stamp) in kept {
        bytes.extend_from_slice(&digest);
        bytes.extend_from_slice(&stamp.to_le_bytes());
    }
    publish_file(path, |tmp| fs::write(tmp, &bytes));
}

/// Compact every index in the cache to the entries that still exist: run by
/// the sweep after it evicts, so an index never outlives its entries.
pub(super) fn compact_all(cache_dir: &Path, exists: impl Fn(&[u8; HASH_BYTES]) -> bool) {
    let Ok(indexes) = fs::read_dir(cache_dir.join(BASELINES_DIR)) else {
        return;
    };
    for index in indexes.flatten() {
        let path = index.path();
        if path.extension().is_some_and(|ext| ext == "tmp") {
            continue;
        }
        compact_index(&path, &exists);
    }
}
