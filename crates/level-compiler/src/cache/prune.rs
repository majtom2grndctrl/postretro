// The start-of-build sweep: evict unspared entries, oldest first, down to the budget.
// See: context/lib/build_pipeline.md §Build Cache (Eviction)

use std::fs;
use std::path::PathBuf;
use std::time::SystemTime;

use super::records;
use super::{STALE_STAGE_AGE, StageCache, hex_encode, human_bytes};

impl StageCache {
    /// Evict entries outside every live map's use record, oldest write first,
    /// until the cache directory's total size is at or below `max_bytes` or
    /// nothing unspared remains. Run once at build start, before any bake
    /// writes a fresh generation, so the directory stays bounded across builds.
    ///
    /// A spared entry is one a live map's last successful build read or wrote,
    /// or one a later build of that map read or wrote (see `records`, which
    /// also retires the record of a map missing for a day and sweeps record
    /// debris on this read). Everything else is the orphaned-generation tail
    /// content addressing leaves behind, aged by its write time. Within the
    /// same mtime, eviction order is unspecified.
    ///
    /// Best-effort: any I/O error while scanning or deleting is logged and the
    /// prune moves on. A failure to reclaim enough never fails the build — the
    /// cache is always safe to leave larger than the budget. Entries are deleted
    /// oldest-first only as far as needed; if the total already fits, nothing is
    /// touched. `*.tmp` files (`put` stages) are never evicted as entries and
    /// never spared by records: one older than [`STALE_STAGE_AGE`] is debris
    /// from a killed build and is deleted, and a younger one is a live write,
    /// left alone but counted toward the total.
    ///
    /// If the records cannot be read, no map's set is known, so the prune
    /// warns and evicts nothing this build: the cache may stay over budget,
    /// which costs disk, where evicting on a guess could cost a re-bake.
    pub fn prune_to_budget(&self, max_bytes: u64) {
        let read_dir = match fs::read_dir(self.dir.as_path()) {
            Ok(rd) => rd,
            Err(err) => {
                log::warn!(
                    "[cache] prune skipped: cannot read {}: {err}",
                    self.dir.display()
                );
                return;
            }
        };

        // `None` when the records cannot be read: stale stages are still
        // cleaned up, but no entry is evicted.
        let spared_records = records::read_spared_for_prune(self.dir.as_path());
        let spared: Option<std::collections::HashSet<String>> = match spared_records {
            Ok(spared) => Some(spared.keys().map(|digest| hex_encode(digest)).collect()),
            Err(err) => {
                log::warn!(
                    "[cache] prune skipped eviction: {err}; the cache may stay over budget this build"
                );
                None
            }
        };

        // Gather (mtime, size, path) for every entry file. Skip non-files;
        // `.tmp` stages are handled apart from entries; a metadata failure
        // drops just that entry.
        struct Entry {
            mtime: SystemTime,
            size: u64,
            path: PathBuf,
        }
        let mut entries: Vec<Entry> = Vec::new();
        let mut total: u64 = 0;
        let now = SystemTime::now();
        let mut stale_stages_removed: usize = 0;
        let mut stale_stages_failed: usize = 0;
        for dir_entry in read_dir {
            let dir_entry = match dir_entry {
                Ok(e) => e,
                Err(err) => {
                    log::warn!("[cache] prune: directory entry error: {err}");
                    continue;
                }
            };
            let path = dir_entry.path();
            let meta = match dir_entry.metadata() {
                Ok(m) => m,
                Err(err) => {
                    log::warn!("[cache] prune: cannot stat {}: {err}", path.display());
                    continue;
                }
            };
            if !meta.is_file() {
                continue;
            }
            let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            let size = meta.len();
            if path.extension().is_some_and(|ext| ext == "tmp") {
                // A stage is never an entry. Debris from a killed build is
                // deleted; a younger one may be a live write, so it is left
                // alone but still occupies the directory.
                let stale = now
                    .duration_since(mtime)
                    .is_ok_and(|age| age > STALE_STAGE_AGE);
                if stale {
                    match fs::remove_file(&path) {
                        Ok(()) => stale_stages_removed += 1,
                        Err(_) => {
                            stale_stages_failed += 1;
                            total = total.saturating_add(size);
                        }
                    }
                } else {
                    total = total.saturating_add(size);
                }
                continue;
            }
            total = total.saturating_add(size);
            let name = dir_entry.file_name();
            if spared
                .as_ref()
                .is_some_and(|spared| spared.contains(name.to_string_lossy().as_ref()))
            {
                continue;
            }
            entries.push(Entry { mtime, size, path });
        }

        if stale_stages_removed > 0 {
            log::info!("[cache] prune: removed {stale_stages_removed} stale stage files");
        }
        if stale_stages_failed > 0 {
            log::warn!("[cache] prune: failed to remove {stale_stages_failed} stale stage files");
        }

        if spared.is_none() || total <= max_bytes {
            return;
        }

        // Oldest write first: use is recorded in the journals, so an entry's
        // mtime is its write time, and the oldest orphaned generations go first.
        entries.sort_by_key(|e| e.mtime);

        let mut reclaimed: u64 = 0;
        let mut removed: usize = 0;
        for entry in &entries {
            if total <= max_bytes {
                break;
            }
            match fs::remove_file(&entry.path) {
                Ok(()) => {
                    total = total.saturating_sub(entry.size);
                    reclaimed = reclaimed.saturating_add(entry.size);
                    removed += 1;
                }
                Err(err) => {
                    log::warn!(
                        "[cache] prune: failed to remove {}: {err}",
                        entry.path.display()
                    );
                }
            }
        }

        if removed > 0 {
            log::info!(
                "[cache] prune: evicted {removed} unspared entries ({} reclaimed), now ~{} (budget {})",
                human_bytes(reclaimed),
                human_bytes(total),
                human_bytes(max_bytes),
            );
        }
    }
}
