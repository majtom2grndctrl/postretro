// Disk-backed content-hash cache for expensive compile stages.
// See: context/lib/build_pipeline.md

use std::collections::BTreeMap;
#[cfg(test)]
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

mod entry;
mod entry_file;
mod identity;
// The library target, which runs no probe stage, reads none of it.
#[cfg_attr(not(test), allow(dead_code))]
mod probe_parts;
mod prune;
mod ray_records;
mod records;
mod use_set;

use entry_file::HEADER_BYTES;
#[cfg(test)]
#[allow(unused_imports)] // Consumed by binary-only tests, not the library test target.
pub(crate) use entry_file::decode_entry_file_for_test;
pub use identity::{Baseline, EntryIdentity};
#[allow(unused_imports)] // The library target runs no probe stage.
pub(crate) use probe_parts::{DEFAULT_PROBE_MAX_BYTES, ProbePart, ProbePartTally};
pub use ray_records::{
    ChunkRead, ChunkRef, RAY_RECORD_BYTES, RayEvictionCost, RayRecordCeiling, RayRecordChunk,
    RayRecordFootprint, RayRecordManifest, RayRecordPrice, RayRecordVerdict,
};
use records::{Journal, SparedSet};

/// Default size budget for the on-disk stage cache, in bytes (4 GiB). The
/// start-of-build prune spares every live map's use record (the entries its
/// last successful build read or wrote, plus every entry later builds of it
/// read or wrote) and evicts everything else, oldest first, down to this
/// budget unless `--cache-max-size` overrides it. Content addressing never
/// reclaims orphaned generations on its own, so this bound is what stops the
/// cache from growing without limit; the cache can still exceed it by the
/// spared set.
///
/// Sized to hold, with 25% headroom, the on-disk spared sets of every regular
/// `content/dev` map plus stress-warren-crates, and stress-warren-crates' SH
/// ray records priced at 4 B per ray: 1.32 + 0.51 + 0.92 = 2.75 GiB, measured
/// with coded entries when the budget was set.
pub const DEFAULT_MAX_BYTES: u64 = 4 * 1024 * 1024 * 1024;

/// blake3 digest length.
const HASH_BYTES: usize = 32;
/// Age past which the prune deletes a `*.tmp` stage file. A live build's
/// in-flight stage is seconds old (or minutes for a very large streamed
/// entry), so a day-old stage can only be debris from a killed build; younger
/// ones are left alone and merely counted toward the directory total.
const STALE_STAGE_AGE: Duration = Duration::from_secs(24 * 60 * 60);
/// Process-wide counter that makes each writer's stage file name unique, so
/// two writers of the same key never share a temp file.
static STAGE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Identifier for a single cache entry. Hashes `(stage_id, stage_version,
/// input_hash)` so unrelated stages and incompatible bakers never collide on
/// the same filename.
pub struct CacheKey {
    digest: [u8; HASH_BYTES],
    stage: [u8; HASH_BYTES],
    #[cfg(test)]
    stage_id: String,
}

impl CacheKey {
    /// Build a key from a stage identifier, the baker version, and the
    /// caller-computed input hash. The input hash is whatever fingerprint the
    /// stage chose for its inputs; this builder just folds it into the final
    /// filename digest.
    pub fn new(stage_id: &str, stage_version: u32, input_hash: &[u8]) -> Self {
        let mut hasher = blake3::Hasher::new();
        hasher.update(stage_id.as_bytes());
        hasher.update(&stage_version.to_le_bytes());
        hasher.update(input_hash);
        let digest = hasher.finalize();
        Self {
            digest: *digest.as_bytes(),
            stage: *blake3::hash(stage_id.as_bytes()).as_bytes(),
            #[cfg(test)]
            stage_id: stage_id.to_owned(),
        }
    }

    /// The key's blake3 digest: what a memo over other entries folds to
    /// name each one it summarizes.
    #[allow(dead_code)] // Read by the binary's direct SH section memo, not the library.
    pub(crate) fn digest_bytes(&self) -> &[u8; HASH_BYTES] {
        &self.digest
    }

    /// Hex-encoded blake3 digest, used as the on-disk filename.
    pub fn as_filename(&self) -> String {
        hex_encode(&self.digest)
    }
}

/// Directory-backed cache. `put` writes atomically; `get` validates the
/// format marker, length prefix, and blake3 digest before returning the payload.
#[derive(Clone)]
pub struct StageCache {
    dir: Arc<PathBuf>,
    // Independent tables keep a later stage's growth from rehashing an
    // earlier stage's resident baseline. The outer tree never rehashes.
    live_entries: Arc<Mutex<BTreeMap<[u8; HASH_BYTES], SparedSet>>>,
    live_set_reported: Arc<AtomicBool>,
    /// This build's use journal, when the cache was opened for a map.
    journal: Option<Arc<Journal>>,
    /// The map's path-independent identity ([`Self::map_identity`]); empty
    /// when the cache was not opened for a map.
    map_identity: Arc<[u8]>,
    /// This build's ray-record account: chunks referenced, the footprint
    /// check, eviction cost, and the map's eviction log.
    ray_records: Arc<ray_records::BuildState>,
    /// When [`Self::open_for_build`] began and ended: the build-start prune
    /// and the journal's start, which the Build Summary rows.
    opened: Option<(Instant, Instant)>,
    /// This build's reflection-probe part reads and writes, by part.
    #[cfg_attr(not(test), allow(dead_code))] // Read by the binary's probe stage.
    probe_parts: Arc<probe_parts::Tally>,
    #[cfg(test)]
    test_accesses: Arc<Mutex<HashMap<String, CacheTestAccess>>>,
    #[cfg(test)]
    test_seams: TestSeams,
}

/// Runs before a chunk read (test only).
#[cfg(test)]
type ChunkReadHook = Arc<dyn Fn(&ChunkRef) + Send + Sync>;

/// Runs after an entry is published, with its stage id (test only).
#[cfg(test)]
type EntryWriteHook = Arc<dyn Fn(&str) + Send + Sync>;

/// Test-only seams the cache contract's proofs drive.
#[cfg(test)]
#[derive(Clone, Default)]
struct TestSeams {
    /// Simulates a tracer-epoch (or stage-version) bump across every cached
    /// stage: every entry path, and every identity's epoch, take this value.
    epoch_override: Option<u32>,
    /// Replaces `--cache-max-size` in the ray-record ceiling alone, so a
    /// test can price a map past its ceiling without shrinking the sweep.
    ray_record_budget: Option<u64>,
    /// Runs before each chunk read: lets a test remove the chunk mid-bake,
    /// as another build's sweep would.
    before_chunk_read: Option<ChunkReadHook>,
    /// Replaces the dense-change threshold every warm diff reads, so a
    /// test can force each changed reach to bake whole (0) or diff (1).
    dense_change: Option<f64>,
    /// Chunks this cache published, in write order.
    chunk_writes: Arc<Mutex<Vec<[u8; HASH_BYTES]>>>,
    /// Runs after each entry is published: lets a test stop a build right
    /// after a given stage files an entry.
    after_entry_write: Option<EntryWriteHook>,
    /// Entries this cache published, as (stage id, file name), in write
    /// order.
    entry_writes: Arc<Mutex<Vec<(String, String)>>>,
    /// Chunks read and not yet dropped, and the most ever at once.
    chunk_residency: Arc<ray_records::ChunkResidency>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheLiveSet {
    pub entry_count: usize,
    pub total_bytes: u64,
}

#[cfg(test)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct CacheTestAccess {
    pub read_attempts: usize,
    pub read_hits: usize,
    pub writes: usize,
    pub streamed_writes: usize,
    pub max_streamed_write_bytes: usize,
}

impl StageCache {
    /// Open (or create) a cache directory. Any I/O error from `create_dir_all`
    /// surfaces — the caller decides whether to disable caching for the run.
    pub fn new(path: impl AsRef<Path>) -> io::Result<Self> {
        let dir = path.as_ref().to_path_buf();
        fs::create_dir_all(&dir)?;
        Ok(Self {
            dir: Arc::new(dir),
            live_entries: Arc::new(Mutex::new(BTreeMap::new())),
            live_set_reported: Arc::new(AtomicBool::new(false)),
            journal: None,
            map_identity: Arc::from(&[][..]),
            ray_records: Arc::new(ray_records::BuildState::default()),
            opened: None,
            probe_parts: Arc::new(probe_parts::Tally::default()),
            #[cfg(test)]
            test_accesses: Arc::new(Mutex::new(HashMap::new())),
            #[cfg(test)]
            test_seams: TestSeams::default(),
        })
    }

    /// Open the cache for one build of the map at `input`: prune to
    /// `max_bytes` while sparing every live map's use record, then start this
    /// build's journal. The prune reads the records before this build records
    /// anything, so it spares the map's last success and any stopped build
    /// since.
    pub fn open_for_build(
        path: impl AsRef<Path>,
        input: &Path,
        max_bytes: u64,
    ) -> io::Result<Self> {
        let started = Instant::now();
        let mut cache = Self::new(path)?;
        cache.prune_to_budget(max_bytes);
        match Journal::begin(cache.dir.as_path(), input) {
            Ok(journal) => {
                // Read after the prune, so it names what this build's own
                // sweep evicted too.
                cache.ray_records.load_eviction_log(journal.map_dir());
                cache.journal = Some(Arc::new(journal));
            }
            Err(err) => log::warn!(
                "[cache] cannot start a use journal in {} ({err}); the next prune may evict this build's entries",
                cache.dir.display()
            ),
        }
        cache.map_identity = Arc::from(map_identity_of(input));
        cache.opened = Some((started, Instant::now()));
        Ok(cache)
    }

    /// When [`Self::open_for_build`] began and ended; `None` for a cache
    /// opened for no build.
    pub fn opened(&self) -> Option<(Instant, Instant)> {
        self.opened
    }

    /// The map this cache was opened for, as a stage folds it into a
    /// map-scoped [`EntryIdentity`]: the input's file name, never its path,
    /// so two worktrees of one map building on one cache find each other's
    /// baselines. Empty when the cache was opened for no map. A name two
    /// maps share costs only locality: a diff against any baseline is exact.
    pub fn map_identity(&self) -> &[u8] {
        &self.map_identity
    }

    /// The digest an entry is stored under: its key's, unless a test
    /// simulates an epoch bump, which moves every entry at once.
    fn stored_digest(&self, key: &CacheKey) -> [u8; HASH_BYTES] {
        #[cfg(test)]
        if let Some(epoch) = self.test_seams.epoch_override {
            let mut hasher = blake3::Hasher::new();
            hasher.update(&key.digest);
            hasher.update(b"test epoch override");
            hasher.update(&epoch.to_le_bytes());
            return *hasher.finalize().as_bytes();
        }
        key.digest
    }

    /// Test only: simulate a tracer-epoch bump on this cache handle. Every
    /// entry it reads or writes moves to a new digest, and every identity
    /// takes `epoch`, so nothing written before the bump hits or serves as
    /// a baseline (RW-2).
    #[cfg(test)]
    #[allow(dead_code)] // Consumed by binary-only cache tests, not the library test target.
    pub(crate) fn with_tracer_epoch_override(mut self, epoch: u32) -> Self {
        self.test_seams.epoch_override = Some(epoch);
        self
    }

    /// Test only: price the ray-record ceiling against `bytes` instead of
    /// `--cache-max-size`, leaving the sweep's budget alone.
    #[cfg(test)]
    #[allow(dead_code)] // Consumed by binary-only cache tests, not the library test target.
    pub(crate) fn with_ray_record_budget(mut self, bytes: u64) -> Self {
        self.test_seams.ray_record_budget = Some(bytes);
        self
    }

    /// Test only: run `hook` before every chunk read, as another build's
    /// sweep removing a chunk mid-bake would (RW-13).
    #[cfg(test)]
    #[allow(dead_code)] // Consumed by binary-only cache tests, not the library test target.
    pub(crate) fn with_chunk_read_hook(
        mut self,
        hook: impl Fn(&ChunkRef) + Send + Sync + 'static,
    ) -> Self {
        self.test_seams.before_chunk_read = Some(Arc::new(hook));
        self
    }

    /// Test only: run `hook` with the stage id after every entry this
    /// handle publishes, as a build stopped right after a write would see.
    #[cfg(test)]
    #[allow(dead_code)] // Consumed by binary-only cache tests, not the library test target.
    pub(crate) fn with_entry_write_hook(
        mut self,
        hook: impl Fn(&str) + Send + Sync + 'static,
    ) -> Self {
        self.test_seams.after_entry_write = Some(Arc::new(hook));
        self
    }

    /// Test only: the file names of the entries of `stage_id` this handle
    /// published, in write order.
    #[cfg(test)]
    #[allow(dead_code)] // Consumed by binary-only cache tests, not the library test target.
    pub(crate) fn test_written_entries(&self, stage_id: &str) -> Vec<String> {
        self.test_seams
            .entry_writes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .iter()
            .filter(|(stage, _)| stage == stage_id)
            .map(|(_, name)| name.clone())
            .collect()
    }

    /// Test only: replace the dense-change threshold every warm diff on this
    /// handle reads: 0 bakes every changed reach whole, 1 diffs every one.
    #[cfg(test)]
    #[allow(dead_code)] // Consumed by binary-only cache tests, not the library test target.
    pub(crate) fn with_dense_change_threshold(mut self, threshold: f64) -> Self {
        self.test_seams.dense_change = Some(threshold);
        self
    }

    /// Test only: the threshold [`Self::with_dense_change_threshold`] set.
    #[cfg(test)]
    #[allow(dead_code)] // Read by the binary's warm diffs, not the library test target.
    pub(crate) fn dense_change_override(&self) -> Option<f64> {
        self.test_seams.dense_change
    }
}

/// A map's path-independent identity: its input's file name.
fn map_identity_of(input: &Path) -> Vec<u8> {
    input
        .file_name()
        .map(|name| name.to_string_lossy().as_bytes().to_vec())
        .unwrap_or_default()
}

/// Walk parent directories from `start` looking for the first `Cargo.toml`
/// encountered. Returns the directory containing it, used as the default cache
/// root when the CLI flag is omitted. This finds the nearest crate or workspace
/// manifest — not necessarily a `[workspace]` root — so callers should treat
/// the result as "a reasonable ancestor with a manifest", not a guaranteed
/// workspace root.
pub fn find_workspace_root(start: &Path) -> Option<PathBuf> {
    let mut current: Option<&Path> = Some(start);
    while let Some(dir) = current {
        if dir.join("Cargo.toml").is_file() {
            return Some(dir.to_path_buf());
        }
        current = dir.parent();
    }
    None
}

/// Compact human-readable byte count for prune log lines (e.g. `1.83 GiB`).
pub(crate) fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} {}", UNITS[0])
    } else {
        format!("{value:.2} {}", UNITS[unit])
    }
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

#[cfg(test)]
mod baseline_tests;
#[cfg(test)]
mod entry_file_tests;
#[cfg(test)]
mod sweep_order_tests;
#[cfg(test)]
mod tests;
