// The Settling boot state: what it counts as, and what an abandoned hold leaves behind.
// See: context/lib/boot_sequence.md §1 (Settling)

use postretro_entities::slot_table::SlotValue;
use postretro_test_log_capture::LogCapture;

use super::*;
use crate::session::level_streaming::settle::ResourceSettle;
use crate::startup::LevelRequest;
use crate::startup::settling_test_fixtures::{
    SETTLE_LINE, has_mark, observe, progress, release, report, settling_app, unsettled,
};

#[test]
fn settling_counts_as_installed() {
    let app = settling_app(Instant::now());
    assert!(
        app.has_installed_level(),
        "hot reload and observe-live see it"
    );
    assert!(
        app.level_is_installed_state(),
        "request draining unloads it"
    );
}

#[test]
fn abandoned_settle_logs_no_settle_line() {
    let capture = LogCapture::start();
    let mut app = settling_app(Instant::now());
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

// A request drained on a frame whose settle check would pass wins.
#[test]
fn level_request_during_settling_unloads_without_reveal_edge() {
    let started = Instant::now();
    let mut app = settling_app(started);
    app.advance_settle(
        report(ResourceSettle::Settled, ResourceSettle::Settled),
        started,
    );
    assert!(release(&app).is_some(), "the next redraw would reveal");
    app.enqueue_level_request(LevelRequest::Unload);
    app.drain_level_requests();
    assert_eq!(app.boot_state, BootState::Frontend);
    assert!(app.settle.is_none(), "no stale settle or timer");
    assert!(!app.pending_level_log, "no reveal edge fired");
    // The deciding frame closed line C's hold; no reveal mark follows.
    assert!(has_mark(&app, "settle_hold"));
    assert!(!has_mark(&app, "reveal"));
    assert_eq!(
        progress(&app),
        SlotValue::Number(0.0),
        "the held level's loading screen ends with it"
    );
}

// A suspend during Settling fires no reveal and leaves no timer.
#[test]
fn suspend_during_settling_leaves_no_settle_state() {
    let mut app = settling_app(Instant::now());
    app.reset_boot_state_after_suspend();
    assert_eq!(app.boot_state, BootState::Booting);
    assert!(app.settle.is_none());
    assert!(!app.pending_level_log);
}

#[test]
fn settling_drops_ui_input_like_loading() {
    assert!(BootState::Settling.drops_ui_input());
    assert!(BootState::Loading.drops_ui_input());
    assert!(!BootState::Running.drops_ui_input());
}

// Commands install queued for the reveal frame die with an
// abandoned settle; none plays a sound in the next level or the frontend.
#[test]
fn abandoned_settle_discards_commands_install_queued() {
    let mut app = settling_app(Instant::now());
    app.session
        .as_ref()
        .unwrap()
        .scripting
        .script_ctx
        .system_commands
        .push(
            postretro_entities::reactions::system_commands::SystemReactionCommand::PlaySound {
                audience: None,
                sound: "door".into(),
                bus: None,
                at: None,
            },
        );
    app.enqueue_level_request(LevelRequest::Unload);
    app.drain_level_requests();
    assert!(
        app.session
            .as_ref()
            .unwrap()
            .scripting
            .script_ctx
            .system_commands
            .is_empty()
    );
}
