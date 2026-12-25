// The commit edge: what the frame that enters Running resets, publishes, logs and warns.
// See: context/lib/boot_sequence.md §1 (Commit edge)

use std::time::{Duration, Instant};

use glam::Vec3;
use postretro_entities::slot_table::SlotValue;
use postretro_test_log_capture::LogCapture;
use postretro_visibility::VisibilityPath;
use winit::keyboard::KeyCode;

use super::*;
use crate::cpu_timing::{CpuFrameTimer, TimingGate};
use crate::input::{Action, ButtonState};
use crate::startup::settle_decision::{SETTLE_TIMEOUT, SettleRelease};
use crate::startup::settle_test_fixtures::{
    SETTLE_LINE, SETTLED, TIMEOUT_WARNING, entry, has_mark, held_app, hold_level, load, observe,
    progress, release, unsettled,
};

/// An app whose held level settled at `started`: its next redraw commits.
fn settled_app(started: Instant) -> App {
    let mut app = held_app(started);
    app.advance_settle(SETTLED, started);
    assert_eq!(release(&app), Some(SettleRelease::Settled));
    app
}

fn logged_pose(position: Vec3) -> PresentedPose {
    PresentedPose {
        position,
        yaw: 0.0,
        pitch: 0.0,
    }
}

#[test]
fn a_timed_out_level_warns_once_and_commits_into_running() {
    let capture = LogCapture::start();
    let started = Instant::now();
    let mut app = held_app(started);
    app.advance_settle(unsettled(3), started + Duration::from_secs(5));
    assert_eq!(release(&app), None);
    app.advance_settle(unsettled(3), started + SETTLE_TIMEOUT);
    assert_eq!(
        progress(&app),
        SlotValue::Number(1.0),
        "the deciding frame's bar is full, timed out or not"
    );
    assert!(app.level.is_none(), "the deciding frame commits nothing");
    capture.assert_not_logged(log::Level::Warn, TIMEOUT_WARNING);

    app.commit_settled_load();
    capture.assert_logged_once(log::Level::Warn, TIMEOUT_WARNING);
    capture.assert_logged_once(log::Level::Warn, "SH 3 unsettled, lightmap not streamed");
    assert_eq!(app.boot_state, BootState::Running);
    assert!(app.level.is_some());
    assert!(!app.level_load_in_flight(), "the hold ended with its load");
    assert!(app.pending_level_log, "line C closes on the commit frame");
}

#[test]
fn a_settled_commit_logs_no_timeout_warning() {
    let capture = LogCapture::start();
    let mut app = settled_app(Instant::now());
    app.commit_settled_load();
    capture.assert_not_logged(log::Level::Warn, TIMEOUT_WARNING);
    assert_eq!(app.boot_state, BootState::Running);
}

#[test]
fn the_commit_ends_the_loading_screen() {
    let mut app = settled_app(Instant::now());
    assert_eq!(progress(&app), SlotValue::Number(1.0));
    app.commit_settled_load();
    assert_eq!(
        progress(&app),
        SlotValue::Number(0.0),
        "the loading slots reset"
    );
    assert!(app.loading_screen_progress().is_none());
}

#[test]
fn line_c_marks_the_hold_then_the_commit_frame() {
    let mut app = settled_app(Instant::now());
    app.commit_settled_load();
    let top_level: Vec<&str> = app
        .level_timings
        .entries
        .iter()
        .map(|(mark, _)| *mark)
        .filter(|mark| ["settle_hold", "commit_frame"].contains(mark))
        .collect();
    assert_eq!(top_level, ["settle_hold", "commit_frame"]);
    assert!(!has_mark(&app, "reveal"));
}

// The entry's line waits for the commit frame's tail, carries the hold to the
// deciding frame, and logs once.
#[test]
fn an_entry_logs_one_settle_line_after_its_commit_frame() {
    let capture = LogCapture::start();
    let started = Instant::now();
    let mut app = held_app(started);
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
    app.commit_settled_load();
    capture.assert_not_logged(log::Level::Info, SETTLE_LINE);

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

// The timer belongs to the load: a level entered after a timed-out one gets the
// whole timeout.
#[test]
fn the_next_entry_starts_a_fresh_settle_timer() {
    let started = Instant::now();
    let mut app = held_app(started);
    app.advance_settle(unsettled(1), started + SETTLE_TIMEOUT);
    app.commit_settled_load();
    app.unload_level();

    let restarted = started + SETTLE_TIMEOUT + Duration::from_secs(1);
    let world = crate::runtime_movers::tests::single_cell_world(Default::default());
    hold_level(&mut app, load(), world, restarted);
    app.advance_settle(unsettled(1), restarted + Duration::from_secs(9));
    assert_eq!(release(&app), None);
}

fn host_revealed(app: &App) -> Option<String> {
    match app.session.as_ref()?.net_endpoint.as_ref()? {
        netcode::NetEndpoint::Host { server, .. } => server.revealed_level().map(str::to_owned),
        netcode::NetEndpoint::Client { .. } => None,
    }
}

// A timed-out commit reveals the host's level like a settled one, and unload
// and suspend retract it (both through `clear_net_level_parity`).
#[test]
fn the_host_reveals_its_level_at_the_commit_and_an_unload_retracts_it() {
    let started = Instant::now();
    let mut app = held_app(started);
    app.session.as_mut().unwrap().net_endpoint =
        netcode::NetEndpoint::from_role(&netcode::NetRole::Host { port: 0 }, None).unwrap();
    app.advance_settle(unsettled(2), started + SETTLE_TIMEOUT);
    assert_eq!(host_revealed(&app), None, "a held level is not revealed");

    app.commit_settled_load();
    assert_eq!(host_revealed(&app), entry().catalog_id);

    app.clear_net_level_parity();
    assert_eq!(host_revealed(&app), None);
}

// Input from the gap between the deciding frame and the commit is suspended as
// on a held frame: a mouse delta turns nothing and a press reaches no tick.
#[test]
fn input_that_arrived_before_the_commit_is_neutral() {
    let mut app = settled_app(Instant::now());
    let input = &mut app.session.as_mut().unwrap().input_system;
    input.handle_mouse_delta(40.0, -25.0);
    input.handle_keyboard_event(KeyCode::Space, true);

    app.commit_settled_load();
    let input = &mut app.session.as_mut().unwrap().input_system;
    let look = input.drain_look_inputs();
    assert_eq!(look.yaw_delta(1.0 / 60.0), 0.0, "no gap mouse look");
    assert_eq!(look.pitch_delta(1.0 / 60.0), 0.0, "no gap mouse look");
    assert_eq!(
        input.snapshot().button(Action::Jump),
        ButtonState::Inactive,
        "a gap press reaches no tick, and stays inert while held"
    );
}

// Lead control's correction belongs to the level left behind.
#[test]
fn the_commit_returns_the_time_scale_to_one() {
    let mut app = settled_app(Instant::now());
    app.frame_timing.set_time_scale(1.04);
    app.commit_settled_load();
    assert_eq!(app.frame_timing.time_scale(), 1.0);
}

#[test]
fn the_commit_frame_never_counts_and_clears_the_cpu_window() {
    let start = Instant::now();
    let mut app = settled_app(start);
    app.cpu_timer = CpuFrameTimer::new(TimingGate::ON);
    app.cpu_timer.begin_frame(start);
    app.cpu_timer.commit_frame(start + Duration::from_millis(1));
    assert_eq!(app.cpu_timer.partial_frames(), 1);

    app.cpu_timer.begin_frame(start);
    app.commit_settled_load();
    app.cpu_timer.commit_frame(start + Duration::from_millis(2));
    assert_eq!(app.cpu_timer.partial_frames(), 0);
}

// The commit resolves the pose again, over the level it installed: when that
// differs from the pose the held frames settled toward, its own answer stands
// and one warning names both.
#[test]
fn a_commit_that_presents_another_pose_warns_once_naming_both() {
    let capture = LogCapture::start();
    let mut app = settled_app(Instant::now());
    let settled = logged_pose(Vec3::new(7.0, 8.0, 9.0));
    app.level_loads.settle_hold_mut().unwrap().pose = Some(settled);
    app.commit_held_level_without_renderer();
    let presented = app.presented_pose();
    assert!(presented.differs_from(settled));
    assert_eq!(app.camera.position, presented.position);
    capture.assert_logged_once(
        log::Level::Warn,
        &format!("settled toward {settled}, but its commit presents {presented}"),
    );
}

#[test]
fn a_commit_that_presents_the_settled_pose_warns_nothing() {
    let capture = LogCapture::start();
    let mut app = settled_app(Instant::now());
    let resolved = app.bundle_presented_pose(app.held_level().unwrap());
    app.level_loads.settle_hold_mut().unwrap().pose = Some(resolved);
    app.commit_held_level_without_renderer();
    capture.assert_not_logged(log::Level::Warn, "settled toward");
}

// The first drawn frame renders between two endpoints at the presented pose.
#[test]
fn both_interpolation_endpoints_hold_the_presented_pose() {
    let mut app = settled_app(Instant::now());
    app.frame_timing
        .hold_state(postretro_sim::sim::frame_timing::InterpolableState::new(
            Vec3::splat(99.0),
        ));
    app.commit_held_level_without_renderer();
    let presented = app.presented_pose().position;
    assert_eq!(app.frame_timing.previous_state.position, presented);
    assert_eq!(app.frame_timing.current_state.position, presented);
}

// A beside commit whose load was never decided ends as its settle set stands:
// a level that streams nothing is settled.
#[test]
fn an_undecided_hold_ends_as_its_streams_stand() {
    let started = Instant::now();
    let hold = SettleHold::new(started);
    let (timed_out, _) = hold.end(SETTLED, started);
    assert!(!timed_out);
    let capture = LogCapture::start();
    let hold = SettleHold::new(started);
    let (timed_out, _) = hold.end(unsettled(2), started + Duration::from_secs(1));
    assert!(timed_out);
    capture.assert_logged_once(log::Level::Warn, "SH 2 unsettled");
}
