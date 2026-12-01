// Ray-record chunks and manifests: format, digest naming, carried chunks, writes and residency.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::super::{CacheKey, EntryIdentity, HASH_BYTES, StageCache, hex_encode};
use super::{
    ChunkRead, ChunkRef, RAY_RECORD_BYTES, RayRecordChunk, RayRecordManifest, RayRecordPrice,
    chunk_dir,
};

const KEY_WIDTH: u32 = 12;
const RAYS: u32 = 8;

fn fresh_temp_dir(label: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nonce = COUNTER.fetch_add(1, Ordering::Relaxed);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "postretro_ray_record_test_{label}_{stamp}_{nonce}_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    dir
}

/// A chunk of `samples` samples traced against `geometry`; `seed` varies the
/// records so chunks differ.
fn chunk(geometry: u8, samples: u32, seed: u32) -> RayRecordChunk {
    let mut chunk = RayRecordChunk::new([geometry; HASH_BYTES], KEY_WIDTH, RAYS);
    for sample in 0..samples {
        let key: Vec<u8> = (0..KEY_WIDTH).map(|i| (sample * 31 + i) as u8).collect();
        let records: Vec<u32> = (0..RAYS)
            .map(|ray| seed.wrapping_mul(2654435761) ^ (sample * RAYS + ray))
            .collect();
        chunk.push_sample(&key, &records);
    }
    chunk
}

fn chunk_path(dir: &Path, chunk: &ChunkRef) -> PathBuf {
    chunk_dir(dir).join(hex_encode(&chunk.digest))
}

fn sh_identity(cache: &StageCache) -> EntryIdentity {
    EntryIdentity::new("ray_record_test", 1, 7, cache.map_identity())
}

fn manifest_key(name: &str) -> CacheKey {
    CacheKey::new("ray_record_test", 1, name.as_bytes())
}

/// I1 shape: a chunk holds each sample's key and exactly one 4 B record per
/// fixed ray, nothing else, and reads back as written.
#[test]
fn chunk_round_trips_holding_one_four_byte_record_per_fixed_ray() {
    let dir = fresh_temp_dir("round_trip");
    let cache = StageCache::new(&dir).unwrap();
    let written = chunk(1, 5, 9);
    let reference = cache.write_chunk(&written).expect("chunk written");

    let header = 8 + HASH_BYTES as u64 + 12;
    assert_eq!(
        reference.raw_bytes,
        header + 5 * u64::from(KEY_WIDTH) + 5 * u64::from(RAYS) * RAY_RECORD_BYTES
    );
    let read = cache.read_chunk(&reference).served().expect("chunk serves");
    assert_eq!(read, written);
    assert_eq!(read.ray_count(), 5 * u64::from(RAYS));
    assert_eq!(read.sample(2), written.sample(2));
    let _ = fs::remove_dir_all(&dir);
}

/// A chunk is named by its own content digest, which covers the baseline
/// geometry it names: the same records traced against other geometry are
/// another chunk.
#[test]
fn chunk_is_named_by_its_content_digest_including_its_baseline_geometry() {
    let dir = fresh_temp_dir("digest_name");
    let cache = StageCache::new(&dir).unwrap();
    let first = cache.write_chunk(&chunk(1, 3, 4)).unwrap();
    let again = cache.write_chunk(&chunk(1, 3, 4)).unwrap();
    let other_geometry = cache.write_chunk(&chunk(2, 3, 4)).unwrap();

    assert_eq!(first, again);
    assert_ne!(first.digest, other_geometry.digest);
    assert!(chunk_path(&dir, &first).is_file());
    let _ = fs::remove_dir_all(&dir);
}

/// F13: a missing chunk misses, and so does one whose contents disagree
/// with the reference's digest.
#[test]
fn missing_chunk_or_one_whose_digest_disagrees_misses() {
    let dir = fresh_temp_dir("missing_mismatch");
    let cache = StageCache::new(&dir).unwrap();
    let kept = cache.write_chunk(&chunk(1, 4, 1)).unwrap();
    let other = cache.write_chunk(&chunk(1, 4, 2)).unwrap();
    assert_eq!(kept.raw_bytes, other.raw_bytes, "same shape, other records");

    let missing = ChunkRef {
        digest: [0xab; HASH_BYTES],
        ..kept
    };
    assert!(matches!(cache.read_chunk(&missing), ChunkRead::Missing));

    // A whole, valid chunk file under another chunk's name.
    fs::copy(chunk_path(&dir, &other), chunk_path(&dir, &kept)).unwrap();
    assert!(matches!(cache.read_chunk(&kept), ChunkRead::Mismatch));
    let _ = fs::remove_dir_all(&dir);
}

/// R1: a truncated or corrupt chunk misses; it never serves.
#[test]
fn truncated_or_corrupt_chunk_misses() {
    let dir = fresh_temp_dir("corrupt_chunk");
    let cache = StageCache::new(&dir).unwrap();
    let truncated = cache.write_chunk(&chunk(1, 6, 1)).unwrap();
    let path = chunk_path(&dir, &truncated);
    let len = fs::metadata(&path).unwrap().len();
    fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(len - 3)
        .unwrap();
    assert!(matches!(cache.read_chunk(&truncated), ChunkRead::Corrupt));

    let flipped = cache.write_chunk(&chunk(1, 6, 2)).unwrap();
    let path = chunk_path(&dir, &flipped);
    let mut bytes = fs::read(&path).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 0x55;
    fs::write(&path, bytes).unwrap();
    assert!(matches!(cache.read_chunk(&flipped), ChunkRead::Corrupt));
    let _ = fs::remove_dir_all(&dir);
}

/// F13 and F14: a warm build carries the baseline's unchanged chunks forward
/// by digest and writes only the one it changed; a carried chunk serves from
/// the newer manifest, from the baseline's own unrewritten file.
#[test]
fn warm_manifest_carries_unchanged_chunks_and_writes_only_the_changed_one() {
    let dir = fresh_temp_dir("carried");
    let cold = StageCache::new(&dir).unwrap();
    let identity = sh_identity(&cold);
    let cold_chunks: Vec<ChunkRef> = (0..4)
        .map(|seed| cold.write_chunk(&chunk(1, 4, seed)).unwrap())
        .collect();
    cold.put_manifest(
        &manifest_key("cold"),
        &identity,
        &RayRecordManifest {
            chunks: cold_chunks.clone(),
            body: b"cold geometry".to_vec(),
        },
    );
    let carried_bytes: Vec<Vec<u8>> = cold_chunks
        .iter()
        .map(|chunk| fs::read(chunk_path(&dir, chunk)).unwrap())
        .collect();

    let warm = StageCache::new(&dir).unwrap();
    let baseline = warm
        .find_baseline_manifest(&identity)
        .expect("the cold manifest is the baseline");
    assert_eq!(baseline.value.chunks, cold_chunks);
    let mut chunks = baseline.value.chunks.clone();
    chunks[2] = warm.write_chunk(&chunk(2, 4, 99)).unwrap();
    warm.put_manifest(
        &manifest_key("warm"),
        &identity,
        &RayRecordManifest {
            chunks: chunks.clone(),
            body: b"warm geometry".to_vec(),
        },
    );

    assert_eq!(warm.test_chunk_writes(), vec![chunks[2].digest]);
    for (index, chunk) in cold_chunks.iter().enumerate().filter(|(i, _)| *i != 2) {
        assert_eq!(
            fs::read(chunk_path(&dir, chunk)).unwrap(),
            carried_bytes[index],
            "carried chunk {index} is the baseline's file"
        );
    }
    let next = StageCache::new(&dir).unwrap();
    let newest = next.find_baseline_manifest(&identity).unwrap().value;
    assert_eq!(newest.chunks, chunks);
    for chunk in &newest.chunks {
        assert!(
            next.read_chunk(chunk).served().is_some(),
            "carried and rewritten chunks both serve"
        );
    }
    assert_eq!(
        next.get_manifest(&manifest_key("cold"), &identity)
            .unwrap()
            .chunks,
        cold_chunks,
        "the cold manifest is never rewritten"
    );
    let _ = fs::remove_dir_all(&dir);
}

/// A chunk ages by its last reference: writing a manifest that references
/// it refreshes its age.
#[test]
fn manifest_write_refreshes_every_referenced_chunks_age() {
    let dir = fresh_temp_dir("age_refresh");
    let cache = StageCache::new(&dir).unwrap();
    let reference = cache.write_chunk(&chunk(1, 2, 1)).unwrap();
    let path = chunk_path(&dir, &reference);
    let old = SystemTime::now() - Duration::from_secs(10 * 24 * 3600);
    fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(old)
        .unwrap();

    cache.put_manifest(
        &manifest_key("refresh"),
        &sh_identity(&cache),
        &RayRecordManifest {
            chunks: vec![reference],
            body: Vec::new(),
        },
    );
    let age = SystemTime::now()
        .duration_since(fs::metadata(&path).unwrap().modified().unwrap())
        .unwrap_or_default();
    assert!(age < Duration::from_secs(3600), "aged {age:?}");
    let _ = fs::remove_dir_all(&dir);
}

/// F16, cache side: a read holds one decoded chunk until the caller drops
/// it, so a worker streaming chunk by chunk keeps one resident; the bound
/// the SH gate prices covers what a read holds.
#[test]
fn streaming_reads_keep_one_decoded_chunk_resident_per_reader() {
    let dir = fresh_temp_dir("residency");
    let cache = StageCache::new(&dir).unwrap();
    let chunks: Vec<ChunkRef> = (0..6)
        .map(|seed| cache.write_chunk(&chunk(1, 16, seed)).unwrap())
        .collect();

    let mut rays = 0;
    for reference in &chunks {
        let chunk = cache.read_chunk(reference).served().unwrap();
        rays += chunk.ray_count();
    }
    assert_eq!(rays, 6 * 16 * u64::from(RAYS));
    assert_eq!(cache.test_peak_resident_chunks(), 1);

    let held: Vec<_> = chunks[..2]
        .iter()
        .map(|reference| cache.read_chunk(reference).served().unwrap())
        .collect();
    assert_eq!(cache.test_peak_resident_chunks(), 2);
    drop(held);

    let bound = RayRecordChunk::resident_bytes_bound(16, KEY_WIDTH, RAYS);
    assert!(bound >= chunks[0].stored_bytes + 2 * chunks[0].raw_bytes);
    let _ = fs::remove_dir_all(&dir);
}

/// The footprint prices 4 B per ray, before compression.
#[test]
fn ray_record_price_is_four_bytes_per_ray_before_compression() {
    let price = RayRecordPrice {
        patch_rays: 20_370_000,
        probe_rays: 57_980_000,
    };
    assert_eq!(price.bytes(), (20_370_000 + 57_980_000) * 4);
}

/// The sweep's copy of a manifest's references is rewritten from the
/// manifest when a hit finds it missing.
#[test]
fn manifest_hit_restores_a_lost_reference_sidecar() {
    let dir = fresh_temp_dir("sidecar");
    let cache = StageCache::new(&dir).unwrap();
    let identity = sh_identity(&cache);
    let key = manifest_key("sidecar");
    let chunks = vec![cache.write_chunk(&chunk(1, 2, 1)).unwrap()];
    cache.put_manifest(
        &key,
        &identity,
        &RayRecordManifest {
            chunks: chunks.clone(),
            body: Vec::new(),
        },
    );
    let sidecar = super::refs_dir(&dir).join(key.as_filename());
    assert!(sidecar.is_file());
    fs::remove_file(&sidecar).unwrap();
    assert_eq!(
        super::read_refs(&dir, &key_digest(&key)).unwrap(),
        chunks,
        "a lost sidecar reads from the manifest"
    );

    assert!(cache.get_manifest(&key, &identity).is_some());
    assert!(sidecar.is_file());
    let _ = fs::remove_dir_all(&dir);
}

fn key_digest(key: &CacheKey) -> [u8; HASH_BYTES] {
    let name = key.as_filename();
    let mut digest = [0u8; HASH_BYTES];
    for (i, byte) in digest.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&name[i * 2..i * 2 + 2], 16).unwrap();
    }
    digest
}

/// A memo hit downstream of the records marks its manifest used: its chunks
/// stay this build's references, and it becomes the nearest baseline again,
/// so an edit after a revert diffs against the reverted records.
#[test]
fn marking_a_manifest_used_makes_it_the_nearest_baseline_again() {
    let dir = fresh_temp_dir("mark_used");
    let cache = StageCache::new(&dir).unwrap();
    let identity = sh_identity(&cache);
    let reverted = vec![cache.write_chunk(&chunk(1, 2, 1)).unwrap()];
    let edited = vec![cache.write_chunk(&chunk(1, 2, 2)).unwrap()];
    for (name, chunks) in [("reverted", &reverted), ("edited", &edited)] {
        cache.put_manifest(
            &manifest_key(name),
            &identity,
            &RayRecordManifest {
                chunks: chunks.clone(),
                body: name.as_bytes().to_vec(),
            },
        );
    }
    assert_eq!(
        cache
            .find_baseline_manifest(&identity)
            .unwrap()
            .value
            .chunks,
        edited
    );

    assert!(cache.mark_manifest_used(&manifest_key("reverted"), &identity));
    assert_eq!(
        cache
            .find_baseline_manifest(&identity)
            .unwrap()
            .value
            .chunks,
        reverted
    );
    assert!(!cache.mark_manifest_used(&manifest_key("never written"), &identity));
    let _ = fs::remove_dir_all(&dir);
}

/// One build of the map at `map` as prl-build opens it: sweep at `budget`,
/// run `body`, then record its set as the map's last success.
fn build<T>(cache_dir: &Path, map: &Path, budget: u64, body: impl FnOnce(&StageCache) -> T) -> T {
    let cache = StageCache::open_for_build(cache_dir, map, budget).expect("open build");
    let out = body(&cache);
    cache.finish_successful_build(u64::MAX);
    out
}

fn map_file(root: &Path, name: &str) -> PathBuf {
    let path = root.join(name);
    fs::write(&path, b"// map").unwrap();
    path
}

fn set_age(path: &Path, seconds: u64) {
    fs::OpenOptions::new()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(seconds))
        .unwrap();
}

fn stored_size(dir: &Path, chunk: &ChunkRef) -> u64 {
    fs::metadata(chunk_path(dir, chunk)).unwrap().len()
}

/// Every file the sweep counts: top-level entries, chunks and sidecars.
fn swept_total(cache_dir: &Path) -> u64 {
    [
        cache_dir.to_path_buf(),
        chunk_dir(cache_dir),
        super::refs_dir(cache_dir),
    ]
    .iter()
    .flat_map(|dir| fs::read_dir(dir).into_iter().flatten().flatten())
    .filter(|file| file.path().is_file())
    .map(|file| file.metadata().unwrap().len())
    .sum()
}

/// A build that reads a manifest, as an exact or unchanged SH session does,
/// or marks it used on a volume hit, ages every chunk it references from
/// then: the sweep's second phase takes an idle map's referenced chunks
/// before theirs, though theirs were written earlier.
#[test]
fn reads_refresh_chunk_ages_so_an_idle_maps_referenced_chunks_go_first() {
    let root = fresh_temp_dir("read_refresh");
    fs::create_dir_all(&root).unwrap();
    let cache_dir = root.join("cache");
    let names = ["read.map", "volume-hit.map", "idle.map"];
    let maps: Vec<PathBuf> = names.iter().map(|name| map_file(&root, name)).collect();
    let chunks: Vec<Vec<ChunkRef>> = maps
        .iter()
        .zip(0u32..)
        .map(|(map, seed)| {
            build(&cache_dir, map, u64::MAX, |cache| {
                let chunks: Vec<ChunkRef> = (0..2)
                    .map(|n| cache.write_chunk(&chunk(1, 4, 10 * seed + n)).unwrap())
                    .collect();
                cache.put_manifest(
                    &manifest_key(names[seed as usize]),
                    &sh_identity(cache),
                    &RayRecordManifest {
                        chunks: chunks.clone(),
                        body: Vec::new(),
                    },
                );
                chunks
            })
        })
        .collect();
    let [read, hit, idle] = [&chunks[0], &chunks[1], &chunks[2]];
    // The idle map's chunks are the youngest until the reads.
    for chunk in read.iter().chain(hit) {
        set_age(&chunk_path(&cache_dir, chunk), 20_000);
    }
    for chunk in idle {
        set_age(&chunk_path(&cache_dir, chunk), 10_000);
    }

    build(&cache_dir, &maps[0], u64::MAX, |cache| {
        let manifest = cache.get_manifest(&manifest_key(names[0]), &sh_identity(cache));
        assert_eq!(manifest.unwrap().chunks, *read);
    });
    build(&cache_dir, &maps[1], u64::MAX, |cache| {
        assert!(cache.mark_manifest_used(&manifest_key(names[1]), &sh_identity(cache)));
    });

    let idle_bytes: u64 = idle
        .iter()
        .map(|chunk| stored_size(&cache_dir, chunk))
        .sum();
    let budget = swept_total(&cache_dir) - idle_bytes;
    build(&cache_dir, &map_file(&root, "other.map"), budget, |_| {});
    for chunk in read.iter().chain(hit) {
        assert!(
            chunk_path(&cache_dir, chunk).is_file(),
            "a chunk a build read was evicted before an idle map's"
        );
    }
    assert!(
        idle.iter()
            .all(|chunk| !chunk_path(&cache_dir, chunk).is_file()),
        "the idle map's chunks go first"
    );
    let _ = fs::remove_dir_all(&root);
}

/// A manifest whose sidecar is lost gets it back when a build marks it used
/// or reads it as a baseline, so the sweep still counts its chunks as
/// referenced: an orphan chunk goes before them though they are older.
#[test]
fn a_lost_sidecar_comes_back_so_the_sweep_keeps_its_chunks_referenced() {
    let root = fresh_temp_dir("lost_sidecar");
    fs::create_dir_all(&root).unwrap();
    let cache_dir = root.join("cache");
    let map = map_file(&root, "a.map");
    let key = manifest_key("a");
    let chunks: Vec<ChunkRef> = build(&cache_dir, &map, u64::MAX, |cache| {
        let chunks: Vec<ChunkRef> = (0..2)
            .map(|n| cache.write_chunk(&chunk(1, 4, n)).unwrap())
            .collect();
        cache.put_manifest(
            &key,
            &sh_identity(cache),
            &RayRecordManifest {
                chunks: chunks.clone(),
                body: Vec::new(),
            },
        );
        chunks
    });
    let sidecar = super::refs_dir(&cache_dir).join(key.as_filename());

    fs::remove_file(&sidecar).unwrap();
    build(&cache_dir, &map, u64::MAX, |cache| {
        assert!(cache.mark_manifest_used(&key, &sh_identity(cache)));
    });
    assert!(
        sidecar.is_file(),
        "a volume hit's mark restores the sidecar"
    );

    let orphan = build(&cache_dir, &map_file(&root, "b.map"), u64::MAX, |cache| {
        cache.write_chunk(&chunk(1, 4, 99)).unwrap()
    });
    for chunk in &chunks {
        set_age(&chunk_path(&cache_dir, chunk), 20_000);
    }
    set_age(&chunk_path(&cache_dir, &orphan), 100);
    let budget = swept_total(&cache_dir) - stored_size(&cache_dir, &orphan);
    build(&cache_dir, &map_file(&root, "c.map"), budget, |_| {});
    assert!(
        !chunk_path(&cache_dir, &orphan).is_file(),
        "the orphan goes first"
    );
    for chunk in &chunks {
        assert!(
            chunk_path(&cache_dir, chunk).is_file(),
            "a referenced chunk went as an orphan"
        );
    }

    fs::remove_file(&sidecar).unwrap();
    build(&cache_dir, &map, u64::MAX, |cache| {
        assert!(cache.find_baseline_manifest(&sh_identity(cache)).is_some());
    });
    assert!(sidecar.is_file(), "a baseline read restores the sidecar");
    let _ = fs::remove_dir_all(&root);
}
