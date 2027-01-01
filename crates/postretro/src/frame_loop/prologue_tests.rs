// The clock of a redraw that committed a level.
// See: context/lib/boot_sequence.md §1 (Commit edge) · context/lib/rendering_pipeline.md §1

use std::time::{Duration, Instant};

use super::commit_frame_clock;
use crate::frame_timing::InterpolableState;
use crate::startup::settle_test_fixtures::{enter_running_at, held_app};

/// A 200 ms held frame, then a commit that itself takes 300 ms.
const HELD: Duration = Duration::from_millis(200);
const COMMITTED: Duration = Duration::from_millis(500);

// Whatever the redraw's own clock said before the commit ran, the level's first
// frame ticks nothing and advances nothing.
#[test]
fn a_commit_frame_ticks_nothing_after_a_long_hold_and_a_slow_commit() {
    let start = Instant::now();
    let mut app = held_app(start);
    app.frame_timing.rearm(start);
    let redraw = app.frame_timing.begin_frame(start + HELD);
    assert!(redraw.ticks > 0, "the redraw's own clock owes ticks");

    // The install placed the camera: both endpoints hold its pose.
    app.frame_timing
        .hold_state(InterpolableState::new(app.camera.position));
    enter_running_at(&mut app, start + COMMITTED);
    let clock = commit_frame_clock(&mut app);
    assert_eq!(clock.now, start + COMMITTED);
    assert_eq!(clock.frame_result.ticks, 0);
    assert_eq!(clock.frame_result.frame_dt, 0.0);
    assert_eq!(app.frame_timing.alpha(), 0.0);
}

// The hold's wall time and the commit's own reach no later tick either.
#[test]
fn the_frame_after_the_commit_ticks_only_for_the_time_since() {
    let start = Instant::now();
    let mut app = held_app(start);
    app.frame_timing.rearm(start);
    app.frame_timing.begin_frame(start + HELD);
    enter_running_at(&mut app, start + COMMITTED);
    commit_frame_clock(&mut app);

    let tick = Duration::from_secs_f32(app.frame_timing.tick_dt());
    let since = tick + tick / 2;
    let next = app.frame_timing.begin_frame(start + COMMITTED + since);
    assert_eq!(next.ticks, 1);
    assert!((next.frame_dt - since.as_secs_f32()).abs() < 1e-6);
}

// `redraw` needs an event loop, so what keeps a held level from ticking is
// read off it: a Loading redraw that commits nothing ends at boot dispatch,
// ahead of the tick loop.
#[test]
fn a_loading_redraw_that_commits_nothing_ends_before_any_tick() {
    let loading = include_str!("../startup/lifecycle_load.rs");
    assert!(loading.contains("        frame == LoadingFrame::Committed\n    }"));
    let prologue = include_str!("prologue.rs");
    let ends = prologue
        .split_once("if !app.drive_boot_state_for_redraw(event_loop, frame_dt) {")
        .and_then(|(_, rest)| rest.split_once('}'))
        .expect("boot dispatch may end the redraw");
    assert!(ends.0.contains("return BootDispatch::FrameDone;"));
    let redraw = crate::frame_loop::source::file("mod.rs");
    let dispatched = redraw
        .split_once("prologue::run_boot_dispatch(app, event_loop, clock)")
        .expect("redraw dispatches")
        .1;
    let returns = dispatched.find("return;").expect("a done frame returns");
    let ticks = dispatched.find("fixed_ticks::run(").expect("the tick loop");
    assert!(returns < ticks);
}

// Production change this catches: a frame with no swap under way whose request
// drain reads the script time its ticks are still to set. A swap's own verbs
// bring it up to the frame.
#[test]
fn no_frame_sets_script_time_ahead_of_its_drain() {
    let prologue = include_str!("prologue.rs");
    assert!(!prologue.contains("script_time"));
}
