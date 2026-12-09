// Per-probe reflection-probe cache: no-op, placement miss, mip flips, tile and gate, release, key work, progress, a stopped build and edges, each equal to cold.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality: Reflection-probe locality) · §Compiler pipeline step 14

use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::SystemTime;

use glam::Vec3;
use log::Level as LogLevel;
use postretro_test_log_capture::LogCapture;

use super::probe_cache_test_fixtures::{
    bytes, cold, fresh_cache, part_files, room_pools, rooms, run, warm, write_glossy_prm,
};
use super::probe_records::{CaptureWhy, ProbeWork};
use super::probe_window_tests::pools;
use super::reflection_probes_test_fixtures::{fluid_volume, rect, up_rect, volumes};
use super::tests::{
    LitFloorRoom, every_term_room, lit_floor_room, lit_floor_room_with, pool, uniform_block,
    with_inputs, with_inputs_at,
};
use super::tile::ProbeTile;
use super::*;
use crate::cache::{ProbePart, StageCache};
use crate::governor::Governor;
use crate::reporter::StageProgress;

/// `(probes hit, probes captured whole)`.
fn split(outcome: &ReflectionProbeOutcome) -> (usize, usize) {
    (outcome.probes_hit, outcome.captured_whole)
}

// AC 3: a no-op build re-captures, re-shades and re-prefilters no probe,
// and equals cold.
#[test]
fn noop_build_does_no_probe_work() {
    let room = every_term_room();
    let environment = pools(3);
    let (_dir, cache) = fresh_cache();
    let first = warm(&room, &environment, &cache);
    assert_eq!(split(&first), (0, 3));
    assert!(first.primary_rays > 0);
    let noop = warm(&room, &environment, &cache);
    assert_eq!(split(&noop), (3, 0), "every probe hits");
    assert_eq!(noop.capture, MemoUse::Hit);
    assert_eq!(noop.primary_rays, 0, "no primary ray traced");
    assert_eq!(
        noop.phase_times,
        CapturePhaseTimes::default(),
        "nothing captured, prefiltered or encoded"
    );
    let cold = cold(&room, &environment);
    assert_eq!(bytes(&first), cold);
    assert_eq!(bytes(&noop), cold);
}

/// Every warning logged since `logs` started or was cleared.
fn warnings(logs: &LogCapture) -> Vec<String> {
    logs.records()
        .into_iter()
        .filter(|record| record.level == LogLevel::Warn)
        .map(|record| record.message)
        .collect()
}

// AC 10: a placement miss that changes no probe's placement (a lower cap
// that still keeps every probe) hits every entry, and placement's warnings
// replay word for word, on the miss and on the memo hit after it.
#[test]
fn placement_miss_without_change_hits() {
    let mut room = every_term_room();
    // A box over no water: placement drops it, warning, on every build.
    room.extras.authored = vec![MapReflectionVolume {
        source_entity: 7,
        source_label: "entity 7 'reflection_volume'".to_string(),
        min: [2.0, 1.0, 2.0],
        max: [2.8, 2.0, 2.8],
        capture_offset: None,
    }];
    let environment = pools(2);
    let (_dir, cache) = fresh_cache();
    let logs = LogCapture::start();
    let first = warm(&room, &environment, &cache);
    let first_warnings = warnings(&logs);
    assert!(
        first_warnings
            .iter()
            .any(|w| w.contains("binds no up-facing fluid face")),
        "{first_warnings:?}"
    );
    let capped = |cache: Option<&StageCache>| {
        with_inputs(&room, &environment, |inputs| {
            run(
                &ReflectionProbeInputs {
                    probe_cap: 100,
                    ..*inputs
                },
                cache,
            )
        })
    };
    for memo in [MemoUse::Miss, MemoUse::Hit] {
        logs.clear();
        let lowered = capped(Some(&cache));
        assert_eq!(lowered.placement, memo);
        assert_eq!(split(&lowered), (2, 0), "{memo:?}: every entry hits");
        assert_eq!(warnings(&logs), first_warnings, "{memo:?}: warnings replay");
        assert_eq!(bytes(&lowered), bytes(&capped(None)), "{memo:?}");
    }
    assert_eq!(bytes(&first), bytes(&capped(None)));
}

/// Two rooms, the pool in room 0 and, with `glossy`, a glossy floor in room
/// 1 that no ray from the pool reaches; the gate always on.
fn flip_room(glossy: bool) -> LitFloorRoom {
    let mut room = rooms(2);
    room.extras.glossy_reflections = true;
    if glossy {
        write_glossy_prm(room.prm_dir.path(), [99; 32]);
        room.keys.insert("floor1".to_string(), [99; 32]);
    }
    room
}

// AC 11 (PR12): the first world-face probe raises the section's colour mip
// count; the water probe re-shades from its records, tracing no primary
// ray, or with records priced off re-captures; removing the world face
// serves the water probe's cached chain truncated to mip 0, with no capture
// work; a no-op build after each flip does nothing. Each equals cold.
#[test]
fn mip_count_flips() {
    for records in [true, false] {
        mip_count_flips_with(records);
    }
}

fn mip_count_flips_with(records: bool) {
    let environment = room_pools(&[0]);
    let (_dir, cache) = fresh_cache();
    if !records {
        cache.prune_probe_parts(1);
    }
    let build = |glossy: bool| {
        let room = flip_room(glossy);
        let outcome = warm(&room, &environment, &cache);
        assert_eq!(
            bytes(&outcome),
            cold(&room, &environment),
            "glossy {glossy}"
        );
        outcome
    };
    let mip_count =
        |outcome: &ReflectionProbeOutcome| outcome.section.as_ref().unwrap().colour_mip_count;

    let water = build(false);
    assert_eq!((split(&water), mip_count(&water)), ((0, 1), 1));
    let up = build(true);
    assert!(mip_count(&up) > 1, "a world face binds");
    assert_eq!(
        up.served,
        [false, false],
        "flip up: the water probe re-captures"
    );
    let (water_work, world_work) = if records {
        (ProbeWork::Reshaded, CaptureWhy::NoRecords)
    } else {
        (
            ProbeWork::CapturedWhole(CaptureWhy::PricedOff),
            CaptureWhy::PricedOff,
        )
    };
    assert_eq!(
        up.work,
        [water_work, ProbeWork::CapturedWhole(world_work)],
        "records {records}"
    );
    assert!(up.retraced[0].is_empty());
    let noop = build(true);
    assert_eq!(split(&noop), (2, 0), "no-op after flip up");
    assert_eq!(
        (noop.primary_rays, noop.phase_times),
        (0, CapturePhaseTimes::default())
    );
    let down = build(false);
    assert_eq!(mip_count(&down), 1);
    assert_eq!(split(&down), (1, 0), "flip down serves the chain truncated");
    assert_eq!(
        (down.primary_rays, down.phase_times),
        (0, CapturePhaseTimes::default())
    );
    let noop = build(false);
    assert_eq!(split(&noop), (1, 0), "no-op after flip down");
    assert_eq!(bytes(&noop), bytes(&water));
}

// AC 15, tile half (PR11): a tile size changed and changed back hits the
// first size's entries; each build equals cold at its size.
#[test]
fn tile_size_round_trip() {
    let room = every_term_room();
    let environment = pools(2);
    let (_dir, cache) = fresh_cache();
    let at = |edge: u32, cache: Option<&StageCache>| {
        let tile = ProbeTile::authored(edge).unwrap();
        with_inputs_at(&room, &environment, tile, |inputs| run(inputs, cache))
    };
    let first = at(128, Some(&cache));
    assert_eq!(split(&first), (0, 2));
    let other = at(256, Some(&cache));
    assert_eq!(split(&other), (0, 2), "another size misses");
    assert_eq!(bytes(&other), bytes(&at(256, None)));
    let records_before = cache.probe_part_tally(ProbePart::Records).reads;
    let back = at(128, Some(&cache));
    assert_eq!(split(&back), (2, 0), "the first size's entries hit");
    // Every probe hits its entry directly, so the switched-back build reads
    // no record set at all, and so none written at the other tile size.
    assert_eq!(
        cache.probe_part_tally(ProbePart::Records).reads,
        records_before,
        "no record read on the way back"
    );
    assert_eq!(bytes(&back), bytes(&first));
    assert_eq!(bytes(&back), bytes(&at(128, None)));
}

// AC 15, gate half: toggling `--glossy-reflections` misses every entry,
// even where placement is unchanged; each build equals cold.
#[test]
fn glossy_gate_misses_all() {
    let mut room = every_term_room();
    let environment = pools(2);
    let (_dir, cache) = fresh_cache();
    let mut build = |gate: bool| {
        room.extras.glossy_reflections = gate;
        let outcome = warm(&room, &environment, &cache);
        assert_eq!(bytes(&outcome), cold(&room, &environment), "gate {gate}");
        split(&outcome)
    };
    assert_eq!(build(false), (0, 2));
    assert_eq!(build(true), (0, 2), "the gate misses every entry");
    assert_eq!(build(false), (2, 0));
}

/// Every probe part under `root`: its path, bytes and last change. A read
/// refreshes a part's mtime, so an unchanged list proves no read or write.
fn probe_parts(root: &std::path::Path) -> Vec<(std::path::PathBuf, Vec<u8>, SystemTime)> {
    let mut out = Vec::new();
    for part in ProbePart::ALL.map(ProbePart::dir) {
        let dir = root.join("reflection-probes").join(part);
        for entry in std::fs::read_dir(&dir).into_iter().flatten() {
            let path = entry.unwrap().path();
            let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
            out.push((path.clone(), std::fs::read(&path).unwrap(), modified));
        }
    }
    out.sort();
    out
}

// AC 21 (PR17): `--release` beside a warm probe cache opens no stage cache,
// so it reads and writes no probe part, and equals a `--no-cache` release.
#[test]
fn release_ignores_warm_probe_cache() {
    let room = every_term_room();
    let environment = pools(2);
    let dir = tempfile::tempdir().unwrap();
    {
        let cache = StageCache::new(dir.path()).unwrap();
        warm(&room, &environment, &cache);
        assert_eq!(split(&warm(&room, &environment, &cache)), (2, 0));
    }
    let before = probe_parts(dir.path());
    assert_eq!(
        before.len(),
        9,
        "an entry, a summary, a record set and a filing per probe, and the build's geometry \
         snapshot"
    );
    let args = |flag: &str| {
        crate::parse_args_from(
            [
                "release.map".to_string(),
                flag.to_string(),
                "--cache-dir".to_string(),
                dir.path().to_string_lossy().into_owned(),
            ]
            .into_iter(),
        )
        .expect("arguments parse")
    };
    let release = crate::construct_stage_cache(&args("--release"));
    assert!(release.is_none(), "--release opens no stage cache");
    let released = with_inputs(&room, &environment, |inputs| run(inputs, release.as_ref()));
    assert_eq!(
        probe_parts(dir.path()),
        before,
        "no probe part read or written"
    );
    assert_eq!(
        (released.probes_hit, released.key_work, released.capture),
        (0, 0, MemoUse::Uncached)
    );
    let no_cache = crate::construct_stage_cache(&args("--no-cache"));
    assert!(no_cache.is_none());
    let reference = with_inputs(&room, &environment, |inputs| run(inputs, no_cache.as_ref()));
    assert_eq!(bytes(&released), bytes(&reference));
}

// AC 32, key half: key and derive work per build grows at most linearly
// with probe count, cold and warm.
#[test]
fn key_work_linear() {
    let room = every_term_room();
    let work = |count: usize| {
        let (_dir, cache) = fresh_cache();
        let environment = pools(count);
        let cold = warm(&room, &environment, &cache);
        let noop = warm(&room, &environment, &cache);
        assert_eq!(split(&noop), (count, 0));
        (cold.key_work, noop.key_work)
    };
    let (cold_4, warm_4) = work(4);
    let (cold_8, warm_8) = work(8);
    assert!(cold_4 > 0 && warm_4 > 0);
    assert!(
        cold_8 <= 2 * cold_4,
        "cold: {cold_4} at 4 probes, {cold_8} at 8"
    );
    assert!(
        warm_8 <= 2 * warm_4,
        "warm: {warm_4} at 4 probes, {warm_8} at 8"
    );
}

/// Two pools on the lit room's floor; with `moved`, the second shifted, so
/// its capture point moves and the first stays.
fn two_pools(
    moved: bool,
) -> postretro_level_format::environment_volumes::EnvironmentVolumesSection {
    let shift = if moved { 0.25 } else { 0.0 };
    volumes(vec![
        fluid_volume(10, &[up_rect(-2.5, -2.5, -1.5, -1.5, 0.25)]),
        fluid_volume(11, &[up_rect(1.0 + shift, 1.0, 2.0 + shift, 2.0, 0.25)]),
    ])
}

// AC 33 (PR18): a partly warm build publishes cached plus fresh units equal
// to its total at each tile size, the served probe's units cached, and
// equals cold.
#[test]
fn partial_warm_progress_at_each_tile_size() {
    let room = lit_floor_room([180, 120, 60, 255]);
    for edge in ProbeTile::AUTHORED {
        let tile = ProbeTile::authored(edge).unwrap();
        let (_dir, cache) = fresh_cache();
        with_inputs_at(&room, &two_pools(false), tile, |inputs| {
            run(inputs, Some(&cache))
        });
        let progress = StageProgress::indeterminate();
        let control = BakeControl::new(Arc::new(Governor::new(4, false)), &progress);
        let partial = with_inputs_at(&room, &two_pools(true), tile, |inputs| {
            bake_or_load_reflection_probes(inputs, Some(&cache), &control).unwrap()
        });
        assert_eq!(partial.served, [true, false], "{edge}²");
        let counts = progress.counts();
        let per_probe = tile.interior() as usize + 1;
        assert_eq!(counts.total, Some(1 + 2 * per_probe), "{edge}²");
        assert_eq!(counts.cached + counts.fresh, 1 + 2 * per_probe, "{edge}²");
        assert_eq!(
            counts.cached, per_probe,
            "{edge}²: the served probe's units"
        );
        let cold = with_inputs_at(&room, &two_pools(true), tile, |inputs| {
            bytes(&run(inputs, None))
        });
        assert_eq!(bytes(&partial), cold, "{edge}²");
    }
}

/// One worker and one permit: probes run a window of one, parts publish in
/// probe order.
pub(super) fn one_worker<R: Send>(f: impl FnOnce(&BakeControl) -> R + Send) -> R {
    let progress = StageProgress::indeterminate();
    let control = BakeControl::new(Arc::new(Governor::new(1, false)), &progress);
    rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .unwrap()
        .install(|| f(&control))
}

// AC 33 (PR19): a build stopped right after its sixth probe part publishes
// (the geometry snapshot, probe 0's records, entry, summary and filing,
// then probe 1's records) leaves every part whole or absent; the next
// build serves probe 0, re-shades probe 1 from its records, captures the
// rest whole, and equals cold.
#[test]
fn stopped_mid_stage_leaves_parts_whole_or_absent_and_the_next_build_equals_cold() {
    let room = every_term_room();
    let environment = pools(4);
    let dir = tempfile::tempdir().unwrap();
    let published = Arc::new(AtomicUsize::new(0));
    let stopping = {
        let published = Arc::clone(&published);
        StageCache::new(dir.path())
            .unwrap()
            .with_entry_write_hook(move |stage| {
                if stage == STAGE_ID && published.fetch_add(1, Ordering::SeqCst) + 1 == 6 {
                    panic!("the build stops after its sixth probe part");
                }
            })
    };
    let stopped = std::panic::catch_unwind(AssertUnwindSafe(|| {
        one_worker(|control| {
            with_inputs(&room, &environment, |inputs| {
                bake_or_load_reflection_probes(inputs, Some(&stopping), control)
            })
        })
    }));
    assert!(stopped.is_err(), "the build stopped");
    assert_eq!(published.load(Ordering::SeqCst), 6);
    let counts = ProbePart::ALL.map(|part| part_files(dir.path(), part).len());
    assert_eq!(
        counts,
        [1, 1, 2, 1, 1],
        "entries, summaries, records, snapshots, filings"
    );
    for part in ProbePart::ALL {
        for name in part_files(dir.path(), part) {
            let path = dir
                .path()
                .join("reflection-probes")
                .join(part.dir())
                .join(&name);
            assert!(
                crate::cache::decode_entry_file_for_test(&path).is_some(),
                "{part:?}/{name} is whole"
            );
        }
    }
    let resumed = one_worker(|control| {
        with_inputs(&room, &environment, |inputs| {
            bake_or_load_reflection_probes(
                inputs,
                Some(&StageCache::new(dir.path()).unwrap()),
                control,
            )
            .unwrap()
        })
    });
    assert_eq!(resumed.served, [true, false, false, false]);
    assert_eq!(
        resumed.work[1],
        probe_records::ProbeWork::Reshaded,
        "probe 1's records outlived its entry"
    );
    assert_eq!(bytes(&resumed), cold(&room, &environment));
}

// AC 33 (PR20): two fluid entities with one pool give two probes of equal
// placement; at four workers, cold and warm, the section equals a cold
// build at one.
#[test]
fn equal_placement_jobs4() {
    let room = every_term_room();
    let face = up_rect(-1.0, -1.0, 1.0, 1.0, 0.5);
    let twins = volumes(vec![
        fluid_volume(5, std::slice::from_ref(&face)),
        fluid_volume(6, &[face]),
    ]);
    let single = rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .unwrap()
        .install(|| cold(&room, &twins));
    let section = single.as_ref().expect("both twins keep probes");
    let probes = ReflectionProbesSection::from_bytes(section).unwrap().probes;
    assert_eq!(probes.len(), 2);
    assert_eq!(probes[0].capture_point, probes[1].capture_point);
    assert_eq!(
        (probes[0].box_min, probes[0].box_max),
        (probes[1].box_min, probes[1].box_max)
    );
    let (_dir, cache) = fresh_cache();
    let four = rayon::ThreadPoolBuilder::new()
        .num_threads(4)
        .build()
        .unwrap();
    let control = BakeControl::new(
        Arc::new(Governor::new(4, false)),
        &StageProgress::indeterminate(),
    );
    for build in ["cold", "warm"] {
        let outcome = four.install(|| {
            with_inputs(&room, &twins, |inputs| {
                bake_or_load_reflection_probes(inputs, Some(&cache), &control).unwrap()
            })
        });
        assert_eq!(bytes(&outcome), single, "{build}");
    }
}

// AC 34, cache edges: a level with no probe writes no entry or summary.
#[test]
fn edge_no_probes_writes_no_entry() {
    let room = lit_floor_room([200, 40, 40, 255]);
    let (dir, cache) = fresh_cache();
    let outcome = warm(&room, &volumes(Vec::new()), &cache);
    assert!(outcome.section.is_none());
    for part in ProbePart::ALL {
        assert!(part_files(dir.path(), part).is_empty(), "{part:?}");
        assert_eq!(cache.probe_part_tally(part), Default::default(), "{part:?}");
    }
}

// AC 34, cache edges: one probe hits on a no-op build, and equals cold.
#[test]
fn edge_one_probe_hits_on_noop() {
    let room = lit_floor_room([200, 40, 40, 255]);
    let (_dir, cache) = fresh_cache();
    assert_eq!(split(&warm(&room, &pool(), &cache)), (0, 1));
    let noop = warm(&room, &pool(), &cache);
    assert_eq!(split(&noop), (1, 0));
    assert_eq!(bytes(&noop), cold(&room, &pool()));
}

// AC 34, cache edges (PR15, PR16): a probe whose capture point moves
// misses its records and re-traces every primary ray; a light edit after
// it re-shades from the records written at the new point. Each equals
// cold.
#[test]
fn edge_moved_capture_point_captures_whole() {
    let room = lit_floor_room([200, 40, 40, 255]);
    let (_dir, cache) = fresh_cache();
    warm(&room, &pool(), &cache);
    let raised = volumes(vec![fluid_volume(5, &[up_rect(-1.0, -1.0, 1.0, 1.0, 0.6)])]);
    let moved = warm(&room, &raised, &cache);
    assert_eq!(
        moved.work,
        [ProbeWork::CapturedWhole(CaptureWhy::NoRecords)]
    );
    let interior = u64::from(ProbeTile::DEFAULT.interior());
    assert_eq!(
        moved.primary_rays,
        4 * interior * interior,
        "every primary ray"
    );
    assert_eq!(bytes(&moved), cold(&room, &raised));
    let mut lit = lit_floor_room([200, 40, 40, 255]);
    lit.lightmap.blocks[0] = uniform_block(8, 8, 0.5);
    let relit = warm(&lit, &raised, &cache);
    assert_eq!(relit.work, [ProbeWork::Reshaded]);
    assert_eq!(relit.primary_rays, 0, "no primary ray traced");
    assert_eq!(bytes(&relit), cold(&lit, &raised));
}

// AC 5 (PR22): a wall moved into the room, which the derived box's fit
// rays meet, changes the box, so the probe's placement output and every
// key it folds move: it captures whole, and equals cold.
#[test]
fn box_fit_edit_recaptures() {
    let rgba = [200, 40, 40, 255];
    let moved = || {
        lit_floor_room_with(rgba, |builder| {
            let (lo, hi) = (Vec3::new(-3.0, 0.0, -3.0), Vec3::new(3.0, 3.0, 3.0));
            builder.push_face(Vec3::NEG_X, &rect(lo, hi, 0, 2.0), 1, lo, 0, [[0.0; 2]; 4]);
        })
    };
    let (_dir, cache) = fresh_cache();
    let first = warm(&lit_floor_room(rgba), &pool(), &cache);
    let second = warm(&moved(), &pool(), &cache);
    let box_max = |outcome: &ReflectionProbeOutcome| {
        outcome.section.as_ref().expect("a probe is kept").probes[0].box_max
    };
    assert_ne!(
        box_max(&first),
        box_max(&second),
        "the wall moves the fitted box"
    );
    assert_eq!(
        second.work,
        [ProbeWork::CapturedWhole(CaptureWhy::NoRecords)]
    );
    assert_eq!(bytes(&second), cold(&moved(), &pool()));
}

// AC 22, stage half: an interactive build over a cache, cold and warm,
// equals `--release`, which opens no stage cache, glossy probes included:
// a glossy floor's probe and a pool's. No bake fidelity reaches the stage,
// so `low` and `high` share these inputs; `probe_fidelity_tests` builds
// both through the pipeline. This test never sets a fidelity: cached equals
// uncached at the stage, which is the `high`-vs-`--release` claim only
// because the stage has no fidelity input.
#[test]
fn interactive_high_equals_release_glossy() {
    let mut room = rooms(2);
    room.extras.glossy_reflections = true;
    write_glossy_prm(room.prm_dir.path(), [99; 32]);
    room.keys.insert("floor1".to_string(), [99; 32]);
    let pools = room_pools(&[0]);
    let release = cold(&room, &pools);
    let (_dir, cache) = fresh_cache();
    let first = warm(&room, &pools, &cache);
    assert!(
        !first
            .section
            .as_ref()
            .expect("probes are kept")
            .world_bindings
            .is_empty(),
        "a glossy probe binds"
    );
    assert_eq!(split(&first), (0, 2));
    assert_eq!(bytes(&first), release);
    let again = warm(&room, &pools, &cache);
    assert_eq!(split(&again), (2, 0));
    assert_eq!(bytes(&again), release);
}

// The probe cache line: probes hit and captured whole, and the bytes the
// build's entry and summary reads and writes moved, by the cache's tally.
#[test]
fn cache_line_reports_hits_and_part_bytes() {
    let room = lit_floor_room([180, 120, 60, 255]);
    let (_dir, cache) = fresh_cache();
    warm(&room, &two_pools(false), &cache);
    let tally = |part| cache.probe_part_tally(part);
    let (entries, summaries) = (tally(ProbePart::Entry), tally(ProbePart::Summary));
    let logs = LogCapture::start();
    let partial = warm(&room, &two_pools(true), &cache);
    assert_eq!(partial.served, [true, false]);
    let delta = |after: crate::cache::ProbePartTally, before: crate::cache::ProbePartTally| {
        (
            after.read_bytes - before.read_bytes,
            after.written_bytes - before.written_bytes,
        )
    };
    let (entry_read, entry_written) = delta(tally(ProbePart::Entry), entries);
    let (summary_read, summary_written) = delta(tally(ProbePart::Summary), summaries);
    assert!(entry_read > 0 && entry_written > 0 && summary_read > 0 && summary_written > 0);
    logs.assert_logged_once(
        LogLevel::Info,
        &format!(
            "[cache] reflection_probes miss: 1 of 2 probe(s) hit (0 after judging records), 0 \
             re-shaded, 0 partly re-traced (0 rays), 1 captured whole (0 past the dense-change \
             cutoff); entries {entry_read} B read, {entry_written} B written; summaries \
             {summary_read} B read, {summary_written} B written"
        ),
    );
}
