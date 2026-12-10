// The start-of-build sweep: evict unspared entries, then referenced ray-record chunks, oldest first, down to the budget.
// See: context/lib/build_pipeline.md §Build Cache (Eviction)

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::identity::{self, BASELINES_DIR};
use super::ray_records::{append_evicted, chunk_dir, read_refs, refs_dir};
use super::records::{self, MapRecord};
use super::{HASH_BYTES, STALE_STAGE_AGE, StageCache, hex_encode, human_bytes};

impl StageCache {
    /// Evict what no live map's use record spares, oldest first, until the
    /// cache directory's total size is at or below `max_bytes` or nothing
    /// unspared remains. Run once at build start, before any bake writes a
    /// fresh generation, so the directory stays bounded across builds.
    ///
    /// A spared entry is one a live map's last successful build read or wrote,
    /// or one a later build of that map read or wrote (see `records`, which
    /// also retires the record of a map missing for a day and sweeps record
    /// debris on this read). Spared entries are never evicted. Ray-record
    /// chunks are never spared; they go in two phases:
    /// 1. every unspared entry and every chunk no spared manifest references
    ///    (no map's newest build references it), oldest first together;
    /// 2. only then the chunks a map's newest build references, oldest
    ///    reference first, each logged to the eviction log of every map that
    ///    referenced it.
    ///
    /// An entry ages by its write time; a chunk by its last reference
    /// ([`StageCache::put_manifest`], [`StageCache::get_manifest`] and
    /// [`StageCache::mark_manifest_used`] refresh it). Within the same mtime,
    /// eviction order is unspecified.
    ///
    /// Best-effort: any I/O error while scanning or deleting is logged and the
    /// prune moves on. A failure to reclaim enough never fails the build — the
    /// cache is always safe to leave larger than the budget. Files are deleted
    /// oldest-first only as far as needed; if the total already fits, nothing
    /// is touched. `*.tmp` files (`put` stages) are never evicted as entries
    /// and never spared by records: one older than [`STALE_STAGE_AGE`] is
    /// debris from a killed build and is deleted, and a younger one is a live
    /// write, left alone but counted toward the total.
    ///
    /// If the records cannot be read, no map's set is known, so the prune
    /// warns and evicts nothing this build: the cache may stay over budget,
    /// which costs disk, where evicting on a guess could cost a re-bake.
    pub fn prune_to_budget(&self, max_bytes: u64) {
        let now = SystemTime::now();
        let top = match scan_dir(self.dir.as_path(), now) {
            Ok(scan) => scan,
            Err(err) => {
                log::warn!(
                    "[cache] prune skipped: cannot read {}: {err}",
                    self.dir.display()
                );
                return;
            }
        };

        // `None` when the records cannot be read: stale stages are still
        // cleaned up, but nothing is evicted.
        let maps = match records::read_maps_for_prune(self.dir.as_path()) {
            Ok(maps) => Some(maps),
            Err(err) => {
                log::warn!(
                    "[cache] prune skipped eviction: {err}; the cache may stay over budget this build"
                );
                None
            }
        };

        let chunks_dir = chunk_dir(&self.dir);
        let (chunks, _) = scan_subdir(&chunks_dir, now);
        // Without the sidecars no chunk can be told referenced from orphaned,
        // so none is evicted.
        let (refs, refs_listed) = scan_subdir(&refs_dir(&self.dir), now);
        let (baselines, _) = scan_subdir(&self.dir.join(BASELINES_DIR), now);
        let mut stale_stages_removed = 0;
        let mut stale_stages_failed = 0;
        let mut total: u64 = 0;
        for scan in [&top, &chunks, &refs] {
            stale_stages_removed += scan.stale_removed;
            stale_stages_failed += scan.stale_failed;
            total = total.saturating_add(scan.tmp_bytes);
            total = scan
                .files
                .iter()
                .fold(total, |total, file| total.saturating_add(file.size));
        }
        stale_stages_removed += baselines.stale_removed;
        stale_stages_failed += baselines.stale_failed;
        if stale_stages_removed > 0 {
            log::info!("[cache] prune: removed {stale_stages_removed} stale stage files");
        }
        if stale_stages_failed > 0 {
            log::warn!("[cache] prune: failed to remove {stale_stages_failed} stale stage files");
        }

        let Some(maps) = maps else {
            return;
        };
        if total <= max_bytes {
            return;
        }

        let spared: HashSet<String> = records::merge(&maps)
            .keys()
            .map(|digest| hex_encode(digest))
            .collect();
        let referenced = referenced_chunks(&self.dir, &maps, &refs);
        let (mut phase_one, mut phase_two) = (Vec::new(), Vec::new());
        for file in top.files.iter().filter(|file| !spared.contains(&file.name)) {
            phase_one.push(Candidate { file, chunk: None });
        }
        for file in chunks.files.iter().filter(|_| refs_listed) {
            let Some(digest) = digest_of(&file.name) else {
                continue;
            };
            let candidate = Candidate {
                file,
                chunk: Some(digest),
            };
            if referenced.contains_key(&digest) {
                phase_two.push(candidate);
            } else {
                phase_one.push(candidate);
            }
        }
        // Oldest first: an entry's mtime is its write time (use is recorded in
        // the journals), a chunk's its last reference.
        phase_one.sort_by_key(|candidate| candidate.file.mtime);
        phase_two.sort_by_key(|candidate| candidate.file.mtime);

        let mut sweep = Sweep::default();
        for candidate in phase_one.iter().chain(&phase_two) {
            if total <= max_bytes {
                break;
            }
            match fs::remove_file(&candidate.file.path) {
                Ok(()) => {
                    total = total.saturating_sub(candidate.file.size);
                    sweep.record(candidate, &referenced);
                }
                Err(err) => log::warn!(
                    "[cache] prune: failed to remove {}: {err}",
                    candidate.file.path.display()
                ),
            }
        }

        for (map, digests) in &sweep.evicted_by_map {
            append_evicted(&maps[*map].dir, digests);
        }
        if sweep.removed_entries > 0 {
            log::info!(
                "[cache] prune: evicted {} unspared entries ({} reclaimed), now ~{} (budget {})",
                sweep.removed_entries,
                human_bytes(sweep.entry_bytes),
                human_bytes(total),
                human_bytes(max_bytes),
            );
        }
        if sweep.removed_chunks > 0 {
            log::info!(
                "[cache] prune: evicted {} ray-record chunks ({} reclaimed), {} of them referenced by {} map(s)' newest builds",
                sweep.removed_chunks,
                human_bytes(sweep.chunk_bytes),
                sweep.removed_referenced,
                sweep.evicted_by_map.len(),
            );
        }
        if sweep.removed_entries > 0 {
            self.compact_after_sweep(&refs);
        }
    }

    /// Drop what an evicted entry leaves behind: its baseline index records
    /// and its manifest's reference sidecar. Existence is checked on disk,
    /// not against this sweep's listing, so an entry another build published
    /// since keeps both.
    fn compact_after_sweep(&self, refs: &DirScan) {
        let exists = |digest: &[u8; HASH_BYTES]| self.dir.join(hex_encode(digest)).is_file();
        identity::compact_all(&self.dir, exists);
        for sidecar in &refs.files {
            if digest_of(&sidecar.name).is_none_or(|digest| !exists(&digest)) {
                let _ = fs::remove_file(&sidecar.path);
            }
        }
    }
}

/// Every chunk some live map's newest build references, with the maps
/// (indices into `maps`) that reference it: the chunks of every spared
/// manifest. A manifest whose references read neither from its sidecar nor
/// from itself is a miss, so its chunks protect no one.
fn referenced_chunks(
    cache_dir: &Path,
    maps: &[MapRecord],
    refs: &DirScan,
) -> HashMap<[u8; HASH_BYTES], Vec<usize>> {
    let manifests: HashSet<[u8; HASH_BYTES]> = refs
        .files
        .iter()
        .filter_map(|file| digest_of(&file.name))
        .collect();
    let mut chunk_refs: HashMap<[u8; HASH_BYTES], Option<Vec<[u8; HASH_BYTES]>>> = HashMap::new();
    let mut referenced: HashMap<[u8; HASH_BYTES], Vec<usize>> = HashMap::new();
    for (index, map) in maps.iter().enumerate() {
        let mut seen = HashSet::new();
        for (digest, _) in map.spared() {
            if !manifests.contains(digest) || !seen.insert(*digest) {
                continue;
            }
            let chunks = chunk_refs.entry(*digest).or_insert_with(|| {
                read_refs(cache_dir, digest)
                    .map(|chunks| chunks.into_iter().map(|chunk| chunk.digest).collect())
            });
            for chunk in chunks.iter().flatten() {
                let maps = referenced.entry(*chunk).or_default();
                if maps.last() != Some(&index) {
                    maps.push(index);
                }
            }
        }
    }
    referenced
}

/// What one sweep removed.
#[derive(Default)]
struct Sweep {
    removed_entries: usize,
    entry_bytes: u64,
    removed_chunks: usize,
    removed_referenced: usize,
    chunk_bytes: u64,
    /// Per map (index into the records), the referenced chunks evicted.
    evicted_by_map: HashMap<usize, Vec<[u8; HASH_BYTES]>>,
}

impl Sweep {
    fn record(
        &mut self,
        candidate: &Candidate<'_>,
        referenced: &HashMap<[u8; HASH_BYTES], Vec<usize>>,
    ) {
        let Some(chunk) = candidate.chunk else {
            self.removed_entries += 1;
            self.entry_bytes = self.entry_bytes.saturating_add(candidate.file.size);
            return;
        };
        self.removed_chunks += 1;
        self.chunk_bytes = self.chunk_bytes.saturating_add(candidate.file.size);
        if let Some(maps) = referenced.get(&chunk) {
            self.removed_referenced += 1;
            for &map in maps {
                self.evicted_by_map.entry(map).or_default().push(chunk);
            }
        }
    }
}

/// One file the sweep may evict: an entry, or a chunk with its digest.
struct Candidate<'a> {
    file: &'a ScannedFile,
    chunk: Option<[u8; HASH_BYTES]>,
}

pub(super) struct ScannedFile {
    pub(super) name: String,
    pub(super) path: PathBuf,
    pub(super) mtime: SystemTime,
    pub(super) size: u64,
}

/// One directory's files, with its stage files handled apart.
#[derive(Default)]
pub(super) struct DirScan {
    pub(super) files: Vec<ScannedFile>,
    /// Young stage files: live writes, left alone but counted.
    pub(super) tmp_bytes: u64,
    pub(super) stale_removed: usize,
    pub(super) stale_failed: usize,
}

/// List `dir`'s files. Skip non-files; a metadata failure drops just that
/// file. A `.tmp` stage is never an entry: debris from a killed build is
/// deleted, and a younger one may be a live write, so it is left alone but
/// still occupies the directory.
fn scan_dir(dir: &Path, now: SystemTime) -> io::Result<DirScan> {
    let mut scan = DirScan::default();
    for dir_entry in fs::read_dir(dir)? {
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
            let stale = now
                .duration_since(mtime)
                .is_ok_and(|age| age > STALE_STAGE_AGE);
            if stale {
                match fs::remove_file(&path) {
                    Ok(()) => scan.stale_removed += 1,
                    Err(_) => {
                        scan.stale_failed += 1;
                        scan.tmp_bytes = scan.tmp_bytes.saturating_add(size);
                    }
                }
            } else {
                scan.tmp_bytes = scan.tmp_bytes.saturating_add(size);
            }
            continue;
        }
        scan.files.push(ScannedFile {
            name: dir_entry.file_name().to_string_lossy().into_owned(),
            path,
            mtime,
            size,
        });
    }
    Ok(scan)
}

/// [`scan_dir`] for a ray-record or baseline subdirectory, which a cache
/// that never wrote one lacks. The flag is `false` when it exists but
/// cannot be listed.
pub(super) fn scan_subdir(dir: &Path, now: SystemTime) -> (DirScan, bool) {
    match scan_dir(dir, now) {
        Ok(scan) => (scan, true),
        Err(err) if err.kind() == io::ErrorKind::NotFound => (DirScan::default(), true),
        Err(err) => {
            log::warn!("[cache] prune: cannot read {}: {err}", dir.display());
            (DirScan::default(), false)
        }
    }
}

/// The digest a chunk or sidecar file is named by; `None` for any other name.
fn digest_of(name: &str) -> Option<[u8; HASH_BYTES]> {
    if name.len() != HASH_BYTES * 2 {
        return None;
    }
    let mut digest = [0u8; HASH_BYTES];
    for (byte, pair) in digest.iter_mut().zip(name.as_bytes().as_chunks::<2>().0) {
        let hex = std::str::from_utf8(pair).ok()?;
        *byte = u8::from_str_radix(hex, 16).ok()?;
    }
    Some(digest)
}
