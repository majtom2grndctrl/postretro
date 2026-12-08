// Primary-ray records: rebuilt outcomes equal traced ones, the segment oracle, light and brush edits in one build, the dense cutoff, pricing, partial loss, stale records, the cache line and part sizes, each equal to cold.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality: Reflection-probe locality)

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
    bytes, cold, fresh_cache, lit_rooms, lit_rooms_with, part_files, room_face, room_pools, warm,
};
use super::probe_records::{
    CaptureWhy, CurrentGeometry, ProbeResolver, ProbeWork, RowRecords, Stamp, WorkCounts,
};
use super::probe_records_test_fixtures::{
    gap_panel, oracle_rooms, part_counts, pillar, record_sets, segment_oracle, under_lid,
};
use super::probe_window_tests::pools;
use super::tests::{LitFloorRoom, every_term_room, uniform_block, with_inputs_at};
use super::tile::ProbeTile;
use super::*;
use crate::cache::{ProbePart, StageCache};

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

// AC 4: one build edits four rooms' geometry, checked against a brute-force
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

// AC 12 (PR1): one build with a light edit reaching room 0 and room 2 and a
// brush edit in room 1 and room 2. Room 0 re-shades with no ray traced,
// room 1 re-traces its crossing rays, room 2 does both in one pass. Each
// probe's records afterwards describe the post-edit rays: equal to a cold
// build's, stamped with the new geometry where a ray re-traced, the old
// stamp kept where none did.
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
    let before = record_sets(dir.path(), ProbeTile::DEFAULT.interior());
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
        assert_eq!(
            (&set.words, &set.sides),
            (&cold_set.words, &cold_set.sides),
            "{name}"
        );
        let kept = before
            .iter()
            .any(|(old, old_set)| old == name && old_set.stamp == set.stamp);
        assert!(set.stamp == stamp || kept, "{name}");
    }
    let kept = after.iter().filter(|(_, set)| set.stamp != stamp).count();
    assert_eq!(kept, 1, "room 0's records keep their stamp");
}

// AC 13 (PR2): a brush edit past the dense-change cutoff (forced to 0)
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

// AC 14 (PR3) and AC 17's warning: records priced on, off, then on across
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
    assert_eq!(off.priced_off, 1);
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

// AC 14 (PR4): after a warm build, losing only the entries, only the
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

// AC 14 (PR5): a brush edit deletes the triangles room 1's records name;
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

// AC 17: the probe cache line's counts equal the build's counters and its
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

// AC 18: after a cold build with records priced on, each probe holds one
// entry, one summary and one record set, beside the build's one geometry
// snapshot; each record set holds one record per primary ray, four per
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
        assert_eq!(part_counts(dir.path()), [3, 3, 3, 1], "{tile:?}");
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
