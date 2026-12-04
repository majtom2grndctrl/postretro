// Sweep order, eviction reports, the ray-record ceiling and killed record writes, across maps.
// See: context/lib/build_pipeline.md §Build Cache (Eviction, Local-edit locality)

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use log::Level;
use postretro_test_log_capture::LogCapture;

use super::ray_records::chunk_dir;
use super::{
    CacheKey, ChunkRead, ChunkRef, EntryIdentity, HASH_BYTES, HEADER_BYTES, RayEvictionCost,
    RayRecordChunk, RayRecordManifest, RayRecordPrice, RayRecordVerdict, StageCache, hex_encode,
};

const PAYLOAD: usize = 1000;
const EPOCH: u32 = 7;

fn fresh_temp_dir(label: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nonce = COUNTER.fetch_add(1, Ordering::Relaxed);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "postretro_sweep_order_{label}_{stamp}_{nonce}_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn map_file(root: &Path, name: &str) -> PathBuf {
    let path = root.join(name);
    fs::write(&path, b"// map").unwrap();
    path
}

fn entry_key(name: &str) -> CacheKey {
    CacheKey::new("sweep_test", 1, name.as_bytes())
}

fn manifest_key(name: &str) -> CacheKey {
    CacheKey::new("sweep_test_records", 1, name.as_bytes())
}

fn sh_identity(cache: &StageCache) -> EntryIdentity {
    EntryIdentity::new("sweep_test_records", 1, EPOCH, cache.map_identity())
}

/// One chunk of 8 samples × 16 rays; `seed` makes it unique.
fn chunk(seed: u32) -> RayRecordChunk {
    let mut chunk = RayRecordChunk::new([seed as u8; HASH_BYTES], 4, 16);
    for sample in 0..8u32 {
        let records: Vec<u32> = (0..16).map(|ray| seed * 1000 + sample * 16 + ray).collect();
        chunk.push_sample(&(seed * 8 + sample).to_le_bytes(), &records);
    }
    chunk
}

/// One build of `map` the way prl-build opens one: sweep at `budget`, then
/// journal. `body` runs the build; success promotes its set.
fn build<T>(cache_dir: &Path, map: &Path, budget: u64, body: impl FnOnce(&StageCache) -> T) -> T {
    let cache = StageCache::open_for_build(cache_dir, map, budget).expect("open build");
    let out = body(&cache);
    cache.finish_successful_build(u64::MAX);
    out
}

/// Read every named entry, writing those that miss.
fn touch_entries(cache: &StageCache, names: &[&str]) {
    for name in names {
        if cache.get(&entry_key(name)).is_none() {
            cache.put(&entry_key(name), &[1; PAYLOAD]);
        }
    }
}

/// Write a manifest referencing `chunks` under `name`.
fn put_manifest(cache: &StageCache, name: &str, chunks: &[ChunkRef]) {
    cache.put_manifest(
        &manifest_key(name),
        &sh_identity(cache),
        &RayRecordManifest {
            chunks: chunks.to_vec(),
            body: name.as_bytes().to_vec(),
        },
    );
}

fn chunk_path(cache_dir: &Path, chunk: &ChunkRef) -> PathBuf {
    chunk_dir(cache_dir).join(hex_encode(&chunk.digest))
}

fn chunk_exists(cache_dir: &Path, chunk: &ChunkRef) -> bool {
    chunk_path(cache_dir, chunk).is_file()
}

fn set_age(path: &Path, seconds: u64) {
    fs::OpenOptions::new()
        .write(true)
        .open(path)
        .expect("open to age")
        .set_modified(SystemTime::now() - Duration::from_secs(seconds))
        .expect("age");
}

fn age_chunk(cache_dir: &Path, chunk: &ChunkRef, seconds: u64) {
    set_age(&chunk_path(cache_dir, chunk), seconds);
}

fn age_entry(cache_dir: &Path, key: &CacheKey, seconds: u64) {
    set_age(&cache_dir.join(key.as_filename()), seconds);
}

/// Every file the sweep counts: top-level entries, chunks and sidecars.
fn swept_total(cache_dir: &Path) -> u64 {
    let sizes = |dir: PathBuf| -> u64 {
        fs::read_dir(dir)
            .map(|files| {
                files
                    .flatten()
                    .filter(|file| file.path().is_file())
                    .map(|file| file.metadata().unwrap().len())
                    .sum()
            })
            .unwrap_or(0)
    };
    sizes(cache_dir.to_path_buf())
        + sizes(chunk_dir(cache_dir))
        + sizes(super::ray_records::refs_dir(cache_dir))
}

fn chunk_bytes(cache_dir: &Path, chunks: &[&ChunkRef]) -> u64 {
    chunks
        .iter()
        .map(|chunk| fs::metadata(chunk_path(cache_dir, chunk)).unwrap().len())
        .sum()
}

fn entry_bytes() -> u64 {
    (HEADER_BYTES + PAYLOAD) as u64
}

/// Read a manifest's chunks as a warm SH bake would, one at a time, and
/// count how each read.
fn read_all(cache: &StageCache, chunks: &[ChunkRef]) -> (usize, usize, usize) {
    let (mut served, mut evicted, mut other) = (0, 0, 0);
    for chunk in chunks {
        match cache.read_chunk(chunk) {
            ChunkRead::Served(_) => served += 1,
            ChunkRead::Evicted => evicted += 1,
            _ => other += 1,
        }
    }
    (served, evicted, other)
}

/// RW-20 (F11): after several warm edits leave orphaned chunks, a sweep that
/// must reclaim less than the orphans hold evicts no chunk the newest
/// manifest references, even when those are the oldest files in the cache.
#[test]
fn referenced_chunks_outlive_orphaned_chunks_of_earlier_edits() {
    let root = fresh_temp_dir("rw20");
    let cache_dir = root.join("cache");
    let map = map_file(&root, "a.map");

    let mut current: Vec<ChunkRef> = build(&cache_dir, &map, u64::MAX, |cache| {
        touch_entries(cache, &["a-lightmap"]);
        let chunks: Vec<_> = (0..4)
            .map(|s| cache.write_chunk(&chunk(s)).unwrap())
            .collect();
        put_manifest(cache, "a-cold", &chunks);
        chunks
    });
    let mut orphans = Vec::new();
    for edit in 1..=3usize {
        current = build(&cache_dir, &map, u64::MAX, |cache| {
            touch_entries(cache, &["a-lightmap"]);
            let baseline = cache.find_baseline_manifest(&sh_identity(cache)).unwrap();
            let mut chunks = baseline.value.chunks;
            orphans.push(chunks[edit]);
            chunks[edit] = cache.write_chunk(&chunk(100 + edit as u32)).unwrap();
            put_manifest(cache, &format!("a-edit-{edit}"), &chunks);
            chunks
        });
    }
    // The newest references are the oldest files; the orphans are young.
    for chunk in &current {
        age_chunk(&cache_dir, chunk, 10_000);
    }
    for chunk in &orphans {
        age_chunk(&cache_dir, chunk, 100);
    }
    let orphan_bytes = chunk_bytes(&cache_dir, &orphans.iter().collect::<Vec<_>>());
    // Orphaned manifests a-cold, a-edit-1, a-edit-2 are unspared entries too.
    let budget = swept_total(&cache_dir) - orphan_bytes / 2;

    build(&cache_dir, &map, budget, |cache| {
        for chunk in &current {
            assert!(
                chunk_exists(&cache_dir, chunk),
                "a referenced chunk was evicted"
            );
        }
        let baseline = cache.find_baseline_manifest(&sh_identity(cache)).unwrap();
        assert_eq!(baseline.value.chunks, current);
        assert_eq!(
            read_all(cache, &current),
            (4, 0, 0),
            "the next edit stays local"
        );
    });
    let _ = fs::remove_dir_all(&root);
}

/// RW-21 (F12): map B's orphaned chunks and entries, younger than map A's
/// referenced chunks, all go before any chunk A's newest build references,
/// though the sweep must reclaim more than A's own orphans hold.
#[test]
fn referenced_chunks_outlive_every_maps_orphaned_entries_and_chunks() {
    let root = fresh_temp_dir("rw21");
    let cache_dir = root.join("cache");
    let map_a = map_file(&root, "a.map");
    let map_b = map_file(&root, "b.map");

    let cold_a: Vec<ChunkRef> = build(&cache_dir, &map_a, u64::MAX, |cache| {
        touch_entries(cache, &["a-lightmap"]);
        let chunks: Vec<_> = (0..3)
            .map(|s| cache.write_chunk(&chunk(s)).unwrap())
            .collect();
        put_manifest(cache, "a-cold", &chunks);
        chunks
    });
    let current_a: Vec<ChunkRef> = build(&cache_dir, &map_a, u64::MAX, |cache| {
        touch_entries(cache, &["a-lightmap"]);
        let mut chunks = cold_a.clone();
        chunks[1] = cache.write_chunk(&chunk(50)).unwrap();
        put_manifest(cache, "a-edit", &chunks);
        chunks
    });
    let mut b_orphan_chunks = Vec::new();
    let mut b_chunks: Vec<ChunkRef> = build(&cache_dir, &map_b, u64::MAX, |cache| {
        touch_entries(cache, &["b-lightmap-0"]);
        let chunks: Vec<_> = (200..203)
            .map(|s| cache.write_chunk(&chunk(s)).unwrap())
            .collect();
        put_manifest(cache, "b-cold", &chunks);
        chunks
    });
    for edit in 1..=2u32 {
        b_chunks = build(&cache_dir, &map_b, u64::MAX, |cache| {
            // A lightmap edit re-keys B's entry, orphaning the old one.
            touch_entries(cache, &[format!("b-lightmap-{edit}").as_str()]);
            let mut chunks = b_chunks.clone();
            b_orphan_chunks.push(chunks[0]);
            chunks[0] = cache.write_chunk(&chunk(300 + edit)).unwrap();
            put_manifest(cache, &format!("b-edit-{edit}"), &chunks);
            chunks
        });
    }

    // A's references are older than every orphan of B.
    for chunk in &current_a {
        age_chunk(&cache_dir, chunk, 5_000);
    }
    age_chunk(&cache_dir, &cold_a[1], 6_000);
    age_entry(&cache_dir, &manifest_key("a-cold"), 6_000);
    for (age, chunk) in (100..).step_by(10).zip(&b_orphan_chunks) {
        age_chunk(&cache_dir, chunk, age);
    }
    for (age, name) in [(150, "b-lightmap-0"), (160, "b-lightmap-1")] {
        age_entry(&cache_dir, &entry_key(name), age);
    }
    for (age, name) in [(170, "b-cold"), (180, "b-edit-1")] {
        age_entry(&cache_dir, &manifest_key(name), age);
    }

    let a_orphans = chunk_bytes(&cache_dir, &[&cold_a[1]]) + entry_bytes();
    let b_orphans =
        chunk_bytes(&cache_dir, &b_orphan_chunks.iter().collect::<Vec<_>>()) + 2 * entry_bytes();
    // More than A's orphans, less than every map's.
    let reclaim = a_orphans + b_orphans / 2;
    assert!(reclaim > a_orphans && reclaim < a_orphans + b_orphans);
    let budget = swept_total(&cache_dir) - reclaim;

    let map_c = map_file(&root, "c.map");
    build(&cache_dir, &map_c, budget, |_| {});
    for chunk in &current_a {
        assert!(
            chunk_exists(&cache_dir, chunk),
            "A's referenced chunk was evicted"
        );
    }
    assert!(
        !chunk_exists(&cache_dir, &cold_a[1]),
        "A's orphan goes first"
    );
    build(&cache_dir, &map_a, u64::MAX, |cache| {
        let baseline = cache.find_baseline_manifest(&sh_identity(cache)).unwrap();
        assert_eq!(baseline.value.chunks, current_a);
        assert_eq!(
            read_all(cache, &current_a),
            (3, 0, 0),
            "A's next edit stays local"
        );
    });
    let _ = fs::remove_dir_all(&root);
}

/// RW-19 (F10), F5: building map B at a budget too small for A's records
/// evicts them, though A's entries stay spared. A's no-op names no cost; its
/// next edit reads every chunk as evicted and its Build Summary says SH
/// traced whole because of it; the edit after that is local again.
#[test]
fn another_maps_build_evicts_records_and_the_next_edit_names_it() {
    let root = fresh_temp_dir("rw19");
    let cache_dir = root.join("cache");
    let map_a = map_file(&root, "a.map");
    let map_b = map_file(&root, "b.map");

    let cold: Vec<ChunkRef> = build(&cache_dir, &map_a, u64::MAX, |cache| {
        touch_entries(cache, &["a-lightmap"]);
        let chunks: Vec<_> = (0..3)
            .map(|s| cache.write_chunk(&chunk(s)).unwrap())
            .collect();
        put_manifest(cache, "a-cold", &chunks);
        chunks
    });
    let records = chunk_bytes(&cache_dir, &cold.iter().collect::<Vec<_>>());
    let budget = swept_total(&cache_dir) - records;
    build(&cache_dir, &map_b, budget, |cache| {
        touch_entries(cache, &["b-lightmap"])
    });
    assert!(cold.iter().all(|chunk| !chunk_exists(&cache_dir, chunk)));
    assert!(
        cache_dir
            .join(entry_key("a-lightmap").as_filename())
            .is_file()
    );
    assert!(
        cache_dir
            .join(manifest_key("a-cold").as_filename())
            .is_file()
    );

    // No-op: every entry hits, nothing is traced, no eviction is named.
    let lines = build(&cache_dir, &map_a, u64::MAX, |cache| {
        touch_entries(cache, &["a-lightmap"]);
        assert!(
            cache
                .get_manifest(&manifest_key("a-cold"), &sh_identity(cache))
                .is_some()
        );
        cache.summary_lines(u64::MAX)
    });
    assert!(
        !lines.iter().any(|line| line.contains("evicted")),
        "{lines:?}"
    );

    // First edit: every chunk reads evicted, so SH traces whole and says why.
    let lines = build(&cache_dir, &map_a, u64::MAX, |cache| {
        touch_entries(cache, &["a-lightmap"]);
        let baseline = cache.find_baseline_manifest(&sh_identity(cache)).unwrap();
        let (served, evicted, other) = read_all(cache, &baseline.value.chunks);
        assert_eq!((served, evicted, other), (0, 3, 0));
        cache.note_ray_eviction_cost(RayEvictionCost {
            evicted_chunks: evicted as u64,
            referenced_chunks: 3,
            evicted_rays: 3 * 8 * 16,
            retrace_rays: 0,
        });
        let chunks: Vec<_> = (10..13)
            .map(|s| cache.write_chunk(&chunk(s)).unwrap())
            .collect();
        put_manifest(cache, "a-edit-1", &chunks);
        cache.summary_lines(u64::MAX)
    });
    assert!(
        lines.contains(
            &"  SH traced whole because the cache sweep evicted this map's ray records".to_string()
        ),
        "{lines:?}"
    );

    // Second edit: local again, and nothing names an eviction.
    build(&cache_dir, &map_a, u64::MAX, |cache| {
        let baseline = cache.find_baseline_manifest(&sh_identity(cache)).unwrap();
        assert_eq!(read_all(cache, &baseline.value.chunks), (3, 0, 0));
        let lines = cache.summary_lines(u64::MAX);
        assert!(
            !lines.iter().any(|line| line.contains("evicted")),
            "{lines:?}"
        );
    });
    let _ = fs::remove_dir_all(&root);
}

/// RW-3 (F7, F6): a map's own start-of-build sweep evicting some of its
/// referenced chunks names them; the build reads those as evicted and the
/// rest serve, and its Build Summary counts the evicted chunks' rays apart
/// from the re-trace set.
#[test]
fn own_sweep_evicting_some_chunks_names_their_rays_apart_from_the_retrace_set() {
    let root = fresh_temp_dir("rw3_partial");
    let cache_dir = root.join("cache");
    let map = map_file(&root, "a.map");
    let cold: Vec<ChunkRef> = build(&cache_dir, &map, u64::MAX, |cache| {
        let chunks: Vec<_> = (0..3)
            .map(|s| cache.write_chunk(&chunk(s)).unwrap())
            .collect();
        put_manifest(cache, "a-cold", &chunks);
        chunks
    });
    for (age, chunk) in [(300, &cold[0]), (200, &cold[1]), (100, &cold[2])] {
        age_chunk(&cache_dir, chunk, age);
    }
    let budget = swept_total(&cache_dir) - 1;

    let lines = build(&cache_dir, &map, budget, |cache| {
        assert!(
            !chunk_exists(&cache_dir, &cold[0]),
            "the oldest reference goes"
        );
        let baseline = cache.find_baseline_manifest(&sh_identity(cache)).unwrap();
        assert_eq!(read_all(cache, &baseline.value.chunks), (2, 1, 0));
        cache.note_ray_eviction_cost(RayEvictionCost {
            evicted_chunks: 1,
            referenced_chunks: 3,
            evicted_rays: 128,
            retrace_rays: 17,
        });
        cache.summary_lines(u64::MAX)
    });
    assert!(
        lines.contains(
            &"  128 SH rays traced because the cache sweep evicted 1 of 3 ray-record chunks, apart from the 17 rays of the re-trace set"
                .to_string()
        ),
        "{lines:?}"
    );
    let _ = fs::remove_dir_all(&root);
}

/// RW-13 (F13): another build's sweep removing a chunk while this build
/// reads its baseline makes that read miss as evicted; the chunks read
/// before it serve.
#[test]
fn chunk_removed_mid_bake_by_another_builds_sweep_misses() {
    let root = fresh_temp_dir("rw13");
    let cache_dir = root.join("cache");
    let map_a = map_file(&root, "a.map");
    let map_b = map_file(&root, "b.map");
    let cold: Vec<ChunkRef> = build(&cache_dir, &map_a, u64::MAX, |cache| {
        let chunks: Vec<_> = (0..3)
            .map(|s| cache.write_chunk(&chunk(s)).unwrap())
            .collect();
        put_manifest(cache, "a-cold", &chunks);
        chunks
    });

    let swept = Arc::new(Mutex::new(false));
    let hook_dir = cache_dir.clone();
    let hook_swept = Arc::clone(&swept);
    let last = cold[2];
    let cache = StageCache::open_for_build(&cache_dir, &map_a, u64::MAX)
        .unwrap()
        .with_chunk_read_hook(move |chunk| {
            let mut swept = hook_swept.lock().unwrap();
            if chunk.digest == last.digest && !*swept {
                *swept = true;
                // Map B's build starts here, at a budget only A's spared
                // entries fit: its sweep takes every chunk.
                let _ = StageCache::open_for_build(&hook_dir, &map_b, 0).unwrap();
            }
        });
    let baseline = cache.find_baseline_manifest(&sh_identity(&cache)).unwrap();
    let reads: Vec<ChunkRead> = baseline
        .value
        .chunks
        .iter()
        .map(|chunk| cache.read_chunk(chunk))
        .collect();
    assert!(*swept.lock().unwrap());
    assert!(matches!(reads[0], ChunkRead::Served(_)));
    assert!(matches!(reads[1], ChunkRead::Served(_)));
    assert!(matches!(reads[2], ChunkRead::Evicted), "{:?}", reads[2]);
    let _ = fs::remove_dir_all(&root);
}

/// The sweep logs evicted referenced chunks only to the maps that referenced
/// them, and a successful build that writes the map's records anew clears
/// its log.
#[test]
fn eviction_log_names_only_referencing_maps_and_clears_after_new_records() {
    let root = fresh_temp_dir("eviction_log");
    let cache_dir = root.join("cache");
    let map_a = map_file(&root, "a.map");
    let map_b = map_file(&root, "b.map");
    let a_chunks: Vec<ChunkRef> = build(&cache_dir, &map_a, u64::MAX, |cache| {
        let chunks = vec![cache.write_chunk(&chunk(1)).unwrap()];
        put_manifest(cache, "a", &chunks);
        chunks
    });
    let b_chunks: Vec<ChunkRef> = build(&cache_dir, &map_b, u64::MAX, |cache| {
        let chunks = vec![cache.write_chunk(&chunk(2)).unwrap()];
        put_manifest(cache, "b", &chunks);
        chunks
    });
    age_chunk(&cache_dir, &a_chunks[0], 1_000);
    age_chunk(&cache_dir, &b_chunks[0], 10);
    let budget = swept_total(&cache_dir) - 1;
    let map_c = map_file(&root, "c.map");
    build(&cache_dir, &map_c, budget, |_| {});

    build(&cache_dir, &map_b, u64::MAX, |cache| {
        assert!(matches!(
            cache.read_chunk(&b_chunks[0]),
            ChunkRead::Served(_)
        ));
        assert!(
            matches!(cache.read_chunk(&a_chunks[0]), ChunkRead::Missing),
            "B never referenced A's chunk"
        );
    });
    build(&cache_dir, &map_a, u64::MAX, |cache| {
        assert!(matches!(cache.read_chunk(&a_chunks[0]), ChunkRead::Evicted));
        put_manifest(cache, "a-new", &[cache.write_chunk(&chunk(3)).unwrap()]);
    });
    build(&cache_dir, &map_a, u64::MAX, |cache| {
        assert!(
            matches!(cache.read_chunk(&a_chunks[0]), ChunkRead::Missing),
            "the log cleared once new records landed"
        );
    });
    let _ = fs::remove_dir_all(&root);
}

/// Unspared ray records: a spared set never keeps a chunk, though it keeps
/// the manifest that references it.
#[test]
fn ray_records_are_never_spared() {
    let root = fresh_temp_dir("unspared");
    let cache_dir = root.join("cache");
    let map = map_file(&root, "a.map");
    let chunks: Vec<ChunkRef> = build(&cache_dir, &map, u64::MAX, |cache| {
        let chunks = vec![cache.write_chunk(&chunk(1)).unwrap()];
        put_manifest(cache, "a", &chunks);
        chunks
    });
    let spared = StageCache::test_last_success_entry_names(&cache_dir, &map).unwrap();
    assert!(spared.contains(&manifest_key("a").as_filename()));
    assert!(!spared.contains(&hex_encode(&chunks[0].digest)));

    build(&cache_dir, &map, 0, |_| {});
    assert!(!chunk_exists(&cache_dir, &chunks[0]));
    assert!(cache_dir.join(manifest_key("a").as_filename()).is_file());
    let _ = fs::remove_dir_all(&root);
}

/// F4, F1: the ceiling is the budget less every other map's spared set and
/// this map's last build, each shared entry once; this build's own new
/// entries are not charged. Past it the check warns by name, and the Build
/// Summary reports the footprint against the ceiling.
#[test]
fn ceiling_is_budget_less_spared_set_and_past_it_warns_by_name() {
    let root = fresh_temp_dir("ceiling");
    let cache_dir = root.join("cache");
    let map_a = map_file(&root, "a.map");
    let map_b = map_file(&root, "b.map");
    let map_c = map_file(&root, "street.map");
    build(&cache_dir, &map_a, u64::MAX, |cache| {
        touch_entries(cache, &["a", "shared"])
    });
    build(&cache_dir, &map_b, u64::MAX, |cache| {
        touch_entries(cache, &["b", "shared"])
    });
    build(&cache_dir, &map_c, u64::MAX, |cache| {
        touch_entries(cache, &["c-last"])
    });
    let spared = 4 * entry_bytes();
    let budget = 1_000_000;

    let capture = LogCapture::start();
    let cache = StageCache::open_for_build(&cache_dir, &map_c, u64::MAX).unwrap();
    touch_entries(&cache, &["c-new-1", "c-new-2"]);
    let ceiling = cache.ray_record_ceiling(budget);
    assert_eq!(ceiling.spared, spared);
    assert_eq!(ceiling.ceiling, budget - spared);

    let fits = cache.check_ray_record_footprint(
        budget,
        RayRecordPrice {
            patch_rays: 1_000,
            probe_rays: 2_000,
        },
    );
    assert_eq!(fits.verdict, RayRecordVerdict::Fits);
    capture.assert_not_logged(Level::Warn, "SH ray records past their ceiling");
    let past = cache.check_ray_record_footprint(
        budget,
        RayRecordPrice {
            patch_rays: 200_000,
            probe_rays: 50_000,
        },
    );
    assert_eq!(past.verdict, RayRecordVerdict::PastCeiling);
    assert!(past.ceiling.ceiling <= budget - spared);
    capture.assert_logged_once(
        Level::Warn,
        "[cache] SH ray records past their ceiling: street.map prices",
    );
    capture.assert_logged_once(Level::Warn, "SH bakes whole this build");

    let lines = cache.summary_lines(budget);
    assert!(lines[0].starts_with("Build cache: "), "{lines:?}");
    assert!(
        lines[0]
            .contains("this build used 2.04 KiB in 2 entries, plus 0 B of ray records in 0 chunks"),
        "{lines:?}"
    );
    assert_eq!(
        lines[1],
        format!(
            "  ray records: 976.56 KiB priced past a {} ceiling (976.56 KiB budget less {} spared); SH baked whole",
            super::human_bytes(budget - spared),
            super::human_bytes(spared),
        )
    );
    let _ = fs::remove_dir_all(&root);
}

/// F1: the Build Summary counts the ray records this build's manifest
/// references and prices them against the ceiling.
#[test]
fn summary_reports_cache_footprint_with_ray_records_against_the_ceiling() {
    let root = fresh_temp_dir("summary");
    let cache_dir = root.join("cache");
    let map = map_file(&root, "a.map");
    let lines = build(&cache_dir, &map, u64::MAX, |cache| {
        touch_entries(cache, &["a-lightmap"]);
        let chunks: Vec<_> = (0..2)
            .map(|s| cache.write_chunk(&chunk(s)).unwrap())
            .collect();
        let stored: u64 = chunks.iter().map(|chunk| chunk.stored_bytes).sum();
        put_manifest(cache, "a", &chunks);
        let footprint = cache.check_ray_record_footprint(
            1 << 30,
            RayRecordPrice {
                patch_rays: 2 * 8 * 16,
                probe_rays: 0,
            },
        );
        assert_eq!(footprint.verdict, RayRecordVerdict::Fits);
        let lines = cache.summary_lines(1 << 30);
        assert!(
            lines[0].contains(&format!(
                "plus {} of ray records in 2 chunks, against a 1.00 GiB budget",
                super::human_bytes(stored)
            )),
            "{lines:?}"
        );
        lines
    });
    assert!(
        lines[1].starts_with("  ray records: 1.00 KiB priced against a "),
        "{lines:?}"
    );
    let _ = fs::remove_dir_all(&root);
}

/// RW-11 (F15), cache side: a test-only small budget prices the map past its
/// ceiling; the next build at the real budget fits again, and a third build
/// back at the small budget is past it again. The sweep's own budget is
/// untouched throughout.
#[test]
fn ceiling_crossing_out_and_back_follows_the_budget() {
    let root = fresh_temp_dir("rw11");
    let cache_dir = root.join("cache");
    let map = map_file(&root, "a.map");
    let price = RayRecordPrice {
        patch_rays: 10_000,
        probe_rays: 10_000,
    };
    let verdicts: Vec<RayRecordVerdict> = [Some(1_000), None, Some(1_000)]
        .into_iter()
        .map(|small| {
            let cache = StageCache::open_for_build(&cache_dir, &map, u64::MAX).unwrap();
            let cache = match small {
                Some(bytes) => cache.with_ray_record_budget(bytes),
                None => cache,
            };
            touch_entries(&cache, &["a-lightmap"]);
            let verdict = cache.check_ray_record_footprint(u64::MAX, price).verdict;
            cache.finish_successful_build(u64::MAX);
            verdict
        })
        .collect();
    assert_eq!(
        verdicts,
        [
            RayRecordVerdict::PastCeiling,
            RayRecordVerdict::Fits,
            RayRecordVerdict::PastCeiling
        ]
    );
    let _ = fs::remove_dir_all(&root);
}

/// Child half of the killed record write: stage records for an edit, then
/// stall mid-write of the next chunk until killed.
const KILL_CHILD_ENV: &str = "POSTRETRO_RAY_RECORD_KILL_CHILD";

#[test]
fn ray_record_kill_child_writer() {
    let Some(spec) = std::env::var_os(KILL_CHILD_ENV) else {
        return;
    };
    let spec = PathBuf::from(spec);
    let cache_dir = spec.join("cache");
    let map = spec.join("a.map");
    let cache = StageCache::open_for_build(&cache_dir, &map, u64::MAX).expect("child build");
    let baseline = cache
        .find_baseline_manifest(&sh_identity(&cache))
        .expect("child baseline");
    assert!(baseline.value.chunks.len() == 2);
    cache.write_chunk(&chunk(77)).expect("first edit chunk");
    // The next chunk stages exactly as `write_chunk` does, then stalls with
    // half its bytes written: the kill lands mid-record-write, before the
    // manifest.
    let stalled = chunk_dir(&cache_dir).join(hex_encode(&[0x5a; HASH_BYTES]));
    super::entry::publish_file(&stalled, |tmp| {
        let mut file = fs::File::create(tmp)?;
        file.write_all(&[0x5a; 512])?;
        file.flush()?;
        fs::write(spec.join("child-is-mid-write"), b"")?;
        loop {
            std::thread::sleep(Duration::from_secs(1));
        }
    });
    unreachable!("the parent kills the child mid-write");
}

/// RW-15 (R3): a build killed while writing ray records, before its SH
/// manifest lands, leaves the baseline whole and its own chunks orphaned.
/// The next build diffs against the intact baseline, every baseline chunk
/// serves, the half-written chunk is never published, and the orphan goes
/// before any referenced chunk.
#[test]
fn build_killed_mid_record_write_leaves_the_next_build_correct() {
    let root = fresh_temp_dir("rw15");
    let cache_dir = root.join("cache");
    let map = map_file(&root, "a.map");
    let cold: Vec<ChunkRef> = build(&cache_dir, &map, u64::MAX, |cache| {
        let chunks: Vec<_> = (0..2)
            .map(|s| cache.write_chunk(&chunk(s)).unwrap())
            .collect();
        put_manifest(cache, "a-cold", &chunks);
        chunks
    });

    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "cache::sweep_order_tests::ray_record_kill_child_writer",
            "--exact",
            "--nocapture",
        ])
        .env(KILL_CHILD_ENV, &root)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn child writer");
    let marker = root.join("child-is-mid-write");
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    while !marker.exists() {
        assert!(
            std::time::Instant::now() < deadline,
            "child never reached its mid-write point"
        );
        if let Some(status) = child.try_wait().expect("poll child") {
            panic!("child exited before the kill: {status}");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    child.kill().expect("kill child mid-write");
    child.wait().expect("reap child");

    let orphan = chunk(77);
    let orphan_digest = {
        let scratch = StageCache::new(root.join("scratch")).unwrap();
        scratch.write_chunk(&orphan).unwrap()
    };
    assert!(
        chunk_exists(&cache_dir, &orphan_digest),
        "the first edit chunk landed"
    );
    assert!(
        !chunk_dir(&cache_dir)
            .join(hex_encode(&[0x5a; HASH_BYTES]))
            .exists(),
        "the stalled chunk never published"
    );

    for chunk in &cold {
        age_chunk(&cache_dir, chunk, 10_000);
    }
    let budget = swept_total(&cache_dir) - 1;
    build(&cache_dir, &map, budget, |cache| {
        assert!(
            !chunk_exists(&cache_dir, &orphan_digest),
            "the orphan goes first"
        );
        let baseline = cache.find_baseline_manifest(&sh_identity(cache)).unwrap();
        assert_eq!(baseline.value.chunks, cold);
        assert_eq!(read_all(cache, &cold), (2, 0, 0));
        let stalled = ChunkRef {
            digest: [0x5a; HASH_BYTES],
            ..cold[0]
        };
        assert!(matches!(cache.read_chunk(&stalled), ChunkRead::Missing));
    });
    let _ = fs::remove_dir_all(&root);
}
