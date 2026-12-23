//! A load at and after its bundle is ready, in both commit orders: its one
//! check, the sessions that stream from then on, and who ends them.
//! See: context/lib/boot_sequence.md §4 (Load state machine)

use postretro_level_loader::LevelWorld;
use postretro_telemetry::Kind;

use super::sh::sh_case;
use super::streaming::probes_case;
use super::streaming_release::world_less_frame;
use super::*;
use crate::level_load::{BundleSet, LevelBundle};
use crate::session::level_streaming::{
    StreamingLevelData, StreamingLevelParts, decode_streaming_level_data,
};
use crate::startup::lifecycle::lifecycle_bundle_ready::BundlePoll;
use crate::startup::lifecycle::lifecycle_commit_tests::untouched_state;
use crate::startup::lifecycle::lifecycle_test_fixtures::{
    lifecycle_events, payload_generation, telemetry_hub,
};
use crate::startup::settle_hold::SETTLE_TIMEOUT;
use crate::streaming::load::LoadRank;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Order {
    LoadingScreen,
    Beside,
}

const ORDERS: [Order; 2] = [Order::LoadingScreen, Order::Beside];

/// An app that can start a load in `order`: in Frontend, or running a level.
fn ready_app(test: &str, order: Order, case: &CommitCase) -> Option<(App, TestExit)> {
    match order {
        Order::LoadingScreen => Some((gpu_app(test, case)?, TestExit::default())),
        Order::Beside => running_level(test, &CommitCase::textured()),
    }
}

/// Start `case`'s load in `order`, dispatched and not polled; its generation.
fn begin(app: &mut App, order: Order, case: &CommitCase) -> u64 {
    match order {
        Order::LoadingScreen => {
            use_case(app, case, |_| {});
            request_path(app, &case.map);
            app.drain_level_requests();
            active_generation(app).expect("the load is active")
        }
        Order::Beside => begin_beside(app, case, |_| {}),
    }
}

/// Poll the load begun in `order` until it holds its bundle, whose set this is.
fn hold_begun(app: &mut App, exit: &TestExit, order: Order) -> LevelSetId {
    match order {
        Order::LoadingScreen => {
            let deadline = Instant::now() + APP_LOAD_TIMEOUT;
            loop {
                app.poll_stage_retirements();
                app.try_dispatch_level_load();
                match app.poll_active_bundle() {
                    BundlePoll::Pending => {}
                    BundlePoll::Held => break,
                    BundlePoll::Failed(failure) => panic!("the load failed: {failure}"),
                }
                assert!(Instant::now() < deadline, "the bundle never got ready");
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        Order::Beside => run_running_until(app, exit, "the held bundle", held, |_, _| {}),
    }
    held_set(app)
}

fn hold(app: &mut App, exit: &TestExit, order: Order, case: &CommitCase) -> LevelSetId {
    begin(app, order, case);
    hold_begun(app, exit, order)
}

/// Commit the held bundle as its order does.
fn commit(app: &mut App, exit: &TestExit, order: Order) {
    match order {
        Order::LoadingScreen => assert_eq!(frame(app, exit), Some(LoadingFrame::Ended)),
        Order::Beside => assert!(app.commit_ready_beside_bundle().is_some()),
    }
    assert_eq!(app.boot_state, BootState::Settling, "{order:?}: committed");
}

/// One frame that streams the held level from cell 0: the running level's own,
/// or a loading screen's, whose present submits what the step wrote.
fn stream_held(app: &mut App, exit: &TestExit, order: Order) {
    let cells = VisibleCells::Culled(vec![0]);
    if order == Order::Beside {
        running_frame_beside(app, exit, Some(&cells)).expect("Running");
        return;
    }
    let cpu = postretro_stage_timing::StageFrame::default();
    let bundle = app.level_loads.held_bundle().expect("a held bundle");
    let session = app.session.as_mut().unwrap();
    let renderer = app.renderer.as_mut().unwrap();
    session.streaming.advance_clock(DT);
    let step = session
        .run_level_streaming_step(
            renderer,
            StreamingFrame {
                scene_time: 0.0,
                cpu: &cpu,
            },
            &[LevelFrame {
                set: bundle.set.expect("a resident set"),
                level: &bundle.world,
                view: StreamingView {
                    visible_cells: &cells,
                    main_visible_cells: &cells,
                    sh_visible_cells: &cells,
                    camera_cell: Some(0),
                    path: VisibilityPath::PrlPortal { walk_reach: 1 },
                },
                settling: true,
            }],
        )
        .expect("the held level streams");
    session
        .drain_sh_streaming(renderer, step.sh)
        .expect("its SH drains");
    world_less_frame(app, exit, false);
}

fn load_of(app: &App, set: LevelSetId) -> Option<&LevelStreaming> {
    app.session.as_ref().unwrap().streaming.load(set)
}

/// The generations of the SH and lightmap sessions that stream into `set`; no
/// two sessions of a process share one.
fn generations(app: &App, set: LevelSetId) -> [Option<u64>; 2] {
    let load = load_of(app, set).expect("the level streams");
    [
        load.sh().map(|sh| sh.generation()),
        load.lightmap()
            .map(|lightmap| lightmap.controller().generation()),
    ]
}

fn installs_reported(hub: &postretro_telemetry::Hub) -> Vec<postretro_telemetry::Envelope> {
    lifecycle_events(hub)
        .into_iter()
        .filter(|event| event.kind == Kind::GeometryInstall)
        .collect()
}

/// `case`'s streaming data from a parse of its own.
fn another_levels_data(case: &CommitCase) -> StreamingLevelData {
    let world = case.oracle_world();
    decode_streaming_level_data(StreamingLevelParts::of(&world), || {
        Ok(postretro_level_loader::requested_streaming_mode()?)
    })
    .expect("the fixture decodes")
}

// Every resource the checks can refuse, in both orders: one report by the
// order's own route, the set and anything streaming into it gone, no install
// reported, and nothing of the session or a running level touched.
#[test]
fn a_check_that_refuses_a_bundle_fails_its_load_and_touches_nothing_else() {
    let test = "a_check_that_refuses_a_bundle_fails_its_load_and_touches_nothing_else";
    type Refuse = fn(&mut App, &mut LevelBundle, &CommitCase);
    type Row = (&'static str, fn() -> CommitCase, Refuse, &'static str);
    let rows: [Row; 4] = [
        (
            "the set",
            sh_case,
            |app, bundle, _| {
                let BundleSet::Resident(set) = bundle.set else {
                    panic!("a resident set");
                };
                assert!(app.renderer.as_mut().unwrap().release_level_set(set));
            },
            "no longer resident",
        ),
        (
            "SH",
            sh_case,
            |_, bundle, _| {
                let sh = bundle.streaming.sh.as_mut().expect("it streams SH");
                sh.topology.break_for_tests();
            },
            "topology",
        ),
        (
            "the lightmap",
            || probes_case("lightmap"),
            |_, bundle, case| {
                bundle.streaming.lightmap = another_levels_data(case).lightmap;
                assert!(bundle.streaming.lightmap.is_some());
            },
            "[Lightmap streaming]",
        ),
        (
            "the probes",
            || probes_case("probes"),
            |_, bundle, case| {
                bundle.streaming.probe = another_levels_data(case).probe;
                assert!(bundle.streaming.probe.is_some());
            },
            "[Probe streaming]",
        ),
    ];
    for order in ORDERS {
        let (hub, _scope) = telemetry_hub();
        let Some((mut app, exit)) = ready_app(test, order, &sh_case()) else {
            return;
        };
        let running = active_set(&app);
        let running_generations = running.map(|set| generations(&app, set));
        let state = |app: &mut App| {
            app.script_time = 0.0;
            format!("{} {:?}", untouched_state(app), registry_fingerprint(app))
        };
        let before = state(&mut app);
        let installs = installs_reported(&hub).len();
        let capture = LogCapture::start();
        for (what, case, refuse, says) in rows {
            let what = format!("{order:?}, {what}");
            capture.clear();
            let case = std::rc::Rc::new(case());
            let taken = std::rc::Rc::new(Cell::new(None));
            let checks = app.level_loads.test.commit_checks;
            begin(&mut app, order, &case);
            let (edited, set) = (std::rc::Rc::clone(&case), std::rc::Rc::clone(&taken));
            app.level_loads.test.edit_bundle = Some(Box::new(move |app, bundle| {
                let BundleSet::Resident(id) = bundle.set else {
                    panic!("a resident set");
                };
                set.set(Some(id));
                refuse(app, bundle, &edited);
            }));
            match order {
                Order::LoadingScreen => run_until(&mut app, &exit, &what, load_ended),
                Order::Beside => {
                    run_running_until(&mut app, &exit, &what, load_ended, |app, _| {
                        assert!(!held(app));
                    });
                }
            }
            let set = taken.get().expect("the bundle reached its checks");
            let errors = loader_errors(&capture);
            assert_eq!(errors.len(), 1, "{what}: one report: {errors:?}");
            assert!(
                errors[0].contains("level commit checks failed") && errors[0].contains(says),
                "{what}: {errors:?}"
            );
            assert_eq!(
                errors[0].contains("keeps running"),
                order == Order::Beside,
                "{what}: by its order's route: {errors:?}"
            );
            assert_eq!(app.level_loads.test.commit_checks, checks + 1, "{what}");
            assert!(resident_sets(&app).is_empty(), "{what}: its set went");
            assert!(load_of(&app, set).is_none(), "{what}: nothing streams");
            assert_eq!(installs_reported(&hub).len(), installs, "{what}");
            assert_eq!(state(&mut app), before, "{what}: nothing mutated");
            assert_eq!(active_set(&app), running, "{what}");
            assert_eq!(
                running.map(|set| generations(&app, set)),
                running_generations,
                "{what}: the running level streams on"
            );
            retire_all(&mut app);
        }
    }
}

// Each way a load ends while it holds its checked bundle, in both orders: its
// set, its sessions and every read route go, its stages retire, and nothing is
// reported.
#[test]
fn every_cancel_of_a_held_bundle_releases_its_set_and_its_streaming() {
    let test = "every_cancel_of_a_held_bundle_releases_its_set_and_its_streaming";
    type Cancel = fn(&mut App, &TestExit, &CommitCase);
    /// The next frame's request drain, in whichever state it finds the app.
    fn drain(app: &mut App) {
        app.poll_stage_retirements();
        app.drain_level_requests();
    }
    let rows: [(&str, Cancel); 6] = [
        ("cancelled", |app, _, _| {
            assert!(app.cancel_active_level_load());
        }),
        ("superseded", |app, _, case| {
            request_path(app, &case.map);
            drain(app);
        }),
        ("an unload request", |app, _, _| {
            app.enqueue_level_request(LevelRequest::Unload);
            drain(app);
        }),
        ("the session's end", |app, _, _| {
            app.quit_to_menu();
            drain(app);
        }),
        ("suspend", |app, _, _| app.suspend_platform()),
        ("exit", |app, _, _| app.exit_saves_and_teardown()),
    ];
    let case = sh_case();
    for order in ORDERS {
        for (what, cancel) in rows {
            let what = format!("{order:?}, {what}");
            let (hub, _scope) = telemetry_hub();
            let Some((mut app, exit)) = ready_app(test, order, &case) else {
                return;
            };
            let capture = LogCapture::start();
            let generation = begin(&mut app, order, &case);
            let set = hold_begun(&mut app, &exit, order);
            // Its reads route through the session's threads by now.
            stream_held(&mut app, &exit, order);
            let manifest = {
                let bundle = app.level_loads.held_bundle().unwrap();
                Arc::downgrade(bundle.world.sh_stream_manifest().expect("it streams SH"))
            };
            assert_eq!(load_of(&app, set).unwrap().rank(), LoadRank::Beside);
            assert!(app.level_loads.active().is_some(), "{what}: cancellable");

            cancel(&mut app, &exit, &case);
            assert!(load_of(&app, set).is_none(), "{what}: its sessions");
            if let Some(renderer) = app.renderer.as_mut() {
                assert!(!renderer.resident_level_sets().contains(&set), "{what}");
                assert!(!renderer.release_level_set(set), "{what}: released");
            }
            if what.ends_with("exit") {
                // The process ends with its load still named.
                drop(app);
            } else {
                assert_ne!(active_generation(&app), Some(generation), "{what}");
                // A superseding load, if one began, has a manifest of its own.
                app.cancel_active_level_load();
                retire_all(&mut app);
            }
            let deadline = Instant::now() + APP_LOAD_TIMEOUT;
            while manifest.strong_count() > 0 {
                assert!(Instant::now() < deadline, "{what}: a route still holds it");
                std::thread::sleep(Duration::from_millis(1));
            }
            assert!(loader_errors(&capture).is_empty(), "{what}: no report");
            assert!(
                installs_reported(&hub)
                    .iter()
                    .all(|event| payload_generation(event) != Some(generation)),
                "{what}: no install reported"
            );
        }
    }
}

// One check a bundle, and the sessions built at it are the ones the level runs
// on: what streamed before the commit is not read again.
#[test]
fn a_bundle_is_checked_once_and_its_commit_keeps_its_sessions() {
    let test = "a_bundle_is_checked_once_and_its_commit_keeps_its_sessions";
    for order in ORDERS {
        for case in [sh_case(), probes_case("probes")] {
            let what = format!("{order:?}, {}", case.label);
            let Some((mut app, exit)) = ready_app(test, order, &case) else {
                return;
            };
            let checks = app.level_loads.test.commit_checks;
            let set = hold(&mut app, &exit, order, &case);
            assert_eq!(load_of(&app, set).unwrap().rank(), LoadRank::Beside);
            let started = Instant::now();
            while !load_of(&app, set).unwrap().settle_report().settled() {
                assert!(started.elapsed() < SETTLE_TIMEOUT, "{what}: never settled");
                stream_held(&mut app, &exit, order);
                std::thread::sleep(Duration::from_millis(1));
            }
            assert_eq!(app.level_loads.test.commit_checks, checks + 1, "{what}");
            let before = generations(&app, set);
            assert!(before.iter().any(Option::is_some), "{what}");
            let read =
                |world: &LevelWorld| world.prl_read_counters().map(|reads| reads.total_bytes());
            let bytes_read = read(&app.level_loads.held_bundle().unwrap().world);
            assert!(bytes_read.is_some(), "{what}: its reads are counted");

            commit(&mut app, &exit, order);
            assert_eq!(app.level_loads.test.commit_checks, checks + 1, "{what}");
            assert_eq!(active_set(&app), Some(set), "{what}");
            let load = load_of(&app, set).expect("it streams on");
            assert_eq!(load.rank(), LoadRank::Running, "{what}");
            assert!(load.settle_report().settled(), "{what}: residency kept");
            assert_eq!(generations(&app, set), before, "{what}: the same sessions");
            assert_eq!(
                read(app.level.as_ref().unwrap()),
                bytes_read,
                "{what}: nothing read again"
            );
            retire_all(&mut app);
        }
    }
}

// The load owns the bundle's set until its commit's run starts, and the run
// owns it from there: at the hand-over exactly one of them would release it.
#[test]
fn the_commits_run_takes_the_set_from_the_load() {
    let test = "the_commits_run_takes_the_set_from_the_load";
    let case = sh_case();
    for order in ORDERS {
        let Some((mut app, exit)) = ready_app(test, order, &case) else {
            return;
        };
        let set = hold(&mut app, &exit, order, &case);
        assert_eq!(app.committing_set, None, "{order:?}: the load's");
        assert!(app.level_loads.held_bundle().is_some());

        let run = app.begin_held_commit().expect("a held bundle");
        assert_eq!(app.committing_set, Some(set), "{order:?}: the run's");
        assert!(!app.cancel_active_level_load(), "{order:?}: no load has it");
        assert_eq!(active_set(&app), None, "{order:?}: no level runs");
        assert_eq!(resident_sets(&app), [set], "{order:?}");
        assert!(load_of(&app, set).is_some(), "{order:?}");

        drop(run);
        app.unload_level();
        assert_eq!(app.committing_set, None, "{order:?}");
        assert!(resident_sets(&app).is_empty(), "{order:?}");
        assert!(load_of(&app, set).is_none(), "{order:?}");
        retire_all(&mut app);
    }
}

// The geometry install goes out at the commit, once, under the load's own
// generation, while the envelope still names a level it replaces.
#[test]
fn a_loads_geometry_install_is_reported_at_its_commit() {
    let test = "a_loads_geometry_install_is_reported_at_its_commit";
    let case = CommitCase::textured();
    for order in ORDERS {
        let (hub, _scope) = telemetry_hub();
        let Some((mut app, exit)) = ready_app(test, order, &case) else {
            return;
        };
        let earlier = installs_reported(&hub).len();
        let running = postretro_telemetry::level();
        assert_eq!(running.is_some(), order == Order::Beside);
        let generation = begin(&mut app, order, &case);
        hold_begun(&mut app, &exit, order);
        assert_eq!(installs_reported(&hub).len(), earlier, "{order:?}: held");

        commit(&mut app, &exit, order);
        let installs = installs_reported(&hub);
        assert_eq!(installs.len(), earlier + 1, "{order:?}: once");
        let install = installs.last().unwrap();
        assert_eq!(payload_generation(install), Some(generation), "{order:?}");
        assert_eq!(install.level, running, "{order:?}");
        let committed = postretro_telemetry::level().expect("it runs now");
        assert_eq!(committed.generation, generation, "{order:?}");
        retire_all(&mut app);
    }
}

// Behind a loading screen an uncaptured wgpu error raised before the checks, or
// on a later frame while the load holds its bundle, is that load's one failure.
// From its commit on, one is fatal again.
#[test]
fn a_gpu_error_before_the_commit_fails_the_load_that_holds_its_bundle() {
    let test = "a_gpu_error_before_the_commit_fails_the_load_that_holds_its_bundle";
    let case = sh_case();
    let Some(mut app) = gpu_app(test, &case) else {
        return;
    };
    let exit = TestExit::default();
    let provoke = |app: &App| {
        app.renderer
            .as_ref()
            .unwrap()
            .provoke_uncaptured_validation_error();
    };
    let capture = LogCapture::start();
    for while_held in [false, true] {
        capture.clear();
        let checks = app.level_loads.test.commit_checks;
        begin(&mut app, Order::LoadingScreen, &case);
        if while_held {
            let set = hold_begun(&mut app, &exit, Order::LoadingScreen);
            provoke(&app);
            assert_eq!(frame(&mut app, &exit), Some(LoadingFrame::Ended));
            assert!(load_of(&app, set).is_none());
        } else {
            app.level_loads.test.edit_bundle = Some(Box::new(move |app, _| provoke(app)));
            run_until(&mut app, &exit, "the failure", load_ended);
        }
        let checked = app.level_loads.test.commit_checks - checks;
        assert_eq!(checked, usize::from(while_held), "an error is routed first");
        let errors = loader_errors(&capture);
        assert_eq!(errors.len(), 1, "held {while_held}: {errors:?}");
        assert!(errors[0].contains("uncaptured wgpu error"), "{errors:?}");
        assert_eq!(app.boot_state, BootState::Frontend);
        assert!(app.level.is_none() && resident_sets(&app).is_empty());
        retire_all(&mut app);
    }

    hold(&mut app, &exit, Order::LoadingScreen, &case);
    commit(&mut app, &exit, Order::LoadingScreen);
    let fatal = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| provoke(&app)));
    assert!(fatal.is_err(), "the committed level's errors are its own");
    retire_all(&mut app);
}
