// Use set: the entries this build read or wrote, the use journal, and the budget report.
// See: context/lib/build_pipeline.md §Build Cache (Budget observability, Eviction)

use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::sync::atomic::Ordering as AtomicOrdering;

#[cfg(test)]
use super::hex_encode;
use super::records::{self, SparedSet};
use super::{CacheKey, CacheLiveSet, StageCache, human_bytes};
#[cfg(test)]
use std::io;
#[cfg(test)]
use std::path::Path;

impl StageCache {
    /// This build's use set (entries read, written, or marked used) as entry
    /// file names.
    #[cfg(test)]
    #[allow(dead_code)] // Consumed by binary-only cache tests, not the library test target.
    pub(crate) fn test_live_entry_names(&self) -> std::collections::HashSet<String> {
        self.live_entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .values()
            .flat_map(HashMap::keys)
            .map(|digest| hex_encode(digest))
            .collect()
    }

    /// The `last-success` record of the map at `input`, alone, as entry file
    /// names: what the map's last successful build promoted.
    #[cfg(test)]
    #[allow(dead_code)] // Consumed by binary-only cache tests, not the library test target.
    pub(crate) fn test_last_success_entry_names(
        cache_dir: &Path,
        input: &Path,
    ) -> io::Result<std::collections::HashSet<String>> {
        Ok(records::read_last_success(cache_dir, input)?
            .keys()
            .map(|digest| hex_encode(digest))
            .collect())
    }

    /// Count an entry this build used without reading it: a section-memo hit
    /// stands in for the per-light partitions it summarizes. A missing entry
    /// is ignored.
    pub fn mark_used(&self, key: &CacheKey) {
        self.mark_used_if_present(key);
    }

    /// [`Self::mark_used`], reporting whether the entry is stored. Stats the
    /// file only: it neither reads nor validates the entry.
    pub fn mark_used_if_present(&self, key: &CacheKey) -> bool {
        match fs::metadata(self.entry_path(key)) {
            Ok(metadata) => {
                self.record_live_entry(key, metadata.len());
                true
            }
            Err(_) => false,
        }
    }

    /// End a successful build: its read/write set replaces the map's use
    /// record, superseding the journals that predate this build and are no
    /// longer live, then the spared-set warning runs.
    pub fn finish_successful_build(&self, budget_bytes: u64) {
        if let Some(journal) = &self.journal {
            let entries = self
                .live_entries
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .values()
                .flat_map(|stage| stage.iter().map(|(digest, size)| (*digest, *size)))
                .collect();
            match journal.promote(&entries) {
                Ok(()) => self.ray_records.finish_successful_build(),
                Err(err) => log::warn!(
                    "[cache] cannot record this build's entries in {} ({err}); the next prune may evict them",
                    self.dir.display()
                ),
            }
        }
        self.warn_if_live_set_exceeds(budget_bytes);
    }

    /// The entries the next prune would spare: every live map's record on
    /// disk plus this build's read/write set. The records are only read, never
    /// retired or marked. When they cannot be read, the set is this build's
    /// alone, and a warning says so.
    fn spared_set(&self) -> SparedSet {
        let mut spared = match records::read_spared_for_report(self.dir.as_path()) {
            Ok(spared) => spared,
            Err(err) => {
                log::warn!(
                    "[cache] budget report: {err}; it counts only this build's entries against the budget"
                );
                SparedSet::new()
            }
        };
        spared.extend(
            self.live_entries
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .values()
                .flat_map(HashMap::iter)
                .map(|(digest, &size)| (*digest, size)),
        );
        spared
    }

    /// Unique cache entries successfully read or written by this build: this
    /// build's own use set, while the budget warning reports the larger spared set.
    pub fn live_set(&self) -> CacheLiveSet {
        let entries = self
            .live_entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        CacheLiveSet {
            entry_count: entries.values().map(HashMap::len).sum(),
            total_bytes: entries
                .values()
                .flat_map(HashMap::values)
                .copied()
                .fold(0u64, u64::saturating_add),
        }
    }

    /// Warn once when the spared set (every live map's use record plus this
    /// build's read/write set) is larger than the configured cache budget.
    /// The prune keeps the spared set whole, so the cache then outgrows its
    /// budget. Reporting only reads: it never prunes, retires or marks a
    /// record, or changes the build.
    pub fn warn_if_live_set_exceeds(&self, budget_bytes: u64) {
        let spared = self.spared_set();
        let total = spared.values().copied().fold(0u64, u64::saturating_add);
        if total <= budget_bytes || self.live_set_reported.swap(true, AtomicOrdering::AcqRel) {
            return;
        }
        log::warn!(
            "[cache] spared set {} across {} entries (every live map's use record plus this build's) exceeds cache budget {}; the cache keeps the spared set and evicts only entries outside it",
            ByteCount(total),
            spared.len(),
            ByteCount(budget_bytes),
        );
    }

    pub(super) fn record_live_entry(&self, key: &CacheKey, bytes: u64) {
        let digest = self.stored_digest(key);
        let first_use = self
            .live_entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .entry(key.stage)
            .or_default()
            .insert(digest, bytes)
            .is_none();
        if first_use && let Some(journal) = &self.journal {
            journal.append(&digest, bytes);
        }
    }
}

struct ByteCount(u64);

impl fmt::Display for ByteCount {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} ({})", self.0, human_bytes(self.0))
    }
}
