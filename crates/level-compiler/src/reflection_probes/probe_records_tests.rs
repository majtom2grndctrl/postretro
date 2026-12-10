// Primary-ray records: rebuilt outcomes equal traced ones, the segment oracle, light and brush edits in one build, the dense cutoff, pricing, partial loss, stale records, re-stamping, superseded parts and snapshots, twins, the snapshot a priced-off or unread set names, filing repair, the snapshot's eviction order, the cache line and part sizes, each equal to cold.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality: Reflection-probe locality)

use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use log::Level as LogLevel;
use postretro_test_log_capture::LogCapture;

use super::capture::{SUPERSAMPLE_OFFSETS, octahedral_direction, sample_uv};
use super::capture_exclusion::RayOutcome;
use super::capture_exclusion_test_fixtures::{
    CEILING_TEXTURE, CaptureFixture, ROOM_MAX, exclusion, pillar as brush_pillar, pool_entity,
    textured_room,
};
use super::capture_exclusion_tests::{IN_CEILING, IN_PILLAR, only_probe};
use super::placement_test_fixtures::textured_box_brush;
use super::probe_cache_test_fixtures::{
    bytes, cold, fresh_cache, lit_rooms, lit_rooms_with, one_worker, part_files, room_face,
    room_pools, warm,
};
use super::probe_records::{
    CaptureWhy, CurrentGeometry, ProbeResolver, ProbeWork, RowRecords, Stamp, WorkCounts,
};
use super::probe_records_test_fixtures::{
    gap_panel, oracle_rooms, part_counts, pillar, record_sets, segment_oracle, under_lid,
};
use super::probe_window_tests::pools;
use super::reflection_probes_test_fixtures::{GeometryBuilder, fluid_volume, up_rect, volumes};
use super::tests::{LitFloorRoom, every_term_room, uniform_block, with_inputs, with_inputs_at};
use super::tile::ProbeTile;
use super::*;
use crate::cache::{ProbePart, StageCache};
use crate::governor::Governor;
use crate::reporter::StageProgress;

/// Every lightmap block of `room` at `irradiance`: a light edit every probe's
/// summary reads.
fn relight(room: &mut LitFloorRoom, irradiance: f32) {
    for block in &mut room.lightmap.blocks {
        *block = uniform_block(8, 8, irradiance);
    }
}

/// Room `room`'s floor block at `irradiance`: a light edit only its probe
/// reads.
fn relight_floor(room: &mut LitFloorRoom, index: u32, irradiance: f32) {
    room.lightmap.blocks[room_face(index, 0)] = uniform_block(8, 8, irradiance);
}

// Re-shade rebuilds each recorded outcome exactly as the trace reported it:
// hits and leak guards re-intersect their triangle, fills rebuild from
// their sides and lit triangle. On the pool room with a pillar to the
// ceiling, whose excluded pillar fills from the ceiling, and with a kept
// brush overlapping the ceiling above the pillar, whose bottom is
// coplanar with the ceiling's.
#[test]
fn every_cold_outcome_rebuilds_from_its_record() {
    let over = textured_box_brush([32.0, -16.0, 128.0], [64.0, 16.0, 140.0], CEILING_TEXTURE);
    let mut overlapping = textured_room();
    overlapping.push(over);
    overlapping.push(brush_pillar(ROOM_MAX[2]));
    let fixtures = [
        CaptureFixture::pool_room(Some(ROOM_MAX[2])),
        CaptureFixture::compile(&overlapping, &[pool_entity()]),
    ];
    let mut kinds = [0usize; 4];
    for room in &fixtures {
        let pillar_brush = room.brush_at(IN_PILLAR);
        assert!(room.brush_at(IN_CEILING) != pillar_brush);
        let current = CurrentGeometry::of(&room.world.geometry);
        room.with_scene(|scene, probes| {
            let probe = only_probe(probes);
            let filter = exclusion(scene, probe, &[pillar_brush]);
            let resolver = ProbeResolver::new(&current, Stamp::Current, &filter);
            let origin = probe.capture_point_vec3();
            let interior = scene.tile.interior();
            for row in 0..interior {
                let mut records = RowRecords::default();
                let mut traced = Vec::new();
                for column in 0..interior {
                    for sample in 0..SUPERSAMPLE_OFFSETS.len() {
                        let (u, v) = sample_uv(interior, row, column, sample);
                        let direction = octahedral_direction(u, v);
                        let outcome = scene.trace(origin, direction, &filter);
                        records.push(&scene.tracer, scene.brushes.volumes, &outcome);
                        kinds[match outcome {
                            RayOutcome::Miss => 0,
                            RayOutcome::Hit(_) => 1,
                            RayOutcome::LeakGuard(_) => 2,
                            RayOutcome::Fill(_) => 3,
                        }] += 1;
                        traced.push((direction, outcome));
                    }
                }
                assert!(!records.broken, "every outcome records");
                let set = super::probe_records::ProbeRecordSet::of_rows(
                    current.stamp(),
                    interior,
                    (0..interior).map(|r| {
                        if r == row {
                            records.clone()
                        } else {
                            filler(interior)
                        }
                    }),
                )
                .expect("a whole set");
                let mut recorded = set.row(row);
                for (ray, (direction, outcome)) in traced.into_iter().enumerate() {
                    let record = recorded.next(ray as u32);
                    let rebuilt = resolver.rebuild(scene, &filter, record, origin, direction);
                    assert_eq!(rebuilt, Some(outcome), "row {row}, ray {ray}");
                }
            }
        });
    }
    assert!(
        kinds[1] > 0 && kinds[3] > 0,
        "hits and fills rebuild: {kinds:?}"
    );
}

/// A row of misses: the rows a one-row set's other rows hold.
fn filler(interior: u32) -> RowRecords {
    RowRecords {
        words: vec![0; super::probe_records::rays_per_row(interior) as usize],
        sides: Vec::new(),
        broken: false,
    }
}

// One build edits four rooms' geometry, checked against a brute-force
// oracle of every primary and shadow segment of the cold capture before
// it. A step in room 2 and a slab under room 3's open floor cross primary
// segments (room 3's are misses), and those probes re-trace exactly those
// rays; a panel in the gap crosses only room 0's shadow segments toward the
// gap light, and room 0 re-shades with no ray traced; room 1 is untouched
// and hits after judging. The slab grows the level's bounds, so the ray
// length no key folds moves too.
#[test]
fn brush_edit_matches_segment_oracle() {
    let environment = room_pools(&[0, 1, 2, 3]);
    let before = oracle_rooms(|_| {});
    let after = oracle_rooms(|builder| {
        gap_panel(builder);
        pillar(builder, 2);
        under_lid(builder, 3);
    });
    let (_dir, cache) = fresh_cache();
    assert_eq!(warm(&before, &environment, &cache).captured_whole, 4);
    let oracle = segment_oracle(&before, &after.geometry, &environment);
    assert!(
        oracle[0].primary.is_empty() && oracle[0].shadow,
        "room 0: shadow only"
    );
    assert!(
        oracle[1].primary.is_empty() && !oracle[1].shadow,
        "room 1: untouched"
    );
    assert!(!oracle[2].primary.is_empty() && !oracle[3].primary.is_empty());
    let edited = warm(&after, &environment, &cache);
    assert_eq!(bytes(&edited), cold(&after, &environment));
    for (probe, expected) in oracle.iter().enumerate() {
        let work = edited.work[probe];
        if !expected.primary.is_empty() {
            assert_eq!(
                work,
                ProbeWork::PartlyRetraced {
                    rays: expected.primary.len() as u64
                },
                "probe {probe}"
            );
            assert_eq!(edited.retraced[probe], expected.primary, "probe {probe}");
        } else if expected.shadow {
            assert_eq!(work, ProbeWork::Reshaded, "probe {probe}");
        } else {
            assert_eq!(work, ProbeWork::HitJudged, "probe {probe}");
        }
    }
    // The next build finds every probe under this geometry's keys.
    let noop = warm(&after, &environment, &cache);
    assert_eq!(noop.work, [ProbeWork::Hit; 4]);
}

// One build with a light edit reaching room 0 and room 2 and a
// brush edit in room 1 and room 2. Room 0 re-shades with no ray traced,
// room 1 re-traces its crossing rays, room 2 does both in one pass. Each
// probe's records afterwards describe the post-edit rays: equal to a cold
// build's and stamped with the new geometry, room 0's too, though no ray
// of it re-traced.
#[test]
fn light_and_brush_edit_one_build() {
    let environment = room_pools(&[0, 1, 2]);
    let mut edited = lit_rooms_with(|builder| {
        pillar(builder, 1);
        pillar(builder, 2);
    });
    relight_floor(&mut edited, 0, 2.0);
    relight_floor(&mut edited, 2, 2.0);
    let (dir, cache) = fresh_cache();
    warm(&lit_rooms(), &environment, &cache);
    let outcome = warm(&edited, &environment, &cache);
    assert_eq!(bytes(&outcome), cold(&edited, &environment));
    assert_eq!(outcome.work[0], ProbeWork::Reshaded);
    for probe in [1, 2] {
        assert!(
            matches!(outcome.work[probe], ProbeWork::PartlyRetraced { rays } if rays > 0),
            "probe {probe}: {:?}",
            outcome.work[probe]
        );
    }
    let (cold_dir, cold_cache) = fresh_cache();
    warm(&edited, &environment, &cold_cache);
    let interior = ProbeTile::DEFAULT.interior();
    let after = record_sets(dir.path(), interior);
    let reference = record_sets(cold_dir.path(), interior);
    assert_eq!(after.len(), 3);
    let stamp = CurrentGeometry::of(&edited.geometry).stamp();
    for ((name, set), (cold_name, cold_set)) in after.iter().zip(&reference) {
        assert_eq!(name, cold_name);
        assert_eq!(set, cold_set, "{name}");
        assert_eq!(set.stamp, stamp, "{name}");
    }
}

// A brush edit past the dense-change cutoff (forced to 0)
// captures every probe whole and leaves whole records, equal to a cold
// build's; a light edit every probe's summary reads re-shades every probe,
// traces no primary ray, and never takes the cold path.
#[test]
fn dense_brush_cold_light_never_cold() {
    let environment = room_pools(&[0, 1, 2]);
    let dir = tempfile::tempdir().unwrap();
    let cache = StageCache::new(dir.path())
        .unwrap()
        .with_dense_change_threshold(0.0);
    warm(&lit_rooms(), &environment, &cache);
    let mut edited = lit_rooms_with(|builder| pillar(builder, 1));
    let brushed = warm(&edited, &environment, &cache);
    assert_eq!(
        brushed.work,
        [ProbeWork::CapturedWhole(CaptureWhy::Dense); 3]
    );
    assert_eq!(bytes(&brushed), cold(&edited, &environment));
    let (cold_dir, cold_cache) = fresh_cache();
    warm(&edited, &environment, &cold_cache);
    let interior = ProbeTile::DEFAULT.interior();
    assert_eq!(
        record_sets(dir.path(), interior),
        record_sets(cold_dir.path(), interior)
    );
    relight(&mut edited, 3.0);
    let lit = warm(&edited, &environment, &cache);
    assert_eq!(lit.work, [ProbeWork::Reshaded; 3]);
    assert_eq!(lit.primary_rays, 0);
    assert_eq!(bytes(&lit), cold(&edited, &environment));
}

// Records priced on, off, then on across
// light edits. Build 2 shrinks the probe budget, whose sweep evicts the
// records, prices them off with one warning, captures whole and writes
// none; build 3 restores the budget, captures whole and writes records;
// build 4 re-shades. Only build 2 warns. Each equals cold.
#[test]
fn pricing_on_off_on() {
    let environment = room_pools(&[0]);
    let mut room = lit_rooms();
    let (dir, cache) = fresh_cache();
    let build = |room: &LitFloorRoom, budget: u64, warns: bool| {
        cache.prune_probe_parts(budget);
        let logs = LogCapture::start();
        let outcome = warm(room, &environment, &cache);
        if warns {
            logs.assert_logged_once(LogLevel::Warn, "records priced off for 1 of 1 probe(s)");
        } else {
            logs.assert_not_logged(LogLevel::Warn, "records priced off");
        }
        assert_eq!(bytes(&outcome), cold(room, &environment));
        outcome
    };
    let budget = crate::cache::DEFAULT_PROBE_MAX_BYTES;
    let first = build(&room, budget, false);
    assert_eq!(
        first.work,
        [ProbeWork::CapturedWhole(CaptureWhy::NoRecords)]
    );
    assert_eq!(part_files(dir.path(), ProbePart::Records).len(), 1);
    relight(&mut room, 2.0);
    let writes = || cache.probe_part_tally(ProbePart::Records).writes;
    let written = writes();
    // A budget below one probe's entry: the sweep evicts every part, records
    // first, and the ceiling admits no record set.
    let off = build(&room, 1, true);
    assert_eq!(off.work, [ProbeWork::CapturedWhole(CaptureWhy::PricedOff)]);
    assert_eq!(
        off.admission.map(|admission| admission.priced_off()),
        Some(1)
    );
    assert_eq!(writes(), written, "no record set written");
    assert!(part_files(dir.path(), ProbePart::Records).is_empty());
    relight(&mut room, 3.0);
    let on = build(&room, budget, false);
    assert_eq!(on.work, [ProbeWork::CapturedWhole(CaptureWhy::NoRecords)]);
    assert_eq!(part_files(dir.path(), ProbePart::Records).len(), 1);
    relight(&mut room, 4.0);
    let reshaded = build(&room, budget, false);
    assert_eq!(reshaded.work, [ProbeWork::Reshaded]);
}

/// Remove every part of `part` under `root`.
fn remove_all(root: &std::path::Path, part: ProbePart) {
    for name in part_files(root, part) {
        std::fs::remove_file(root.join("reflection-probes").join(part.dir()).join(name)).unwrap();
    }
}

// After a warm build, losing only the entries, only the
// records, only the summaries, or only the geometry snapshot costs
// locality, never bytes: a no-op build and then a light edit each equal
// cold, and no torn set hits.
#[test]
fn partial_loss_costs_locality_not_bytes() {
    let environment = room_pools(&[0, 1]);
    for (lost, noop, lit) in [
        (ProbePart::Entry, ProbeWork::Reshaded, ProbeWork::Reshaded),
        (
            ProbePart::Records,
            ProbeWork::Hit,
            ProbeWork::CapturedWhole(CaptureWhy::NoRecords),
        ),
        (
            ProbePart::Summary,
            ProbeWork::HitJudged,
            ProbeWork::Reshaded,
        ),
        (ProbePart::Geometry, ProbeWork::Hit, ProbeWork::Reshaded),
    ] {
        let mut room = lit_rooms();
        let (dir, cache) = fresh_cache();
        warm(&room, &environment, &cache);
        remove_all(dir.path(), lost);
        let after_noop = warm(&room, &environment, &cache);
        assert_eq!(bytes(&after_noop), cold(&room, &environment), "{lost:?}");
        assert_eq!(after_noop.work, [noop; 2], "{lost:?}: no-op");
        relight(&mut room, 2.0);
        let after_light = warm(&room, &environment, &cache);
        assert_eq!(bytes(&after_light), cold(&room, &environment), "{lost:?}");
        assert_eq!(after_light.work, [lit; 2], "{lost:?}: light edit");
    }
    // A geometry edit after the snapshot is lost: the records cannot be
    // judged, and the probes capture whole.
    let (dir, cache) = fresh_cache();
    warm(&lit_rooms(), &environment, &cache);
    remove_all(dir.path(), ProbePart::Geometry);
    let edited = lit_rooms_with(|builder| pillar(builder, 1));
    let outcome = warm(&edited, &environment, &cache);
    assert_eq!(
        outcome.work,
        [ProbeWork::CapturedWhole(CaptureWhy::Lost); 2]
    );
    assert_eq!(bytes(&outcome), cold(&edited, &environment));
}

// A brush edit deletes the triangles room 1's records name;
// those rays re-trace, then a light edit re-shades from the new records.
// Each equals cold.
#[test]
fn stale_record_retraces() {
    let environment = room_pools(&[0, 1]);
    let (_dir, cache) = fresh_cache();
    warm(
        &lit_rooms_with(|builder| pillar(builder, 1)),
        &environment,
        &cache,
    );
    let mut removed = lit_rooms();
    let outcome = warm(&removed, &environment, &cache);
    assert_eq!(bytes(&outcome), cold(&removed, &environment));
    assert_eq!(outcome.work[0], ProbeWork::HitJudged);
    assert!(matches!(outcome.work[1], ProbeWork::PartlyRetraced { rays } if rays > 0));
    relight(&mut removed, 2.0);
    let lit = warm(&removed, &environment, &cache);
    assert_eq!(lit.work, [ProbeWork::Reshaded; 2]);
    assert_eq!(bytes(&lit), cold(&removed, &environment));
}

// The probe cache line's counts equal the build's counters and its
// bytes the cache's tally, on a build that hits, re-shades and re-traces.
#[test]
fn cache_line_matches_counters() {
    let environment = room_pools(&[0, 1, 2]);
    let (_dir, cache) = fresh_cache();
    warm(&lit_rooms(), &environment, &cache);
    let mut edited = lit_rooms_with(|builder| pillar(builder, 2));
    relight_floor(&mut edited, 0, 2.0);
    let before = ProbePart::ALL.map(|part| cache.probe_part_tally(part));
    let logs = LogCapture::start();
    let outcome = warm(&edited, &environment, &cache);
    let counts = WorkCounts::of(&outcome.work);
    assert_eq!(
        (
            counts.hit,
            counts.judged,
            counts.reshaded,
            counts.partly_retraced,
            counts.whole
        ),
        (1, 1, 1, 1, 0)
    );
    assert_eq!(
        counts.retraced_rays,
        outcome
            .retraced
            .iter()
            .map(|rays| rays.len() as u64)
            .sum::<u64>()
    );
    let parts: Vec<String> = ProbePart::ALL
        .iter()
        .zip(before)
        .map(|(&part, before)| {
            let after = cache.probe_part_tally(part);
            format!(
                "{} {} B read, {} B written",
                part.dir(),
                after.read_bytes - before.read_bytes,
                after.written_bytes - before.written_bytes
            )
        })
        .collect();
    logs.assert_logged_once(
        LogLevel::Info,
        &format!(
            "[cache] reflection_probes miss: 1 of 3 probe(s) hit (1 after judging records), 1 \
             re-shaded, 1 partly re-traced ({} rays), 0 captured whole (0 past the dense-change \
             cutoff); {}",
            counts.retraced_rays,
            parts.join("; ")
        ),
    );
}

// After a cold build with records priced on, each probe holds one
// entry, one summary, one record set and one filing, beside the build's one
// geometry snapshot; each record set holds one record per primary ray, four per
// interior texel, at every tile size.
#[test]
fn one_part_each_per_probe_and_a_record_per_primary_ray() {
    let room = every_term_room();
    let environment = pools(3);
    for tile in [ProbeTile::DEFAULT, ProbeTile::authored(256).unwrap()] {
        let (dir, cache) = fresh_cache();
        let outcome = with_inputs_at(&room, &environment, tile, |inputs| {
            bake_or_load_reflection_probes(inputs, Some(&cache), &BakeControl::unrestricted())
                .unwrap()
        });
        assert_eq!(part_counts(dir.path()), [3, 3, 3, 1, 3], "{tile:?}");
        let interior = tile.interior();
        let sets = record_sets(dir.path(), interior);
        for (_, set) in &sets {
            assert_eq!(set.rays(), 4 * (interior * interior) as usize, "{tile:?}");
        }
        assert_eq!(
            sets.iter().map(|(_, set)| set.rays() as u64).sum::<u64>(),
            outcome.primary_rays,
            "one record per traced primary ray"
        );
    }
}

/// The entry, summary, record, snapshot and filing names under `root` equal
/// those a cold build of `room` files: no superseded part is left beside
/// them, and one geometry snapshot, the current geometry's.
fn assert_live_parts_equal_cold(
    root: &std::path::Path,
    room: &LitFloorRoom,
    environment: &postretro_level_format::environment_volumes::EnvironmentVolumesSection,
) {
    let (cold_dir, cold_cache) = fresh_cache();
    warm(room, environment, &cold_cache);
    assert_eq!(
        part_files(cold_dir.path(), ProbePart::Geometry).len(),
        1,
        "a cold build files one snapshot"
    );
    for part in ProbePart::ALL {
        assert_eq!(
            part_files(root, part),
            part_files(cold_dir.path(), part),
            "{part:?}"
        );
    }
}

/// The record sets under `root` equal those a cold build of `room` files,
/// stamp included.
fn assert_records_equal_cold(
    root: &std::path::Path,
    room: &LitFloorRoom,
    environment: &postretro_level_format::environment_volumes::EnvironmentVolumesSection,
) {
    let (cold_dir, cold_cache) = fresh_cache();
    warm(room, environment, &cold_cache);
    let interior = ProbeTile::DEFAULT.interior();
    assert_eq!(
        record_sets(root, interior),
        record_sets(cold_dir.path(), interior)
    );
}

/// Snapshot reads `cache` made during `build`.
fn snapshot_reads(cache: &StageCache, build: impl FnOnce()) -> u64 {
    let before = cache.probe_part_tally(ProbePart::Geometry).reads;
    build();
    cache.probe_part_tally(ProbePart::Geometry).reads - before
}

// The current geometry snapshot outlives the record sets stamped with it.
// After a cold build and two light edits that re-shade room 0's probe, a
// sweep that must free bytes evicts a record set no build read since, not
// the snapshot; a brush edit then judges every probe left with records and
// captures only the evicted one whole. Each equals cold.
#[test]
fn a_records_sweep_keeps_the_current_snapshot_so_a_brush_edit_judges() {
    let environment = room_pools(&[0, 1, 2]);
    let mut room = lit_rooms();
    let (dir, cache) = fresh_cache();
    warm(&room, &environment, &cache);
    for irradiance in [2.0, 3.0] {
        relight_floor(&mut room, 0, irradiance);
        let lit = warm(&room, &environment, &cache);
        assert_eq!(
            lit.work,
            [ProbeWork::Reshaded, ProbeWork::Hit, ProbeWork::Hit]
        );
        assert_eq!(bytes(&lit), cold(&room, &environment));
    }
    // A handle of its own, so the next build prices against the default.
    StageCache::new(dir.path())
        .unwrap()
        .prune_probe_parts(cache.probe_category_bytes() - 1);
    assert_eq!(
        part_files(dir.path(), ProbePart::Geometry).len(),
        1,
        "the snapshot stays"
    );
    assert_eq!(
        part_files(dir.path(), ProbePart::Records).len(),
        2,
        "one record set goes"
    );
    let mut edited = lit_rooms_with(|builder| pillar(builder, 1));
    relight_floor(&mut edited, 0, 3.0);
    let outcome = warm(&edited, &environment, &cache);
    assert_eq!(bytes(&outcome), cold(&edited, &environment));
    assert_eq!(outcome.work[0], ProbeWork::HitJudged, "{:?}", outcome.work);
    let whole = ProbeWork::CapturedWhole;
    assert!(
        !outcome.work.contains(&whole(CaptureWhy::Lost)),
        "{:?}",
        outcome.work
    );
    assert_eq!(
        outcome
            .work
            .iter()
            .filter(|&&work| work == whole(CaptureWhy::NoRecords))
            .count(),
        1,
        "{:?}",
        outcome.work
    );
}

// Light edits in a row leave one entry, one summary and one filing per
// probe: each re-shade removes the entry its previous filing named. After
// each, the cache holds exactly the parts a cold build of its inputs files.
#[test]
fn light_edits_in_a_row_leave_one_entry_per_probe() {
    let environment = room_pools(&[0, 1]);
    let mut room = lit_rooms();
    let (dir, cache) = fresh_cache();
    warm(&room, &environment, &cache);
    for irradiance in [2.0, 3.0, 4.0] {
        relight(&mut room, irradiance);
        let lit = warm(&room, &environment, &cache);
        assert_eq!(lit.work, [ProbeWork::Reshaded; 2]);
        assert_eq!(bytes(&lit), cold(&room, &environment));
        assert_eq!(part_counts(dir.path()), [2, 2, 2, 1, 2], "{irradiance}");
        assert_live_parts_equal_cold(dir.path(), &room, &environment);
    }
}

// A brush edit whose pillar room 1's re-traced rays now hit changes that
// probe's face set: the summary and entry it filed before go. Room 0,
// served after judging, moves its own rather than copying them. A light
// edit after it moves only the entries. After each build the cache holds
// exactly the parts a cold build files, and each equals cold.
#[test]
fn a_retrace_that_changes_the_face_set_removes_the_superseded_entry() {
    let environment = room_pools(&[0, 1]);
    let (dir, cache) = fresh_cache();
    warm(&lit_rooms(), &environment, &cache);
    let mut edited = lit_rooms_with(|builder| pillar(builder, 1));
    let brushed = warm(&edited, &environment, &cache);
    assert_eq!(bytes(&brushed), cold(&edited, &environment));
    assert_eq!(brushed.work[0], ProbeWork::HitJudged);
    assert!(
        matches!(brushed.work[1], ProbeWork::PartlyRetraced { rays } if rays > 0),
        "{:?}",
        brushed.work
    );
    assert_live_parts_equal_cold(dir.path(), &edited, &environment);
    relight(&mut edited, 2.0);
    let lit = warm(&edited, &environment, &cache);
    assert_eq!(lit.work, [ProbeWork::Reshaded; 2]);
    assert_eq!(bytes(&lit), cold(&edited, &environment));
    assert_live_parts_equal_cold(dir.path(), &edited, &environment);
}

/// The edit [`a_brush_edit_restamps_every_judged_record_set`] makes to
/// [`oracle_rooms`]: a gap panel (room 0's shadow segments), a pillar in
/// room 2 and a slab under room 3 (primary segments); room 1 untouched.
fn oracle_edit(builder: &mut GeometryBuilder) {
    gap_panel(builder);
    pillar(builder, 2);
    under_lid(builder, 3);
}

// After a brush edit, every probe's records carry the new geometry's
// stamp, whatever its verdict: shadow only (room 0), untouched (room 1) or
// crossed (rooms 2 and 3), each set equal to a cold build's. So the next
// brush edit reads one earlier snapshot, not one per stamp left behind.
#[test]
fn a_brush_edit_restamps_every_judged_record_set() {
    let environment = room_pools(&[0, 1, 2, 3]);
    let after = oracle_rooms(oracle_edit);
    let (dir, cache) = fresh_cache();
    warm(&oracle_rooms(|_| {}), &environment, &cache);
    let edited = warm(&after, &environment, &cache);
    assert_eq!(bytes(&edited), cold(&after, &environment));
    assert_eq!(
        edited.work[..2],
        [ProbeWork::Reshaded, ProbeWork::HitJudged]
    );
    assert_records_equal_cold(dir.path(), &after, &environment);
    let again = oracle_rooms(|builder| {
        oracle_edit(builder);
        pillar(builder, 1);
    });
    let reads = snapshot_reads(&cache, || {
        let outcome = warm(&again, &environment, &cache);
        assert_eq!(bytes(&outcome), cold(&again, &environment));
    });
    assert_eq!(reads, 1, "one earlier snapshot");
}

// Records left at an earlier stamp while their probe filed under a later
// geometry (the first build's, restored after a brush edit, with the
// snapshot their stamp names, which a build that leaves a set unread keeps)
// re-stamp on the next light edit, which re-shades them: room 0's with no
// ray re-traced, room 1's across the pillar. Each set then equals a cold
// build's, and the next brush edit reads one earlier snapshot. Each build
// equals cold.
#[test]
fn a_light_edit_restamps_records_left_at_an_earlier_stamp() {
    let environment = room_pools(&[0, 1]);
    let (dir, cache) = fresh_cache();
    warm(&lit_rooms(), &environment, &cache);
    let saved = |part: ProbePart| -> Vec<(std::path::PathBuf, Vec<u8>)> {
        let at = dir.path().join("reflection-probes").join(part.dir());
        part_files(dir.path(), part)
            .into_iter()
            .map(|name| {
                let bytes = std::fs::read(at.join(&name)).unwrap();
                (at.join(name), bytes)
            })
            .collect()
    };
    let first = [saved(ProbePart::Records), saved(ProbePart::Geometry)].concat();
    let mut edited = lit_rooms_with(|builder| pillar(builder, 1));
    assert_eq!(
        bytes(&warm(&edited, &environment, &cache)),
        cold(&edited, &environment)
    );
    for (path, bytes) in &first {
        std::fs::write(path, bytes).unwrap();
    }
    relight(&mut edited, 2.0);
    let lit = warm(&edited, &environment, &cache);
    assert_eq!(bytes(&lit), cold(&edited, &environment));
    assert_eq!(lit.work[0], ProbeWork::Reshaded);
    assert!(
        matches!(lit.work[1], ProbeWork::PartlyRetraced { rays } if rays > 0),
        "{:?}",
        lit.work
    );
    assert_records_equal_cold(dir.path(), &edited, &environment);
    let mut again = lit_rooms_with(|builder| {
        pillar(builder, 1);
        pillar(builder, 0);
    });
    relight(&mut again, 2.0);
    let reads = snapshot_reads(&cache, || {
        let outcome = warm(&again, &environment, &cache);
        assert_eq!(bytes(&outcome), cold(&again, &environment));
    });
    assert_eq!(reads, 1, "one earlier snapshot");
}

// A brush edit re-stamps every probe's record set, so the first build's
// snapshot names no set and goes at stage end: the cache holds one
// snapshot, the edited geometry's, and exactly the parts a cold build of
// it files. Each build equals cold.
#[test]
fn a_brush_edit_removes_the_snapshot_no_record_set_names() {
    let environment = room_pools(&[0, 1]);
    let (dir, cache) = fresh_cache();
    warm(&lit_rooms(), &environment, &cache);
    let edited = lit_rooms_with(|builder| pillar(builder, 1));
    let outcome = warm(&edited, &environment, &cache);
    assert_eq!(bytes(&outcome), cold(&edited, &environment));
    assert_eq!(outcome.work[0], ProbeWork::HitJudged);
    assert_eq!(
        part_files(dir.path(), ProbePart::Geometry).len(),
        1,
        "one snapshot remains"
    );
    assert_live_parts_equal_cold(dir.path(), &edited, &environment);
}

/// Twins: two fluid entities over one pool in room 0, so two probes of one
/// ray key.
fn twin_pools() -> postretro_level_format::environment_volumes::EnvironmentVolumesSection {
    let face = up_rect(-1.0, -1.0, 1.0, 1.0, 0.5);
    volumes(vec![
        fluid_volume(20, std::slice::from_ref(&face)),
        fluid_volume(21, &[face]),
    ])
}

// Regression: the second of two twins judged clean in one window re-shaded.
// Twins judged clean in one window both serve: the first moves the entry to
// this build's keys, and the second finds it there. At four workers; each
// build equals cold and leaves exactly a cold build's parts.
#[test]
fn twins_judged_clean_in_one_window_both_serve_after_judging() {
    let twins = twin_pools();
    let four = rayon::ThreadPoolBuilder::new()
        .num_threads(4)
        .build()
        .unwrap();
    let control = BakeControl::new(
        Arc::new(Governor::new(4, false)),
        &StageProgress::indeterminate(),
    );
    let (dir, cache) = fresh_cache();
    let build = |room: &LitFloorRoom| {
        four.install(|| {
            with_inputs(room, &twins, |inputs| {
                bake_or_load_reflection_probes(inputs, Some(&cache), &control).unwrap()
            })
        })
    };
    let room = lit_rooms();
    let first = build(&room);
    assert_eq!(bytes(&first), cold(&room, &twins));
    assert_eq!(first.work.len(), 2, "both twins keep probes");
    assert_eq!(
        part_files(dir.path(), ProbePart::Records).len(),
        1,
        "the twins share one ray key"
    );
    let edited = lit_rooms_with(|builder| pillar(builder, 1));
    let outcome = build(&edited);
    assert_eq!(bytes(&outcome), cold(&edited, &twins));
    assert_eq!(outcome.work, [ProbeWork::HitJudged; 2]);
    assert_live_parts_equal_cold(dir.path(), &edited, &twins);
}

// Regression: twins in windows of their own kept the earlier snapshot.
// Under one worker each twin has a window: the first judges clean, moves
// the entry and re-stamps the shared record set; the second then hits
// directly under this build's keys. Its set was re-filed this build, so the
// first build's snapshot still goes: the cache holds exactly a cold build's
// parts, one snapshot among them, and each build equals cold.
#[test]
fn twins_in_windows_of_their_own_leave_one_snapshot() {
    let twins = twin_pools();
    let (dir, cache) = fresh_cache();
    let build = |room: &LitFloorRoom| {
        one_worker(|control| {
            with_inputs(room, &twins, |inputs| {
                bake_or_load_reflection_probes(inputs, Some(&cache), control).unwrap()
            })
        })
    };
    let room = lit_rooms();
    let first = build(&room);
    assert_eq!(bytes(&first), cold(&room, &twins));
    assert_eq!(
        part_files(dir.path(), ProbePart::Records).len(),
        1,
        "the twins share one ray key"
    );
    let edited = lit_rooms_with(|builder| pillar(builder, 1));
    let outcome = build(&edited);
    assert_eq!(bytes(&outcome), cold(&edited, &twins));
    assert_eq!(outcome.work, [ProbeWork::HitJudged, ProbeWork::Hit]);
    assert_live_parts_equal_cold(dir.path(), &edited, &twins);
}

// A probe priced off keeps its record set at the earlier stamp, so the
// build keeps that stamp's snapshot. A budget one record set short of both
// probes' prices room 1's off across a brush edit in room 0: room 0
// re-traces and re-stamps, room 1 captures whole, and two snapshots remain.
// A second brush edit at the full budget judges both sets, room 1's against
// the first snapshot (never lost), then leaves exactly a cold build's
// parts. Each build equals cold.
#[test]
fn a_probe_priced_off_keeps_the_snapshot_its_set_names() {
    let environment = room_pools(&[0, 1]);
    let (dir, cache) = fresh_cache();
    let first = warm(&lit_rooms(), &environment, &cache);
    let admission = first.admission.expect("a cached build prices records");
    assert_eq!(admission.priced_off(), 0);
    // The set-aside grows by the edit's few triangles, far under one record
    // set's price, so the edited build still admits room 0's.
    let set_aside = admission.budget - admission.ceiling;
    let before = part_counts(dir.path());
    cache.prune_probe_parts(set_aside + 2 * admission.price - 1);
    assert_eq!(part_counts(dir.path()), before, "the sweep evicts nothing");
    let once = lit_rooms_with(|builder| pillar(builder, 0));
    let priced = warm(&once, &environment, &cache);
    assert_eq!(bytes(&priced), cold(&once, &environment));
    assert_eq!(
        priced.admission.map(|admission| admission.priced_off()),
        Some(1)
    );
    assert!(
        matches!(priced.work[0], ProbeWork::PartlyRetraced { rays } if rays > 0),
        "{:?}",
        priced.work
    );
    assert_eq!(
        priced.work[1],
        ProbeWork::CapturedWhole(CaptureWhy::PricedOff)
    );
    assert_eq!(
        part_files(dir.path(), ProbePart::Geometry).len(),
        2,
        "room 1's set still names the first snapshot"
    );
    cache.prune_probe_parts(crate::cache::DEFAULT_PROBE_MAX_BYTES);
    let twice = lit_rooms_with(|builder| {
        pillar(builder, 0);
        pillar(builder, 1);
    });
    let judged = warm(&twice, &environment, &cache);
    assert_eq!(bytes(&judged), cold(&twice, &environment));
    assert_eq!(judged.work[0], ProbeWork::HitJudged);
    assert!(
        matches!(judged.work[1], ProbeWork::PartlyRetraced { rays } if rays > 0),
        "{:?}",
        judged.work
    );
    assert_live_parts_equal_cold(dir.path(), &twice, &environment);
}

// A probe served directly with its record set unread keeps the snapshot
// that set names. A build stopped after probe 0's filing, judged clean
// across a brush edit in room 1, leaves its entry and summary under the
// edited geometry's keys (the ones they superseded already removed) and its
// records at the first stamp. The next build serves probe 0 directly and
// keeps the first snapshot while room 1 re-traces from it; a second brush
// edit then re-traces probe 0's set against it, never lost. The cache then
// holds exactly a cold build's parts, and each build equals cold.
#[test]
fn a_probe_served_with_its_set_unread_keeps_the_snapshot_its_set_names() {
    let environment = room_pools(&[0, 1]);
    let dir = tempfile::tempdir().unwrap();
    warm(
        &lit_rooms(),
        &environment,
        &StageCache::new(dir.path()).unwrap(),
    );
    let published = Arc::new(AtomicUsize::new(0));
    let stopping = {
        let published = Arc::clone(&published);
        StageCache::new(dir.path())
            .unwrap()
            .with_entry_write_hook(move |stage| {
                // Probe 0's entry, summary and filing, before its records.
                if stage == STAGE_ID && published.fetch_add(1, Ordering::SeqCst) + 1 == 3 {
                    panic!("the build stops after probe 0's filing");
                }
            })
    };
    let once = lit_rooms_with(|builder| pillar(builder, 1));
    let stopped = std::panic::catch_unwind(AssertUnwindSafe(|| {
        one_worker(|control| {
            with_inputs(&once, &environment, |inputs| {
                bake_or_load_reflection_probes(inputs, Some(&stopping), control)
            })
        })
    }));
    assert!(stopped.is_err(), "the build stopped");
    assert_eq!(published.load(Ordering::SeqCst), 3);
    assert_eq!(
        part_counts(dir.path()),
        [2, 2, 2, 1, 2],
        "probe 0's superseded entry and summary go before its filing"
    );
    let cache = StageCache::new(dir.path()).unwrap();
    let resumed = warm(&once, &environment, &cache);
    assert_eq!(bytes(&resumed), cold(&once, &environment));
    assert_eq!(resumed.work[0], ProbeWork::Hit);
    assert!(
        matches!(resumed.work[1], ProbeWork::PartlyRetraced { rays } if rays > 0),
        "{:?}",
        resumed.work
    );
    assert_eq!(
        part_files(dir.path(), ProbePart::Geometry).len(),
        2,
        "probe 0's set still names the first snapshot"
    );
    let twice = lit_rooms_with(|builder| {
        pillar(builder, 0);
        pillar(builder, 1);
    });
    let judged = warm(&twice, &environment, &cache);
    assert_eq!(bytes(&judged), cold(&twice, &environment));
    assert!(
        matches!(judged.work[0], ProbeWork::PartlyRetraced { rays } if rays > 0),
        "{:?}",
        judged.work
    );
    // Probe 1's set is judged against the snapshot it names, not lost: room
    // 0's pillar crosses some of its rays, so it re-traces only those.
    assert!(
        matches!(
            judged.work[1],
            ProbeWork::HitJudged | ProbeWork::PartlyRetraced { .. }
        ),
        "{:?}",
        judged.work
    );
    assert_live_parts_equal_cold(dir.path(), &twice, &environment);
}

// Regression: a served probe's missing filing left its old entry behind.
// A build stopped after probe 0's summary write, before its filing, leaves
// it unfiled; the no-op build after serves it and files it, so the light
// edit after that removes the entry the filing names. The cache then holds
// exactly the parts a cold build files, and each build equals cold.
#[test]
fn a_served_probe_files_its_missing_filing_so_the_next_edit_removes_its_entry() {
    let environment = room_pools(&[0, 1]);
    let mut room = lit_rooms();
    let dir = tempfile::tempdir().unwrap();
    let published = Arc::new(AtomicUsize::new(0));
    let stopping = {
        let published = Arc::clone(&published);
        StageCache::new(dir.path())
            .unwrap()
            .with_entry_write_hook(move |stage| {
                // The snapshot, then probe 0's records, entry and summary.
                if stage == STAGE_ID && published.fetch_add(1, Ordering::SeqCst) + 1 == 4 {
                    panic!("the build stops before probe 0's filing");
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
    assert_eq!(
        ProbePart::ALL.map(|part| part_files(dir.path(), part).len()),
        [1, 1, 1, 1, 0],
        "entries, summaries, records, snapshots, filings"
    );
    let cache = StageCache::new(dir.path()).unwrap();
    let noop = warm(&room, &environment, &cache);
    assert_eq!(
        noop.work,
        [
            ProbeWork::Hit,
            ProbeWork::CapturedWhole(CaptureWhy::NoRecords)
        ]
    );
    assert_eq!(bytes(&noop), cold(&room, &environment));
    assert_eq!(part_files(dir.path(), ProbePart::Filing).len(), 2);
    relight(&mut room, 2.0);
    let lit = warm(&room, &environment, &cache);
    assert_eq!(lit.work, [ProbeWork::Reshaded; 2]);
    assert_eq!(bytes(&lit), cold(&room, &environment));
    assert_live_parts_equal_cold(dir.path(), &room, &environment);
}
