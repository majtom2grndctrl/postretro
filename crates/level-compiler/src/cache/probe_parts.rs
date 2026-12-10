// Reflection-probe cache parts: each probe's entry, summary, record set and filing, and the geometry snapshots records name, in their own category under their own budget.
// See: context/lib/build_pipeline.md §Build Cache (Eviction, Local-edit locality: Reflection-probe locality)

use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use super::entry_file::{publish_file, read_entry_file_sized, write_entry_file};
use super::prune::{ScannedFile, scan_subdir};
use super::{CacheKey, StageCache, hex_encode, human_bytes};

/// Default budget for the reflection-probe category, in bytes (8 GiB),
/// `--reflection-probe-cache-max-size`. Outside `--cache-max-size` and the SH
/// ray-record ceiling: the probe stage's parts never count against either.
// The binary's argument parser reads it; the library's own tests do not.
#[cfg_attr(test, allow(dead_code))]
pub(crate) const DEFAULT_PROBE_MAX_BYTES: u64 = 8 * 1024 * 1024 * 1024;

/// The category's directory under the cache root.
const PROBE_DIR: &str = "reflection-probes";

/// One part of one probe's cache state. Each evicts whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProbePart {
    /// The probe's whole encoded output: its colour chain with the chain's
    /// mip count and the prefilter key bytes its later mips were made under,
    /// its distance tile, and its share table with the share report used for
    /// the build log (`EntryShare` holds both).
    Entry,
    /// The stable ids of the faces its rays hit, read through the leak guard, or fill from.
    Summary,
    /// Its primary rays' outcomes. Evicted first.
    Records,
    /// One build's static triangles by stable identity and box, shared by
    /// every record set stamped with that build's geometry: what a later
    /// build diffs a record set's rays against. Geometry only. Evicted with
    /// the records; removed at stage end once a build re-stamps every set
    /// that named it and no probe kept its set unread.
    Geometry,
    /// Under the probe's ray key, the geometry stamp and derived-input
    /// digest its summary and entry were last filed under: key digests
    /// only, so the next filing can remove what it supersedes. Evicted with
    /// entries and summaries.
    Filing,
}

impl ProbePart {
    pub(crate) const ALL: [Self; 5] = [
        Self::Entry,
        Self::Summary,
        Self::Records,
        Self::Geometry,
        Self::Filing,
    ];

    pub(crate) fn dir(self) -> &'static str {
        match self {
            Self::Entry => "entries",
            Self::Summary => "summaries",
            Self::Records => "records",
            Self::Geometry => "geometry",
            Self::Filing => "filings",
        }
    }

    fn index(self) -> usize {
        self as usize
    }

    /// Whether the sweep evicts it in the first tier, before any entry or
    /// summary.
    fn evicts_first(self) -> bool {
        matches!(self, Self::Records | Self::Geometry)
    }
}

/// Bytes on disk this build read and wrote, per part, and the category's
/// budget as the build-start sweep was given it.
#[derive(Debug, Default)]
pub(super) struct Tally {
    read_bytes: [AtomicU64; PARTS],
    written_bytes: [AtomicU64; PARTS],
    reads: [AtomicU64; PARTS],
    writes: [AtomicU64; PARTS],
    budget: Mutex<Option<u64>>,
}

const PARTS: usize = ProbePart::ALL.len();

/// A snapshot of [`Tally`] for one part.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ProbePartTally {
    pub(crate) reads: u64,
    pub(crate) read_bytes: u64,
    pub(crate) writes: u64,
    pub(crate) written_bytes: u64,
}

impl StageCache {
    fn probe_part_path(&self, part: ProbePart, key: &CacheKey) -> PathBuf {
        self.dir
            .join(PROBE_DIR)
            .join(part.dir())
            .join(hex_encode(&self.stored_digest(key)))
    }

    /// Load and validate one probe part. A miss returns `None` silently; a
    /// corrupt part misses with a warning. A hit refreshes the part's mtime,
    /// so the category's sweep evicts the least recently used first.
    pub(crate) fn get_probe_part(&self, part: ProbePart, key: &CacheKey) -> Option<Vec<u8>> {
        let read = read_entry_file_sized(&self.probe_part_path(part, key))?;
        self.touch_probe_part(part, key);
        let tally = &self.probe_parts;
        tally.reads[part.index()].fetch_add(1, Ordering::Relaxed);
        tally.read_bytes[part.index()].fetch_add(read.file_bytes, Ordering::Relaxed);
        Some(read.payload)
    }

    /// Write one probe part atomically, best-effort as [`Self::put`]. Not
    /// recorded in the use journal: the category is never spared, and its
    /// bytes never count against `--cache-max-size` or the SH ray-record
    /// ceiling.
    pub(crate) fn put_probe_part(&self, part: ProbePart, key: &CacheKey, bytes: &[u8]) -> bool {
        let path = self.probe_part_path(part, key);
        if let Some(parent) = path.parent()
            && let Err(err) = fs::create_dir_all(parent)
        {
            log::warn!("[cache] cannot create {}: {err}", parent.display());
            return false;
        }
        let mut file_bytes = 0;
        let published = publish_file(&path, |tmp| {
            file_bytes = write_entry_file(tmp, bytes)?;
            Ok(())
        });
        if published {
            let tally = &self.probe_parts;
            tally.writes[part.index()].fetch_add(1, Ordering::Relaxed);
            tally.written_bytes[part.index()].fetch_add(file_bytes, Ordering::Relaxed);
        }
        #[cfg(test)]
        if published && let Some(hook) = &self.test_seams.after_entry_write {
            hook(&key.stage_id);
        }
        published
    }

    /// Whether one probe part is on disk, refreshing its mtime as a read
    /// would, without reading it.
    pub(crate) fn touch_probe_part(&self, part: ProbePart, key: &CacheKey) -> bool {
        fs::File::options()
            .append(true)
            .open(self.probe_part_path(part, key))
            .is_ok_and(|file| {
                let _ = file.set_modified(SystemTime::now());
                true
            })
    }

    /// Delete one probe part a later state superseded. Best-effort.
    pub(crate) fn remove_superseded_probe_part(&self, part: ProbePart, key: &CacheKey) {
        let _ = fs::remove_file(self.probe_part_path(part, key));
    }

    /// The category's budget, `--reflection-probe-cache-max-size`: what the
    /// build-start sweep was given, else the default. Records price against
    /// it.
    pub(crate) fn probe_budget(&self) -> u64 {
        self.probe_parts
            .budget
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .unwrap_or(DEFAULT_PROBE_MAX_BYTES)
    }

    /// This build's reads and writes of `part`.
    pub(crate) fn probe_part_tally(&self, part: ProbePart) -> ProbePartTally {
        let tally = &self.probe_parts;
        let i = part.index();
        ProbePartTally {
            reads: tally.reads[i].load(Ordering::Relaxed),
            read_bytes: tally.read_bytes[i].load(Ordering::Relaxed),
            writes: tally.writes[i].load(Ordering::Relaxed),
            written_bytes: tally.written_bytes[i].load(Ordering::Relaxed),
        }
    }

    /// Delete one probe part, as an eviction would (test only).
    #[cfg(test)]
    #[allow(dead_code)] // Consumed by binary-only probe cache tests.
    pub(crate) fn remove_probe_part(&self, part: ProbePart, key: &CacheKey) -> bool {
        fs::remove_file(self.probe_part_path(part, key)).is_ok()
    }

    /// Bytes the category holds on disk, every part and live stage file.
    pub(crate) fn probe_category_bytes(&self) -> u64 {
        let now = SystemTime::now();
        ProbePart::ALL
            .into_iter()
            .map(|part| {
                let (scan, _) = scan_subdir(&self.dir.join(PROBE_DIR).join(part.dir()), now);
                scan.files.iter().map(|file| file.size).sum::<u64>() + scan.tmp_bytes
            })
            .sum()
    }

    /// Bound the reflection-probe category to `max_bytes`: evict record sets
    /// and geometry snapshots, least recently used first, then entries,
    /// summaries and filings together, least recently used first, until it
    /// fits. The budget is kept for the build's record pricing. No part is
    /// spared: losing one costs its probe locality, never bytes, since every
    /// path ends in what a cold capture writes. Run at build start, beside
    /// [`Self::prune_to_budget`], which neither counts nor touches this
    /// category. Best-effort.
    pub(crate) fn prune_probe_parts(&self, max_bytes: u64) {
        *self
            .probe_parts
            .budget
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(max_bytes);
        let now = SystemTime::now();
        let root = self.dir.join(PROBE_DIR);
        let mut total: u64 = 0;
        let mut records = Vec::new();
        let mut rest = Vec::new();
        for part in ProbePart::ALL {
            let (scan, listed) = scan_subdir(&root.join(part.dir()), now);
            if !listed {
                log::warn!(
                    "[cache] reflection-probe prune skipped: a part directory is unreadable"
                );
                return;
            }
            total = total.saturating_add(scan.tmp_bytes);
            total = scan
                .files
                .iter()
                .fold(total, |total, file| total.saturating_add(file.size));
            let into = if part.evicts_first() {
                &mut records
            } else {
                &mut rest
            };
            into.extend(scan.files);
        }
        if total <= max_bytes {
            return;
        }
        records.sort_by_key(|file: &ScannedFile| file.mtime);
        rest.sort_by_key(|file: &ScannedFile| file.mtime);
        let (mut evicted, mut reclaimed) = (0usize, 0u64);
        for file in records.iter().chain(&rest) {
            if total <= max_bytes {
                break;
            }
            match fs::remove_file(&file.path) {
                Ok(()) => {
                    total = total.saturating_sub(file.size);
                    evicted += 1;
                    reclaimed = reclaimed.saturating_add(file.size);
                }
                Err(err) => log::warn!(
                    "[cache] reflection-probe prune: failed to remove {}: {err}",
                    file.path.display()
                ),
            }
        }
        if evicted > 0 {
            log::info!(
                "[cache] reflection-probe prune: evicted {evicted} part(s) ({} reclaimed), now ~{} (budget {})",
                human_bytes(reclaimed),
                human_bytes(total),
                human_bytes(max_bytes),
            );
        }
    }
}

#[cfg(test)]
#[path = "probe_parts_tests.rs"]
mod tests;
