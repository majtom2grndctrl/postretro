// The reflection-probe category: parts round-trip and tally, evict records first and least recently used first, and stay out of the main budget and the SH ray-record ceiling.
// See: context/lib/build_pipeline.md §Build Cache (Eviction)

use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use super::*;

fn key(name: &str) -> CacheKey {
    CacheKey::new("reflection_probe_test", 1, name.as_bytes())
}

/// Incompressible bytes, so a part's size on disk tracks its payload.
fn payload(len: usize, seed: u8) -> Vec<u8> {
    let mut state = 0x9E37_79B9u32 ^ u32::from(seed);
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as u8
        })
        .collect()
}

fn age(cache: &StageCache, part: ProbePart, key: &CacheKey, seconds: u64) {
    let path = cache.probe_part_path(part, key);
    let file = fs::File::options().append(true).open(&path).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(seconds))
        .unwrap();
}

fn map(dir: &Path) -> std::path::PathBuf {
    let map = dir.join("level.map");
    fs::write(&map, "// map").unwrap();
    map
}

#[test]
fn a_part_round_trips_and_tallies_its_reads_and_writes() {
    let dir = tempfile::tempdir().unwrap();
    let cache = StageCache::new(dir.path()).unwrap();
    let bytes = payload(10_000, 1);
    for part in ProbePart::ALL {
        assert!(cache.get_probe_part(part, &key("a")).is_none());
        assert!(cache.put_probe_part(part, &key("a"), &bytes));
        assert_eq!(cache.get_probe_part(part, &key("a")), Some(bytes.clone()));
        let tally = cache.probe_part_tally(part);
        assert_eq!((tally.reads, tally.writes), (1, 1), "{part:?}");
        assert_eq!(tally.read_bytes, tally.written_bytes, "{part:?}");
        assert!(tally.written_bytes >= bytes.len() as u64, "{part:?}");
    }
    assert!(cache.remove_probe_part(ProbePart::Records, &key("a")));
    assert!(
        cache
            .get_probe_part(ProbePart::Records, &key("a"))
            .is_none()
    );
    assert!(cache.get_probe_part(ProbePart::Entry, &key("a")).is_some());
}

#[test]
fn touch_refreshes_without_reading_and_superseded_parts_go() {
    let dir = tempfile::tempdir().unwrap();
    let cache = StageCache::new(dir.path()).unwrap();
    assert!(!cache.touch_probe_part(ProbePart::Geometry, &key("g")));
    assert!(cache.put_probe_part(ProbePart::Geometry, &key("g"), &payload(100, 2)));
    age(&cache, ProbePart::Geometry, &key("g"), 3600);
    assert!(cache.touch_probe_part(ProbePart::Geometry, &key("g")));
    let modified = fs::metadata(cache.probe_part_path(ProbePart::Geometry, &key("g")))
        .unwrap()
        .modified()
        .unwrap();
    assert!(
        modified > SystemTime::now() - Duration::from_secs(60),
        "touch refreshed the mtime"
    );
    assert_eq!(
        cache.probe_part_tally(ProbePart::Geometry).reads,
        0,
        "touch reads nothing"
    );
    cache.remove_superseded_probe_part(ProbePart::Geometry, &key("g"));
    assert!(!cache.touch_probe_part(ProbePart::Geometry, &key("g")));
}

#[test]
fn the_probe_budget_is_the_sweeps_else_the_default() {
    let dir = tempfile::tempdir().unwrap();
    let cache = StageCache::new(dir.path()).unwrap();
    assert_eq!(cache.probe_budget(), DEFAULT_PROBE_MAX_BYTES);
    cache.prune_probe_parts(1 << 20);
    assert_eq!(cache.probe_budget(), 1 << 20);
}

#[test]
fn records_evict_before_entries_and_summaries_least_recently_used_first() {
    let dir = tempfile::tempdir().unwrap();
    let cache = StageCache::new(dir.path()).unwrap();
    let bytes = payload(20_000, 2);
    // Records are the newest parts, entries and summaries older.
    for (name, part, seconds) in [
        ("old-entry", ProbePart::Entry, 400),
        ("used-entry", ProbePart::Entry, 300),
        ("summary", ProbePart::Summary, 200),
        ("record-a", ProbePart::Records, 20),
        ("record-b", ProbePart::Records, 10),
    ] {
        cache.put_probe_part(part, &key(name), &bytes);
        age(&cache, part, &key(name), seconds);
    }
    // A read refreshes: the used entry is now the most recent.
    assert!(
        cache
            .get_probe_part(ProbePart::Entry, &key("used-entry"))
            .is_some()
    );
    let one = cache.probe_category_bytes() / 5;

    // Room for three parts: both records go first.
    cache.prune_probe_parts(3 * one);
    assert!(
        cache
            .get_probe_part(ProbePart::Records, &key("record-a"))
            .is_none()
    );
    assert!(
        cache
            .get_probe_part(ProbePart::Records, &key("record-b"))
            .is_none()
    );
    assert!(
        cache
            .get_probe_part(ProbePart::Entry, &key("old-entry"))
            .is_some()
    );

    // Room for one: the least recently used entry and summary go.
    for (name, part, seconds) in [
        ("old-entry", ProbePart::Entry, 400),
        ("summary", ProbePart::Summary, 200),
    ] {
        age(&cache, part, &key(name), seconds);
    }
    cache.prune_probe_parts(one);
    assert!(
        cache
            .get_probe_part(ProbePart::Entry, &key("used-entry"))
            .is_some()
    );
    assert!(
        cache
            .get_probe_part(ProbePart::Entry, &key("old-entry"))
            .is_none()
    );
    assert!(
        cache
            .get_probe_part(ProbePart::Summary, &key("summary"))
            .is_none()
    );
}

// Probe parts count against their own budget only: the main sweep neither
// counts nor evicts them, and filling the category moves no SH ray-record
// ceiling. A regular entry of the same size, the positive control, does.
#[test]
fn the_probe_category_stays_out_of_the_main_budget_and_the_ray_record_ceiling() {
    let dir = tempfile::tempdir().unwrap();
    let map = map(dir.path());
    let cache_dir = dir.path().join("cache");
    let budget = 1 << 30;
    let bytes = payload(200_000, 3);

    let ceiling_after = |write: &dyn Fn(&StageCache)| {
        let build = StageCache::open_for_build(&cache_dir, &map, u64::MAX).unwrap();
        write(&build);
        build.finish_successful_build(u64::MAX);
        StageCache::open_for_build(&cache_dir, &map, u64::MAX)
            .unwrap()
            .ray_record_ceiling(budget)
    };
    let before = ceiling_after(&|_| {});
    let with_parts = ceiling_after(&|cache| {
        for i in 0..8u8 {
            for part in ProbePart::ALL {
                cache.put_probe_part(part, &key(&format!("p{i}")), &bytes);
            }
        }
    });
    assert_eq!(
        with_parts.spared, before.spared,
        "probe parts are never spared"
    );
    assert_eq!(with_parts.ceiling, before.ceiling);
    let with_entry = ceiling_after(&|cache| cache.put(&key("regular"), &bytes));
    assert!(with_entry.spared > before.spared, "the control counts");

    // The probe sweep to zero leaves every other entry.
    let probe_sweep = StageCache::new(&cache_dir).unwrap();
    probe_sweep.prune_probe_parts(0);
    assert_eq!(probe_sweep.probe_category_bytes(), 0);
    assert!(
        probe_sweep.get(&key("regular")).is_some(),
        "no other stage's entry goes"
    );
    for i in 0..8u8 {
        for part in ProbePart::ALL {
            probe_sweep.put_probe_part(part, &key(&format!("p{i}")), &bytes);
        }
    }

    // A main sweep to zero leaves every probe part.
    let sweep = StageCache::open_for_build(&cache_dir, &map, 0).unwrap();
    for i in 0..8u8 {
        for part in ProbePart::ALL {
            assert!(
                sweep.get_probe_part(part, &key(&format!("p{i}"))).is_some(),
                "{part:?} {i}"
            );
        }
    }
}
