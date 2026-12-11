// SH ray records through the SH base stage: the re-trace set against an independent
// oracle, chunk writes, the ceiling and its manifest, eviction and lost chunks, the
// zero-source chain, the IP guard's shape, and the gate's price of record streaming.
// Every warm build equals its cold build, id 34 and id 59 alike.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use log::Level;
use postretro_test_log_capture::LogCapture;

use super::bounce::DEFAULT_BOUNCE_FILL;
use super::patches::PatchSet;
use super::plan_sh_base;
use super::ray_record::{
    PATCH_KEY_BYTES, PROBE_KEY_BYTES, PatchSampleKey, ProbeSampleKey, RayRecord, RecordOutcome,
    RetraceReason, SampleKind, patch_bucket, probe_brick,
};
use crate::bake_counters::directions_traced;
use crate::cache::{RayRecordVerdict, StageCache};
use crate::sh_bake::{animation_table_bytes, static_light_refs};

use super::ray_record_test_fixtures::*;

// ---------------------------------------------------------------------

// L17. After a brush edit inside the room, the SH rays re-traced are
// exactly the re-trace set an independent oracle names: every ray of a
// patch on the changed crate, and every ray whose recorded segment meets a
// changed triangle's padded box. Every other ray re-evaluates from its
// record. The build reports the count on its `[cache]` line, and equals
// its cold build.
#[test]
fn an_edit_retraces_exactly_the_oracle_set_and_reports_the_count() {
    let lights = lights();
    let base = room(1.0, &[], &[]);
    let edited = room(1.3, &[], &[]);
    let dir = tempfile::tempdir().expect("cache dir");
    let first = warm_equals_cold(
        &base,
        &lights,
        &StageCache::new(dir.path()).unwrap(),
        "base",
    );
    assert_eq!(
        first.outcome,
        RecordOutcome::Recorded {
            exact: false,
            baseline: false
        }
    );
    assert_eq!(
        first.patch.traced_for(RetraceReason::Unrecorded),
        first.patch.rays,
        "an empty cache records every ray"
    );

    let capture = LogCapture::start();
    let records = warm_equals_cold(
        &edited,
        &lights,
        &StageCache::new(dir.path()).unwrap(),
        "crate raised",
    );
    let expected = assert_retraces_exactly_the_oracle(&base, &edited, &lights, &records, "crate");
    assert!(
        expected.iter().any(|&(kind, ..)| kind == SampleKind::Probe)
            && expected.iter().any(|&(kind, ..)| kind == SampleKind::Patch),
        "both kinds cross the crate"
    );
    assert_eq!(
        records.changed_triangles, 4,
        "two old and two new crate triangles"
    );
    capture.assert_logged(
        Level::Info,
        &format!(
            "patch rays {} re-traced (re-trace set",
            records.patch.retrace_set()
        ),
    );
    capture.assert_logged(
        Level::Info,
        &format!(
            "probe rays {} re-traced (re-trace set",
            records.probe.retrace_set()
        ),
    );
}

// L8, count half. An edit that grows the map's bounds moves no existing
// probe, and its SH re-trace is exactly the re-trace set: the new probes'
// rays, the new floor's patches, and every ray whose recorded segment now
// meets the far floor. Renumbering every face changes none of it.
#[test]
fn growing_the_bounds_moves_no_probe_and_retraces_exactly_the_oracle_set() {
    let lights = lights();
    let base = room(1.0, &[], &[]);
    let far = floor(14.0, 0.0, 3.0, 2.0, 0.0);
    let grown = room(1.0, std::slice::from_ref(&far), &[]);
    let (before, after) = (layout(&base, &lights), layout(&grown, &lights));
    assert!(
        after.total_probes() > before.total_probes(),
        "the grid grows"
    );
    for probe in 0..before.total_probes() {
        let moved = after
            .probe_of(before.lattice_coord(probe))
            .expect("every old probe stays in the grid");
        assert_eq!(
            after.probe_positions[moved], before.probe_positions[probe],
            "a probe keeps its position"
        );
    }

    let dir = tempfile::tempdir().expect("cache dir");
    warm_equals_cold(
        &base,
        &lights,
        &StageCache::new(dir.path()).unwrap(),
        "base",
    );
    let records = warm_equals_cold(
        &grown,
        &lights,
        &StageCache::new(dir.path()).unwrap(),
        "bounds grown",
    );
    assert_retraces_exactly_the_oracle(&base, &grown, &lights, &records, "bounds grown");
    assert!(
        records.probe.traced_for(RetraceReason::NewSample) > 0,
        "new probes trace"
    );
}

// R4 end to end. A light-only edit and a revert leave the geometry as it
// was: the build's own manifest serves and no ray re-traces.
#[test]
fn a_light_edit_or_a_revert_retraces_no_ray() {
    let lights = lights();
    let base = room(1.0, &[], &[]);
    let dir = tempfile::tempdir().expect("cache dir");
    warm_equals_cold(
        &base,
        &lights,
        &StageCache::new(dir.path()).unwrap(),
        "base",
    );
    let records = warm_equals_cold(
        &base,
        &tinted(&lights, 0.4),
        &StageCache::new(dir.path()).unwrap(),
        "tint",
    );
    assert_eq!(
        records.outcome,
        RecordOutcome::Recorded {
            exact: true,
            baseline: true
        }
    );
    assert_eq!(traced_total(&records), 0, "{records:?}");
    assert_eq!(records.chunks_written, 0);

    warm_equals_cold(
        &room(1.3, &[], &[]),
        &lights,
        &StageCache::new(dir.path()).unwrap(),
        "edit",
    );
    let reverted = warm_equals_cold(
        &base,
        &tinted(&lights, 0.5),
        &StageCache::new(dir.path()).unwrap(),
        "revert",
    );
    assert_eq!(
        traced_total(&reverted),
        0,
        "a revert re-traces nothing: {reverted:?}"
    );
}

// F14. A warm build after a one-brush edit writes exactly the chunks that
// hold a re-traced ray, one per bucket or brick it reaches; every other
// chunk its manifest references is the baseline's file, carried by digest.
#[test]
fn a_warm_build_writes_only_chunks_holding_a_retraced_ray() {
    let lights = lights();
    let base = room(1.0, &[], &[]);
    let edited = room(1.3, &[], &[]);
    let dir = tempfile::tempdir().expect("cache dir");
    let seed = StageCache::new(dir.path()).unwrap();
    warm_equals_cold(&base, &lights, &seed, "base");
    let baseline: HashSet<[u8; 32]> = newest_manifest(&seed)
        .chunks
        .iter()
        .map(|chunk| chunk.digest)
        .collect();

    let cache = StageCache::new(dir.path()).unwrap();
    let records = warm_equals_cold(&edited, &lights, &cache, "crate raised");
    let written = cache.test_chunk_writes();
    let patches = PatchSet::build(&edited.geometry);
    let grid = layout(&edited, &lights);
    let reached: HashSet<(SampleKind, [i32; 3])> = records
        .traced
        .iter()
        .map(|&(kind, sample, ..)| {
            let bucket = match kind {
                SampleKind::Patch => patch_bucket(patches.patches()[sample as usize].centroid),
                SampleKind::Probe => probe_brick(grid.lattice_coord(sample as usize)),
            };
            (kind, bucket)
        })
        .collect();
    assert_eq!(written.len(), reached.len(), "one chunk per reached bucket");
    assert_eq!(records.chunks_written, written.len() as u64);
    assert!(records.chunks_carried > 0, "most chunks carry");
    let manifest = newest_manifest(&cache);
    let written: HashSet<[u8; 32]> = written.into_iter().collect();
    for chunk in &manifest.chunks {
        assert!(
            written.contains(&chunk.digest) || baseline.contains(&chunk.digest),
            "a referenced chunk is written this build or the baseline's file"
        );
    }
    assert_eq!(
        manifest
            .chunks
            .iter()
            .filter(|chunk| !written.contains(&chunk.digest))
            .count() as u64,
        records.chunks_carried
    );
}

// F13 (RW-13). A record chunk that is missing, whose bytes disagree with
// its reference, or that another build's sweep removes mid-bake misses: its
// rays re-trace, nothing else does, and the build equals cold. A chunk
// carried forward from an older baseline, whose digest matches the
// reference, serves.
#[test]
fn lost_chunks_retrace_their_rays_and_carried_chunks_serve() {
    let lights = lights();
    let base = room(1.0, &[], &[]);
    let seeded = tempfile::tempdir().expect("cache dir");
    warm_equals_cold(
        &base,
        &lights,
        &StageCache::new(seeded.path()).unwrap(),
        "base",
    );
    let chunks = newest_manifest(&StageCache::new(seeded.path()).unwrap()).chunks;
    assert!(chunks.len() > 2);
    let edit = tinted(&lights, 0.3);

    let missing = copy_cache(seeded.path());
    std::fs::remove_file(chunk_path(missing.path(), &chunks[0])).unwrap();
    let swapped = copy_cache(seeded.path());
    std::fs::copy(
        chunk_path(swapped.path(), &chunks[1]),
        chunk_path(swapped.path(), &chunks[0]),
    )
    .unwrap();
    let removed = copy_cache(seeded.path());
    let target = chunks[0].digest;
    let path = chunk_path(removed.path(), &chunks[0]);
    let mid_bake = StageCache::new(removed.path())
        .unwrap()
        .with_chunk_read_hook(move |chunk| {
            if chunk.digest == target {
                let _ = std::fs::remove_file(&path);
            }
        });
    for (case, cache) in [
        ("missing", StageCache::new(missing.path()).unwrap()),
        ("digest disagrees", StageCache::new(swapped.path()).unwrap()),
        ("removed mid-bake", mid_bake),
    ] {
        let records = warm_equals_cold(&base, &edit, &cache, case);
        let lost = records.patch.traced_for(RetraceReason::ChunkLost)
            + records.probe.traced_for(RetraceReason::ChunkLost);
        assert!(lost > 0, "{case}: the lost chunk's rays trace");
        assert_eq!(
            traced_total(&records),
            lost,
            "{case}: only those rays trace"
        );
        assert_eq!(
            records.chunks_written, 1,
            "{case}: the lost chunk is rewritten"
        );
    }

    // Carried: after a crate edit most chunks are the base build's files;
    // a light edit over that manifest reads them and they serve.
    let carried = copy_cache(seeded.path());
    let edited = room(1.3, &[], &[]);
    let after_edit = StageCache::new(carried.path()).unwrap();
    let records = warm_equals_cold(&edited, &lights, &after_edit, "crate raised");
    assert!(records.chunks_carried > 0);
    let records = warm_equals_cold(
        &edited,
        &edit,
        &StageCache::new(carried.path()).unwrap(),
        "tint over carried chunks",
    );
    assert_eq!(
        traced_total(&records),
        0,
        "carried chunks serve: {records:?}"
    );
}

// I2. Gather and later-bounce ray directions are identical with ray
// records present, absent or corrupted: a record decides only whether a ray
// re-evaluates or traces, never where it points.
#[test]
fn ray_directions_are_identical_with_records_present_absent_or_corrupt() {
    let lights = lights();
    let scene = room(1.0, &[], &[]);
    let seeded = tempfile::tempdir().expect("cache dir");
    bake_with(
        &scene,
        &lights,
        Some(&StageCache::new(seeded.path()).unwrap()),
        RayRecordVerdict::Fits,
    );
    let edit = tinted(&lights, 0.3);
    let corrupt = copy_cache(seeded.path());
    for chunk in newest_manifest(&StageCache::new(corrupt.path()).unwrap()).chunks {
        std::fs::write(chunk_path(corrupt.path(), &chunk), b"not a chunk").unwrap();
    }
    let traced = |cache: Option<&Path>| {
        directions_traced(4, || {
            let cache = cache.map(|dir| StageCache::new(dir).unwrap());
            bake_with(&scene, &edit, cache.as_ref(), RayRecordVerdict::Fits).1
        })
    };
    let (_, absent) = traced(None);
    let (present_records, present) = traced(Some(seeded.path()));
    let (corrupt_records, corrupted) = traced(Some(corrupt.path()));
    assert!(
        present_records.patch.reevaluated > 0,
        "records present re-evaluate"
    );
    assert_eq!(present_records.patch.retrace_set(), 0);
    assert!(
        corrupt_records.patch.traced_for(RetraceReason::ChunkLost) > 0,
        "corrupt records trace"
    );
    assert!(!absent.is_empty());
    assert!(present == absent, "records present: the same directions");
    assert!(corrupted == absent, "records corrupt: the same directions");
}

// I1. A ray record is one 4 B hit-triangle identity per fixed ray: a chunk
// holds each sample's key (a patch's face geometry, cell and seed, or a
// probe's lattice coordinate) and one 4 B value per ray, nothing else. No
// value names a patch, a sample or a light: each is a miss or the folded
// identity of a current triangle.
#[test]
fn a_ray_record_chunk_holds_one_four_byte_triangle_identity_per_fixed_ray() {
    assert_eq!(size_of::<RayRecord>(), 4);
    let lights = lights();
    let scene = room(1.0, &[], &[]);
    let dir = tempfile::tempdir().expect("cache dir");
    let cache = StageCache::new(dir.path()).unwrap();
    bake_with(&scene, &lights, Some(&cache), RayRecordVerdict::Fits);
    let patch_keys: HashSet<Vec<u8>> = PatchSet::build(&scene.geometry)
        .patches()
        .iter()
        .map(|patch| {
            PatchSampleKey::of(&scene.geometry, patch)
                .to_bytes()
                .to_vec()
        })
        .collect();
    let probe_layout = layout(&scene, &lights);
    let probe_keys: HashSet<Vec<u8>> = (0..probe_layout.total_probes())
        .map(|probe| ProbeSampleKey::of(&probe_layout, probe).to_bytes().to_vec())
        .collect();
    let triangles: HashSet<u32> = crate::reach_geometry::triangle_boxes(&scene.geometry)
        .iter()
        .map(|t| RayRecord::of(Some(t.id)).0)
        .collect();
    // Marker, baseline geometry digest, key width, rays per sample, samples.
    let header = 8 + 32 + 3 * 4;
    let (mut patch_chunks, mut probe_chunks) = (0, 0);
    for reference in newest_manifest(&cache).chunks {
        let chunk = cache.read_chunk(&reference).served().expect("chunk serves");
        let rays = u64::from(chunk.rays_per_sample());
        let samples = chunk.sample_count() as u64;
        let key = match rays {
            64 => {
                patch_chunks += 1;
                PATCH_KEY_BYTES
            }
            256 => {
                probe_chunks += 1;
                PROBE_KEY_BYTES
            }
            other => panic!("a chunk of {other} rays per sample"),
        } as u64;
        assert_eq!(reference.raw_bytes, header + samples * (key + 4 * rays));
        assert_eq!(chunk.ray_count(), samples * rays);
        for (sample_key, records) in chunk.samples() {
            if rays == 64 {
                assert!(
                    patch_keys.contains(sample_key),
                    "a patch key, never an index"
                );
            } else {
                assert!(
                    probe_keys.contains(sample_key),
                    "a probe's lattice coordinate, never an index"
                );
            }
            for &record in records {
                assert!(
                    RayRecord(record).is_miss() || triangles.contains(&record),
                    "a record names a miss or a current triangle"
                );
            }
        }
    }
    assert!(patch_chunks > 0 && probe_chunks > 0);
}

// I3. No code that writes PRL reads ray records: the packing and
// publication modules and the level format crate name no ray-record type
// or reader, and only the cache and the SH ray-record module call one.
#[test]
fn no_prl_writer_reads_ray_records() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let compiler = crates.join("level-compiler").join("src");
    let format = crates.join("level-format").join("src");
    let mut files = Vec::new();
    fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect(&path, out);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                out.push(path);
            }
        }
    }
    collect(&compiler, &mut files);
    collect(&format, &mut files);
    let relative = |path: &Path| {
        path.strip_prefix(&compiler)
            .map(|p| format!("level-compiler/{}", p.display()))
            .or_else(|_| {
                path.strip_prefix(&format)
                    .map(|p| format!("level-format/{}", p.display()))
            })
            .unwrap()
            // `/` on every host: the prefixes below are written with it.
            .replace('\\', "/")
    };
    let writes_prl = |name: &str| {
        name.starts_with("level-format/")
            || name.starts_with("level-compiler/pack")
            || name == "level-compiler/pipeline/finalized_publication.rs"
    };
    let reader_symbols = [
        "ray_record",
        "RayRecord",
        "read_chunk",
        "get_manifest",
        "find_baseline_manifest",
        "sh_ray_records",
        "sh_patch_layer",
        "SparseLayer",
        "LayerCache",
    ];
    let reader_calls = ["read_chunk(", "get_manifest(", "find_baseline_manifest"];
    let readers_allowed = |name: &str| {
        name.starts_with("level-compiler/cache")
            || name.starts_with("level-compiler/surface_radiance/ray_record")
    };
    let mut writers = 0;
    for path in &files {
        let name = relative(path);
        let source = std::fs::read_to_string(path).unwrap();
        if writes_prl(&name) {
            writers += 1;
            for symbol in reader_symbols {
                assert!(
                    !source.contains(symbol),
                    "{name}, a PRL writer, names `{symbol}`"
                );
            }
        }
        for call in reader_calls {
            let calls = source
                .lines()
                .filter(|line| line.contains(call) && !line.contains("fn "))
                .count();
            assert!(
                calls == 0 || readers_allowed(&name),
                "{name} calls `{call}` outside the cache and the SH ray-record module"
            );
        }
    }
    assert!(writers > 10, "the PRL writers were found: {writers}");
}

// F4. A map priced past the ray-record ceiling bakes SH whole, equal to
// cold, keeps no record, warns by name, and leaves a manifest with no
// chunk. The ceiling is the budget less the spared set.
#[test]
fn past_the_ceiling_sh_traces_whole_keeps_no_record_and_warns_by_name() {
    let lights = lights();
    let scene = room(1.0, &[], &[]);
    let root = tempfile::tempdir().expect("root");
    let map = map_file(root.path(), "records-room.map");
    let cache = StageCache::open_for_build(root.path().join("cache"), &map, u64::MAX)
        .unwrap()
        .with_ray_record_budget(1024);
    let capture = LogCapture::start();
    let checked = footprint(&scene, &lights, &cache, u64::MAX);
    assert_eq!(checked.verdict, RayRecordVerdict::PastCeiling);
    assert!(checked.price.bytes() > 1024);
    assert_eq!(
        checked.ceiling.ceiling,
        checked
            .ceiling
            .budget
            .saturating_sub(checked.ceiling.spared)
    );
    capture.assert_logged(
        Level::Warn,
        "SH ray records past their ceiling: records-room.map",
    );

    let records = warm_equals_cold_with(&scene, &lights, &cache, checked.verdict, "past");
    assert_eq!(records.outcome, RecordOutcome::PastCeiling);
    assert!(cache.test_chunk_writes().is_empty(), "no record is kept");
    assert!(
        newest_manifest(&cache).chunks.is_empty(),
        "a manifest with no chunk"
    );
    let lines = cache.summary_lines(u64::MAX);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("past") && line.contains("SH baked whole")),
        "{lines:?}"
    );
}

// F15 (RW-11). An edit that renumbers faces takes the map past its
// ceiling, then one brings it back: each build equals cold; the past build
// keeps no record; the first build back under the ceiling traces SH whole,
// finding only the past build's empty manifest, and the next is local.
#[test]
fn crossing_the_ceiling_and_back_traces_whole_once_then_locally() {
    let lights = lights();
    let dir = tempfile::tempdir().expect("cache dir");
    let a = room(1.0, &[], &[]);
    warm_equals_cold(&a, &lights, &StageCache::new(dir.path()).unwrap(), "under");

    let ahead = floor(0.5, 0.5, 0.5, 0.5, 2.0);
    let b = room(1.0, std::slice::from_ref(&ahead), &[]);
    let tight = StageCache::new(dir.path())
        .unwrap()
        .with_ray_record_budget(1024);
    let verdict = footprint(&b, &lights, &tight, u64::MAX).verdict;
    assert_eq!(verdict, RayRecordVerdict::PastCeiling);
    let past = warm_equals_cold_with(&b, &lights, &tight, verdict, "past");
    assert_eq!(past.outcome, RecordOutcome::PastCeiling);
    assert!(tight.test_chunk_writes().is_empty());

    let c = room(1.15, std::slice::from_ref(&ahead), &[]);
    let back = StageCache::new(dir.path()).unwrap();
    assert_eq!(
        footprint(&c, &lights, &back, u64::MAX).verdict,
        RayRecordVerdict::Fits
    );
    let whole = warm_equals_cold(&c, &lights, &back, "back under");
    assert_eq!(
        whole.outcome,
        RecordOutcome::Recorded {
            exact: false,
            baseline: true
        },
        "the past build's empty manifest is the baseline"
    );
    for counts in [&whole.patch, &whole.probe] {
        assert_eq!(counts.traced_for(RetraceReason::Unrecorded), counts.rays);
    }
    assert!(
        !back.test_chunk_writes().is_empty(),
        "records written again"
    );

    let d = room(1.3, std::slice::from_ref(&ahead), &[]);
    let local = warm_equals_cold(&d, &lights, &StageCache::new(dir.path()).unwrap(), "local");
    assert_retraces_exactly_the_oracle(&c, &d, &lights, &local, "local again");
}

// F5 and RW-3. A start-of-build sweep at a budget too small to keep any
// record chunk evicts them all; the next edit traces SH whole because of
// it and its Build Summary says so; the build after it is local again.
// Each build equals cold.
#[test]
fn evicting_every_chunk_traces_whole_once_and_the_summary_names_it() {
    let lights = lights();
    let scene = room(1.0, &[], &[]);
    let root = tempfile::tempdir().expect("root");
    let map = map_file(root.path(), "evicted.map");
    let cache_dir = root.path().join("cache");
    recorded_build(&cache_dir, &map, u64::MAX, &scene, &lights, "base");

    let (evicted, lines) = recorded_build(
        &cache_dir,
        &map,
        0,
        &scene,
        &tinted(&lights, 0.4),
        "evicted",
    );
    assert!(evicted.eviction.whole(), "{:?}", evicted.eviction);
    assert_eq!(evicted.eviction.retrace_rays, 0);
    assert_eq!(
        evicted.eviction.evicted_rays,
        evicted.patch.rays + evicted.probe.rays,
        "every ray traced because of the eviction"
    );
    assert!(
        lines.contains(
            &"  SH traced whole because the cache sweep evicted this map's ray records".to_string()
        ),
        "{lines:?}"
    );

    let (local, lines) = recorded_build(
        &cache_dir,
        &map,
        u64::MAX,
        &scene,
        &tinted(&lights, 0.5),
        "after",
    );
    assert_eq!(traced_total(&local), 0, "local again: {local:?}");
    assert!(
        !lines.iter().any(|line| line.contains("evicted")),
        "{lines:?}"
    );
}

// F6 and RW-3. A sweep that evicts some of the map's record chunks
// re-traces at most those chunks' rays, and the Build Summary counts them
// apart from the re-trace set.
#[test]
fn evicting_some_chunks_retraces_at_most_their_rays() {
    let lights = lights();
    let scene = room(1.0, &[], &[]);
    let root = tempfile::tempdir().expect("root");
    let map = map_file(root.path(), "partial.map");
    let cache_dir = root.path().join("cache");
    recorded_build(&cache_dir, &map, u64::MAX, &scene, &lights, "base");
    // Opened against the map, as its builds open the cache: its manifests
    // file under the map's identity.
    let chunks =
        newest_manifest(&StageCache::open_for_build(&cache_dir, &map, u64::MAX).unwrap()).chunks;
    let oldest = &chunks[0];
    let aged = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    std::fs::OpenOptions::new()
        .write(true)
        .open(chunk_path(&cache_dir, oldest))
        .unwrap()
        .set_modified(aged)
        .unwrap();
    let swept_total = |dir: &Path| -> u64 {
        let sizes = |dir: PathBuf| -> u64 {
            std::fs::read_dir(dir)
                .map(|files| {
                    files
                        .flatten()
                        .filter(|file| file.path().is_file())
                        .map(|file| file.metadata().unwrap().len())
                        .sum()
                })
                .unwrap_or(0)
        };
        sizes(dir.to_path_buf())
            + sizes(dir.join("ray-records").join("chunks"))
            + sizes(dir.join("ray-records").join("refs"))
    };
    let budget = swept_total(&cache_dir) - 1;

    let (records, lines) = recorded_build(
        &cache_dir,
        &map,
        budget,
        &scene,
        &tinted(&lights, 0.4),
        "partial",
    );
    let cost = records.eviction;
    assert_eq!(cost.evicted_chunks, 1, "{cost:?}");
    assert!(cost.referenced_chunks > 1);
    assert!(!cost.whole());
    assert_eq!(
        traced_total(&records),
        cost.evicted_rays,
        "only the evicted rays trace"
    );
    assert!(cost.evicted_rays > 0);
    assert!(
        lines.contains(&format!(
            "  {} SH rays traced because the cache sweep evicted 1 of {} ray-record chunks, apart from the 0 rays of the re-trace set",
            cost.evicted_rays, cost.referenced_chunks
        )),
        "{lines:?}"
    );
}

// W13 (RW-12). Every static light dimmed to zero, then a brush edit, then
// one light restored: the zero builds trace no later bounce and keep no
// patch record; the restore traces the patch rays it needs, reading no
// absent record as a miss, while its probe rays re-evaluate. Each build
// equals cold.
#[test]
fn zero_sources_then_an_edit_then_one_restored_each_equal_cold() {
    let lit = lights();
    let mut dark = lit.clone();
    dark[0].intensity = 0.0;
    let dir = tempfile::tempdir().expect("cache dir");
    warm_equals_cold(
        &room(1.0, &[], &[]),
        &lit,
        &StageCache::new(dir.path()).unwrap(),
        "lit",
    );

    let zero = warm_equals_cold(
        &room(1.0, &[], &[]),
        &dark,
        &StageCache::new(dir.path()).unwrap(),
        "zero",
    );
    assert_eq!(zero.patch.rays, 0, "no later bounce traces");
    let edited = room(1.3, &[], &[]);
    let zero_edit = warm_equals_cold(
        &edited,
        &dark,
        &StageCache::new(dir.path()).unwrap(),
        "zero, edit",
    );
    assert_eq!(zero_edit.patch.rays, 0);
    assert!(
        zero_edit.probe.retrace_set() > 0,
        "probe rays crossing the crate re-trace"
    );

    let restored = warm_equals_cold(
        &edited,
        &lit,
        &StageCache::new(dir.path()).unwrap(),
        "restored",
    );
    assert_eq!(
        restored.patch.traced_for(RetraceReason::Unrecorded),
        restored.patch.rays,
        "every patch ray traces: the zero builds kept none"
    );
    assert_eq!(restored.patch.reevaluated, 0);
    assert_eq!(
        traced_total(&restored) - restored.patch.rays,
        0,
        "probe rays re-evaluate"
    );
}

// F16. Ray records stream per chunk: a warm SH bake's measured peak stays
// within the SH base gate's prediction, at one worker and several, with at
// most one record chunk read per worker resident.
#[test]
fn a_warm_recorded_bake_stays_within_the_gate_with_one_chunk_per_worker() {
    let lights = lights();
    let base = room(1.0, &[], &[]);
    let edited = room(1.3, &[], &[]);
    let seeded = tempfile::tempdir().expect("cache dir");
    bake_with(
        &base,
        &lights,
        Some(&StageCache::new(seeded.path()).unwrap()),
        RayRecordVerdict::Fits,
    );
    let predicted = edited.with_ctx(&lights, |ctx| {
        plan_sh_base(
            &edited.geometry,
            &static_light_refs(ctx),
            animation_table_bytes(ctx.animated_lights, ctx.total_light_count),
            SPACING,
            DEFAULT_BOUNCE_FILL,
            u64::MAX,
        )
        .expect("priced")
        .1
    });
    assert!(predicted.ray_record_bytes > 0);
    for threads in [1, 4] {
        let dir = copy_cache(seeded.path());
        let cache = StageCache::new(dir.path()).unwrap();
        let ((_, records), report) = crate::live_bytes::measured(threads, || {
            bake_with(&edited, &lights, Some(&cache), RayRecordVerdict::Fits)
        });
        assert!(records.patch.reevaluated > 0, "the bake streamed records");
        assert!(
            predicted.estimated_peak_bytes >= report.peak,
            "x{threads}: predicted {} under the measured peak {} ({:?})",
            predicted.estimated_peak_bytes,
            report.peak,
            report.at_peak
        );
        assert!(
            cache.test_peak_resident_chunks() <= threads,
            "x{threads}: {} chunks resident at once",
            cache.test_peak_resident_chunks()
        );
        assert!(cache.test_peak_resident_chunks() >= 1);
    }
}
