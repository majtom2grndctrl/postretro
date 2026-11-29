// Entry format, use set, budget report and sweep: the cache substrate's unit tests.
// See: context/lib/build_pipeline.md §Build Cache

use super::*;
use log::Level;
use postretro_test_log_capture::LogCapture;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Unique per-test temp directory under the OS temp dir. Avoids pulling in
/// `tempfile` for a handful of unit tests.
fn fresh_temp_dir(label: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nonce = COUNTER.fetch_add(1, Ordering::Relaxed);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "postretro_cache_test_{label}_{stamp}_{nonce}_{}",
        std::process::id()
    ));
    // Start clean if a previous run left this path behind.
    let _ = fs::remove_dir_all(&dir);
    dir
}

/// Every `*.tmp` stage file directly in `dir`.
fn stage_files(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .map(|read_dir| {
            read_dir
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| path.extension().is_some_and(|ext| ext == "tmp"))
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn cache_roundtrip_stores_and_retrieves_bytes() {
    let dir = fresh_temp_dir("roundtrip");
    let cache = StageCache::new(&dir).expect("create cache dir");
    let key = CacheKey::new("lightmap", 1, b"input-fingerprint");
    let payload = b"hello cache".to_vec();

    cache.put(&key, &payload);
    let loaded = cache.get(&key).expect("entry should be present");
    assert_eq!(loaded, payload);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn live_set_counts_each_read_or_written_key_once() {
    let dir = fresh_temp_dir("live_set_dedup");
    let cache = StageCache::new(&dir).unwrap();
    let first = CacheKey::new("lightmap_layer", 6, b"first");
    let second = CacheKey::new("lightmap_section", 3, b"second");
    cache.put(&first, b"1234");
    cache.put(&first, b"1234");
    assert_eq!(cache.get(&first), Some(b"1234".to_vec()));
    cache.put(&second, b"12345678");
    assert_eq!(cache.get(&second), Some(b"12345678".to_vec()));
    cache.mark_used(&first);
    cache.mark_used(&second);
    assert_eq!(cache.test_live_entry_names().len(), 2);
    // Regression: lightmap-pair growth used to rehash prior SH entries.
    let entries = cache.live_entries.lock().unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[&first.stage].len(), 1);
    assert_eq!(entries[&second.stage].len(), 1);
    drop(entries);

    assert_eq!(
        cache.live_set(),
        CacheLiveSet {
            entry_count: 2,
            total_bytes: (HEADER_BYTES * 2 + 12) as u64,
        }
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn later_stage_live_entries_grow_without_rehashing_prior_stages() {
    // Regression: pricing only new lightmap entries missed a resize that
    // temporarily copied the prior SH stages' entire live-entry baseline.
    let dir = fresh_temp_dir("stage_live_set_growth");
    let cache = StageCache::new(&dir).unwrap();
    let prior = CacheKey::new("sh_light", 1, b"baseline");
    cache.record_live_entry(&prior, 10);
    let prior_capacity = cache.live_entries.lock().unwrap()[&prior.stage].capacity();
    for i in 0u32..1000 {
        let key = CacheKey::new("lightmap_layer", 1, &i.to_le_bytes());
        cache.record_live_entry(&key, 20);
        cache.record_live_entry(&key, 20);
    }
    assert_eq!(
        cache.live_entries.lock().unwrap()[&prior.stage].capacity(),
        prior_capacity
    );
    assert_eq!(
        cache.live_set(),
        CacheLiveSet {
            entry_count: 1001,
            total_bytes: 20_010
        }
    );
    assert_eq!(cache.test_live_entry_names().len(), 1001);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn live_set_warning_is_exactly_once_and_names_total_and_budget() {
    let dir = fresh_temp_dir("live_set_warning");
    let cache = StageCache::new(&dir).unwrap();
    let key = CacheKey::new("lightmap_layer", 6, b"large");
    cache.put(&key, &[0; 32]);
    let total = (HEADER_BYTES + 32) as u64;
    let budget = total - 1;
    let capture = LogCapture::start();

    cache.warn_if_live_set_exceeds(budget);
    cache.warn_if_live_set_exceeds(budget);

    capture.assert_logged_once(
        Level::Warn,
        &format!("[cache] spared set {total} ({})", human_bytes(total)),
    );
    capture.assert_logged_once(
        Level::Warn,
        &format!("exceeds cache budget {budget} ({})", human_bytes(budget)),
    );
    capture.assert_not_logged(Level::Warn, "may evict");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn live_set_under_budget_is_silent() {
    let dir = fresh_temp_dir("live_set_under_budget");
    let cache = StageCache::new(&dir).unwrap();
    let key = CacheKey::new("lightmap_layer", 6, b"small");
    cache.put(&key, b"payload");
    let capture = LogCapture::start();

    cache.warn_if_live_set_exceeds(u64::MAX);

    capture.assert_not_logged(Level::Warn, "[cache] spared set");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn streamed_cache_write_matches_contiguous_entry_bytes_and_roundtrips() {
    let dir = fresh_temp_dir("streamed_identity");
    let cache = StageCache::new(&dir).expect("create cache dir");
    let contiguous_key = CacheKey::new("shadowmask_atlas", 2, b"contiguous");
    let streamed_key = CacheKey::new("shadowmask_atlas", 2, b"streamed");
    let parts: [&[u8]; 4] = [b"header", b"channels", &[0, 0, 0], b"atlas-data"];
    let payload: Vec<u8> = parts.iter().flat_map(|part| part.iter().copied()).collect();

    cache.put(&contiguous_key, &payload);
    cache.put_streamed(&streamed_key, payload.len() as u64, |writer| {
        for part in parts {
            writer.write_all(part)?;
        }
        Ok(())
    });

    let contiguous_entry =
        fs::read(dir.join(contiguous_key.as_filename())).expect("read contiguous entry");
    let streamed_entry =
        fs::read(dir.join(streamed_key.as_filename())).expect("read streamed entry");
    assert_eq!(streamed_entry, contiguous_entry);
    assert_eq!(cache.get(&streamed_key), Some(payload));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn streamed_cache_write_rejects_length_mismatch_without_publishing() {
    let dir = fresh_temp_dir("streamed_length_mismatch");
    let cache = StageCache::new(&dir).expect("create cache dir");
    let key = CacheKey::new("shadowmask_atlas", 2, b"wrong-length");

    cache.put_streamed(&key, 6, |writer| writer.write_all(b"short"));

    assert!(cache.get(&key).is_none());
    assert!(stage_files(&dir).is_empty(), "the stage must be cleaned up");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn failed_streamed_cache_write_preserves_published_entry_and_cleans_stage() {
    let dir = fresh_temp_dir("streamed_atomic_failure");
    let cache = StageCache::new(&dir).expect("create cache dir");
    let key = CacheKey::new("shadowmask_atlas", 2, b"preserve-published");
    cache.put(&key, b"published");

    cache.put_streamed(&key, 7, |writer| {
        writer.write_all(b"partial")?;
        Err(io::Error::other("injected cache write failure"))
    });

    assert_eq!(cache.get(&key), Some(b"published".to_vec()));
    assert!(stage_files(&dir).is_empty(), "the stage must be cleaned up");

    let _ = fs::remove_dir_all(&dir);
}

/// Concurrent writers of one key stage to distinct files, so none truncates
/// another's bytes; whichever publishes last, the entry reads back whole.
#[test]
fn concurrent_writers_of_one_key_publish_a_whole_entry() {
    let dir = fresh_temp_dir("same_key_writers");
    let cache = StageCache::new(&dir).expect("create cache dir");
    let key = CacheKey::new("lightmap_layer", 1, b"shared");
    let payload = vec![9u8; 256 * 1024];

    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                for _ in 0..20 {
                    cache.put(&key, &payload);
                }
            });
        }
    });

    assert_eq!(cache.get(&key), Some(payload));
    assert!(stage_files(&dir).is_empty(), "no stage may be left behind");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cache_get_returns_none_for_missing_entry() {
    let dir = fresh_temp_dir("missing");
    let cache = StageCache::new(&dir).expect("create cache dir");
    let key = CacheKey::new("sh_volume", 2, b"never-written");

    assert!(cache.get(&key).is_none());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cache_detects_corrupted_entry() {
    let dir = fresh_temp_dir("corrupt");
    let cache = StageCache::new(&dir).expect("create cache dir");
    let key = CacheKey::new("lightmap", 1, b"corrupt-case");

    // Write garbage straight into the entry path so the header and hash
    // checks both fail.
    let entry_path = dir.join(key.as_filename());
    fs::write(&entry_path, b"not a valid cache entry payload").expect("write garbage");

    assert!(cache.get(&key).is_none());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cache_uses_a_u64_payload_length_and_rejects_legacy_entries() {
    let dir = fresh_temp_dir("u64_length");
    let cache = StageCache::new(&dir).expect("create cache dir");
    let key = CacheKey::new("shadowmask_atlas", 1, b"large-entry");
    let path = dir.join(key.as_filename());

    // A pre-v2 `u32 length + hash + payload` entry must be a safe miss,
    // rather than being decoded as a huge u64 payload length.
    fs::write(&path, [0u8; 4 + HASH_BYTES]).expect("write legacy header");
    assert!(cache.get(&key).is_none());

    cache.put(&key, b"payload");
    let encoded = fs::read(&path).expect("read v2 entry");
    assert_eq!(&encoded[..ENTRY_MAGIC.len()], ENTRY_MAGIC);
    let length_start = ENTRY_MAGIC.len();
    let length_end = length_start + LENGTH_PREFIX_BYTES;
    assert_eq!(
        u64::from_le_bytes(encoded[length_start..length_end].try_into().unwrap()),
        7
    );
    assert_eq!(cache.get(&key), Some(b"payload".to_vec()));

    let _ = fs::remove_dir_all(&dir);
}

/// Overwrite an entry's mtime so prune-ordering tests are deterministic
/// instead of depending on wall-clock write order.
///
/// Opened for writing, not with `File::open`: Windows refuses to set a file
/// time through a read-only handle.
fn set_mtime(path: &Path, t: SystemTime) {
    fs::OpenOptions::new()
        .write(true)
        .open(path)
        .expect("open entry for writing to set mtime")
        .set_modified(t)
        .expect("set mtime");
}

#[test]
fn prune_evicts_oldest_written_until_under_budget() {
    let dir = fresh_temp_dir("prune_oldest_written");
    let cache = StageCache::new(&dir).expect("create cache dir");

    // Three 100-byte entries with distinct ages: a oldest, c newest.
    let payload = vec![0u8; 100];
    let entry_len = (HEADER_BYTES + payload.len()) as u64;
    let now = SystemTime::now();
    for (label, age_secs) in [("a", 300u64), ("b", 200), ("c", 100)] {
        let key = CacheKey::new("lightmap_layer", 1, label.as_bytes());
        cache.put(&key, &payload);
        set_mtime(
            &dir.join(key.as_filename()),
            now - std::time::Duration::from_secs(age_secs),
        );
    }

    // Budget fits two entries but not three: the oldest (a) must go.
    cache.prune_to_budget(entry_len * 2 + 10);

    let a = CacheKey::new("lightmap_layer", 1, b"a");
    let b = CacheKey::new("lightmap_layer", 1, b"b");
    let c = CacheKey::new("lightmap_layer", 1, b"c");
    assert!(cache.get(&a).is_none(), "oldest entry must be evicted");
    assert!(cache.get(&b).is_some(), "newer entry must survive");
    assert!(cache.get(&c).is_some(), "newest entry must survive");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn prune_is_noop_when_under_budget() {
    let dir = fresh_temp_dir("prune_noop");
    let cache = StageCache::new(&dir).expect("create cache dir");
    let key = CacheKey::new("kept_stage", 1, b"keep-me");
    cache.put(&key, b"payload");

    cache.prune_to_budget(DEFAULT_MAX_BYTES);

    assert!(
        cache.get(&key).is_some(),
        "entry must survive when total is under budget"
    );
    let _ = fs::remove_dir_all(&dir);
}

/// A hit is recorded in the build's use journal through its one read
/// handle: the entry's mtime is left alone, and the next build's prune
/// spares it even though it is the oldest entry in the directory.
#[test]
fn get_hit_is_recorded_without_touching_the_entry() {
    let dir = fresh_temp_dir("hit_recorded");
    let input = dir.join("map.map");
    let payload = vec![0u8; 100];
    let old = CacheKey::new("lightmap_layer", 1, b"old");
    let new = CacheKey::new("lightmap_layer", 1, b"new");
    {
        let seed = StageCache::new(&dir).expect("create cache dir");
        seed.put(&old, &payload);
        seed.put(&new, &payload);
    }
    let stale = SystemTime::now() - std::time::Duration::from_secs(3600);
    set_mtime(&dir.join(old.as_filename()), stale);

    let build = StageCache::open_for_build(&dir, &input, u64::MAX).expect("open build");
    assert!(build.get(&old).is_some(), "warm-up read must hit");
    let after = fs::metadata(dir.join(old.as_filename()))
        .and_then(|metadata| metadata.modified())
        .expect("entry mtime");
    assert_eq!(after, stale, "a hit must not touch the entry");
    build.finish_successful_build(u64::MAX);

    let next = StageCache::open_for_build(&dir, &input, 0).expect("open next build");
    assert!(
        next.get(&old).is_some(),
        "the recorded hit must survive the prune"
    );
    assert!(
        next.get(&new).is_none(),
        "the unrecorded entry must be evicted"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn prune_skips_in_flight_tmp_files() {
    let dir = fresh_temp_dir("prune_tmp");
    let cache = StageCache::new(&dir).expect("create cache dir");

    // Simulate an in-flight `put` stage file that prune must not touch.
    let tmp = dir.join("deadbeef.tmp");
    fs::write(&tmp, vec![0u8; 4096]).expect("write tmp stage");

    // Budget 0 forces eviction of everything prune is willing to delete.
    cache.prune_to_budget(0);

    assert!(
        tmp.is_file(),
        "a young .tmp stage file must be left untouched"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn prune_deletes_stale_tmp_stages_and_counts_young_ones() {
    let dir = fresh_temp_dir("prune_stale_tmp");
    let cache = StageCache::new(&dir).expect("create cache dir");
    let payload = vec![0u8; 100];
    let entry_len = (HEADER_BYTES + payload.len()) as u64;
    let key = CacheKey::new("lightmap_layer", 1, b"entry");
    cache.put(&key, &payload);

    // Debris from a killed build: older than the stale-stage age.
    let stale = dir.join("deadbeef.1-0.tmp");
    fs::write(&stale, vec![0u8; 4096]).expect("write stale stage");
    set_mtime(
        &stale,
        SystemTime::now() - STALE_STAGE_AGE - Duration::from_secs(60),
    );
    // A live write: young, so left alone, but it occupies the directory.
    let young = dir.join("cafef00d.2-1.tmp");
    fs::write(&young, vec![0u8; 4096]).expect("write young stage");

    // The entry alone fits this budget; entry plus the young stage does not.
    cache.prune_to_budget(entry_len + 10);

    assert!(!stale.exists(), "a stale stage must be deleted");
    assert!(young.is_file(), "a young stage must be left untouched");
    assert!(
        cache.get(&key).is_none(),
        "the young stage counts toward the total, so the entry is evicted"
    );
    let _ = fs::remove_dir_all(&dir);
}

/// Child half of the killed-write case: when the parent sets this
/// variable, stage a partial entry, signal, and wait to be killed.
const KILL_CHILD_ENV: &str = "POSTRETRO_CACHE_KILL_CHILD_DIR";

#[test]
fn cache_kill_child_writer() {
    let Some(dir) = std::env::var_os(KILL_CHILD_ENV) else {
        return;
    };
    let dir = PathBuf::from(dir);
    let cache = StageCache::new(&dir).expect("child cache dir");
    let key = CacheKey::new("lightmap_layer", 1, b"killed");
    cache.put_streamed(&key, 4096, |writer| {
        writer.write_all(&[7; 1024])?;
        writer.flush()?;
        fs::write(dir.join("child-is-mid-write"), b"")?;
        loop {
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
    });
    unreachable!("the parent kills the child mid-write");
}

// Regression guard: durability is by verification, not sync. A deleted,
// truncated, or zeroed entry, or a write killed before it published, reads
// back as a miss, never as a wrong hit.
#[test]
fn cache_deleted_truncated_or_killed_entry_is_a_miss() {
    let dir = fresh_temp_dir("durability_guard");
    let cache = StageCache::new(&dir).expect("create cache dir");
    let payload = vec![42u8; 4096];

    let deleted = CacheKey::new("lightmap_layer", 1, b"deleted");
    cache.put(&deleted, &payload);
    fs::remove_file(dir.join(deleted.as_filename())).expect("delete entry");
    assert!(cache.get(&deleted).is_none(), "a deleted entry must miss");

    let truncated = CacheKey::new("lightmap_layer", 1, b"truncated");
    cache.put(&truncated, &payload);
    let path = dir.join(truncated.as_filename());
    for keep in [HEADER_BYTES as u64 + 100, HEADER_BYTES as u64 - 1, 0] {
        fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .expect("open entry")
            .set_len(keep)
            .expect("truncate entry");
        assert!(
            cache.get(&truncated).is_none(),
            "truncated to {keep} must miss"
        );
    }

    // Power loss after the rename can leave a right-length file whose
    // payload never reached disk (zeros). Magic, length, and file size all
    // still agree, so only the blake3 check can reject it.
    let zeroed = CacheKey::new("lightmap_layer", 1, b"zeroed");
    cache.put(&zeroed, &payload);
    let zeroed_path = dir.join(zeroed.as_filename());
    let mut bytes = fs::read(&zeroed_path).expect("read entry");
    let original_len = bytes.len();
    bytes[HEADER_BYTES + 10..HEADER_BYTES + 200].fill(0);
    fs::write(&zeroed_path, &bytes).expect("overwrite payload with zeros");
    assert_eq!(
        fs::metadata(&zeroed_path).expect("stat entry").len(),
        original_len as u64,
        "the zeroed entry keeps its length"
    );
    assert!(
        cache.get(&zeroed).is_none(),
        "a right-length entry with a zeroed payload must miss on the hash"
    );

    let child_dir = dir.join("killed");
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "cache::tests::cache_kill_child_writer",
            "--exact",
            "--nocapture",
        ])
        .env(KILL_CHILD_ENV, &child_dir)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn child writer");
    let marker = child_dir.join("child-is-mid-write");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !marker.exists() {
        assert!(
            std::time::Instant::now() < deadline,
            "child never reached its mid-write point"
        );
        if let Some(status) = child.try_wait().expect("poll child") {
            panic!("child exited before the kill: {status}");
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    child.kill().expect("kill child mid-write");
    child.wait().expect("reap child");
    let killed = CacheKey::new("lightmap_layer", 1, b"killed");
    let reopened = StageCache::new(&child_dir).expect("reopen cache after kill");
    assert!(reopened.get(&killed).is_none(), "a killed write must miss");
    assert!(
        !child_dir.join(killed.as_filename()).exists(),
        "a killed write must not publish its entry"
    );

    let _ = fs::remove_dir_all(&dir);
}

/// Flat-directory cost: per-op `put` and `get` time at 1k to 150k entries
/// in one directory. Prints; asserts nothing. Set
/// `POSTRETRO_CACHE_MEASURE_DIR` to measure on the volume a bake uses;
/// real-time antivirus scanning of new files dominates if it covers it.
#[test]
#[ignore = "writes ~150k cache entries; run on demand"]
fn measure_flat_cache_dir_op_cost() {
    const SAMPLE: usize = 1000;
    let dir = std::env::var_os("POSTRETRO_CACHE_MEASURE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| fresh_temp_dir("flat_dir_cost"));
    let _ = fs::remove_dir_all(&dir);
    let cache = StageCache::new(&dir).expect("create cache dir");
    let payload = vec![3u8; 14 * 1024];
    let mut written = 0usize;
    for target in [SAMPLE, 10_000, 50_000, 150_000] {
        while written + SAMPLE < target {
            let key = CacheKey::new("measure", 1, &(written as u64).to_le_bytes());
            cache.put(&key, &payload);
            written += 1;
        }
        let started = std::time::Instant::now();
        for i in 0..SAMPLE {
            let key = CacheKey::new("measure", 1, &((written + i) as u64).to_le_bytes());
            cache.put(&key, &payload);
        }
        let put = started.elapsed() / SAMPLE as u32;
        let started = std::time::Instant::now();
        for i in 0..SAMPLE {
            let key = CacheKey::new("measure", 1, &((written + i) as u64).to_le_bytes());
            assert!(cache.get(&key).is_some());
        }
        let get = started.elapsed() / SAMPLE as u32;
        written += SAMPLE;
        eprintln!("[flat-dir] {written} entries: put {put:?}/op, get {get:?}/op");
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn find_workspace_root_locates_cargo_toml() {
    // CARGO_MANIFEST_DIR points at the level-compiler crate; src/ is a
    // child of that. Searching from src/ should find the crate manifest
    // (the first Cargo.toml encountered while walking up).
    let start = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let root = find_workspace_root(&start).expect("workspace root should be found");
    assert!(root.join("Cargo.toml").is_file());
}
