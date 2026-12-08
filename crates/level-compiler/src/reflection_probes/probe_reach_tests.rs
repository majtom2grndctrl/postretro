// Capture reach at `low`: what clips, what an edit past reach re-captures, reach changes, `low` reading `high` first, and the edges, each equal to cold.
// See: context/lib/build_pipeline.md §Build Cache (Bake fidelity, Local-edit locality: Reflection-probe locality)

use super::probe_cache_test_fixtures::{fresh_cache, room_pools, rooms, write_glossy_prm};
use super::probe_reach::{CaptureReach, ProbeReach, box_corner};
use super::probe_reach_test_fixtures::*;
use super::probe_records::{CaptureWhy, ProbeWork};
use super::reflection_probes_test_fixtures::GeometryBuilder;
use super::*;
use crate::bake_fidelity::{BakeFidelity, BakeMode};
use crate::cache::{ProbePart, StageCache};

const LOW: CaptureReach = CaptureReach::TwiceBoxCorner;
const FULL: CaptureReach = CaptureReach::Full;

/// Successful reads of `part` on `cache` so far.
fn reads(cache: &StageCache, part: ProbePart) -> u64 {
    cache.probe_part_tally(part).reads
}

/// The cache line's work, captured whole for want of records.
fn captured() -> ProbeWork {
    ProbeWork::CapturedWhole(CaptureWhy::NoRecords)
}

/// Every ray of the one probe in two note sets, as
/// `(full read, low read, low clipped)`.
fn rays(full: &TexelNotes, low: &TexelNotes) -> Vec<(f32, f32, bool)> {
    full.notes[0]
        .iter()
        .zip(&low.notes[0])
        .flat_map(|(full, low)| (0..4).map(move |s| (full.reads[s], low.reads[s], low.clipped[s])))
        .collect()
}

// AC 5, first clause (PR9's control): an edit past every probe's reach, on
// none of its primary, shadow or box-fit segments, re-captures nothing. The
// corridor's probe keys on the triangles in its reach box, and its box is
// authored, so a panel 35 m down the corridor reaches no key of it.
#[test]
fn edit_past_reach_recaptures_nothing() {
    let pools = corridor_pools(1);
    let edited = corridors(1, |b| panel_at(b, 0, 35.0));
    let (_dir, cache) = fresh_cache();
    let first = run_at(&corridors(1, |_| {}), &pools, LOW, Some(&cache));
    assert_eq!(first.work, [captured()]);
    assert_eq!(first.reach.approximate(), [true], "the corridor clips");
    let second = run_at(&edited, &pools, LOW, Some(&cache));
    assert_eq!(second.work, [ProbeWork::Hit], "the edit reaches no key");
    assert_eq!(
        second.reach.approximate(),
        [true],
        "served clipped, still approximate"
    );
    assert_eq!(bytes_of(&second), cold_at(&edited, &pools, LOW));
}

// AC 5, second clause, with records (PR9): a panel 20 m down the corridor,
// past the probe's reach, crosses shadow segments from its near hits to an
// sdf light 30 m down. Its identity holds, its entry key moves, and its
// records re-shade it, judged clean of primary crossings: no primary ray
// is traced.
#[test]
fn shadow_segment_past_reach_reshades_with_records() {
    let pools = corridor_pools(1);
    let lit = |more: fn(&mut GeometryBuilder)| {
        let mut room = corridors(1, more);
        far_light(&mut room);
        room
    };
    let (_dir, cache) = fresh_cache();
    run_at(&lit(|_| {}), &pools, LOW, Some(&cache));
    let edited = lit(|b| panel_at(b, 0, 20.0));
    let second = run_at(&edited, &pools, LOW, Some(&cache));
    assert!(second.reach.approximate()[0]);
    assert_eq!(second.work, [ProbeWork::Reshaded]);
    assert_eq!(second.primary_rays, 0, "no primary ray traced");
    assert_eq!(bytes_of(&second), cold_at(&edited, &pools, LOW));
}

// AC 5, second clause, without records: the same edit re-captures the probe
// whole when its records are priced off, while the panel at 35 m, past the
// light, is on no shadow segment and leaves its entry hit.
#[test]
fn shadow_segment_past_reach_recaptures_without_records() {
    let pools = corridor_pools(1);
    let lit = |more: fn(&mut GeometryBuilder)| {
        let mut room = corridors(1, more);
        far_light(&mut room);
        room
    };
    let (_dir, cache) = fresh_cache();
    // Room for the probe's entry, summary and snapshot, not its records.
    let build = |room: &_| {
        cache.prune_probe_parts(160_000);
        run_at(room, &pools, LOW, Some(&cache))
    };
    let priced_off = ProbeWork::CapturedWhole(CaptureWhy::PricedOff);
    assert_eq!(build(&lit(|_| {})).work, [priced_off]);
    let off_segment = lit(|b| panel_at(b, 0, 35.0));
    let second = build(&off_segment);
    assert_eq!(second.work, [ProbeWork::Hit], "no segment meets the panel");
    assert_eq!(bytes_of(&second), cold_at(&off_segment, &pools, LOW));
    let on_segment = lit(|b| {
        panel_at(b, 0, 35.0);
        panel_at(b, 0, 20.0);
    });
    let third = build(&on_segment);
    assert_eq!(third.work, [priced_off], "re-captured whole");
    assert_eq!(bytes_of(&third), cold_at(&on_segment, &pools, LOW));
}

// AC 5, third clause (PR10): moving the corridor's end wall, which a
// derived box's fit rays meet, changes the box, so the probe re-captures
// with its reach floor at the new farthest corner.
#[test]
fn box_fit_edit_recaptures() {
    let pools = corridor_pools(1);
    let derived = |end: f32| {
        let mut room = corridors_ending(1, end, |_| {});
        room.extras.authored.clear();
        room
    };
    let reach = CaptureReach::AtLeast(1.0);
    let (_dir, cache) = fresh_cache();
    let first = run_at(&derived(CORRIDOR_END), &pools, reach, Some(&cache));
    let moved = derived(CORRIDOR_END - 4.0);
    let second = run_at(&moved, &pools, reach, Some(&cache));
    assert_ne!(
        section(&first).probes[0].box_max,
        section(&second).probes[0].box_max,
        "the end wall moves the fitted box"
    );
    assert_eq!(second.work, [captured()]);
    assert_eq!(bytes_of(&second), cold_at(&moved, &pools, reach));
}

// AC 5 (PR22): a changed triangle within the pad of the probe's reach, just
// inside it and just past it. The bytes equal cold; the cache outcome is
// not asserted.
#[test]
fn reach_boundary_equals_cold() {
    let pools = corridor_pools(1);
    let (_dir, cache) = fresh_cache();
    let first = run_at(&corridors(1, |_| {}), &pools, LOW, Some(&cache));
    let probe = &section(&first).probes[0];
    let corner = (0..3)
        .map(|axis| {
            let p = probe.capture_point[axis];
            (p - probe.box_min[axis])
                .abs()
                .max((probe.box_max[axis] - p).abs())
                .powi(2)
        })
        .sum::<f32>()
        .sqrt();
    for x in [2.0 * corner - 0.02, 2.0 * corner + 0.02] {
        let edited = corridors(1, |b| panel_at(b, 0, x));
        let warm = run_at(&edited, &pools, LOW, Some(&cache));
        assert_eq!(
            bytes_of(&warm),
            cold_at(&edited, &pools, LOW),
            "panel at {x} m"
        );
    }
}

// AC 15, reach half: a reach change misses exactly the probes whose
// effective reach moved. Corridor 1's box is 28 m deep, so its corner
// (about 14.5 m) floors its reach at both 8 and 12 m; corridor 0's moves.
#[test]
fn reach_change_misses_moved_only() {
    let pools = corridor_pools(2);
    let mut room = corridors(2, |_| {});
    room.extras.authored[1].min[2] = CORRIDOR_PITCH - 14.0;
    room.extras.authored[1].max[2] = CORRIDOR_PITCH + 14.0;
    let (_dir, cache) = fresh_cache();
    let (near, far) = (CaptureReach::AtLeast(8.0), CaptureReach::AtLeast(12.0));
    let (_, notes) = notes_at(&room, &pools, near);
    let first_reach = reaches(&notes);
    run_at(&room, &pools, near, Some(&cache));
    let second = run_at(&room, &pools, far, Some(&cache));
    let (_, notes) = notes_at(&room, &pools, far);
    let second_reach = reaches(&notes);
    assert_eq!(first_reach[0], 8.0);
    assert_eq!(second_reach[0], 12.0);
    assert_eq!(
        first_reach[1], second_reach[1],
        "the box floors corridor 1's reach"
    );
    assert!(first_reach[1] > 12.0, "{first_reach:?}");
    assert_eq!(second.work, [captured(), ProbeWork::Hit]);
    assert_eq!(bytes_of(&second), cold_at(&room, &pools, far));
}

// AC 16 (PR6): a `high` build after a `low` one reads no clipped entry,
// summary or record, and a light edit at `high` then re-shades only from
// the records the `high` build wrote at full reach.
#[test]
fn high_after_low_reads_no_low() {
    let pools = corridor_pools(1);
    let room = corridors(1, |_| {});
    let (_dir, cache) = fresh_cache();
    run_at(&room, &pools, LOW, Some(&cache));
    let before = ProbePart::ALL.map(|part| reads(&cache, part));
    let high = run_at(&room, &pools, FULL, Some(&cache));
    for (part, before) in ProbePart::ALL.into_iter().zip(before) {
        if part != ProbePart::Geometry {
            assert_eq!(reads(&cache, part), before, "{part:?}: no low part read");
        }
    }
    assert_eq!(high.work, [captured()]);
    assert_eq!(high.reach.approximate(), [false]);
    assert!(
        high.reach.summary_lines().is_empty(),
        "full reach writes no block"
    );
    assert_eq!(bytes_of(&high), cold_at(&room, &pools, FULL));
    let mut lit = corridors(1, |_| {});
    relight_near_floor(&mut lit, 0, 0.5);
    let relit = run_at(&lit, &pools, FULL, Some(&cache));
    assert_eq!(relit.work, [ProbeWork::Reshaded]);
    assert_eq!(relit.primary_rays, 0);
    assert_eq!(bytes_of(&relit), cold_at(&lit, &pools, FULL));
}

// AC 16 (PR7): after `high`, a `low` build with one brush edit serves every
// unedited probe's `high` entry unmarked (its full-reach records judged
// clean), and captures the edited probe clipped, marked approximate. Its
// bytes are cold `low`'s for the edited probe and the `high` entry's for
// the other; a no-op build after it serves both as they were.
#[test]
fn low_after_high_serves_high() {
    let pools = corridor_pools(2);
    let (_dir, cache) = fresh_cache();
    run_at(&corridors(2, |_| {}), &pools, FULL, Some(&cache));
    let edited = corridors(2, |b| step_near(b, 0));
    let low = run_at(&edited, &pools, LOW, Some(&cache));
    assert_eq!(low.work, [captured(), ProbeWork::HitJudged]);
    assert_eq!(low.reach.approximate(), [true, false]);
    let lines = low.reach.summary_lines();
    assert!(
        lines[0].contains("1 of 2 probe(s) approximate"),
        "{lines:?}"
    );
    assert!(
        lines[1].starts_with("  probe 0 ") && lines[1].contains("est."),
        "{lines:?}"
    );
    let (cold_low, cold_high) = (
        run_at(&edited, &pools, LOW, None),
        run_at(&edited, &pools, FULL, None),
    );
    assert_eq!(
        probe_part(section(&low), 0),
        probe_part(section(&cold_low), 0)
    );
    assert_eq!(
        probe_part(section(&low), 1),
        probe_part(section(&cold_high), 1)
    );
    assert_ne!(
        probe_part(section(&cold_low), 1),
        probe_part(section(&cold_high), 1),
        "probe 1 clips at low, so serving high is visible"
    );
    let again = run_at(&edited, &pools, LOW, Some(&cache));
    assert_eq!(again.work, [ProbeWork::Hit, ProbeWork::Hit]);
    assert_eq!(again.reach.approximate(), [true, false]);
    assert_eq!(bytes_of(&again), bytes_of(&low));
}

// AC 16 (PR8): reach grows with records. At 16 m the probe misses and reads
// no record written at 12 m; a light edit at 16 m then re-shades from the
// records written there. Each build equals cold at its reach.
#[test]
fn reach_grows_with_records() {
    let pools = corridor_pools(1);
    let room = corridors(1, |_| {});
    let (shorter, longer) = (CaptureReach::AtLeast(12.0), CaptureReach::AtLeast(16.0));
    let (_dir, cache) = fresh_cache();
    run_at(&room, &pools, shorter, Some(&cache));
    let records = reads(&cache, ProbePart::Records);
    let grown = run_at(&room, &pools, longer, Some(&cache));
    assert_eq!(grown.work, [captured()]);
    assert_eq!(
        reads(&cache, ProbePart::Records),
        records,
        "no 12 m record read"
    );
    assert_eq!(bytes_of(&grown), cold_at(&room, &pools, longer));
    let mut lit = corridors(1, |_| {});
    relight_near_floor(&mut lit, 0, 0.5);
    let relit = run_at(&lit, &pools, longer, Some(&cache));
    assert_eq!(relit.work, [ProbeWork::Reshaded]);
    assert_eq!(relit.primary_rays, 0);
    assert_eq!(bytes_of(&relit), cold_at(&lit, &pools, longer));
}

// AC 22: interactive `high` equals `--release`, glossy probes included: a
// glossy floor's probe and a pool's, cold and warm over a cache, against a
// build with none.
#[test]
fn interactive_high_equals_release_glossy() {
    let mut room = rooms(2);
    room.extras.glossy_reflections = true;
    write_glossy_prm(room.prm_dir.path(), [99; 32]);
    room.keys.insert("floor1".to_string(), [99; 32]);
    let pools = room_pools(&[0]);
    let release = cold_at(&room, &pools, CaptureReach::of(BakeMode::Release, None));
    let high = CaptureReach::of(BakeMode::Interactive(BakeFidelity::High), None);
    assert_eq!(high, FULL);
    let (_dir, cache) = fresh_cache();
    let cold = run_at(&room, &pools, high, Some(&cache));
    assert!(
        !section(&cold).world_bindings.is_empty(),
        "a glossy probe binds"
    );
    assert_eq!(bytes_of(&cold), release);
    let warm = run_at(&room, &pools, high, Some(&cache));
    assert_eq!(warm.work, [ProbeWork::Hit, ProbeWork::Hit]);
    assert_eq!(bytes_of(&warm), release);
}

// AC 23, routine half: a reach below the box corner floors at it, so a
// probe whose box is wider than the author's reach captures every wall of
// its box. Every ray whose full-reach surface lies within the box corner
// reads it at `low` and clips nothing.
#[test]
fn box_wider_than_reach_keeps_walls() {
    let pools = corridor_pools(1);
    let room = corridors(1, |_| {});
    let (low, low_notes) = notes_at(&room, &pools, CaptureReach::AtLeast(1.0));
    let (_, full_notes) = notes_at(&room, &pools, FULL);
    let probe = &section(&low).probes[0];
    let corner = reaches(&low_notes)[0];
    let placed_corner = (0..3)
        .map(|axis| {
            let p = probe.capture_point[axis];
            (p - probe.box_min[axis])
                .abs()
                .max((probe.box_max[axis] - p).abs())
                .powi(2)
        })
        .sum::<f32>()
        .sqrt();
    assert!(
        (corner - placed_corner).abs() < 1e-4,
        "{corner} vs {placed_corner}"
    );
    let mut within = 0;
    for (full, low, clipped) in rays(&full_notes, &low_notes) {
        if full > 0.0 && full < corner {
            within += 1;
            assert_eq!(low, full, "a wall of the box reads as at full reach");
            assert!(!clipped);
        }
    }
    assert!(within > 0);
}

// AC 34, reach edges: reach 0 at `low` keys and captures as full reach,
// sharing `high`'s entries, and marks nothing approximate. Every mode but
// `low` captures full reach.
#[test]
fn edge_reach_zero_is_full_and_unmarked() {
    let low = BakeMode::Interactive(BakeFidelity::Low);
    assert_eq!(CaptureReach::of(low, Some(0.0)), FULL);
    assert_eq!(CaptureReach::of(low, None), LOW);
    assert_eq!(
        CaptureReach::of(low, Some(40.0)),
        CaptureReach::AtLeast(40.0)
    );
    assert_eq!(CaptureReach::of(BakeMode::Release, None), FULL);
    let pools = corridor_pools(1);
    let room = corridors(1, |_| {});
    let (_dir, cache) = fresh_cache();
    run_at(&room, &pools, FULL, Some(&cache));
    let zero = run_at(
        &room,
        &pools,
        CaptureReach::of(low, Some(0.0)),
        Some(&cache),
    );
    assert_eq!(zero.work, [ProbeWork::Hit], "it shares high's entry");
    assert_eq!(zero.reach.approximate(), [false]);
    assert_eq!(bytes_of(&zero), cold_at(&room, &pools, FULL));
}

// AC 34, reach edges: without the flag a probe's reach is twice its box
// corner; it clips no ray whose full-reach surface lies inside that and
// clips every ray whose surface lies past it. A reach past the level keys
// as full reach.
#[test]
fn edge_default_reach_clips_exactly_past_twice_box_corner() {
    let pools = corridor_pools(1);
    let room = corridors(1, |_| {});
    let (low, low_notes) = notes_at(&room, &pools, LOW);
    let (_, full_notes) = notes_at(&room, &pools, FULL);
    let probe = &section(&low).probes[0];
    let placed = placement::PlacedProbe {
        source_entity: 0,
        authored: true,
        box_min: probe.box_min,
        box_max: probe.box_max,
        capture_point: probe.capture_point,
        facing: facing::Facing::Up,
        bound_area: 0.0,
        fluid_faces: Vec::new(),
        world_faces: Vec::new(),
    };
    let reach = reaches(&low_notes)[0];
    assert_eq!(reach, 2.0 * box_corner(&placed));
    let (mut kept, mut clipped) = (0, 0);
    for (full, low, was_clipped) in rays(&full_notes, &low_notes) {
        assert!(full > 0.0, "the corridor is sealed");
        if (full - reach).abs() < 1e-3 {
            continue;
        }
        if full < reach {
            kept += 1;
            assert_eq!(low, full);
            assert!(!was_clipped);
        } else {
            clipped += 1;
            assert_eq!(low, 0.0, "a clipped ray reads a miss");
            assert!(was_clipped);
        }
    }
    assert!(kept > 0 && clipped > 0, "{kept} kept, {clipped} clipped");
    let (_, past) = notes_at(&room, &pools, CaptureReach::AtLeast(1000.0));
    assert!(all_full(&past), "a reach past the level keys as full");
}

// AC 34, reach edges (PR15, PR16): a probe whose capture point moves misses
// its records and re-traces every primary ray; a light edit after re-shades
// from the records written at the new point. Each equals cold.
#[test]
fn edge_moved_capture_point_retraces_every_ray() {
    let pools = corridor_pools(1);
    let moved = || {
        let mut room = corridors(1, |_| {});
        room.extras.authored[0].capture_offset = Some([0.5, 0.0]);
        room
    };
    let (_dir, cache) = fresh_cache();
    let first = run_at(&corridors(1, |_| {}), &pools, LOW, Some(&cache));
    let second = run_at(&moved(), &pools, LOW, Some(&cache));
    assert_ne!(
        section(&first).probes[0].capture_point,
        section(&second).probes[0].capture_point
    );
    let interior = u64::from(tile::ProbeTile::DEFAULT.interior());
    assert_eq!(second.work, [captured()]);
    assert_eq!(second.primary_rays, 4 * interior * interior);
    assert_eq!(bytes_of(&second), cold_at(&moved(), &pools, LOW));
    let mut lit = moved();
    relight_near_floor(&mut lit, 0, 0.5);
    let relit = run_at(&lit, &pools, LOW, Some(&cache));
    assert_eq!(relit.work, [ProbeWork::Reshaded]);
    assert_eq!(bytes_of(&relit), cold_at(&lit, &pools, LOW));
}

// Effective reach stays at full whatever the author typed at `high`, and
// never under the box corner at `low`.
#[test]
fn effective_reach_floors_at_the_box_corner() {
    let probe = placement::PlacedProbe {
        source_entity: 0,
        authored: true,
        box_min: [-3.0, 0.0, -3.0],
        box_max: [3.0, 4.0, 3.0],
        capture_point: [0.0, 0.0, 0.0],
        facing: facing::Facing::Up,
        bound_area: 0.0,
        fluid_faces: Vec::new(),
        world_faces: Vec::new(),
    };
    let corner = box_corner(&probe);
    assert!((corner - (9.0f32 + 16.0 + 9.0).sqrt()).abs() < 1e-5);
    assert!(corner >= (9.0f32 + 16.0 + 9.0).sqrt(), "rounded up");
    assert_eq!(
        CaptureReach::AtLeast(1.0).effective(&probe, 100.0),
        ProbeReach::Clipped(corner)
    );
    assert_eq!(
        CaptureReach::AtLeast(20.0).effective(&probe, 100.0),
        ProbeReach::Clipped(20.0)
    );
    assert_eq!(
        LOW.effective(&probe, 100.0),
        ProbeReach::Clipped(2.0 * corner)
    );
    assert_eq!(
        LOW.effective(&probe, 10.0),
        ProbeReach::Full,
        "past the level"
    );
    assert_eq!(FULL.effective(&probe, 100.0), ProbeReach::Full);
}
