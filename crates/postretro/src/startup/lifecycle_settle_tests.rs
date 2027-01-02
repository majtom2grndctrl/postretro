//! A loading-screen level entry through real frames on an offscreen renderer:
//! it holds until its settle set is resident, commits on the redraw after,
//! and ends wherever a request, an unload, a session end or a suspend reaches
//! it first.
//! See: context/lib/boot_sequence.md §1 (Settling, Commit edge)

use postretro_entities::SystemReactionCommand;
use postretro_level_format::reflection_probes::ReflectionProbeClass::Water;

use super::sh::{
    assert_left_over_rows_compose_after_the_commit_frame, assert_nothing_left_to_compose,
    fail_compose, rows_composed, sh_case, sh_state,
};
use super::streaming::probes_case;
use super::*;
use crate::sh_streaming::sync_manifest_test_fixture::{StoredChunk, write_one_cluster_prl_stored};
use crate::startup::lifecycle::session_membership::LeaveCause;
use crate::startup::settle_decision::SETTLE_TIMEOUT;
use crate::startup::settle_test_fixtures::SETTLE_LINE;
use crate::streaming::request::StreamResource;

/// An App with the streamed-SH level in its catalog as `level`.
pub(super) fn catalog_app(test: &str, case: &CommitCase) -> Option<App> {
    let mut app = gpu_app(test, case)?;
    let map = case.map.to_str().unwrap();
    script_ctx(&app)
        .data_registry
        .borrow_mut()
        .replace_maps(vec![catalog_map("level", map, "Level", &[])]);
    use_case(&mut app, case, |_| {});
    Some(app)
}

fn load_catalog_level(app: &mut App, _: &TestExit) {
    app.enqueue_level_request(LevelRequest::Load(LevelSource::Catalog("level".into())));
}

fn restart_level(app: &mut App, exit: &TestExit) {
    load_catalog_level(app, exit);
    run_to_commit(app, exit, "the level to restart");
    retire_all(app);
    script_ctx(app)
        .system_commands
        .push(SystemReactionCommand::RestartLevel {
            dispatch_source: "named:restart".to_string(),
        });
    app.dispatch_system_commands();
}

fn show_backdrop(app: &mut App, _: &TestExit) {
    app.session.as_mut().unwrap().frontend = Some(postretro_scripting_core::runtime::Frontend {
        menu_tree: String::new(),
        background_level: Some("level".to_string()),
        camera: postretro_scripting_core::runtime::MenuCamera {
            position: [0.0, 0.0, 0.0],
            yaw: 0.0,
            pitch: 0.0,
        },
    });
    app.navigate_to_frontend();
}

pub(super) fn follow_the_host(app: &mut App, _: &TestExit) {
    connect_test_app_as_client(app);
    app.follow_relevel_catalog("level".to_string(), 1, false);
}

/// Frames until the next redraw would commit.
pub(super) fn run_to_decision(app: &mut App, exit: &TestExit, what: &str) {
    run_until(app, exit, what, App::settle_release_decided);
}

// The five ways into a level: each holds with nothing installed until
// its set settled, commits on the redraw after into Running, and its first
// frame draws no cluster it lacks.
#[test]
fn every_entry_commits_only_once_settled_and_first_draws_no_miss() {
    let test = "every_entry_commits_only_once_settled_and_first_draws_no_miss";
    type Enter = fn(&mut App, &TestExit);
    let entries: [(&str, Enter); 5] = [
        ("boot", |app, _| {
            let map = catalog_path(app);
            app.start_boot_destination(BootDestination::BootMap(map));
        }),
        ("catalog", load_catalog_level),
        ("restartLevel", restart_level),
        ("backdrop", show_backdrop),
        ("client relevel", follow_the_host),
    ];
    for (entry, enter) in entries {
        let case = sh_case();
        let Some(mut app) = catalog_app(test, &case) else {
            return;
        };
        let exit = TestExit::default();
        enter(&mut app, &exit);
        run_to_undecided_hold(&mut app, &exit, entry);
        let set = held_set(&app);
        run_until(&mut app, &exit, entry, |app| {
            assert!(app.level.is_none(), "{entry}: nothing installs in the hold");
            assert_eq!(app.boot_state, BootState::Loading, "{entry}");
            app.settle_release_decided()
        });
        assert!(
            held_answer(&app).settled(),
            "{entry}: settled, not timed out"
        );
        assert_eq!(progress_slot(&app), 1.0, "{entry}: the bar is full first");

        assert_eq!(
            frame(&mut app, &exit),
            Some(LoadingFrame::Committed),
            "{entry}: the next redraw commits"
        );
        assert_eq!(app.boot_state, BootState::Running, "{entry}");
        assert_eq!(active_set(&app), Some(set), "{entry}: the set it settled");
        assert!(
            app.renderer.as_ref().unwrap().next_promotions_start_whole(),
            "{entry}: a baked light promoted on its first frame fades from nothing"
        );
        running_frame(&mut app, &exit).expect("Running");
        let state = sh_state(&app, set);
        assert_eq!(state.counters.last_frame_drawn_not_resident, 0, "{entry}");
        assert_nothing_left_to_compose(&app, set, entry);
        retire_all(&mut app);
    }
}

// The lightmap's half and the probes': both settle in the hold, and the first
// Running frame draws no block and no probe that is not resident.
#[test]
fn an_entrys_first_frame_draws_every_lightmap_block_and_probe_resident() {
    let test = "an_entrys_first_frame_draws_every_lightmap_block_and_probe_resident";
    let mut case = probes_case("lightmap and probes");
    case.edit_world = Some(|world| world.cells[0].is_drawable = true);
    let Some((mut app, exit, set)) = committed(test, &case) else {
        return;
    };
    let settled = app.settle_answer(Some(set)).0;
    for resource in [
        StreamResource::LightmapBlock,
        StreamResource::ReflectionProbe,
    ] {
        assert_eq!(settled[resource], ResourceSettle::Settled, "{resource:?}");
    }
    running_frame(&mut app, &exit).expect("Running");
    let load = app.running_level_streaming().expect("the level streams");
    assert_eq!(load.last_frame_lightmap_misses(), Some(0));
    let probes = load.probe().expect("its probes stream").controller();
    let counters = probes.counters(Water);
    assert_eq!(counters.last_frame_drawn_not_resident, 0);
}

// The boot splash's logo waits under the hold and goes at the commit.
#[test]
fn a_boot_entrys_commit_clears_the_splash() {
    let test = "a_boot_entrys_commit_clears_the_splash";
    let case = sh_case();
    let Some(mut app) = catalog_app(test, &case) else {
        return;
    };
    let logo = postretro_ui::UiTexture {
        data: vec![255; 4],
        width: 1,
        height: 1,
    };
    app.renderer.as_mut().unwrap().show_splash_for_test(&logo);
    let shown = |app: &App| app.renderer.as_ref().unwrap().holds_splash_logo();
    let exit = TestExit::default();
    let map = catalog_path(&app);
    app.start_boot_destination(BootDestination::BootMap(map));
    run_to_decision(&mut app, &exit, "the boot load");
    assert!(shown(&app), "until the commit");
    assert_eq!(frame(&mut app, &exit), Some(LoadingFrame::Committed));
    assert!(!shown(&app));
    retire_all(&mut app);
}

fn catalog_path(app: &App) -> PathBuf {
    let ctx = script_ctx(app);
    let data = ctx.data_registry.borrow();
    PathBuf::from(&data.maps[0].path)
}

// Every way to cancel a hold, each on a held frame and on the redraw after
// the decision, whose drain comes before its commit: nothing of the level
// installs or logs, and its set and streaming go.
#[test]
fn a_cancel_on_any_held_frame_or_after_the_decision_commits_nothing() {
    let test = "a_cancel_on_any_held_frame_or_after_the_decision_commits_nothing";
    type Cancel = fn(&mut App);
    let cancels: [(&str, Cancel); 4] = [
        ("a superseding load", |app| {
            app.enqueue_level_request(LevelRequest::Load(LevelSource::Catalog("level".into())));
        }),
        ("an unload", |app| {
            app.enqueue_level_request(LevelRequest::Unload)
        }),
        ("a session end", |app| {
            assert!(app.leave_session(LeaveCause::Own));
        }),
        ("a suspend", App::suspend_platform),
    ];
    for (route, cancel) in cancels {
        for decided in [false, true] {
            let what = format!("{route}, decided {decided}");
            let case = sh_case();
            let Some(mut app) = catalog_app(test, &case) else {
                return;
            };
            let exit = TestExit::default();
            let capture = LogCapture::start();
            follow_the_host(&mut app, &exit);
            run_to_undecided_hold(&mut app, &exit, &what);
            if decided {
                run_to_decision(&mut app, &exit, &what);
            }
            let generation = active_generation(&app);
            let set = held_set(&app);
            // Holds the superseding load at its dispatch.
            let gate = block_dispatch(&mut app);

            cancel(&mut app);
            frame(&mut app, &exit);
            assert_ne!(active_generation(&app), generation, "{what}");
            assert!(app.level.is_none(), "{what}: nothing installed");
            assert_ne!(app.boot_state, BootState::Running, "{what}");
            assert!(!app.pending_level_log, "{what}: no commit edge");
            let streaming = &app.session.as_ref().unwrap().streaming;
            assert!(streaming.load(set).is_none(), "{what}: its streaming went");
            if app.renderer.is_some() {
                assert!(!resident_sets(&app).contains(&set), "{what}: its set went");
            }
            capture.assert_not_logged(log::Level::Info, SETTLE_LINE);
            gate.release();
            app.cancel_active_level_load();
            retire_all(&mut app);
        }
    }
}

// Regression: frames pass faster than real ones here, so a client whose load
// was slow ran out its connect attempts to a host that never answers, left the
// session and dropped the load it was waiting for.
#[test]
fn a_following_clients_load_outlasts_any_number_of_frames() {
    let test = "a_following_clients_load_outlasts_any_number_of_frames";
    let case = sh_case();
    let Some(mut app) = catalog_app(test, &case) else {
        return;
    };
    let exit = TestExit::default();
    let capture = LogCapture::start();
    follow_the_host(&mut app, &exit);
    let gate = block_dispatch(&mut app);
    // Two minutes of frames: twice what the client's connect attempts last.
    for _ in 0..120 * 60 {
        frame(&mut app, &exit);
    }
    gate.release();
    capture.assert_not_logged(log::Level::Error, "could not connect to host");
    run_to_undecided_hold(&mut app, &exit, "the slow load");
    app.cancel_active_level_load();
    retire_all(&mut app);
}

// P25 in the loading-screen order: the hold composed the settled set, so
// commit frames that acquire no surface, and the one that does draw, have
// none of it to compose.
#[test]
fn a_commit_frame_with_no_surface_leaves_the_next_nothing_to_compose() {
    let test = "a_commit_frame_with_no_surface_leaves_the_next_nothing_to_compose";
    let Some((mut app, exit, set)) = committed(test, &sh_case()) else {
        return;
    };
    skipped_level_frame(&mut app);
    skipped_level_frame(&mut app);
    assert_nothing_left_to_compose(&app, set, "no surface");
    let frame = running_frame(&mut app, &exit).expect("Running");
    assert!(frame.composed);
    assert_nothing_left_to_compose(&app, set, "the first drawn frame");
    assert_eq!(rows_composed(&app, set), 0, "no light changed either");
    let state = sh_state(&app, set);
    assert_eq!(state.counters.last_frame_drawn_not_resident, 0);
}

// P69 and P110 in the loading-screen order: while its compose fails the hold
// stays open to its timeout, and the level then draws the cluster as a miss
// until a frame past the commit composes it.
#[test]
fn a_hold_whose_compose_fails_times_out_and_composes_after_the_commit() {
    let test = "a_hold_whose_compose_fails_times_out_and_composes_after_the_commit";
    let case = sh_case();
    let Some(mut app) = catalog_app(test, &case) else {
        return;
    };
    let exit = TestExit::default();
    let held_from = Instant::now();
    load_catalog_level(&mut app, &exit);
    run_to_undecided_hold(&mut app, &exit, "the hold");
    let set = held_set(&app);
    fail_compose(&mut app, set, true);
    run_until(&mut app, &exit, "its cluster landed", |app| {
        sh_state(app, set).installed_uncomposed_clusters == 1
    });
    for _ in 0..4 {
        frame(&mut app, &exit);
        assert!(!app.settle_release_decided(), "it holds on");
    }
    let answer = held_answer(&app);
    assert!(!answer.settled());
    app.advance_settle(answer, held_from + SETTLE_TIMEOUT + APP_LOAD_TIMEOUT);
    assert_eq!(frame(&mut app, &exit), Some(LoadingFrame::Committed));
    retire_all(&mut app);
    fail_compose(&mut app, set, false);
    assert_left_over_rows_compose_after_the_commit_frame(&mut app, &exit, set);
}

// P15's other half: the commit presents what its installed level resolves,
// and a cluster that view draws past the settled set counts as a miss.
#[test]
fn a_commit_that_draws_past_its_settled_set_counts_the_miss() {
    let test = "a_commit_that_draws_past_its_settled_set_counts_the_miss";
    // A cell with no face asks for nothing in the hold.
    let Some((mut app, exit, set)) = committed(test, &CommitCase::streamed_sh()) else {
        return;
    };
    app.level.as_mut().unwrap().cells[0].is_drawable = true;
    running_frame(&mut app, &exit).expect("Running");
    let state = sh_state(&app, set);
    assert_eq!(state.counters.last_frame_drawn_not_resident, 1);
}

// The commit frame streams in play over what the hold installed: it reads
// nothing again and evicts nothing.
#[test]
fn the_commit_frame_neither_rereads_nor_evicts_the_settled_set() {
    let test = "the_commit_frame_neither_rereads_nor_evicts_the_settled_set";
    let Some((mut app, exit, set)) = committed(test, &sh_case()) else {
        return;
    };
    let before = sh_state(&app, set);
    for _ in 0..3 {
        running_frame(&mut app, &exit).expect("Running");
    }
    let after = sh_state(&app, set);
    assert_eq!(after.sampleable_clusters, 1);
    assert_eq!(after.counters.rereads, before.counters.rereads);
    assert_eq!(after.counters.installs, before.counters.installs);
    assert_eq!(after.counters.evictions, before.counters.evictions);
}

/// `case` loaded, settled and committed, its first Running frame still to
/// draw: the published set.
fn committed(test: &str, case: &CommitCase) -> Option<(App, TestExit, LevelSetId)> {
    let mut app = catalog_app(test, case)?;
    let exit = TestExit::default();
    load_catalog_level(&mut app, &exit);
    run_to_commit(&mut app, &exit, case.label);
    retire_all(&mut app);
    let set = active_set(&app).expect("a published set");
    Some((app, exit, set))
}

// A cluster whose chunk cannot decode never settles, so its level
// waits out the timeout and commits with the miss fallback.
#[test]
fn a_failed_read_holds_to_the_timeout_then_commits_with_misses() {
    let test = "a_failed_read_holds_to_the_timeout_then_commits_with_misses";
    let mut case = sh_case();
    let (dir, map) = write_one_cluster_prl_stored(StoredChunk::CorruptFrame);
    case.map = map;
    case._keep = Box::new(dir);
    let Some(mut app) = catalog_app(test, &case) else {
        return;
    };
    let exit = TestExit::default();
    let capture = LogCapture::start();
    let held_from = Instant::now();
    load_catalog_level(&mut app, &exit);
    run_to_hold(&mut app, &exit, "the hold");
    run_until(&mut app, &exit, "the refused chunk", |_| {
        capture
            .records()
            .iter()
            .any(|record| record.message.contains("decode"))
    });
    for _ in 0..5 {
        frame(&mut app, &exit);
        assert!(!app.settle_release_decided(), "it holds on");
    }
    let answer = held_answer(&app);
    assert!(!answer.settled());
    app.advance_settle(answer, held_from + SETTLE_TIMEOUT + APP_LOAD_TIMEOUT);
    assert!(app.settle_release_decided(), "the timeout ends it");
    assert_eq!(frame(&mut app, &exit), Some(LoadingFrame::Committed));
    running_frame(&mut app, &exit).expect("Running");
    let state = sh_state(&app, active_set(&app).unwrap());
    assert_eq!(state.counters.last_frame_drawn_not_resident, 1);
    assert_eq!(state.counters.miss_buckets.failed, 1, "by its cause");
    assert!(!exit.0.get(), "a failed read ends no session");
    retire_all(&mut app);
}

// The commit frame polls no world-less transport: what a poll could bring
// waits for the next redraw's drain, and the Running path polls for itself.
#[test]
fn only_a_frame_that_commits_nothing_polls_the_world_less_transport() {
    let test = "only_a_frame_that_commits_nothing_polls_the_world_less_transport";
    let case = sh_case();
    let Some(mut app) = catalog_app(test, &case) else {
        return;
    };
    let exit = TestExit::default();
    load_catalog_level(&mut app, &exit);
    run_to_undecided_hold(&mut app, &exit, "the hold");
    let polls = app.level_loads.test.transport_polls;
    frame(&mut app, &exit);
    assert_eq!(
        app.level_loads.test.transport_polls,
        polls + 1,
        "a held frame"
    );
    run_to_decision(&mut app, &exit, "the decision");
    let polls = app.level_loads.test.transport_polls;
    assert_eq!(frame(&mut app, &exit), Some(LoadingFrame::Committed));
    assert_eq!(
        app.level_loads.test.transport_polls, polls,
        "the commit frame"
    );
    retire_all(&mut app);
}

// A CLI boot load refuses runtime requests until its bundle is held. From
// there it is an ordinary load a request supersedes.
#[test]
fn a_held_boot_load_accepts_a_runtime_request() {
    let test = "a_held_boot_load_accepts_a_runtime_request";
    let case = sh_case();
    let Some(mut app) = catalog_app(test, &case) else {
        return;
    };
    let exit = TestExit::default();
    let capture = LogCapture::start();
    let map = catalog_path(&app);
    app.start_boot_destination(BootDestination::BootMap(map));
    run_to_undecided_hold(&mut app, &exit, "the boot load");
    app.enqueue_level_request(LevelRequest::Unload);
    frame(&mut app, &exit);
    capture.assert_not_logged(log::Level::Warn, BOOT_REFUSAL);
    assert_eq!(app.boot_state, BootState::Frontend);
    assert!(!app.level_load_in_flight() && app.level.is_none());
    retire_all(&mut app);
}
