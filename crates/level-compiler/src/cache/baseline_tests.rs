// Full-content-key writes and baseline lookup by entry identity: the cache contract's unit tests.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use super::{CacheKey, EntryIdentity, StageCache, hex_encode};

const STAGE: &str = "baseline_test";
const EPOCH: u32 = 7;

fn fresh_temp_dir(label: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nonce = COUNTER.fetch_add(1, Ordering::Relaxed);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "postretro_baseline_test_{label}_{stamp}_{nonce}_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    dir
}

/// A light's identity under the current stage version and epoch.
fn light(version: u32, epoch: u32) -> EntryIdentity {
    EntryIdentity::new(STAGE, version, epoch, b"light 3")
}

/// The full content key of what an entry holds: here, its payload.
fn content_key(version: u32, content: &[u8]) -> CacheKey {
    CacheKey::new(STAGE, version, content)
}

fn decode_any(bytes: Vec<u8>) -> Option<Vec<u8>> {
    Some(bytes)
}

fn entry_file(dir: &Path, key: &CacheKey) -> PathBuf {
    dir.join(key.as_filename())
}

/// Every entry is written under the full content key of what it holds: an
/// exact match hits, so reverting to an earlier content is a hit, not a
/// diff.
#[test]
fn full_content_key_writes_make_a_revert_an_exact_hit() {
    let dir = fresh_temp_dir("revert_hit");
    let cache = StageCache::new(&dir).unwrap();
    let identity = light(1, EPOCH);
    let before = content_key(1, b"before edit");
    let after = content_key(1, b"after edit");
    cache.put_identified(&before, &identity, b"before edit");
    cache.put_identified(&after, &identity, b"after edit");

    assert_eq!(
        cache.get_identified(&before, &identity),
        Some(b"before edit".to_vec()),
        "the revert's content key still holds the pre-edit entry"
    );
    let _ = fs::remove_dir_all(&dir);
}

/// A miss finds the nearest baseline under its identity, diffs against it,
/// and writes a new entry; the baseline's file is never rewritten, and the
/// new entry becomes the next miss's baseline.
#[test]
fn a_miss_diffs_against_its_baseline_and_writes_a_new_entry_leaving_it_untouched() {
    let dir = fresh_temp_dir("never_mutated");
    let cache = StageCache::new(&dir).unwrap();
    let identity = light(1, EPOCH);
    let cold = content_key(1, b"cold");
    cache.put_identified(&cold, &identity, b"cold");
    let cold_bytes = fs::read(entry_file(&dir, &cold)).unwrap();

    let warm = content_key(1, b"cold + edit");
    assert!(cache.get_identified(&warm, &identity).is_none());
    let baseline = cache
        .find_baseline(&identity, decode_any)
        .expect("the cold entry is the baseline");
    assert_eq!(baseline.value, b"cold");
    assert_eq!(hex_encode(&baseline.digest), cold.as_filename());
    let mut patched = baseline.value.clone();
    patched.extend_from_slice(b" + edit");
    cache.put_identified(&warm, &identity, &patched);

    assert_eq!(
        fs::read(entry_file(&dir, &cold)).unwrap(),
        cold_bytes,
        "the baseline's file is byte-identical after the warm write"
    );
    assert_eq!(cache.get(&cold), Some(b"cold".to_vec()));
    assert_eq!(cache.get(&warm), Some(b"cold + edit".to_vec()));
    assert_eq!(
        cache.find_baseline(&identity, decode_any).unwrap().value,
        b"cold + edit",
        "the new entry is the next miss's nearest baseline"
    );
    let _ = fs::remove_dir_all(&dir);
}

/// Nearest is most recently written or hit: after a revert hits the
/// pre-edit entry, the next edit diffs against it, not the later write.
#[test]
fn nearest_baseline_is_the_entry_most_recently_written_or_hit() {
    let dir = fresh_temp_dir("nearest");
    let cache = StageCache::new(&dir).unwrap();
    let identity = light(1, EPOCH);
    let a = content_key(1, b"A");
    let b = content_key(1, b"B");
    cache.put_identified(&a, &identity, b"A");
    cache.put_identified(&b, &identity, b"B");
    assert_eq!(
        cache.find_baseline(&identity, decode_any).unwrap().value,
        b"B"
    );

    assert!(cache.get_identified(&a, &identity).is_some(), "revert hits");
    assert_eq!(
        cache.find_baseline(&identity, decode_any).unwrap().value,
        b"A",
        "the revert's hit makes A the nearest baseline"
    );
    let _ = fs::remove_dir_all(&dir);
}

/// R1: an entry written under an older stage version never serves as a
/// baseline, though its file is intact.
#[test]
fn baseline_from_a_stale_stage_version_never_serves() {
    let dir = fresh_temp_dir("stale_version");
    let cache = StageCache::new(&dir).unwrap();
    let old = content_key(1, b"v1 payload");
    cache.put_identified(&old, &light(1, EPOCH), b"v1 payload");

    assert!(cache.find_baseline(&light(2, EPOCH), decode_any).is_none());
    assert!(
        cache.get(&old).is_some(),
        "the stale entry is intact, yet unused"
    );
    let _ = fs::remove_dir_all(&dir);
}

/// R1: a truncated or corrupt baseline never serves; the next newest valid
/// one does, and with none valid the miss bakes whole.
#[test]
fn corrupt_or_truncated_baseline_never_serves_and_an_older_valid_one_does() {
    let dir = fresh_temp_dir("corrupt_baseline");
    let cache = StageCache::new(&dir).unwrap();
    let identity = light(1, EPOCH);
    let older = content_key(1, b"older");
    let newer = content_key(1, b"newer");
    let newest = content_key(1, b"newest");
    cache.put_identified(&older, &identity, b"older");
    cache.put_identified(&newer, &identity, b"newer");
    cache.put_identified(&newest, &identity, b"newest");

    // Truncated mid-payload, and a right-length payload with flipped bytes.
    let truncated = entry_file(&dir, &newest);
    let len = fs::metadata(&truncated).unwrap().len();
    fs::OpenOptions::new()
        .write(true)
        .open(&truncated)
        .unwrap()
        .set_len(len - 2)
        .unwrap();
    let corrupt = entry_file(&dir, &newer);
    let mut bytes = fs::read(&corrupt).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0xff;
    fs::write(&corrupt, bytes).unwrap();

    assert_eq!(
        cache.find_baseline(&identity, decode_any).unwrap().value,
        b"older"
    );

    fs::remove_file(entry_file(&dir, &older)).unwrap();
    assert!(
        cache.find_baseline(&identity, decode_any).is_none(),
        "with no valid baseline the miss bakes whole"
    );
    let _ = fs::remove_dir_all(&dir);
}

/// A baseline whose payload the stage cannot decode (another format under
/// the same version) is skipped like a corrupt one.
#[test]
fn baseline_the_stage_cannot_decode_is_skipped() {
    let dir = fresh_temp_dir("undecodable");
    let cache = StageCache::new(&dir).unwrap();
    let identity = light(1, EPOCH);
    cache.put_identified(&content_key(1, b"good"), &identity, b"good");
    cache.put_identified(&content_key(1, b"bad"), &identity, b"bad");

    let found = cache.find_baseline(&identity, |bytes| (bytes != b"bad").then_some(bytes));
    assert_eq!(found.unwrap().value, b"good");
    let _ = fs::remove_dir_all(&dir);
}

/// R2: an entry from another tracer epoch never serves as a baseline.
#[test]
fn baseline_from_another_tracer_epoch_never_serves() {
    let dir = fresh_temp_dir("other_epoch");
    let cache = StageCache::new(&dir).unwrap();
    cache.put_identified(
        &content_key(1, b"old epoch"),
        &light(1, EPOCH),
        b"old epoch",
    );

    assert!(
        cache
            .find_baseline(&light(1, EPOCH + 1), decode_any)
            .is_none()
    );
    assert!(cache.find_baseline(&light(1, EPOCH), decode_any).is_some());
    let _ = fs::remove_dir_all(&dir);
}

/// R2 seam: a handle that simulates an epoch bump finds no entry and no
/// baseline written before it, with the identity's epoch unchanged in the
/// stage's code, while an unbumped handle still hits.
#[test]
fn simulated_epoch_bump_hits_no_entry_and_serves_no_baseline() {
    let dir = fresh_temp_dir("epoch_override");
    let cache = StageCache::new(&dir).unwrap();
    let identity = light(1, EPOCH);
    let key = content_key(1, b"pre-bump");
    cache.put_identified(&key, &identity, b"pre-bump");

    let bumped = StageCache::new(&dir)
        .unwrap()
        .with_tracer_epoch_override(EPOCH + 1);
    assert!(bumped.get_identified(&key, &identity).is_none());
    assert!(bumped.find_baseline(&identity, decode_any).is_none());

    bumped.put_identified(&key, &identity, b"post-bump");
    assert_eq!(bumped.get(&key), Some(b"post-bump".to_vec()));
    assert_eq!(cache.get(&key), Some(b"pre-bump".to_vec()));
    let _ = fs::remove_dir_all(&dir);
}

/// An identity hit every build keeps a bounded index that still names the
/// newest entry.
#[test]
fn identity_index_stays_bounded_and_keeps_the_newest() {
    let dir = fresh_temp_dir("index_bound");
    let cache = StageCache::new(&dir).unwrap();
    let identity = light(1, EPOCH);
    let stable = content_key(1, b"stable");
    cache.put_identified(&stable, &identity, b"stable");
    for _ in 0..200 {
        assert!(cache.get_identified(&stable, &identity).is_some());
    }
    let last = content_key(1, b"last");
    cache.put_identified(&last, &identity, b"last");

    let index = fs::read_dir(dir.join(super::identity::BASELINES_DIR))
        .unwrap()
        .flatten()
        .map(|entry| entry.metadata().unwrap().len())
        .max()
        .unwrap();
    assert!(index <= 64 * 40, "index is {index} bytes");
    assert_eq!(
        cache.find_baseline(&identity, decode_any).unwrap().value,
        b"last"
    );
    let _ = fs::remove_dir_all(&dir);
}

/// A torn tail from an interrupted append is cut before the next record, so
/// every record stays on its 40-byte boundary and reads back whole.
#[test]
fn a_torn_index_tail_is_cut_before_the_next_append() {
    use std::io::Write;
    let dir = fresh_temp_dir("index_torn");
    let cache = StageCache::new(&dir).unwrap();
    let identity = light(1, EPOCH);
    let first = content_key(1, b"first");
    cache.put_identified(&first, &identity, b"first");

    let index = fs::read_dir(dir.join(super::identity::BASELINES_DIR))
        .unwrap()
        .flatten()
        .next()
        .unwrap()
        .path();
    fs::OpenOptions::new()
        .append(true)
        .open(&index)
        .unwrap()
        .write_all(&[0xAB; 17])
        .unwrap();

    let second = content_key(1, b"second");
    cache.put_identified(&second, &identity, b"second");

    let len = fs::metadata(&index).unwrap().len();
    assert_eq!(len % 40, 0, "index is {len} bytes");
    assert_eq!(len, 2 * 40);
    assert_eq!(
        cache.find_baseline(&identity, decode_any).unwrap().value,
        b"second"
    );
    let _ = fs::remove_dir_all(&dir);
}

/// The map identity is the input's file name, so two worktrees of one map
/// on one cache share map-scoped baselines.
#[test]
fn map_identity_is_the_input_file_name_not_its_path() {
    let dir = fresh_temp_dir("map_identity");
    let first = dir.join("worktree-a").join("street.map");
    let second = dir.join("worktree-b").join("street.map");
    for map in [&first, &second] {
        fs::create_dir_all(map.parent().unwrap()).unwrap();
        fs::write(map, b"// map").unwrap();
    }
    let cache_dir = dir.join("cache");
    let a = StageCache::open_for_build(&cache_dir, &first, u64::MAX).unwrap();
    let b = StageCache::open_for_build(&cache_dir, &second, u64::MAX).unwrap();
    assert_eq!(a.map_identity(), b"street.map");
    assert_eq!(a.map_identity(), b.map_identity());

    let identity = EntryIdentity::new(STAGE, 1, EPOCH, a.map_identity());
    a.put_identified(&content_key(1, b"worktree a"), &identity, b"worktree a");
    let identity_b = EntryIdentity::new(STAGE, 1, EPOCH, b.map_identity());
    assert_eq!(
        b.find_baseline(&identity_b, decode_any).unwrap().value,
        b"worktree a"
    );
    let _ = fs::remove_dir_all(&dir);
}

/// Marking an identified entry used without reading it: a present entry is
/// counted in this build's use set and becomes its identity's nearest
/// baseline, as a hit would; a missing one is reported absent and left
/// alone. Neither rewrites the entry's file.
#[test]
fn mark_used_identified_files_a_present_entry_as_used_and_nearest() {
    let dir = fresh_temp_dir("mark_used_identified");
    let writer = StageCache::new(&dir).unwrap();
    let identity = light(1, EPOCH);
    let a = content_key(1, b"A");
    let b = content_key(1, b"B");
    writer.put_identified(&a, &identity, b"A");
    writer.put_identified(&b, &identity, b"B");
    drop(writer);
    let a_bytes = fs::read(entry_file(&dir, &a)).unwrap();

    let cache = StageCache::new(&dir).unwrap();
    assert!(cache.test_live_entry_names().is_empty());
    assert!(cache.mark_used_identified(&a, &identity), "A is present");
    assert!(
        cache.test_live_entry_names().contains(&a.as_filename()),
        "A counts as this build's use"
    );
    assert_eq!(
        cache.find_baseline(&identity, decode_any).unwrap().value,
        b"A",
        "marking A makes it the nearest baseline, as a hit would"
    );
    assert_eq!(
        fs::read(entry_file(&dir, &a)).unwrap(),
        a_bytes,
        "A untouched"
    );

    let missing = content_key(1, b"never written");
    assert!(!cache.mark_used_identified(&missing, &identity));
    assert!(
        !cache
            .test_live_entry_names()
            .contains(&missing.as_filename())
    );
    assert!(
        !entry_file(&dir, &missing).exists(),
        "a missing entry stays missing"
    );
    assert_eq!(
        cache.find_baseline(&identity, decode_any).unwrap().value,
        b"A",
        "a missing entry never becomes the nearest baseline"
    );
    let _ = fs::remove_dir_all(&dir);
}

/// A baseline-only read validates like a get but is never this build's use
/// and never makes the entry nearest; the entry's file is not rewritten. A
/// corrupt entry reads as `None`.
#[test]
fn read_baseline_entry_records_no_use_and_mutates_nothing() {
    let dir = fresh_temp_dir("read_baseline_entry");
    let writer = StageCache::new(&dir).unwrap();
    let identity = light(1, EPOCH);
    let a = content_key(1, b"A");
    let b = content_key(1, b"B");
    writer.put_identified(&a, &identity, b"A");
    writer.put_identified(&b, &identity, b"B");
    drop(writer);
    let a_bytes = fs::read(entry_file(&dir, &a)).unwrap();

    let cache = StageCache::new(&dir).unwrap();
    assert_eq!(cache.read_baseline_entry(&a), Some(b"A".to_vec()));
    assert!(
        cache.test_live_entry_names().is_empty(),
        "a baseline read is never this build's use"
    );
    assert_eq!(
        cache.find_baseline(&identity, decode_any).unwrap().value,
        b"B",
        "a baseline read does not make its entry nearest"
    );
    assert_eq!(
        fs::read(entry_file(&dir, &a)).unwrap(),
        a_bytes,
        "A untouched"
    );

    let mut corrupt = a_bytes.clone();
    let last = corrupt.len() - 1;
    corrupt[last] ^= 0xff;
    fs::write(entry_file(&dir, &a), &corrupt).unwrap();
    assert_eq!(
        cache.read_baseline_entry(&a),
        None,
        "a corrupt entry never serves"
    );
    assert_eq!(
        cache.read_baseline_entry(&content_key(1, b"never written")),
        None
    );
    let _ = fs::remove_dir_all(&dir);
}
