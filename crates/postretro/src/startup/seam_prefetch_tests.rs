//! Loading ahead of a seam: which frame starts a load, what stops one, and that
//! no end of a load leaves its seam believing it still runs.
//! See: context/lib/entity_model.md §7e

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use log::Level;
use postretro_telemetry::Kind;
use postretro_test_log_capture::LogCapture;

use super::lifecycle_beside::BesideLoadStep;
use super::lifecycle_load_tests::TestExit;
use super::lifecycle_swap_test_fixtures::{pace, step_to_the_end};
use super::lifecycle_test_fixtures::{
    connect_test_app_as_client, lifecycle_events, payload_generation, telemetry_hub,
};
use super::seam_prefetch_test_fixtures::*;
use super::seam_test_fixtures::*;
use super::session_membership::LeaveCause;
use super::*;
use crate::LevelRequest;
use crate::seam_transition::PrefetchEnd;
use crate::startup::level_loads::{LoadOrder, SetBuild};
use crate::startup::movement_names_gate_tests::relative_slashed;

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

/// Every `transition_prefetch` told, as its state and reason.
fn told(hub: &postretro_telemetry::Hub) -> Vec<(String, Option<String>)> {
    let word = |value: &serde_json::Value| value.as_str().map(str::to_owned);
    let events = prefetch_events(hub).into_iter();
    let told = events.map(|event| {
        let state = word(&event.payload["state"]).expect("a state");
        (state, word(&event.payload["reason"]))
    });
    told.collect()
}

fn prefetch_events(hub: &postretro_telemetry::Hub) -> Vec<postretro_telemetry::Envelope> {
    let events = lifecycle_events(hub).into_iter();
    events
        .filter(|event| event.kind == Kind::TransitionPrefetch)
        .collect()
}

fn ended(state: &str, reason: &str) -> Vec<(String, Option<String>)> {
    vec![(state.to_owned(), Some(reason.to_owned()))]
}

#[test]
fn only_an_end_that_would_recur_is_remembered_as_a_failure() {
    use PrefetchEnd::*;
    let ends = [
        (WindowEmpty, false, "released", "window_empty"),
        (NoEntryWindow, true, "failed", "no_entry_window"),
        (Superseded, false, "released", "superseded"),
        (NeedGrowth, false, "released", "need_growth"),
        (TierRestart, false, "restarted", "shadow_tier"),
        (Failed("unreadable"), true, "failed", "unreadable"),
        (LevelRequest, false, "released", "level_request"),
        (Suspend, false, "released", "suspend"),
        (SessionEnd, false, "released", "session_end"),
        (LevelGone, false, "released", "level_gone"),
    ];
    for (why, fails, state, reason) in ends {
        let mut app = loading_past_the_door();
        let (seam, generation) = app.seam_transition.prefetch().unwrap();
        app.seam_transition.stand_wait_at(seam);
        app.seam_transition.stand_swap(seam, generation);
        let (hub, _scope) = telemetry_hub();
        assert!(app.end_prefetch(why), "{why:?}");
        assert_eq!(told(&hub), ended(state, reason), "{why:?}");
        assert!(!app.level_loads.beside_active(), "{why:?} cancels");
        assert_eq!(target_and_load(&app), (None, None), "{why:?}");
        assert_eq!(app.seam_transition.prefetch(), None, "{why:?}");
        // The level or its players go: nobody waits, and nothing is left to swap.
        let leaves = matches!(why, LevelRequest | Suspend | SessionEnd);
        assert_eq!(app.seam_transition.wait_open(), !leaves, "{why:?}");
        assert_eq!(app.seam_transition.swap_queued(), !leaves, "{why:?}");
        app.seam_transition.clear_crossing();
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
    fn request(app: &mut App, request: crate::LevelRequest) {
        app.enqueue_level_request(request);
        app.drain_level_requests();
    }
    let gone = Some(("released", "level_gone"));
    let asked = Some(("released", "level_request"));
    let converted = Some(("converted", "loading_screen"));
    let go_on: End = |app| app.convert_held_prefetch(DOOR);
    /// How it ended, whether it was held by then, and what was told of it.
    type Case<'a> = (&'a str, bool, Option<(&'a str, &'a str)>, End);
    let ends: &[Case<'_>] = &[
        ("cancelled", false, gone, |app| {
            app.cancel_active_level_load();
        }),
        ("cancelled beside", false, gone, |app| {
            app.cancel_beside_level_load();
        }),
        ("failed", false, Some(("failed", "unreadable")), |app| {
            app.finish_level_failure("unreadable".into(), &TestExit::default());
        }),
        (
            "suspended",
            false,
            Some(("released", "suspend")),
            App::suspend_platform,
        ),
        ("left", false, Some(("released", "session_end")), |app| {
            connect_test_app_as_client(app);
            assert!(app.leave_session(LeaveCause::Own));
        }),
        ("no level runs", false, gone, |app| {
            app.boot_state = BootState::Frontend;
            app.poll_beside_level_load(&TestExit::default());
        }),
        ("another beside", false, gone, |app| {
            let load = load_entry(THIRD);
            assert!(app.begin_level_load_beside(load, SetBuild::AtOnce));
        }),
        ("another through a seam", false, gone, |app| {
            let hatch = SetBuild::ThroughSeam(Arc::from(HATCH));
            assert!(app.begin_level_load_beside(load_entry(THIRD), hatch));
        }),
        ("a level request", false, asked, |app| {
            request(app, LevelRequest::Load(LevelSource::Catalog(THIRD.into())));
        }),
        ("an unload", false, asked, |app| {
            request(app, LevelRequest::Unload);
        }),
        ("held and cancelled", true, gone, |app| {
            app.cancel_active_level_load();
        }),
        // The swap tells its own.
        (
            "committed",
            true,
            None,
            App::commit_held_level_without_renderer,
        ),
        ("swapped to", true, None, |app| {
            assert!(app.swap_through_seam(DOOR));
        }),
        ("converted", false, converted, go_on),
        ("held and converted", true, converted, go_on),
    ];
    for &(label, held, tells, end) in ends {
        let mut app = loading_past_the_door();
        let (_, generation) = app.seam_transition.prefetch().unwrap();
        if held {
            deliver(&mut app, beyond_the_door(), Some(&[0]));
        }
        let (hub, _scope) = telemetry_hub();
        end(&mut app);
        assert_eq!(app.seam_transition.prefetch(), None, "{label}");
        assert!(!app.level_loads.runs_beside(generation), "{label}");
        let tells = tells.map_or(Vec::new(), |(state, reason)| ended(state, reason));
        assert_eq!(told(&hub), tells, "{label}");
    }
}

#[test]
fn a_load_ahead_tells_its_start_ready_and_end_once_each_and_names_both_levels() {
    let (hub, _scope) = telemetry_hub();
    let capture = LogCapture::start();
    let mut app = loading_past_the_door();
    let (_, generation) = app.seam_transition.prefetch().unwrap();
    deliver(&mut app, beyond_the_door(), Some(&[0]));
    for _ in 0..3 {
        frame(&mut app, DOOR_REGION);
    }
    frame(&mut app, HATCH_REGION);
    frame(&mut app, HATCH_REGION);
    let (_, next) = app.seam_transition.prefetch().unwrap();
    let events = prefetch_events(&hub);
    let read = |event: &postretro_telemetry::Envelope| {
        let text = |key: &str| event.payload[key].as_str().map(str::to_owned);
        (
            text("seam").unwrap(),
            text("from").unwrap(),
            text("to").unwrap(),
            payload_generation(event).unwrap(),
            text("state").unwrap(),
            text("reason"),
        )
    };
    let read: Vec<_> = events.iter().map(read).collect();
    let row = |(seam, to, of): (&str, &str, u64), state: &str, reason: Option<&str>| {
        let reason = reason.map(str::to_owned);
        (
            seam.into(),
            SOURCE.into(),
            to.into(),
            of,
            state.into(),
            reason,
        )
    };
    let (door, hatch) = ((DOOR, DESTINATION, generation), (HATCH, THIRD, next));
    assert_eq!(
        read,
        [
            row(door, "started", None),
            row(door, "ready", None),
            row(door, "released", Some("superseded")),
            row(hatch, "started", None),
        ]
    );
    let since: Vec<f64> = events
        .iter()
        .map(|event| event.payload["since_dispatch_ms"].as_f64().unwrap())
        .collect();
    assert_eq!((since[0], since[3]), (0.0, 0.0));
    assert!(0.0 < since[1] && since[1] <= since[2], "{since:?}");
    for said in ["started at 0.0ms", "ready at ", "released at "] {
        let line = format!(
            "[Loader] load {generation} ahead of seam `{DOOR}`, `{SOURCE}` to `{DESTINATION}`, {said}"
        );
        capture.assert_logged_once(Level::Info, &line);
    }
}

#[test]
fn a_shadow_tier_change_loads_the_seam_again_at_the_new_tier_each_time() {
    use crate::options::ShadowQuality::{High, Low, Medium};
    let mut app = loading_past_the_door();
    let set_tier = |app: &mut App, tier| {
        let session = app.session.as_mut().unwrap();
        session.player_options.shadow_quality = tier;
    };
    let mut last = app.seam_transition.prefetch().unwrap();
    // Not dispatched, it has read no tier: it will read the new one.
    set_tier(&mut app, Low);
    frame(&mut app, DOOR_REGION);
    assert_eq!(app.seam_transition.prefetch(), Some(last));

    app.seam_transition.stand_wait_at(DOOR_SEAM);
    let waits = app.seam_transition.wait();
    for (built, wanted) in [(High, Low), (Low, Medium), (Medium, High)] {
        deliver_at(&mut app, built);
        set_tier(&mut app, built);
        frame(&mut app, DOOR_REGION);
        assert_eq!(app.seam_transition.prefetch(), Some(last), "its own tier");
        let (hub, _scope) = telemetry_hub();
        set_tier(&mut app, wanted);
        frame(&mut app, DOOR_REGION);
        let next = app.seam_transition.prefetch().expect("it loads again");
        assert!(next.0 == DOOR_SEAM && next.1 > last.1, "{next:?}");
        assert!(app.level_loads.held_bundle().is_none());
        let restarted = ("restarted".to_owned(), Some("shadow_tier".to_owned()));
        assert_eq!(told(&hub), [restarted, ("started".to_owned(), None)]);
        assert_eq!(
            app.seam_transition.wait(),
            waits,
            "it waits on, its clock too"
        );
        last = next;
    }
    assert_eq!(app.seam_transition.failed(), [0; 0]);

    // Toward another seam it is no restart, but the other's load.
    deliver_at(&mut app, Low);
    app.seam_transition.clear_crossing();
    set_tier(&mut app, Low);
    frame(&mut app, HATCH_REGION);
    set_tier(&mut app, High);
    let (hub, _scope) = telemetry_hub();
    frame(&mut app, HATCH_REGION);
    assert_eq!(told(&hub)[0], ended("released", "superseded")[0]);
}

/// [`deliver`] the level past the door, built at shadow tier `built`.
fn deliver_at(app: &mut App, built: crate::options::ShadowQuality) {
    deliver(app, beyond_the_door(), Some(&[0]));
    let held = app.level_loads.held_bundle_mut().expect("just delivered");
    held.tiers.shadow_quality = built;
}

#[test]
fn a_need_warns_once_for_a_seam_until_no_eye_is_in_its_window() {
    let mut app = loading_past_the_door();
    let give_way = |app: &mut App| {
        let warns = app.seam_transition.gives_way_to_a_need();
        assert!(app.end_prefetch(PrefetchEnd::NeedGrowth));
        warns
    };
    let load_again = |app: &mut App, cell| {
        frame(app, cell);
        frame(app, DOOR_REGION);
        frame(app, DOOR_REGION);
        assert!(app.seam_transition.prefetch().is_some());
    };
    assert!(give_way(&mut app));
    // From the region, and across its window with a player still there.
    for cell in [DOOR_REGION, BETWEEN] {
        load_again(&mut app, cell);
        assert_eq!(app.seam_transition.need_released(), Some(DOOR_SEAM));
        assert!(!give_way(&mut app), "{cell}");
    }
    // The window empty, the next need is news, loaded for by then or not.
    frame(&mut app, CLEAR);
    assert_eq!(app.seam_transition.need_released(), None);
    load_again(&mut app, CLEAR);
    assert!(give_way(&mut app));
    load_again(&mut app, DOOR_REGION);
    app.end_prefetch(PrefetchEnd::WindowEmpty);
    assert_eq!(app.seam_transition.need_released(), None);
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

    app.change_levels();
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

/// Every production source of the crate, by its path under `src`, its parts
/// joined by `/` on every host.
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
        let name = relative_slashed(&root, &path);
        (name, std::fs::read_to_string(&path).unwrap())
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
    // A conversion alone keeps the load it takes from beside the level.
    let converts = "startup/lifecycle_convert.rs";
    assert_eq!(saying(&sources, ".convert_to_loading_screen()"), [converts]);
    let told: Vec<&str> = saying(&sources, ".end_load(")
        .into_iter()
        .filter(|name| *name != "seam_transition/dispatch.rs")
        .collect();
    assert_eq!(told, [ends[0], converts, ends[1]]);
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

#[test]
fn an_eye_at_another_seam_takes_no_load_from_a_wait_or_a_queued_swap() {
    for (held_by, expected) in [
        ("a wait", DOOR_SEAM),
        ("a swap", DOOR_SEAM),
        ("nothing", HATCH_SEAM),
    ] {
        let mut app = loading_past_the_door();
        let (seam, generation) = app.seam_transition.prefetch().unwrap();
        match held_by {
            "a wait" => app.seam_transition.stand_wait_at(seam),
            "a swap" => app.seam_transition.stand_swap(seam, generation),
            _ => {}
        }
        app.step_seams(HATCH_REGION);
        assert_eq!(app.seam_transition.target(), Some(expected), "{held_by}");
    }
}
