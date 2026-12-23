// Settling with streamed reflection probes: the timeout names the unsettled probes, and the
// reveal frame is the first frame whose drain installs fading.
// See: context/lib/boot_sequence.md §1 (Settling)

use std::time::{Duration, Instant};

use postretro_test_log_capture::LogCapture;

use crate::session::level_streaming::settle::{ResourceSettle, SettleReport};
use crate::startup::BootState;
use crate::startup::lifecycle::tests::test_app;
use crate::startup::settle_hold::{SETTLE_TIMEOUT, SettleRelease};
use crate::streaming::request::PerResource;

// Probes still unsettled at the deadline release the level with the
// miss policy, and the one timeout warning names their count; a level whose
// only unsettled answer was probes, settled on the deadline frame, warns
// nothing.
#[test]
fn a_forced_timeout_reveals_and_names_the_unsettled_probe_count() {
    let capture = LogCapture::start();
    let started = Instant::now();
    let mut app = test_app();
    app.level = Some(crate::runtime_movers::tests::single_cell_world(
        Default::default(),
    ));
    app.enter_settling(started);
    let pending: SettleReport = PerResource([
        ResourceSettle::Settled,
        ResourceSettle::NotStreamed,
        ResourceSettle::Unsettled(4),
    ]);
    app.advance_settle(pending, started + SETTLE_TIMEOUT - Duration::from_millis(1));
    assert!(
        app.settle.as_ref().unwrap().release.is_none(),
        "probes hold the reveal"
    );
    app.advance_settle(pending, started + SETTLE_TIMEOUT);
    assert_eq!(
        app.settle.as_ref().unwrap().release,
        Some(SettleRelease::TimedOut(pending))
    );
    assert!(app.reveal_if_released());
    assert_eq!(app.boot_state, BootState::Running);
    capture.assert_logged_once(
        log::Level::Warn,
        "settle timeout: SH settled, lightmap not streamed, probe 4 unsettled",
    );
}

// A Settling frame drains with `settling: true`, the play frame
// with `settling: false`, and a revealing redraw reveals before it prepares
// any held frame, so the reveal frame runs as Running and its drain installs
// fading while every earlier install was settled.
#[test]
fn the_reveal_frame_is_the_first_frame_that_drains_in_play() {
    let settling = include_str!("settling.rs")
        .split("#[cfg(test)]")
        .next()
        .unwrap();
    let body = settling.split("fn run_settling_frame(").nth(1).unwrap();
    let reveal = body.find("self.reveal_if_released()").unwrap();
    let held = body.find("self.prepare_held_level_frame(").unwrap();
    assert!(reveal < held, "a revealing redraw prepares no held frame");
    let held_frame = include_str!("../app/world_less_frame.rs");
    assert!(held_frame.contains("settling: true,"));
    let play = include_str!("../frame_loop/streaming_step.rs");
    assert!(play.contains("settling: false,"));
    let redraw = include_str!("../frame_loop/mod.rs");
    assert_eq!(
        redraw
            .matches("streaming_step::run_streaming_step(")
            .count(),
        1
    );
    for source in [play, redraw, include_str!("../frame_loop/prologue.rs")] {
        assert!(!source.contains("settling: true"));
    }
}
