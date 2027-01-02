// A held frame: what a held level counts as, what a cancelled one leaves, and which frames drain settled.
// See: context/lib/boot_sequence.md §1 (Settling)

use std::time::Instant;

use postretro_entities::slot_table::SlotValue;
use postretro_test_log_capture::LogCapture;

use crate::startup::loading_screen::LoadingFrame;
use crate::startup::settle_test_fixtures::{
    ExitFlag, SETTLE_LINE, SETTLED, has_mark, held_app, observe, progress, release, unsettled,
};
use crate::startup::{BootState, LevelRequest};

#[test]
fn a_held_level_does_not_count_as_installed() {
    let app = held_app(Instant::now());
    assert!(app.held_level().is_some());
    assert!(app.level_load_in_flight());
    assert!(!app.has_installed_level());
    assert!(!app.level_is_installed_state());
}

#[test]
fn a_cancelled_hold_logs_no_settle_line() {
    let capture = LogCapture::start();
    let mut app = held_app(Instant::now());
    observe(
        &mut app,
        postretro_visibility::VisibilityPath::PrlPortal { walk_reach: 1 },
        unsettled(1),
    );
    app.enqueue_level_request(LevelRequest::Unload);
    app.drain_level_requests();
    app.log_settle_summary();
    capture.assert_not_logged(log::Level::Info, SETTLE_LINE);
}

// The frame after the decision drains its requests before it commits.
#[test]
fn a_request_drained_after_the_decision_cancels_without_the_commit_edge() {
    let started = Instant::now();
    let mut app = held_app(started);
    app.advance_settle(SETTLED, started);
    assert!(release(&app).is_some(), "the next redraw would commit");
    app.enqueue_level_request(LevelRequest::Unload);
    app.drain_level_requests();
    assert_eq!(app.boot_state, BootState::Frontend);
    assert!(app.held_level().is_none());
    assert!(app.level.is_none(), "nothing committed");
    assert!(!app.pending_level_log, "no commit edge fired");
    assert!(!has_mark(&app, "commit_frame"));
    assert_eq!(
        progress(&app),
        SlotValue::Number(0.0),
        "the held level's loading screen ends with it"
    );
}

#[test]
fn a_suspend_ends_the_hold_with_its_load() {
    let mut app = held_app(Instant::now());
    app.cancel_level_load_for_suspend();
    app.reset_boot_state_after_suspend();
    assert_eq!(app.boot_state, BootState::Booting);
    assert!(app.held_level().is_none());
    assert!(!app.level_load_in_flight());
    assert!(!app.pending_level_log);
}

// The hold is a load's phase, never a state of its own: a level is behind the
// loading screen or it runs, and only the commit edge enters Running for one.
#[test]
fn settling_is_no_boot_state() {
    let states = include_str!("mod.rs");
    let body = states.split_once("enum BootState {").expect("the enum").1;
    let body = body.split_once('}').expect("its end").0;
    assert!(
        !body.contains("Settl") && !body.contains("Reveal"),
        "{body}"
    );
    // One row of the edge, for a loading screen and for a swap.
    let enters = "boot_state = BootState::Running";
    assert_eq!(include_str!("commit_edge.rs").matches(enters).count(), 2);
    for source in [
        include_str!("held_frame.rs"),
        include_str!("settle_hold.rs"),
        include_str!("lifecycle_load.rs"),
        include_str!("lifecycle_boot_state.rs"),
        include_str!("lifecycle_commit_stages.rs"),
        include_str!("../frame_loop/prologue.rs"),
    ] {
        assert!(!source.contains(enters));
    }
}

// A request the transport poll queued keeps a settled frame undecided: the
// next drain ends the load, and no commit may come first.
#[test]
fn a_queued_request_holds_the_decision_and_the_bar() {
    let mut app = held_app(Instant::now());
    let before = progress(&app);
    app.enqueue_level_request(LevelRequest::Unload);
    let exit = ExitFlag::default();
    assert!(app.step_held_bundle(&exit));
    assert_eq!(release(&app), None);
    assert_eq!(progress(&app), before);

    app.level_requests.clear();
    assert!(app.step_held_bundle(&exit));
    assert!(release(&app).is_some(), "with nothing queued it decides");
    assert_eq!(progress(&app), SlotValue::Number(1.0));
    assert!(!exit.exited());
}

// A request that comes in after the redraw's drain holds a decided level once
// more, for the next drain to end.
#[test]
fn a_request_past_the_drain_keeps_a_decided_level_from_committing() {
    let started = Instant::now();
    let mut app = held_app(started);
    app.advance_settle(SETTLED, started);
    app.enqueue_level_request(LevelRequest::Unload);
    let exit = ExitFlag::default();
    assert_eq!(app.step_loading_frame(&exit, 0.016), LoadingFrame::Paint);
    assert!(app.held_level().is_some() && app.level.is_none());
    app.drain_level_requests();
    assert!(app.held_level().is_none());

    let mut app = held_app(started);
    app.advance_settle(SETTLED, started);
    let step = app.step_loading_frame(&exit, 0.016);
    assert_eq!(step, LoadingFrame::Committed, "with nothing queued");
}

// What a held frame's drain installs is settled; a play frame's fades in. The
// commit frame streams as play, so it is the first whose installs fade.
#[test]
fn only_a_held_frame_drains_as_settling() {
    let held = include_str!("held_frame.rs");
    assert!(held.contains("settling: true,"));
    let beside = include_str!("../seam_transition/settle.rs");
    assert!(beside.contains("settling: true,"));
    let play = include_str!("../frame_loop/streaming_step.rs");
    assert!(play.contains("settling: false,"));
    let frame_loop = crate::frame_loop::source::all();
    assert_eq!(
        frame_loop
            .matches("streaming_step::run_streaming_step(")
            .count(),
        1
    );
    assert!(!frame_loop.contains("settling: true"));
}

// No test runs a windowed frame, so the calls that keep two levels' pools
// within the memory target are pinned where the frames make them: a level's
// pools are sized and weighed ahead of its drains, the level beside is told where
// to settle and the drains whether the mirror's cells are optional, and a change that another waits on moves
// last, on whatever they left.
#[test]
fn every_frame_weighs_pool_changes_before_it_drains_and_moves_an_awaited_one_last() {
    let redraw = crate::frame_loop::source::redraw_in_execution_order();
    let at = |needle: &str| {
        let found: Vec<_> = redraw.match_indices(needle).collect();
        assert_eq!(found.len(), 1, "a frame has one `{needle}`");
        found[0].0
    };
    let order = [
        "app.step_seams(visible_render.stats.camera_cell);",
        "app.settle_held_prefetch();",
        "mirror_is_optional: app.seam_pools.at_window_size(),",
        ".with_optional_mirror(mirror_is_optional),",
        ".run_level_streaming_step(",
        ".run_beside_streaming_step(",
    ]
    .map(at);
    assert!(order.is_sorted(), "{order:?}");

    let held = include_str!("held_frame.rs");
    let weighs = held.find("self.step_loading_pools();").expect("it weighs");
    let streams = held.find("self.stream_held_bundle(view)");
    assert!(weighs < streams.expect("it streams"));

    let beside = include_str!("../session/level_streaming/beside.rs");
    let last = "self.run_beside_drains(renderer, frame, load)?;\n        }\n        \
                renderer.advance_awaited_resize()\n    }\n";
    assert!(beside.contains(last));
}
