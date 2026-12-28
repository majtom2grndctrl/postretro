//! A controller beside the running level: its holds and waits reach no ceiling
//! and its misses count nothing until its promotion, which starts every count
//! from zero.
//! See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds, Two loads)

use log::Level;
use postretro_renderer::LightmapMissBuckets;
use postretro_test_log_capture::LogCapture;

use crate::lightmap_streaming::test_fixtures::Rig;

use super::cut_pair_tests::{cut_again, two_cut};
use super::hold_tests::{frame_that_says, held_rig, settled_rig, slice};
use super::*;

/// Twice the ceiling: long enough to pass it, and to pass it again.
const LONG: u32 = 2 * HOLD_CEILING_FRAMES;

// A hold past the ceiling beside the running level is silent. One still out at
// the promotion is counted from there: to the ceiling silent, past it reported.
#[test]
fn a_hold_beside_the_running_level_reaches_no_ceiling_until_its_promotion() {
    let capture = LogCapture::start();
    let mut rig = held_rig();
    rig.controller.stream_beside();
    for _ in 0..LONG {
        slice(&mut rig, 0, &[], false);
    }
    slice(&mut rig, 0, &[], true);
    assert_eq!(rig.controller.counters().holds_past_ceiling, 0);

    for (after, expected) in [(HOLD_CEILING_FRAMES, 0), (HOLD_CEILING_FRAMES + 1, 1)] {
        capture.assert_not_logged(Level::Warn, "A level hold lasted");
        let mut rig = held_rig();
        rig.controller.stream_beside();
        for _ in 0..LONG {
            slice(&mut rig, 0, &[], false);
        }
        rig.controller.promote();
        for frame in 1..=after {
            slice(&mut rig, 0, &[], frame == after);
        }
        let counters = rig.controller.counters();
        assert_eq!(counters.longest_hold_frames, after);
        assert_eq!(counters.holds_past_ceiling, expected, "{after} frames");
    }
    capture.assert_logged_once(Level::Warn, "A level hold lasted");
}

// A growth made to wait beside the running level warns of nothing, however
// long. Still waiting at the promotion, it is one wait, counted from there.
#[test]
fn a_growth_wait_beside_the_running_level_reaches_no_ceiling_until_its_promotion() {
    let capture = LogCapture::start();
    let mut rig = settled_rig();
    rig.controller.stream_beside();
    let wait = |rig: &mut Rig, frames: u32| {
        for _ in 0..frames {
            frame_that_says(rig, |outcome| outcome.growth_waits = true);
        }
        let counters = rig.controller.counters();
        (
            counters.growth_waits,
            counters.longest_growth_wait_frames,
            counters.growth_waits_past_ceiling,
        )
    };
    assert_eq!(wait(&mut rig, LONG), (1, 0, 0));

    rig.controller.promote();
    assert_eq!(
        wait(&mut rig, HOLD_CEILING_FRAMES),
        (1, HOLD_CEILING_FRAMES, 0)
    );
    capture.assert_not_logged(Level::Warn, "A pool growth passed");
    assert_eq!(wait(&mut rig, 1), (1, HOLD_CEILING_FRAMES + 1, 1));
    capture.assert_logged_once(Level::Warn, "A pool growth passed");
}

// A pair the frame budget keeps cutting waits past the ceiling in silence
// beside the running level, and counts its wait from the promotion after it.
#[test]
fn a_cut_wait_beside_the_running_level_reaches_no_ceiling_until_its_promotion() {
    let capture = LogCapture::start();
    let mut rig = two_cut();
    rig.controller.stream_beside();
    for _ in 0..LONG {
        cut_again(&mut rig);
    }
    assert_eq!(rig.controller.counters().cut_waits_past_ceiling, 0);

    rig.controller.promote();
    for _ in 0..HOLD_CEILING_FRAMES {
        cut_again(&mut rig);
    }
    assert_eq!(
        rig.controller.counters().cut_waits_past_ceiling,
        0,
        "from zero"
    );
    capture.assert_not_logged(Level::Warn, "cut by the renderer's drain budget");
    for _ in 0..2 {
        cut_again(&mut rig);
    }
    assert_eq!(rig.controller.counters().cut_waits_past_ceiling, 2);
}

// The cells a frame names for a level beside the running one are drawn by no
// view, so a block not resident there is no miss; once it runs, it is.
#[test]
fn a_level_beside_the_running_one_counts_its_misses_from_its_promotion() {
    let mut rig = held_rig();
    rig.controller.stream_beside();
    slice(&mut rig, 1, &[1], false);
    rig.controller.count_visible_misses();
    let counters = rig.controller.counters();
    assert_eq!(counters.miss_buckets, LightmapMissBuckets::default());

    rig.controller.promote();
    slice(&mut rig, 1, &[1], false);
    rig.controller.count_visible_misses();
    assert_eq!(rig.controller.counters().miss_buckets.waiting_on_hold, 1);
}
