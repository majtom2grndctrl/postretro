//! Loading ahead of a seam: which frame starts a load, what stops one, and that
//! no end of a load leaves its seam believing it still runs.
//! See: context/lib/entity_model.md §7e

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use log::Level;
use postretro_test_log_capture::LogCapture;

use super::lifecycle_beside::BesideLoadStep;
use super::lifecycle_load_tests::TestExit;
use super::lifecycle_swap_test_fixtures::{pace, redraw, step_to_the_end};
use super::lifecycle_test_fixtures::connect_test_app_as_client;
use super::seam_prefetch_test_fixtures::*;
use super::seam_test_fixtures::*;
use super::*;
use crate::LevelRequest;
use crate::seam_transition::PrefetchEnd;
use crate::startup::level_loads::{LoadOrder, SetBuild};

/// The generation, catalog id and seam of the load beside the level.
fn beside(app: &App) -> Option<(u64, String, String)> {
    let active = app.level_loads.active()?;
    let LoadOrder::Beside(load) = &active.order else {
        return None;
    };
    let SetBuild::ThroughSeam(seam) = &active.set_build else {
        return None;
    };
    let id = load.entry.catalog_id.clone().expect("a catalog level");
    Some((active.generation, id, seam.to_string()))
}

fn target_and_load(app: &App) -> (Option<u16>, Option<String>) {
    (
        app.seam_transition.target(),
        beside(app).map(|(_, id, _)| id),
    )
}

#[test]
fn an_eye_entering_a_region_starts_its_load_at_the_next_boundary_and_only_once() {
    let mut app = two_seam_app();
    frame(&mut app, CLEAR);
    assert_eq!(target_and_load(&app), (None, None));

    frame(&mut app, DOOR_REGION);
    assert_eq!(target_and_load(&app), (Some(DOOR_SEAM), None), "picked");
    frame(&mut app, DOOR_REGION);
    let (generation, id, seam) = beside(&app).expect("the boundary started it");
    assert_eq!((&*id, &*seam), (DESTINATION, DOOR));
    let prefetch = Some((DOOR_SEAM, generation));
    assert_eq!(app.seam_transition.prefetch(), prefetch);

    // In a wall, past its region, and in the hatch's window: it stays.
    for cell in [DOOR_REGION, u32::MAX, BETWEEN, BETWEEN] {
        frame(&mut app, cell);
        assert_eq!(app.seam_transition.prefetch(), prefetch, "{cell}");
    }
    assert!(app.has_installed_level(), "the level runs on");
}

#[test]
fn another_seams_region_takes_the_load_over_once_the_first_is_left() {
    let mut app = loading_past_the_door();
    let seat = seat_guest(&mut app, OUT_OF_BOTH, 0.0);
    assert_ne!(seat.0, 0);
    frame(&mut app, HATCH_REGION);
    frame(&mut app, HATCH_REGION);
    let (_, id, seam) = beside(&app).expect("one load");
    assert_eq!((&*id, &*seam), (THIRD, HATCH));
    let (seam, _) = app.seam_transition.prefetch().expect("a prefetch");
    assert_eq!(seam, HATCH_SEAM);
    assert_eq!(app.seam_transition.failed(), [0; 0], "it did not fail");
}

/// Where the fixture's guest stands: its eye is in the first cell, in the
/// door's window and no region.
const OUT_OF_BOTH: Vec3 = Vec3::new(-10.0, 1.2, -10.0);

#[test]
fn a_client_and_a_backdrop_target_nothing() {
    let mut client = two_seam_app();
    connect_test_app_as_client(&mut client);
    let mut backdrop = two_seam_app();
    let seams = &backdrop.level.as_ref().unwrap().seams;
    backdrop.seam_stage = postretro_sim::seam_stage::SeamStage::install(seams, true);
    for (label, mut app) in [("client", client), ("backdrop", backdrop)] {
        for _ in 0..3 {
            frame(&mut app, DOOR_REGION);
        }
        assert_eq!(target_and_load(&app), (None, None), "{label}");
    }
}

#[test]
fn a_level_change_drained_first_leaves_nothing_to_load_ahead() {
    let mut app = two_seam_app();
    frame(&mut app, DOOR_REGION);
    assert_eq!(app.seam_transition.target(), Some(DOOR_SEAM));
    let third = LevelSource::Catalog(THIRD.into());
    app.enqueue_level_request(LevelRequest::Load(third));
    app.drain_level_requests();
    app.dispatch_prefetch_target();
    let active = app.level_loads.active().expect("the change proceeds");
    assert!(!active.is_beside());
    assert_eq!(target_and_load(&app), (None, None));
}

#[test]
fn a_seam_whose_load_failed_waits_for_a_level_change_to_load_again() {
    let mut app = loading_past_the_door();
    app.finish_level_failure("it is unreadable".into(), &TestExit::default());
    assert_eq!(app.seam_transition.failed(), [DOOR_SEAM]);
    for _ in 0..5 {
        frame(&mut app, DOOR_REGION);
    }
    assert_eq!(target_and_load(&app), (None, None), "no retry");

    // Its failure is its own: the other seam loads.
    frame(&mut app, HATCH_REGION);
    frame(&mut app, HATCH_REGION);
    assert_eq!(beside(&app).expect("a load").1, THIRD);

    let third = LevelSource::Catalog(SOURCE.into());
    app.enqueue_level_request(LevelRequest::Load(third));
    drain_and_install(&mut app, two_seam_world(THIRD));
    frame(&mut app, DOOR_REGION);
    frame(&mut app, DOOR_REGION);
    assert_eq!(beside(&app).expect("a load").1, DESTINATION);
}

#[test]
fn a_seam_to_an_unknown_level_warns_once_and_keeps_the_load_there_is() {
    let mut app = seam_app();
    install(&mut app, SOURCE, two_seam_world("nowhere"));
    frame(&mut app, DOOR_REGION);
    frame(&mut app, DOOR_REGION);
    let loading = beside(&app).expect("the door's load");
    let capture = LogCapture::start();
    for _ in 0..5 {
        frame(&mut app, HATCH_REGION);
    }
    capture.assert_logged_once(Level::Warn, "`nowhere` is not registered");
    assert_eq!(app.seam_transition.failed(), [HATCH_SEAM]);
    assert_eq!(beside(&app), Some(loading));
}

#[test]
fn a_bundle_without_a_window_at_its_seam_is_dropped_with_one_warning() {
    let mut app = loading_past_the_door();
    let mut world = beyond_the_door();
    world.seam_windows = None;
    deliver(&mut app, world, None);
    let capture = LogCapture::start();
    assert_eq!(frame(&mut app, DOOR_REGION), BesideLoadStep::Ended);
    for _ in 0..5 {
        frame(&mut app, DOOR_REGION);
    }
    capture.assert_logged_once(Level::Warn, "has no window at seam `door`");
    assert_eq!(app.seam_transition.failed(), [DOOR_SEAM]);
    assert_eq!(target_and_load(&app), (None, None));
}

#[test]
fn only_an_end_that_would_recur_is_remembered_as_a_failure() {
    use PrefetchEnd::*;
    let ends = [
        (WindowEmpty, false),
        (NoEntryWindow, true),
        (Superseded, false),
        (NeedGrowth, false),
        (Failed, true),
        (LevelGone, false),
        (Swapped, false),
    ];
    for (why, fails) in ends {
        let mut app = loading_past_the_door();
        assert!(app.end_prefetch(why), "{why:?}");
        assert!(!app.level_loads.beside_active(), "{why:?} cancels");
        assert_eq!(target_and_load(&app), (None, None), "{why:?}");
        assert_eq!(app.seam_transition.prefetch(), None, "{why:?}");
        let failed: &[u16] = if fails { &[DOOR_SEAM] } else { &[] };
        assert_eq!(app.seam_transition.failed(), failed, "{why:?}");
        frame(&mut app, DOOR_REGION);
        frame(&mut app, DOOR_REGION);
        assert_eq!(app.level_loads.beside_active(), !fails, "{why:?}");
    }
}

/// Ends a load some way a caller does.
type End = fn(&mut App);

#[test]
fn whatever_ends_a_load_beside_the_level_leaves_no_prefetch_naming_it() {
    let request = |app: &mut App, request| {
        app.enqueue_level_request(request);
        app.drain_level_requests();
    };
    let ends: &[(&str, bool, End)] = &[
        ("cancelled", false, |app| {
            app.cancel_active_level_load();
        }),
        ("cancelled beside", false, |app| {
            app.cancel_beside_level_load();
        }),
        ("failed", false, |app| {
            app.finish_level_failure("unreadable".into(), &TestExit::default());
        }),
        ("suspended", false, App::cancel_level_load_for_suspend),
        ("no level runs", false, |app| {
            app.boot_state = BootState::Frontend;
            app.poll_beside_level_load(&TestExit::default());
        }),
        ("another beside", false, |app| {
            let load = load_entry(THIRD);
            assert!(app.begin_level_load_beside(load, SetBuild::AtOnce));
        }),
        ("another through a seam", false, |app| {
            let hatch = SetBuild::ThroughSeam(Arc::from(HATCH));
            assert!(app.begin_level_load_beside(load_entry(THIRD), hatch));
        }),
        ("held and cancelled", true, |app| {
            app.cancel_active_level_load();
        }),
        ("committed", true, App::commit_held_level_without_renderer),
        ("swapped to", true, |app| {
            assert!(app.swap_through_seam(DOOR));
        }),
    ];
    let requests = [
        (
            "a level request",
            LevelRequest::Load(LevelSource::Catalog(THIRD.into())),
        ),
        ("an unload", LevelRequest::Unload),
    ];
    let check = |label: &str, app: &App, generation: u64| {
        assert_eq!(app.seam_transition.prefetch(), None, "{label}");
        let active = app.level_loads.active().map(|active| active.generation);
        assert_ne!(active, Some(generation), "{label}: the load ended");
    };
    for &(label, held, end) in ends {
        let mut app = loading_past_the_door();
        let (_, generation) = app.seam_transition.prefetch().unwrap();
        if held {
            deliver(&mut app, beyond_the_door(), Some(&[0]));
        }
        end(&mut app);
        check(label, &app, generation);
    }
    for (label, level_request) in requests {
        let mut app = loading_past_the_door();
        let (_, generation) = app.seam_transition.prefetch().unwrap();
        request(&mut app, level_request);
        check(label, &app, generation);
    }
}

// The level entered stands its player in its own seam's region, so the way back
// loads while the swap's stepper still builds that level.
#[test]
fn the_way_back_starts_loading_while_the_stepper_still_runs() {
    let mut app = loading_past_the_door();
    deliver(&mut app, beyond_the_door(), Some(&[0]));
    let ran = pace(&mut app, |_| Duration::from_millis(2));
    assert!(app.swap_through_seam(DOOR));
    assert!(app.swap_under_way().is_some(), "work is left to step");
    app.step_seams(0);
    assert_eq!(app.seam_transition.target(), Some(0), "its own seam");

    redraw(&mut app);
    app.dispatch_prefetch_target();
    let back = beside(&app).expect("the level left loads again");
    assert_eq!((&*back.1, &*back.2), (SOURCE, DOOR));
    assert!(app.swap_under_way().is_some(), "beside the stepper");
    step_to_the_end(&mut app, &ran);
    assert_eq!(
        app.level_loads.test.ended_swap.as_ref().unwrap().stopped_by,
        None
    );
    assert_eq!(beside(&app), Some(back), "and outlives it");
}

/// Every production source of the crate, by its path under `src`.
fn sources() -> Vec<(String, String)> {
    fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, found);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                found.push(path);
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = Vec::new();
    walk(&root, &mut found);
    let named = found.into_iter().map(|path| {
        let name = path.strip_prefix(&root).unwrap().to_string_lossy();
        (name.into_owned(), std::fs::read_to_string(&path).unwrap())
    });
    let is_test = |name: &str| {
        ["test", "fixture", "measurement"]
            .iter()
            .any(|word| name.contains(word))
    };
    let mut sources: Vec<_> = named.filter(|(name, _)| !is_test(name)).collect();
    sources.sort();
    sources
}

/// The files that say `needle`, each once.
fn saying<'a>(sources: &'a [(String, String)], needle: &str) -> Vec<&'a str> {
    let saying = sources.iter().filter(|(_, source)| source.contains(needle));
    saying.map(|(name, _)| name.as_str()).collect()
}

#[test]
fn a_load_ends_and_a_pose_is_mapped_only_where_the_transition_hears_of_it() {
    let sources = sources();
    // Both tell the transition; a third place would have to as well.
    let ends = ["startup/lifecycle_commit.rs", "startup/lifecycle_load.rs"];
    assert_eq!(saying(&sources, ".take_active()"), ends);
    let told: Vec<&str> = saying(&sources, ".end_load(")
        .into_iter()
        .filter(|name| *name != "seam_transition/dispatch.rs")
        .collect();
    assert_eq!(told, ends);
    // An install's own arrivals, the loading screen's settle, and the one map
    // ahead of a swap.
    let maps = [
        "seam_crossing.rs",
        "seam_transition/arrivals.rs",
        "startup/bundle_pose.rs",
    ];
    assert_eq!(saying(&sources, "SeamSpawnArrival::resolve("), maps);
    // What orders two levels' changes hears of the swap and of nothing else.
    let weighs = saying(&sources, "weigh_residency_changes(");
    assert_eq!(weighs, ["seam_pools/step.rs"]);
    assert_eq!(
        saying(&sources, "weigh_residency_changes(swap_queued)"),
        weighs
    );
    // The load's phase has one owner.
    let phase = saying(&sources, "ActivePhase");
    assert!(
        !phase
            .iter()
            .any(|name| name.starts_with("seam_transition/"))
    );
}
