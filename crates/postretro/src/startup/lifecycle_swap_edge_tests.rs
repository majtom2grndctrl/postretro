//! What a swap's players keep and what starts over: the seam column of the
//! commit edge a row at a time, the level clocks, and where players arrive,
//! respawn and are let in.
//! See: context/lib/boot_sequence.md §1 (Commit edge) · §3 (The stepper)

use std::time::Duration;

use postretro_entities::{ComponentKind, Transform};
use postretro_foundation::Seat;
use postretro_physics::movement::seam_arrival::{Landmark, LandmarkRelative};
use postretro_test_log_capture::LogCapture;
use winit::keyboard::KeyCode;

use super::lifecycle_swap_test_fixtures::*;
use super::lifecycle_test_fixtures::script_ctx;
use super::seam_test_fixtures::*;
use super::*;
use crate::cpu_timing::{CpuFrameTimer, TimingGate};
use crate::input::{Action, ButtonState};

const TICK: f32 = 1.0 / 60.0;

// The host arrives where the door puts it, moving and looking as it left, and
// the first frame draws between two endpoints at that eye.
#[test]
fn a_swap_carries_the_host_through_the_door() {
    let log = LogCapture::start();
    let mut app = door_app();
    let host = local_pawn(&app);
    app.camera.yaw = 0.4;
    app.camera.pitch = -0.2;
    let source = Landmark {
        origin: SOURCE_LANDMARK,
        yaw: 0.0,
    };
    let motion = LandmarkRelative::capture(&movement(&app, host), INSIDE, 0.4, -0.2, source);
    assert!(app.swap_through_seam(DOOR));

    let host = local_pawn(&app);
    let body = destination_body(&motion);
    assert!(transform(&app, host).position.distance(body) < 1e-4);
    let turned = glam::Quat::from_rotation_y(DESTINATION_YAW) * Vec3::new(2.0, 0.0, -1.0);
    assert!(movement(&app, host).velocity.distance(turned) < 1e-4);
    let (eye, yaw, pitch) = camera_pose(&app);
    assert!(eye.distance(player_eye(body)) < 1e-3);
    let arrived = postretro_foundation::wrap_teleport_yaw(0.4 + DESTINATION_YAW);
    assert!((yaw - arrived).abs() < 1e-5);
    assert!((pitch + 0.2).abs() < 1e-6);
    assert_eq!(app.frame_timing.previous_state.position, eye);
    assert_eq!(app.frame_timing.current_state.position, eye);

    // It stands in the new door, which waits for it to leave.
    assert!(app.seam_stage.is_latched(host, 0));
    assert!(app.seam_crossing().is_none(), "one spawn took the crossing");
    log.assert_not_logged(log::Level::Warn, "settled toward");
}

// Held input and look: neither lifts nor asks for a press again.
#[test]
fn a_swap_lets_go_of_no_input() {
    let mut app = door_app();
    let input = &mut app.session.as_mut().unwrap().input_system;
    input.handle_keyboard_event(KeyCode::Space, true);
    input.snapshot();
    input.handle_mouse_delta(40.0, -25.0);

    assert!(app.swap_through_seam(DOOR));
    let input = &mut app.session.as_mut().unwrap().input_system;
    let look = input.drain_look_inputs();
    assert_ne!(look.yaw_delta(TICK), 0.0);
    assert_ne!(look.pitch_delta(TICK), 0.0);
    assert_eq!(input.snapshot().button(Action::Jump), ButtonState::Held);
}

// Regression: a swap dropped its commit's time from the clock, so motion fell
// behind the picture by it and a host's ticks slipped against its clients'.
#[test]
fn a_swap_leaves_the_tick_clock_alone() {
    let mut app = crowd_app();
    let tick = app.frame_timing.tick_duration;
    let begun = app.frame_timing.last_frame;
    app.frame_timing.accumulator = tick / 4;
    pace(&mut app, |_| Duration::from_millis(30));
    assert!(app.swap_through_seam(DOOR));
    assert!(app.swap_under_way().is_some());
    while app.swap_under_way().is_some() {
        assert_eq!(app.frame_timing.last_frame, begun);
        app.change_levels();
    }
    assert_eq!(app.frame_timing.last_frame, begun, "no time is left out");
    assert_eq!(app.frame_timing.accumulator, tick / 4, "nor the tick begun");
    let next = begun + tick * 2;
    assert_eq!(app.frame_timing.begin_frame(next).ticks, 2);
    assert_eq!(app.frame_timing.accumulator, tick / 4);
}

// No loading screen between the two levels' frames, on any of them.
#[test]
fn a_swap_never_leaves_running() {
    let mut app = crowd_app();
    pace(&mut app, |_| Duration::from_millis(5));
    assert!(app.swap_through_seam(DOOR));
    while app.swap_under_way().is_some() {
        assert_eq!(app.boot_state, BootState::Running);
        assert!(app.has_installed_level());
        assert!(app.loading_screen_progress().is_none());
        app.change_levels();
    }
    assert_eq!(app.boot_state, BootState::Running);
    assert!(!app.pending_level_log, "line C is a loading screen's");
}

#[test]
fn the_swap_frame_clears_the_cpu_window() {
    let start = std::time::Instant::now();
    let mut app = door_app();
    app.cpu_timer = CpuFrameTimer::new(TimingGate::ON);
    app.cpu_timer.begin_frame(start);
    app.cpu_timer.commit_frame(start + Duration::from_millis(1));
    app.cpu_timer.begin_frame(start);
    assert!(app.swap_through_seam(DOOR));
    app.cpu_timer.commit_frame(start + Duration::from_millis(2));
    assert_eq!(app.cpu_timer.partial_frames(), 0);
}

// A client is let in once the level is whole: named, revealed, and its players'
// starts sent, all on the last frame.
#[test]
fn a_host_names_and_reveals_the_level_on_the_steppers_last_frame() {
    let mut app = crowd_app();
    pace(&mut app, |_| Duration::from_millis(5));
    assert_eq!(host_revealed(&app).as_deref(), Some(SOURCE));
    assert!(app.swap_through_seam(DOOR));
    while app.swap_under_way().is_some() {
        assert_eq!(host_revealed(&app), None);
        assert!(app.published_level_identity.is_none());
        app.change_levels();
    }
    assert_eq!(host_revealed(&app).as_deref(), Some(DESTINATION));
    assert!(app.published_level_identity.is_some());
    assert!(app.level_load.is_none(), "the load ended with it");
}

// The players watch one picture go on, so the clocks it runs on do too. Behind a
// loading screen they start over.
#[test]
fn a_swap_keeps_the_presentation_clocks() {
    let mut app = door_app();
    let streaming = |app: &App| app.session.as_ref().unwrap().streaming.clock_seconds();
    app.session.as_mut().unwrap().streaming.set_clock(300.0);
    let set = |app: &mut App| {
        app.presentation.script_time = 12.5;
        app.presentation.anim_time = 11.25;
        let ctx = script_ctx(app);
        ctx.presentation_script_time.set(12.5);
    };
    let read = |app: &App| {
        let presentation = &app.presentation;
        let script = script_ctx(app).presentation_script_time.get();
        (presentation.script_time, presentation.anim_time, script)
    };
    set(&mut app);
    assert!(app.swap_through_seam(DOOR));
    assert_eq!(read(&app), (12.5, 11.25, 12.5));
    while app.swap_under_way().is_some() {
        app.change_levels();
    }
    assert_eq!(read(&app), (12.5, 11.25, 12.5));

    app.unload_level();
    assert_eq!(read(&app), (0.0, 0.0, 0.0));
    set(&mut app);
    let world = seam_world(vec![source_door()], &spawn_points(2));
    install(&mut app, SOURCE, world);
    assert_eq!(read(&app), (0.0, 0.0, 0.0));
    assert_eq!(
        streaming(&app),
        300.0,
        "streaming's starts over for neither"
    );
}

// What a swap's commit starts begins on the clock its frame ticks and draws by,
// not on the last frame's.
#[test]
fn a_swaps_commit_reads_the_script_time_of_its_own_frame() {
    let mut app = door_app();
    let read = |app: &App| script_ctx(app).presentation_script_time.get();
    let begin = |app: &mut App, ms: u64| {
        let now = app.frame_timing.last_frame + Duration::from_millis(ms);
        f64::from(app.frame_timing.begin_frame(now).frame_dt)
    };
    app.presentation.script_time = 12.5;
    let swap_frame = 12.5 + begin(&mut app, 10);
    assert!(app.swap_through_seam(DOOR));
    assert_eq!(read(&app), swap_frame);
    assert_eq!(app.presentation.script_time, 12.5, "its draw moves it");

    app.presentation.script_time = swap_frame;
    let stepped = swap_frame + begin(&mut app, 30);
    app.change_levels();
    assert_eq!(read(&app), stepped);
}

// Level tick 0 is where `levelLoad` fires: the ticks the players had before it
// are none of the level's.
#[test]
fn the_level_tick_counts_from_the_steppers_last_frame() {
    let mut app = crowd_app();
    pace(&mut app, |_| Duration::from_millis(5));
    let scheduler = |app: &App| app.session.as_ref().unwrap().scripting.scheduler.clone();
    scheduler(&app).set_role(crate::scripting_systems::reaction_scheduler::SchedulerRole::Host);
    assert!(app.swap_through_seam(DOOR));
    while app.swap_under_way().is_some() {
        app.change_levels();
        if app.swap_under_way().is_some() {
            scheduler(&app).evaluate(&[]);
            assert!(scheduler(&app).level_tick() > 0);
        }
    }
    assert_eq!(scheduler(&app).level_tick(), 0);
}

// A player outside the door arrives at the new level's start, as at a classic
// crossing, and what they see from there is placed on the swap frame too.
#[test]
fn a_host_outside_the_door_sees_its_start_whole() {
    let log = LogCapture::start();
    let mut app = crowd_app();
    place(&app, local_pawn(&app), OUTSIDE, 0.0, Vec3::ZERO);
    pace(&mut app, |_| NO_TIME);
    assert!(app.swap_through_seam(DOOR));
    let host = local_pawn(&app);
    assert!(transform(&app, host).position.x.abs() < 1e-3);
    // The start's own cell, and the door's for whoever does come through it.
    let npcs = npcs_at(&app);
    for x in [4.0, 6.0, 61.0, 63.0] {
        assert!(npcs.contains(&x), "{x}: {npcs:?}");
    }
    assert!(!npcs.contains(&67.0), "past the solid cell: {npcs:?}");
    assert!(!app.seam_stage.is_latched(host, 0));
    log.assert_not_logged(log::Level::Warn, "settled toward");
}

/// Where along x each NPC stands.
fn npcs_at(app: &App) -> Vec<f32> {
    let ctx = script_ctx(app);
    let registry = ctx.registry.borrow();
    registry
        .iter_with_kind(ComponentKind::Mesh)
        .map(|(id, _)| registry.get_component::<Transform>(id).unwrap())
        .map(|transform| transform.position.x)
        .collect()
}

// Whoever arrives through the door sees its cells, and no more is placed for
// them. The pawn is their seat's from the swap frame on.
#[test]
fn a_host_through_the_door_places_the_doors_cell_alone() {
    let mut app = crowd_app();
    assert!(app.swap_through_seam(DOOR));
    let mut npcs = npcs_at(&app);
    npcs.sort_by(f32::total_cmp);
    assert_eq!(npcs, [61.0, 63.0]);
    let ctx = script_ctx(&app);
    let registry = ctx.registry.borrow();
    assert_eq!(registry.seat_for_pawn(local_pawn(&app)), Some(Seat(0)));
}
