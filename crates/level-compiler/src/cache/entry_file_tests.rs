// Entry file format: coded payloads round-trip, older or corrupt files miss without panicking, and every count is on-disk bytes.
// See: context/lib/build_pipeline.md §Build Cache (Entry format, Eviction)

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use log::Level;
use postretro_test_log_capture::LogCapture;

use super::entry_file::{CODED_ABOVE_BYTES, HEADER_BYTES, ZSTD_CODER_BYTES};
use super::{CacheKey, EntryIdentity, StageCache, records};

fn temp_dir(label: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "postretro_entry_file_{label}_{}_{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&dir);
    dir
}

/// A payload well past the coding threshold that zstd shrinks many times:
/// a repeating ramp, like a partition's sorted texel records.
fn compressible(len: usize) -> Vec<u8> {
    (0..len)
        .map(|i| (i % 251) as u8 ^ (i / 4096) as u8)
        .collect()
}

/// The entry's format marker, which names its payload codec.
fn magic(path: &Path) -> [u8; 4] {
    fs::read(path).expect("entry file")[..4].try_into().unwrap()
}

fn file_len(path: &Path) -> u64 {
    fs::metadata(path).expect("entry metadata").len()
}

#[test]
fn small_payloads_store_raw_and_large_ones_coded_and_both_round_trip() {
    let dir = temp_dir("round_trip");
    let cache = StageCache::new(&dir).expect("cache");
    let small = CacheKey::new("lightmap_layer", 1, b"small");
    let edge = CacheKey::new("lightmap_layer", 1, b"edge");
    let large = CacheKey::new("lightmap_layer", 1, b"large");
    let small_payload = b"a few bytes".to_vec();
    let edge_payload = compressible(CODED_ABOVE_BYTES as usize);
    let large_payload = compressible(2 * 1024 * 1024);

    cache.put(&small, &small_payload);
    cache.put(&edge, &edge_payload);
    cache.put(&large, &large_payload);

    assert_eq!(&magic(&dir.join(small.as_filename())), b"PRC3", "raw");
    assert_eq!(
        &magic(&dir.join(edge.as_filename())),
        b"PRC3",
        "at the threshold: raw"
    );
    assert_eq!(&magic(&dir.join(large.as_filename())), b"PRZ3", "zstd");
    assert_eq!(
        file_len(&dir.join(edge.as_filename())),
        (HEADER_BYTES + edge_payload.len()) as u64
    );
    let coded_len = file_len(&dir.join(large.as_filename()));
    assert!(
        coded_len < large_payload.len() as u64 / 10,
        "coded entry is {coded_len} bytes for a {} byte payload",
        large_payload.len()
    );
    assert_eq!(cache.get(&small), Some(small_payload));
    assert_eq!(cache.get(&edge), Some(edge_payload));
    assert_eq!(cache.get(&large), Some(large_payload));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_streamed_coded_entry_stores_the_contiguous_bytes() {
    let dir = temp_dir("streamed_coded");
    let cache = StageCache::new(&dir).expect("cache");
    let payload = compressible(300_000);
    let contiguous = CacheKey::new("sh_patch_layer", 1, b"contiguous");
    let streamed = CacheKey::new("sh_patch_layer", 1, b"streamed");

    cache.put(&contiguous, &payload);
    cache.put_streamed(&streamed, payload.len() as u64, |writer| {
        for piece in payload.chunks(7_001) {
            writer.write_all(piece)?;
        }
        Ok(())
    });

    assert_eq!(
        fs::read(dir.join(streamed.as_filename())).unwrap(),
        fs::read(dir.join(contiguous.as_filename())).unwrap()
    );
    assert_eq!(&magic(&dir.join(streamed.as_filename())), b"PRZ3");
    assert_eq!(cache.get(&streamed), Some(payload));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_short_streamed_coded_write_publishes_nothing() {
    let dir = temp_dir("streamed_short");
    let cache = StageCache::new(&dir).expect("cache");
    let key = CacheKey::new("sh_patch_layer", 1, b"short");
    let payload = compressible(100_000);

    cache.put_streamed(&key, payload.len() as u64 + 1, |writer| {
        writer.write_all(&payload)
    });

    assert!(cache.get(&key).is_none());
    assert!(!dir.join(key.as_filename()).exists());
    let _ = fs::remove_dir_all(&dir);
}

/// A well-formed entry in the format before payload coding: `PRC2`, payload
/// length, blake3 of the payload, payload.
fn write_prc2(path: &Path, payload: &[u8]) {
    let mut bytes = b"PRC2".to_vec();
    bytes.extend_from_slice(&(payload.len() as u64).to_le_bytes());
    bytes.extend_from_slice(blake3::hash(payload).as_bytes());
    bytes.extend_from_slice(payload);
    fs::write(path, bytes).expect("write PRC2 entry");
}

#[test]
fn an_entry_from_before_payload_coding_misses_quietly() {
    let dir = temp_dir("prc2");
    let cache = StageCache::new(&dir).expect("cache");
    let key = CacheKey::new("lightmap_layer", 1, b"old");
    write_prc2(&dir.join(key.as_filename()), &compressible(10_000));

    let capture = LogCapture::start();
    assert!(cache.get(&key).is_none());
    capture.assert_not_logged(Level::Warn, "[cache]");
    assert_eq!(cache.live_set().entry_count, 0, "a miss is no use");

    // The rewrite replaces it in the current format.
    cache.put(&key, &compressible(10_000));
    assert_eq!(cache.get(&key), Some(compressible(10_000)));
    let _ = fs::remove_dir_all(&dir);
}

/// Rewrite the coded entry at `path` with its header's digest recomputed over
/// `stored` under `raw_len`: a file whose integrity checks pass but whose
/// payload is whatever the test chose.
fn forge(path: &Path, magic: &[u8; 4], raw_len: u64, stored: &[u8]) {
    let mut hasher = blake3::Hasher::new();
    hasher.update(magic);
    hasher.update(&raw_len.to_le_bytes());
    hasher.update(stored);
    let mut bytes = magic.to_vec();
    bytes.extend_from_slice(&raw_len.to_le_bytes());
    bytes.extend_from_slice(hasher.finalize().as_bytes());
    bytes.extend_from_slice(stored);
    fs::write(path, bytes).expect("forge entry");
}

#[test]
fn a_corrupt_or_undecodable_coded_entry_misses_without_panicking() {
    let dir = temp_dir("corrupt");
    // The writer and the reader are separate handles: a write counts as use.
    let writer = StageCache::new(&dir).expect("cache");
    let cache = StageCache::new(&dir).expect("cache");
    let payload = compressible(200_000);
    let key = CacheKey::new("lightmap_layer", 1, b"corrupt");
    let path = dir.join(key.as_filename());
    let fresh = || {
        writer.put(&key, &payload);
        fs::read(&path).unwrap()
    };

    // A flipped stored byte fails the digest.
    let mut bytes = fresh();
    let last = bytes.len() - 1;
    bytes[last] ^= 0xff;
    fs::write(&path, &bytes).unwrap();
    assert!(cache.get(&key).is_none());

    // A raw length the writer never declared fails the digest, before any
    // allocation it would steer.
    let mut bytes = fresh();
    bytes[4..12].copy_from_slice(&u64::MAX.to_le_bytes());
    fs::write(&path, &bytes).unwrap();
    assert!(cache.get(&key).is_none());

    // A coded entry relabelled raw, and an unknown marker.
    for marker in [b"PRC3", b"PRX3"] {
        let mut bytes = fresh();
        bytes[..4].copy_from_slice(marker);
        fs::write(&path, &bytes).unwrap();
        assert!(cache.get(&key).is_none());
    }

    // Truncated anywhere: inside the header, or inside the payload.
    for keep in [3, HEADER_BYTES - 1, HEADER_BYTES + 10] {
        let bytes = fresh();
        fs::write(&path, &bytes[..keep]).unwrap();
        assert!(cache.get(&key).is_none(), "kept {keep} bytes");
    }

    // Integrity holds but the payload is no zstd frame.
    forge(
        &path,
        b"PRZ3",
        payload.len() as u64,
        b"not a zstd frame at all",
    );
    assert!(cache.get(&key).is_none());

    // A valid frame that decodes to fewer bytes than the header declares.
    let short = zstd::bulk::compress(&payload[..1000], 3).unwrap();
    forge(&path, b"PRZ3", payload.len() as u64, &short);
    assert!(cache.get(&key).is_none());

    // A raw entry whose raw and stored lengths disagree.
    forge(&path, b"PRC3", 5, b"four");
    assert!(cache.get(&key).is_none());

    assert_eq!(cache.live_set().entry_count, 0, "no miss counts as use");
    writer.put(&key, &payload);
    assert_eq!(cache.get(&key), Some(payload));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn use_set_budget_and_records_count_on_disk_bytes() {
    let root = temp_dir("accounting");
    let cache_dir = root.join("cache");
    fs::create_dir_all(&root).unwrap();
    let map = root.join("map.map");
    fs::write(&map, "// map").unwrap();
    let payload = compressible(4 * 1024 * 1024);
    let written = CacheKey::new("lightmap_layer", 1, b"written");
    let read = CacheKey::new("lightmap_layer", 1, b"read");

    let seed = StageCache::new(&cache_dir).unwrap();
    seed.put(&read, &payload);
    let read_disk = file_len(&cache_dir.join(read.as_filename()));

    let cache = StageCache::open_for_build(&cache_dir, &map, 1 << 30).unwrap();
    cache.put(&written, &payload);
    assert_eq!(cache.get(&read), Some(payload.clone()));
    let written_disk = file_len(&cache_dir.join(written.as_filename()));
    assert!(written_disk < payload.len() as u64 / 10);

    let live = cache.live_set();
    assert_eq!(live.entry_count, 2);
    assert_eq!(live.total_bytes, written_disk + read_disk);

    // The budget sits between the coded and the raw size: no warning.
    let capture = LogCapture::start();
    cache.finish_successful_build(payload.len() as u64);
    capture.assert_not_logged(Level::Warn, "[cache] spared set");

    let record = records::read_last_success(&cache_dir, &map).unwrap();
    let mut sizes: Vec<u64> = record.values().copied().collect();
    sizes.sort_unstable();
    let mut expected = vec![written_disk, read_disk];
    expected.sort_unstable();
    assert_eq!(sizes, expected, "the record holds on-disk sizes");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_ray_record_chunk_is_stored_raw_and_counted_at_its_file_size() {
    let dir = temp_dir("chunk_raw");
    let cache = StageCache::new(&dir).expect("cache");
    let mut chunk = super::RayRecordChunk::new([5; super::HASH_BYTES], 4, 16);
    for sample in 0..512u32 {
        let records: Vec<u32> = (0..16).map(|ray| sample * 16 + ray).collect();
        chunk.push_sample(&sample.to_le_bytes(), &records);
    }
    let reference = cache.write_chunk(&chunk).expect("chunk written");
    let path = super::ray_records::chunk_dir(&dir).join(super::hex_encode(&reference.digest));
    assert_eq!(&magic(&path), b"PRC3", "already zstd-coded per chunk");
    assert_eq!(reference.stored_bytes, file_len(&path));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_baseline_priced_below_its_raw_length_is_skipped_however_small_on_disk() {
    let dir = temp_dir("baseline_price");
    let cache = StageCache::new(&dir).expect("cache");
    let identity = EntryIdentity::new("lightmap_layer", 1, 1, b"light");
    let payload = compressible(1024 * 1024);
    let key = CacheKey::new("lightmap_layer", 1, b"baseline");
    cache.put_identified(&key, &identity, &payload);
    assert!(file_len(&dir.join(key.as_filename())) < 100_000);

    let priced_low = cache.find_baseline_within(&identity, 100_000, Some);
    assert!(priced_low.is_none(), "the raw payload is past its price");
    let priced = cache.find_baseline_within(&identity, payload.len() as u64, Some);
    assert_eq!(priced.map(|baseline| baseline.value), Some(payload));
    let _ = fs::remove_dir_all(&dir);
}

// The working-set gates price a coded write's encoder (and a read's decoder)
// at `ZSTD_CODER_BYTES`: libzstd's own measure of a level-3 streaming context,
// window at its largest, stays under it.
#[test]
fn a_level_three_coder_fits_its_priced_bound() {
    use zstd::zstd_safe::zstd_sys::ZSTD_EndDirective;
    use zstd::zstd_safe::{self, CCtx, CParameter, DCtx, InBuffer, OutBuffer};
    let raw = compressible(32 * 1024 * 1024);
    let mut cctx = CCtx::create();
    cctx.set_parameter(CParameter::CompressionLevel(3)).unwrap();
    cctx.set_pledged_src_size(Some(raw.len() as u64)).unwrap();
    let mut stored = Vec::with_capacity(zstd_safe::compress_bound(raw.len()));
    let mut input = InBuffer::around(&raw);
    loop {
        let mut output = OutBuffer::around(&mut stored);
        let left = cctx
            .compress_stream2(&mut output, &mut input, ZSTD_EndDirective::ZSTD_e_end)
            .unwrap();
        if left == 0 {
            break;
        }
        stored.reserve(64 * 1024);
    }
    let encoder = (cctx.sizeof() + CCtx::in_size() + CCtx::out_size()) as u64;

    let mut dctx = DCtx::create();
    let mut decoded: Vec<u8> = Vec::with_capacity(raw.len());
    let mut input = InBuffer::around(&stored);
    while input.pos < stored.len() {
        let mut output = OutBuffer::around(&mut decoded);
        dctx.decompress_stream(&mut output, &mut input).unwrap();
    }
    assert!(decoded == raw);
    let decoder = (dctx.sizeof() + DCtx::in_size() + DCtx::out_size()) as u64;
    println!("level-3 encoder {encoder} B, decoder {decoder} B");
    assert!(encoder <= ZSTD_CODER_BYTES, "encoder {encoder} B");
    assert!(decoder <= ZSTD_CODER_BYTES, "decoder {decoder} B");
}
