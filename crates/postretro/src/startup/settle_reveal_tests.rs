// The reveal edge: what it logs, marks and publishes, and the frame order it rests on.
// See: context/lib/boot_sequence.md §1 (Settling)

use std::time::{Duration, Instant};

use postretro_entities::slot_table::SlotValue;
use postretro_test_log_capture::LogCapture;
use winit::keyboard::KeyCode;

use super::*;
use crate::input::{Action, ButtonState};
use crate::session::level_streaming::settle::ResourceSettle;
use crate::startup::settling_test_fixtures::{
    SETTLE_LINE, TIMEOUT_WARNING, entry, has_mark, observe, progress, release, report,
    settling_app, unsettled,
};

#[test]
fn settle_timeout_warns_once_and_reveals_into_running() {
    let capture = LogCapture::start();
    let started = Instant::now();
    let mut app = settling_app(started);
    app.advance_settle(unsettled(3), started + Duration::from_secs(5));
    assert_eq!(release(&app), None);
    app.advance_settle(unsettled(3), started + SETTLE_TIMEOUT);
    let Some(timed_out) = release(&app) else {
        panic!("the deadline releases");
    };
    assert_eq!(
        progress(&app),
        SlotValue::Number(1.0),
        "the last Settling frame's bar is full, timed out or not"
    );
    app.reveal_level(timed_out);
    capture.assert_logged_once(log::Level::Warn, TIMEOUT_WARNING);
    capture.assert_logged_once(log::Level::Warn, "SH 3 unsettled, lightmap not streamed");
    assert_eq!(app.boot_state, BootState::Running);
    assert!(app.settle.is_none());
    assert!(app.pending_level_log, "line C closes on the reveal frame");
    assert_eq!(
        progress(&app),
        SlotValue::Number(0.0),
        "the loading state resets at reveal"
    );
    assert!(
        has_mark(&app, "settle_hold"),
        "the hold is its own line C mark"
    );
    assert!(
        has_mark(&app, "reveal"),
        "a timed-out reveal is line C's reveal mark too"
    );
}

// The entry's line waits for the reveal frame's tail, carries the hold to
// the deciding frame, and logs once; the timeout warning stays as it was.
#[test]
fn timed_out_entry_logs_one_settle_line_after_the_reveal_frame() {
    use postretro_visibility::VisibilityPath;

    let capture = LogCapture::start();
    let started = Instant::now();
    let mut app = settling_app(started);
    observe(
        &mut app,
        VisibilityPath::PrlPortal { walk_reach: 1 },
        unsettled(3),
    );
    app.advance_settle(unsettled(3), started + Duration::from_secs(5));
    let step_limit = VisibilityPath::PortalStepLimitFallback {
        considered: 9,
        accepted: 1,
    };
    observe(&mut app, step_limit, unsettled(2));
    app.advance_settle(unsettled(2), started + SETTLE_TIMEOUT);
    app.reveal_level(release(&app).unwrap());
    capture.assert_not_logged(log::Level::Info, SETTLE_LINE);
    capture.assert_logged_once(log::Level::Warn, TIMEOUT_WARNING);

    app.log_settle_summary();
    app.log_settle_summary();
    capture.assert_logged_once(
        log::Level::Info,
        "[Settling] entry outcome=timed_out hold_ms=10000 frames=2 walk_frames=1 \
         step_limit_frames=1 sh_set_peak=n/a lightmap_set_peak=n/a probe_set_peak=n/a \
         sh_unsettled_peak=3 lightmap_unsettled_peak=n/a probe_unsettled_peak=n/a \
         reveal_misses=n/a planar_held=none planar_reveal=none mirror_only_blocks=n/a",
    );
}

#[test]
fn settled_reveal_logs_no_timeout_warning() {
    let capture = LogCapture::start();
    let started = Instant::now();
    let mut app = settling_app(started);
    app.advance_settle(
        report(ResourceSettle::Settled, ResourceSettle::Settled),
        started + SETTLE_TIMEOUT,
    );
    assert_eq!(release(&app), Some(SettleRelease::Settled));
    app.reveal_level(SettleRelease::Settled);
    capture.assert_not_logged(log::Level::Warn, TIMEOUT_WARNING);
    assert_eq!(app.boot_state, BootState::Running);
}

#[test]
fn restart_after_timeout_starts_fresh_settle_timer() {
    let started = Instant::now();
    let mut app = settling_app(started);
    app.advance_settle(unsettled(1), started + SETTLE_TIMEOUT);
    app.reveal_level(release(&app).unwrap());

    let restarted = started + SETTLE_TIMEOUT + Duration::from_secs(1);
    app.begin_loading_screen(&entry());
    app.enter_settling(restarted);
    app.advance_settle(unsettled(1), restarted + Duration::from_secs(9));
    assert_eq!(release(&app), None, "the new entry gets the whole timeout");
}

fn host_revealed(app: &App) -> Option<String> {
    match app.session.as_ref()?.net_endpoint.as_ref()? {
        crate::netcode::NetEndpoint::Host { server, .. } => {
            server.revealed_level().map(str::to_owned)
        }
        crate::netcode::NetEndpoint::Client { .. } => None,
    }
}

// A timed-out reveal is a reveal, and the host's own reveal is retracted
// by unload and by suspend (both through `clear_net_level_parity`).
#[test]
fn timeout_release_is_a_reveal_edge_and_unload_retracts_it() {
    let started = Instant::now();
    let mut app = settling_app(started);
    app.active_level_source = Some(crate::startup::LevelSource::Catalog("e1m1".into()));
    app.published_level_identity = Some("e1m1".into());
    app.session.as_mut().unwrap().net_endpoint =
        crate::netcode::NetEndpoint::from_role(&crate::netcode::NetRole::Host { port: 0 }, None)
            .unwrap();
    assert_eq!(host_revealed(&app), None, "Settling has not revealed");

    app.advance_settle(unsettled(2), started + SETTLE_TIMEOUT);
    app.reveal_level(release(&app).expect("the deadline releases"));
    assert_eq!(host_revealed(&app).as_deref(), Some("e1m1"));

    app.clear_net_level_parity();
    assert_eq!(host_revealed(&app), None);
}

// The reveal fires in boot dispatch, before the frame's world poll, so
// the promotion it causes is consumed by a world poll that spawns the
// pawn, never by a world-less one.
#[test]
fn host_reveal_lands_before_the_reveal_frames_world_poll() {
    let frame = include_str!("../frame_loop/mod.rs");
    let prologue = include_str!("../frame_loop/prologue.rs");
    let boot_dispatch = prologue.split("fn run_boot_dispatch(").nth(1).unwrap();
    assert!(boot_dispatch.contains("app.drive_boot_state_for_redraw("));
    let dispatch = frame.find("prologue::run_boot_dispatch(").unwrap();
    let world_poll = frame
        .find("frame_order::run_snapshot_apply_stage(")
        .unwrap();
    assert!(dispatch < world_poll);
    // The Running path, from the end of the Frontend early return to the
    // world poll, has no world-less poll to consume the promotion first.
    let running = frame
        .split("app.finish_first_launch_hold_if_closed();")
        .nth(1)
        .unwrap()
        .split("frame_order::run_snapshot_apply_stage(")
        .next()
        .unwrap();
    assert!(
        !running.contains("poll_world_less_transport("),
        "the reveal frame's Running path polls only the world"
    );
    let settling = include_str!("settling.rs")
        .split("#[cfg(test)]")
        .next()
        .unwrap();
    let body = settling.split("fn run_settling_frame(").nth(1).unwrap();
    let reveal = body.find("self.reveal_if_released()").unwrap();
    let world_less = body.find("self.poll_world_less_transport(").unwrap();
    assert!(
        reveal < world_less,
        "a revealing redraw polls only as Running"
    );
}

// Input from the gap between the deciding frame and the reveal frame is
// suspended as on a held frame: a mouse delta turns nothing and a press
// reaches no tick, so the reveal frame presents the settled pose.
#[test]
fn reveal_frame_input_is_neutral() {
    let started = Instant::now();
    let mut app = settling_app(started);
    app.advance_settle(
        report(ResourceSettle::Settled, ResourceSettle::Settled),
        started,
    );
    assert!(release(&app).is_some(), "the next redraw reveals");

    let input = &mut app.session.as_mut().unwrap().input_system;
    input.handle_mouse_delta(40.0, -25.0);
    input.handle_keyboard_event(KeyCode::Space, true);

    assert!(app.reveal_if_released());
    assert_eq!(app.boot_state, BootState::Running);
    let input = &mut app.session.as_mut().unwrap().input_system;
    let look = input.drain_look_inputs();
    assert_eq!(look.yaw_delta(1.0 / 60.0), 0.0, "no gap mouse look");
    assert_eq!(look.pitch_delta(1.0 / 60.0), 0.0, "no gap mouse look");
    let snapshot = input.snapshot();
    assert_eq!(
        snapshot.button(Action::Jump),
        ButtonState::Inactive,
        "a gap press reaches no tick, and stays inert while held"
    );

    // A held stick is persistent, not suspended: the frame loop applies
    // no look on the reveal frame instead.
    let prologue = include_str!("../frame_loop/prologue.rs");
    let boot_dispatch = prologue.split("fn run_boot_dispatch(").nth(1).unwrap();
    let read = boot_dispatch
        .find("let reveal_frame = app.boot_state == BootState::Settling;")
        .unwrap();
    let driven = boot_dispatch
        .find("app.drive_boot_state_for_redraw(")
        .unwrap();
    assert!(read < driven, "read before the reveal leaves Settling");
    assert!(boot_dispatch.contains("BootDispatch::Continue { reveal_frame }"));
    let frame = include_str!("../frame_loop/mod.rs");
    assert!(frame.contains("let BootDispatch::Continue { reveal_frame } ="));
    assert!(frame.contains("let look = if ui_captures_gameplay || reveal_frame {"));
}
