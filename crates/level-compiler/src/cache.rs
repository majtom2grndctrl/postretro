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
use std::time::Duration;

mod entry;
mod prune;
mod records;
mod use_set;

use records::{Journal, SparedSet};

/// Default size budget for the on-disk stage cache, in bytes (2 GiB). The
/// start-of-build prune spares every live map's use record (the entries its
/// last successful build read or wrote, plus every entry later builds of it
/// read or wrote) and evicts everything else, oldest first, down to this
/// budget unless `--cache-max-size` overrides it. Content addressing never
/// reclaims orphaned generations on its own, so this bound is what stops the
/// cache from growing without limit; the cache can still exceed it by the
/// spared set.
pub const DEFAULT_MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// Cache-entry format marker. Entries without this marker predate the 64-bit
/// payload length and are treated as cache misses.
const ENTRY_MAGIC: [u8; 4] = *b"PRC2";
/// Length-of-payload prefix (u64 little endian) preceding the integrity hash.
const LENGTH_PREFIX_BYTES: usize = 8;
/// blake3 digest length.
const HASH_BYTES: usize = 32;
/// Combined header size in front of the payload on disk.
const HEADER_BYTES: usize = ENTRY_MAGIC.len() + LENGTH_PREFIX_BYTES + HASH_BYTES;
/// Write buffer for streamed entries, so a payload streamed in small pieces
/// reaches the file in few writes.
const STREAM_BUFFER_BYTES: usize = 64 * 1024;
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
    #[cfg(test)]
    test_accesses: Arc<Mutex<HashMap<String, CacheTestAccess>>>,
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
            #[cfg(test)]
            test_accesses: Arc::new(Mutex::new(HashMap::new())),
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
        let mut cache = Self::new(path)?;
        cache.prune_to_budget(max_bytes);
        match Journal::begin(cache.dir.as_path(), input) {
            Ok(journal) => cache.journal = Some(Arc::new(journal)),
            Err(err) => log::warn!(
                "[cache] cannot start a use journal in {} ({err}); the next prune may evict this build's entries",
                cache.dir.display()
            ),
        }
        Ok(cache)
    }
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
fn human_bytes(bytes: u64) -> String {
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
mod tests;
