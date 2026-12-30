//! A seam that cannot swap crosses behind a loading screen with the load it has:
//! what the crossing asks for, what of the load stands, and what the level left
//! hands on.
//! See: context/lib/entity_model.md §7e (Seamless crossing) · context/lib/boot_sequence.md §4

use std::time::{Duration, Instant};

use log::Level;
use postretro_foundation::SkyControlSet;
use postretro_level_format::seams::SeamMode;
use postretro_level_format::sky::{SkyControl, SkySection};
use postretro_level_loader::LoadPhase;
use postretro_telemetry::Kind;
use postretro_test_log_capture::LogCapture;

use super::lifecycle_load_tests::TestExit;
use super::lifecycle_test_fixtures::{lifecycle_events, telemetry_hub};
use super::seam_doorway_test_fixtures::*;
use super::seam_hold_tests::walled;
use super::seam_prefetch_test_fixtures::*;
use super::seam_test_fixtures::*;
use super::spawn_pose_handoff_fixtures::{Naming, Relay, standing_on};
use super::*;
use crate::LevelRequest;
use crate::seam_transition::PrefetchEnd;
use crate::startup::level_loads::{ActivePhase, SetBuild};
use crate::startup::settle_decision::SETTLE_TIMEOUT;

fn through(seam: &str, target: &str, held: Option<u64>) -> LevelRequest {
    LevelRequest::Seam {
        catalog_id: target.into(),
        seam: seam.into(),
        held,
    }
}

/// The generation of the load beside the running level.
fn beside(app: &App) -> u64 {
    let load = app.level_loads.active().filter(|load| load.is_beside());
    load.expect("a load beside the level").generation
}

/// The generation the load behind the loading screen has, and whether it holds
/// its bundle.
fn behind_the_loading_screen(app: &App) -> (u64, bool) {
    assert_eq!(app.boot_state, BootState::Loading);
    let load = app.level_loads.active().expect("a load");
    assert!(!load.is_beside());
    (load.generation, matches!(load.phase, ActivePhase::Ready(_)))
}

/// The host waits in the door from `from` until the seam gives up.
fn give_up(seam: &mut Doorway, from: Instant) {
    seam.stand_host(INSIDE);
    seam.evaluate(from);
    assert!(seam.app.seam_transition.wait_open());
    seam.evaluate_over(from, from + SETTLE_TIMEOUT);
}

/// Each `transition_fallback` told: its load, its reason and how many held it.
fn fallbacks(hub: &postretro_telemetry::Hub) -> Vec<(Option<u64>, String, usize)> {
    let events = lifecycle_events(hub).into_iter();
    let fallbacks = events.filter(|event| event.kind == Kind::TransitionFallback);
    fallbacks
        .map(|event| {
            let payload = &event.payload;
            assert_eq!(
                [&payload["seam"], &payload["from"], &payload["to"]],
                [DOOR, SOURCE, DESTINATION]
            );
            (
                payload["generation"].as_u64(),
                payload["reason"].as_str().expect("a reason").to_owned(),
                payload["holders"].as_array().expect("holders").len(),
            )
        })
        .collect()
}

#[test]
fn a_seam_that_gives_up_goes_on_with_the_load_it_has_and_no_other_begins() {
    let blocked = || {
        let mut seam = Doorway::with(|_| (), walled);
        seam.finish_frame();
        seam
    };
    for (ready, mut seam) in [(false, Doorway::loading(|_| ())), (true, blocked())] {
        let (hub, _scope) = telemetry_hub();
        let log = LogCapture::start();
        let generation = beside(&seam.app);
        let progress = std::sync::Arc::clone(&seam.app.level_loads.active().unwrap().progress);
        progress.phase(LoadPhase::ALL[0]).finish();
        let done = progress.fraction();
        assert!(done > 0.0);

        give_up(&mut seam, Instant::now());
        let requests: Vec<_> = seam.app.level_requests.iter().cloned().collect();
        assert_eq!(requests, [through(DOOR, DESTINATION, Some(generation))]);
        assert_eq!(
            fallbacks(&hub),
            [(Some(generation), "timeout".to_owned(), 1)]
        );
        seam.boundary();
        assert_eq!(behind_the_loading_screen(&seam.app), (generation, ready));
        assert!(seam.app.level.is_none(), "the level left is unloaded");
        assert_eq!(seam.app.seam_transition.prefetch(), None);
        let entry = &seam.app.level_load.as_ref().expect("its request").entry;
        assert_eq!(entry.catalog_id.as_deref(), Some(DESTINATION));

        // The bar starts from what the load had done.
        let shown = seam.app.loading_screen_progress().expect("a screen");
        assert_eq!(shown.fraction(), done);

        let ended = lifecycle_events(&hub).into_iter();
        let ended: Vec<_> = ended
            .filter(|event| event.kind == Kind::TransitionPrefetch)
            .map(|event| {
                (
                    event.payload["state"].clone(),
                    event.payload["reason"].clone(),
                )
            })
            .collect();
        assert_eq!(ended, [("converted".into(), "loading_screen".into())]);
        log.assert_logged_once(Level::Warn, "crosses behind a loading screen");

        if !ready {
            deliver(&mut seam.app, beyond_the_door(), Some(&[0]));
        }
        seam.app.commit_held_level_without_renderer();
        assert_eq!(seam.runs(), DESTINATION);
        assert_eq!(seam.app.boot_state, BootState::Running);
        assert!(seam.app.loading_screen_progress().is_none());
        // One load in all: the next is the one after it.
        assert!(
            seam.app
                .begin_level_load_beside(load_entry(THIRD), SetBuild::AtOnce)
        );
        assert_eq!(beside(&seam.app), generation + 1);
    }
}

#[test]
fn a_player_whose_arrival_stays_blocked_stands_at_a_start_after_the_loading_screen() {
    for (edit, inside) in [
        (
            (|_| ()) as fn(&mut postretro_level_loader::LevelWorld),
            true,
        ),
        (walled, false),
    ] {
        let mut seam = Doorway::with(|_| (), edit);
        seam.stand_host(INSIDE);
        let generation = beside(&seam.app);
        seam.app
            .enqueue_level_request(through(DOOR, DESTINATION, Some(generation)));
        seam.boundary();
        seam.app.commit_held_level_without_renderer();
        let expected = if inside {
            arrives_from(INSIDE)
        } else {
            standing_on(&spawn_points(2), 0)
        };
        let body = transform(&seam.app, local_pawn(&seam.app)).position;
        assert!(body.distance(expected) < 1e-3, "{body} for {expected}");
    }
}

#[test]
fn a_request_that_names_no_load_beside_the_level_loads_afresh() {
    type Asks = fn(u64) -> LevelRequest;
    let asks: [(&str, &str, Asks); 4] = [
        ("one that has ended", DESTINATION, |held| {
            through(DOOR, DESTINATION, Some(held + 7))
        }),
        ("none", DESTINATION, |_| through(DOOR, DESTINATION, None)),
        ("a script's", THIRD, |_| {
            LevelRequest::Load(LevelSource::Catalog(THIRD.into()))
        }),
        ("a classic seam's", THIRD, |_| through(HATCH, THIRD, None)),
    ];
    for (label, target, ask) in asks {
        let mut app = loading_past_the_door();
        let held = beside(&app);
        app.enqueue_level_request(ask(held));
        app.drain_level_requests();
        assert_eq!(
            behind_the_loading_screen(&app),
            (held + 1, false),
            "{label}"
        );
        let entry = &app.level_load.as_ref().unwrap().entry;
        assert_eq!(entry.catalog_id.as_deref(), Some(target), "{label}");
    }
}

// The load a request named may end between the two: no level is left waiting.
#[test]
fn a_fallback_whose_load_ends_before_the_boundary_loads_afresh() {
    let mut seam = Doorway::loading(|_| ());
    let generation = beside(&seam.app);
    give_up(&mut seam, Instant::now());
    assert!(seam.app.end_prefetch(PrefetchEnd::TierRestart));
    seam.app.drain_level_requests();
    assert_eq!(
        behind_the_loading_screen(&seam.app),
        (generation + 1, false)
    );
}

// The load ahead is another seam's, whose level this crossing does not want.
#[test]
fn a_seam_that_gives_up_asks_for_no_other_seams_load() {
    let mut seam = Doorway::loading(|_| ());
    let from = Instant::now();
    seam.stand_host(Vec3::new(60.0, 1.2, 0.0));
    seam.evaluate(from);
    let (waits, _) = seam.app.seam_transition.wait().expect("a wait");
    let (loads, _) = seam.app.seam_transition.prefetch().expect("a load");
    assert_eq!((waits, loads), (HATCH_SEAM, DOOR_SEAM));
    seam.evaluate_over(from, from + SETTLE_TIMEOUT);
    let requests: Vec<_> = seam.app.level_requests.iter().cloned().collect();
    assert_eq!(requests, [through(HATCH, THIRD, None)]);
}

#[test]
fn a_fallback_tells_once_why_it_came_to_one_and_what_it_goes_on_with() {
    type Ends = fn(&mut Doorway);
    let cases: [(&str, Ends); 3] = [
        ("load_failed", |seam| {
            assert!(seam.app.end_prefetch(PrefetchEnd::Failed("unreadable")));
        }),
        // Its dropped load warned; the crossing says nothing more, and tells.
        ("load_failed", |seam| {
            let mut world = beyond_the_door();
            world.seam_windows = None;
            deliver(&mut seam.app, world, None);
            seam.app.poll_beside_level_load(&TestExit::default());
        }),
        ("no_window", |seam| {
            assert!(seam.app.end_prefetch(PrefetchEnd::WindowEmpty));
            seam.app.level.as_mut().unwrap().seam_windows = None;
        }),
    ];
    for (reason, end) in cases {
        let mut seam = Doorway::loading(|_| ());
        let (hub, _scope) = telemetry_hub();
        end(&mut seam);
        seam.stand_host(INSIDE);
        seam.evaluate(Instant::now());
        let told = fallbacks(&hub);
        assert_eq!(told.len(), 1, "{reason}: {told:?}");
        assert_eq!((told[0].0, &*told[0].1), (None, reason));
    }
}

// The hold beside the level has run for as long as nobody went through.
#[test]
fn the_settle_starts_afresh_as_the_loading_screen_comes_up() {
    let mut seam = Doorway::shut();
    seam.finish_frame();
    let held = seam.app.level_loads.active_mut().unwrap();
    let ActivePhase::Ready(held) = &mut held.phase else {
        panic!("a held level");
    };
    assert!(held.settle_target.is_some());
    let long_ago = Instant::now() - Duration::from_secs(600);
    held.settle = crate::startup::settle_hold::SettleHold::new(long_ago);
    let generation = beside(&seam.app);
    seam.app
        .enqueue_level_request(through(DOOR, DESTINATION, Some(generation)));
    seam.app.drain_level_requests();
    let active = seam.app.level_loads.active().unwrap();
    let ActivePhase::Ready(held) = &active.phase else {
        panic!("a held level");
    };
    assert!(held.settle.started().elapsed() < SETTLE_TIMEOUT);
    assert_eq!(held.settle.release(), None);
    assert!(held.settle_target.is_none(), "it settles on its own pose");
}

const CLIENT: u64 = 7;

// Beside the level nothing was said of the next one. A client is told as the
// loading screen comes up, once, and the commit repeats nothing.
#[test]
fn a_host_names_the_level_to_its_clients_as_the_loading_screen_comes_up() {
    let mut relay = Relay::host_on(seam_app());
    relay.admit(&[CLIENT]);
    install(&mut relay.app, SOURCE, two_seam_world(THIRD));
    frame(&mut relay.app, DOOR_REGION);
    frame(&mut relay.app, DOOR_REGION);
    deliver(&mut relay.app, beyond_the_door(), Some(&[0]));
    relay.settle();
    let before = relay.naming(CLIENT).len();
    let generation = beside(&relay.app);
    relay
        .app
        .enqueue_level_request(through(DOOR, DESTINATION, Some(generation)));
    relay.app.drain_level_requests();
    relay.world_less = true;
    relay.settle();
    let named = relay.naming(CLIENT).split_off(before);
    assert!(
        matches!(named[..], [Naming::Relevel(life), Naming::Hint(ref hint)]
            if hint.level_life == Some(life)),
        "{named:?}"
    );
    assert_eq!(behind_the_loading_screen(&relay.app), (generation, true));
    relay.app.commit_held_level_without_renderer();
    relay.world_less = false;
    relay.settle();
    assert_eq!(relay.naming(CLIENT).split_off(before), named);
}

/// `world` under a sky that uses `power`, 1 at its start.
fn under_a_sky(world: &mut postretro_level_loader::LevelWorld) {
    world.sky = Some(SkySection {
        controls: vec![SkyControl {
            name: "power".into(),
            start: 1.0,
        }],
        skies: Vec::new(),
        images: Vec::new(),
        textures: Vec::new(),
    });
}

// Half of a four-second blackout ran before the seam gave up.
#[test]
fn a_blackout_goes_on_behind_the_loading_screen_of_a_seamless_seam_alone() {
    for (mode, held, expected) in [
        (SeamMode::Seamless, true, [0.5, 0.25]),
        (SeamMode::Seamless, false, [0.5, 0.25]),
        (SeamMode::Classic, false, [1.0, 1.0]),
    ] {
        let running = |world: &mut _| {
            under_a_sky(world);
            world.seams.seams[usize::from(DOOR_SEAM)].mode = mode;
        };
        let mut seam = match mode {
            SeamMode::Seamless => Doorway::with(running, under_a_sky),
            SeamMode::Classic => Doorway::loading(running),
        };
        let blackout = SkyControlSet {
            control: "power".into(),
            value: 0.0,
            period_ms: 4000.0,
        };
        let controls = &mut seam.app.presentation.sky_controls;
        controls.queue(blackout.into());
        controls.apply_pending(100.0);
        seam.app.presentation.script_time = 102.0;
        let named = held.then(|| beside(&seam.app));
        seam.app
            .enqueue_level_request(through(DOOR, DESTINATION, named));
        seam.app.drain_level_requests();
        assert!(seam.app.presentation.sky_controls.record().is_empty());
        if !held {
            let mut world = beyond_the_door();
            under_a_sky(&mut world);
            deliver(&mut seam.app, world, Some(&[0]));
        }
        seam.app.commit_held_level_without_renderer();
        assert_eq!(seam.app.presentation.script_time, 0.0);
        // A control no call has moved is not in the record, and stands at 1.
        let record = seam.app.presentation.sky_controls.record();
        let value = |time| {
            record
                .first()
                .map_or(1.0, |(_, moved)| moved.value_at(time))
        };
        for (time, expected) in [0.0, 1.0].into_iter().zip(expected) {
            let value = value(time);
            assert!((value - expected).abs() < 1e-3, "{mode:?}: {value}");
        }
        assert!(seam.app.seam_crossing.is_none(), "the next level took it");
    }
}
