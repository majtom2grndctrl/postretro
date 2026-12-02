// Per-map eviction log: which referenced ray-record chunks a sweep removed, for the Build Summary.
// See: context/lib/build_pipeline.md §Build Cache (Eviction)
//
// When a sweep evicts a chunk that a map's newest build references, it appends
// the chunk's digest to that map's log. The map's next build reads the log, so
// a chunk read that misses can say the sweep took it, and the Build Summary can
// name the rays that traced because of it. A build that writes the map's
// manifests anew clears the log on success: its records no longer need it.

use std::collections::HashSet;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::super::HASH_BYTES;

/// The log's file name inside a map's record directory.
const EVICTED_FILE: &str = "evicted-chunks";

/// Append `digests` to the eviction log in `map_dir`. Best effort: a lost
/// record costs the Summary its reason, never correctness.
pub(in super::super) fn append_evicted(map_dir: &Path, digests: &[[u8; HASH_BYTES]]) {
    if digests.is_empty() {
        return;
    }
    let bytes: Vec<u8> = digests.iter().flatten().copied().collect();
    let path = map_dir.join(EVICTED_FILE);
    if let Err(err) = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .and_then(|mut file| file.write_all(&bytes))
    {
        log::info!(
            "[cache] cannot log evicted ray-record chunks in {} ({err})",
            path.display()
        );
    }
}

/// One map's eviction log as this build read it.
#[derive(Default)]
pub(super) struct EvictedLog {
    path: Option<PathBuf>,
    inner: Mutex<LogState>,
}

#[derive(Default)]
struct LogState {
    digests: HashSet<[u8; HASH_BYTES]>,
    /// Bytes read so far: a longer file means a sweep has appended since.
    read_len: u64,
}

impl EvictedLog {
    pub(super) fn open(map_dir: &Path) -> Self {
        let log = Self {
            path: Some(map_dir.join(EVICTED_FILE)),
            inner: Mutex::default(),
        };
        log.refresh();
        log
    }

    /// Whether a sweep evicted `digest` while this map's newest build
    /// referenced it. A digest not yet known re-reads the log if it grew, so
    /// a chunk another build's sweep removes mid-bake is named too.
    pub(super) fn contains(&self, digest: &[u8; HASH_BYTES]) -> bool {
        if self.lock().digests.contains(digest) {
            return true;
        }
        self.refresh();
        self.lock().digests.contains(digest)
    }

    /// Delete the log: the build that wrote the map's manifests anew
    /// succeeded.
    pub(super) fn clear(&self) {
        if let Some(path) = &self.path {
            let _ = fs::remove_file(path);
        }
    }

    fn refresh(&self) {
        let Some(path) = &self.path else {
            return;
        };
        let Ok(len) = fs::metadata(path).map(|metadata| metadata.len()) else {
            return;
        };
        let mut state = self.lock();
        if len <= state.read_len {
            return;
        }
        let mut bytes = Vec::new();
        if fs::File::open(path)
            .and_then(|mut file| file.read_to_end(&mut bytes))
            .is_err()
        {
            return;
        }
        let whole = bytes.as_chunks::<HASH_BYTES>().0;
        state.digests.extend(whole.iter().copied());
        state.read_len = (whole.len() * HASH_BYTES) as u64;
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, LogState> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}
