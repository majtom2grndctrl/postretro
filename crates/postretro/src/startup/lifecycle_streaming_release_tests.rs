//! Where a level's streaming state ends: with the level or the load that owns
//! it, at each way either ends, and never at a frame that draws no world.
//! See: context/lib/boot_sequence.md §4 · context/lib/rendering_pipeline.md §4

use super::*;
use crate::streaming::load::LoadRank;

/// The streamed-SH level, its one cell drawable so a pose asks for its
/// cluster.
fn streamed_case() -> CommitCase {
    let mut case = CommitCase::streamed_sh();
    case.edit_world = Some(|world| world.cells[0].is_drawable = true);
    case
}

/// The set of the running level's streaming load.
fn streamed_set(app: &App) -> Option<LevelSetId> {
    app.running_level_streaming().map(LevelStreaming::set)
}

fn streams(app: &App, set: LevelSetId) -> bool {
    app.session.as_ref().unwrap().streaming.load(set).is_some()
}

fn load_running(app: &mut App, exit: &TestExit, case: &CommitCase, what: &str) {
    use_case(app, case, |_| {});
    request_path(app, &case.map);
    run_to_commit(app, exit, what);
    retire_all(app);
    running_frame(app, exit).expect("Running");
}

/// What ends the running level in one row of the table below.
type End = fn(&mut App, &TestExit, &CommitCase);

// Each way a running level ends takes its streaming load with it, at once and
// with no world-less frame's help, and the next level installs under a set of
// its own.
#[test]
fn each_way_a_level_ends_releases_its_streaming_and_the_next_installs() {
    let test = "each_way_a_level_ends_releases_its_streaming_and_the_next_installs";
    let case = streamed_case();
    let Some((mut app, exit)) = running_level(test, &case) else {
        return;
    };
    let ends: [(&str, End); 4] = [
        ("unload", |app, _, _| {
            app.unload_level();
            app.boot_state = BootState::Frontend;
        }),
        ("a load that supersedes it", |app, exit, case| {
            let gate = block_dispatch(app);
            request_path(app, &case.map);
            frame(app, exit);
            assert!(app.level_load_in_flight(), "queued, its old level gone");
            gate.release();
        }),
        ("suspend", |app, _, _| {
            app.suspend_platform();
            let resumed = crate::level_load::test_support::offscreen_renderer_or_skip("resume");
            app.renderer = Some(resumed.expect("the first renderer built"));
            app.boot_state = BootState::Frontend;
        }),
        ("a load that fails", |app, exit, case| {
            use_case(app, case, |inputs| {
                inputs.hooks.fail = vec![(PrepKind::Collision, "injected prep error")];
            });
            request_path(app, &case.map);
            run_until(app, exit, "the failed load", load_ended);
            assert_eq!(app.boot_state, BootState::Frontend);
        }),
    ];
    for (label, end) in ends {
        let set = streamed_set(&app).unwrap_or_else(|| panic!("{label}: the level streams"));
        end(&mut app, &exit, &case);
        assert!(!streams(&app, set), "{label}: its load went");
        assert!(streamed_set(&app).is_none(), "{label}: none runs");

        run_until(&mut app, &exit, label, load_ended);
        if app.boot_state == BootState::Running {
            retire_all(&mut app);
        } else {
            load_running(&mut app, &exit, &case, label);
        }
        assert_eq!(
            streamed_set(&app),
            active_set(&app),
            "{label}: the next level streams under its own set"
        );
    }
}

#[test]
fn session_exit_releases_every_streaming_load() {
    let test = "session_exit_releases_every_streaming_load";
    let case = streamed_case();
    let Some((mut app, _)) = running_level(test, &case) else {
        return;
    };
    let running = streamed_set(&app).expect("the level streams");
    let beside = LevelSetId::for_test(900);
    let streaming = &mut app.session.as_mut().unwrap().streaming;
    streaming.install_empty(LoadRank::Beside, beside);
    app.exit_saves_and_teardown();
    assert!(!streams(&app, running) && !streams(&app, beside));
}

/// `running` with a bundle held beside it, a streaming load filling the
/// bundle's set.
fn held_streaming_bundle(app: &mut App, exit: &TestExit, case: &CommitCase) -> LevelSetId {
    begin_beside(app, case, |_| {});
    run_running_until(app, exit, "the held bundle", held, |_, _| {});
    let set = held_set(app);
    assert!(streams(app, set), "it streams from its checks on");
    set
}

// A bundle that never commits takes its own streaming load with its set; the
// running level's load streams on with the sessions it had.
#[test]
fn a_held_bundle_that_never_commits_releases_only_its_own_streaming() {
    let test = "a_held_bundle_that_never_commits_releases_only_its_own_streaming";
    let case = streamed_case();
    let Some((mut app, exit)) = running_level(test, &case) else {
        return;
    };
    type NeverCommits = fn(&mut App, &TestExit, &CommitCase) -> LevelSetId;
    let ends: [(&str, NeverCommits); 2] = [
        ("cancelled", |app, exit, case| {
            let set = held_streaming_bundle(app, exit, case);
            assert!(app.cancel_active_level_load());
            set
        }),
        ("refused by the commit's checks", |app, exit, case| {
            let refused = std::rc::Rc::new(Cell::new(None));
            let taken = std::rc::Rc::clone(&refused);
            begin_beside(app, case, |_| {});
            app.level_loads.test.edit_bundle = Some(Box::new(move |app, bundle| {
                let crate::level_load::BundleSet::Resident(set) = bundle.set else {
                    panic!("a dispatched load builds a resident set");
                };
                assert!(app.renderer.as_mut().unwrap().release_level_set(set));
                taken.set(Some(set));
            }));
            run_running_until(app, exit, "the refusal", load_ended, |_, _| {});
            refused.get().expect("the bundle reached its checks")
        }),
    ];
    for (label, end) in ends {
        let running = streamed_set(&app).expect("the level streams");
        let generation = |app: &App| {
            let load = app.running_level_streaming().expect("the level streams");
            load.sh().expect("its SH streams").generation()
        };
        let before = generation(&app);
        let beside = end(&mut app, &exit, &case);
        assert!(!streams(&app, beside), "{label}: the bundle's load went");
        assert_eq!(streamed_set(&app), Some(running), "{label}");
        assert_eq!(generation(&app), before, "{label}: its session is the same");
        retire_all(&mut app);
        running_frame(&mut app, &exit).expect("still Running");
    }
}

// The level beside a loading one ends when its own load does: neither the
// unload of the running level nor the world-less frames after it touch it.
#[test]
fn unloading_the_running_level_leaves_the_load_beside_it() {
    let test = "unloading_the_running_level_leaves_the_load_beside_it";
    let case = streamed_case();
    let Some((mut app, _)) = running_level(test, &case) else {
        return;
    };
    let running = streamed_set(&app).expect("the level streams");
    let beside = LevelSetId::for_test(900);
    let streaming = &mut app.session.as_mut().unwrap().streaming;
    streaming.install_empty(LoadRank::Beside, beside);
    app.unload_level();
    assert!(!streams(&app, running));
    assert!(streams(&app, beside));
}

/// One frame that draws no world, through the real presenter: its surface
/// acquire is skipped, as an occluded window's is.
fn world_less_frame(app: &mut App, exit: &TestExit, export_focus_rects: bool) {
    let renderer = app.renderer.as_mut().expect("a renderer");
    renderer.skip_next_surface_acquire();
    let presented = app.present_world_less_frame(
        exit,
        Instant::now(),
        postretro_ui::UiReadSnapshot::default(),
        crate::render::SPLASH_CLEAR_COLOR,
        export_focus_rects,
    );
    assert!(presented, "the presenter ran");
    assert!(app.exit_result.is_ok() && !exit.0.get());
}

// A Loading paint and a Frontend frame draw no world, and release nothing a
// load owns: its sessions, permits and residency are as they were. Only the
// last drain's admission readout clears.
#[test]
fn a_loading_paint_and_a_frontend_frame_release_no_streaming() {
    let test = "a_loading_paint_and_a_frontend_frame_release_no_streaming";
    // Its pose draws no cell, so its cluster streams in play and not before.
    let case = CommitCase::streamed_sh();
    let Some((mut app, exit)) = running_level(test, &case) else {
        return;
    };
    run_running_until(
        &mut app,
        &exit,
        "a drain that hands SH's cluster over",
        |app| sh_admitted(app) > 0,
        |_, _| {},
    );
    let set = streamed_set(&app);
    let before = sh_controller_state(&app);
    for (label, export_focus_rects) in [("Loading paint", false), ("Frontend frame", true)] {
        world_less_frame(&mut app, &exit, export_focus_rects);
        assert_eq!(streamed_set(&app), set, "{label}");
        let after = sh_controller_state(&app);
        assert_eq!(format!("{after:?}"), format!("{before:?}"), "{label}");
        assert_eq!(sh_admitted(&app), 0, "{label}: the readout cleared");
    }
    running_frame(&mut app, &exit).expect("the level streams on");
}

/// How many of the running level's SH clusters the last drain admitted.
fn sh_admitted(app: &App) -> usize {
    let streaming = &app.session.as_ref().unwrap().streaming;
    streaming.admission()[StreamResource::Sh].admitted
}

// A level's install restarts the level clocks, not streaming's: a load begun
// under one level streams on past that level's end and the next one's install,
// and every session takes each frame's time.
#[test]
fn streaming_time_runs_on_across_an_unload_and_an_install() {
    let test = "streaming_time_runs_on_across_an_unload_and_an_install";
    let case = streamed_case();
    let Some((mut app, exit)) = running_level(test, &case) else {
        return;
    };
    let clock = |app: &App| app.session.as_ref().unwrap().streaming.clock_seconds();
    app.presentation.script_time = 300.0;
    app.session.as_mut().unwrap().streaming.set_clock(300.0);
    running_frame(&mut app, &exit).expect("the long-running level streams");
    let before = clock(&app);
    assert!(before > 300.0);

    request_path(&mut app, &case.map);
    run_to_commit(&mut app, &exit, "the next level");
    assert_eq!(
        app.presentation.script_time, 0.0,
        "the scene clock restarts"
    );
    assert!(clock(&app) >= before, "streaming's never steps back");
    retire_all(&mut app);
    let installed = clock(&app);
    running_frame(&mut app, &exit).expect("the next level streams");
    assert!(clock(&app) > installed);
    assert!(app.presentation.script_time < 1.0);
}

// Every redraw moves streaming's time on, before its boot state decides what,
// if anything, the frame streams: held, world-less and time-frozen frames
// included.
#[test]
fn every_redraw_moves_streaming_time_on() {
    let prologue = include_str!("../frame_loop/prologue.rs");
    let advance = prologue.find("session.streaming.advance_clock(frame_dt);");
    let dispatch = prologue.find("app.drive_boot_state_for_redraw(");
    assert!(advance.expect("the clock moves") < dispatch.expect("the boot state runs"));
    let frame_loop = crate::frame_loop::source::all();
    assert_eq!(
        frame_loop.matches("advance_clock(").count(),
        1,
        "once a redraw"
    );
}
