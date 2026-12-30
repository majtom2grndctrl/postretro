//! What the live channel answers of a crossing: nothing going on, a load under
//! way, a wait and what holds it, and a swap whose level is not whole yet.
//! See: context/lib/networking.md §Not netcode: the live introspection channel ·
//! context/lib/entity_model.md §7e (Seamless crossing)

use std::sync::Arc;
use std::time::{Duration, Instant};

use postretro_telemetry::{Envelope, Kind};
use serde_json::{Value, json};

use super::lifecycle_swap_test_fixtures::{crowd_app, ended_swap, hold_beyond, pace};
use super::lifecycle_test_fixtures::level_world;
use super::seam_crossing_record_tests::{cross_there_and_back, recording_hub};
use super::seam_doorway_test_fixtures::*;
use super::seam_hold_tests::{opening, walled};
use super::seam_prefetch_test_fixtures::*;
use super::seam_test_fixtures::*;
use super::*;
use crate::observability::{HeldPhase, TransitionDump};
use crate::observe_live::socket_test_fixtures::{TEST_WAIT, ask, spawn_events_transport};

const FRAME: Duration = Duration::from_millis(16);
const DUMP: &str = r#"{"verb":"dump","spec":{"transition":true,"cap":0}}"#;

/// `app` read through the live channel, on `port`.
fn on_the_channel(app: &mut App, hub: &Arc<postretro_telemetry::Hub>) -> u16 {
    let (port, requests) = spawn_events_transport(Arc::clone(hub));
    app.observe_live = Some((requests, std::thread::spawn(|| ())));
    port
}

/// What a client on `port` is answered while `app`'s frames run.
fn answered(app: &App, port: u16, request: &'static str) -> Value {
    let client = std::thread::spawn(move || ask(port, request));
    let deadline = Instant::now() + 2 * TEST_WAIT;
    while !client.is_finished() {
        assert!(Instant::now() < deadline, "nobody answers");
        app.drain_observe_live_requests();
        std::thread::yield_now();
    }
    let reply = client.join().expect("a reply");
    assert_eq!(reply["status"], "ok", "{reply}");
    reply
}

fn now(app: &App) -> TransitionDump {
    app.transition_dump(Instant::now())
}

#[test]
fn a_dump_with_nothing_going_on_says_so_of_each_part_and_unasked_says_it_was_not_asked() {
    let hub = recording_hub();
    let mut running = two_seam_app();
    let mut at_the_menu = seam_app();
    for (app, map) in [(&mut running, SOURCE), (&mut at_the_menu, "")] {
        let port = on_the_channel(app, &hub);
        let dump = &answered(app, port, DUMP)["dump"];
        let none = json!({
            "availability": "available", "held": null, "wait": null, "swap": null,
        });
        assert_eq!((&dump["map"], &dump["transition"]), (&json!(map), &none));

        let unasked = answered(app, port, r#"{"verb":"dump"}"#);
        assert_eq!(
            unasked["dump"]["transition"],
            json!({"availability": "not-requested", "reason": "dump-transition-unset"})
        );
    }
}

#[test]
fn a_dump_names_the_load_ahead_and_how_far_it_is() {
    let mut seam = Doorway::loading(|_| ());
    let (_, generation) = seam.app.seam_transition.prefetch().unwrap();
    seam.app
        .seam_transition
        .dispatched_ago(Duration::from_secs(5));
    for phase in [HeldPhase::Queued, HeldPhase::Ready] {
        if phase == HeldPhase::Ready {
            seam.deliver(|_| ());
        }
        let dump = now(&seam.app);
        let held = dump.held.expect("a load ahead");
        assert_eq!(
            (&*held.seam, &*held.from, &*held.to, held.generation),
            (DOOR, SOURCE, DESTINATION, generation)
        );
        assert_eq!(held.phase, phase);
        assert!((5000.0..60_000.0).contains(&held.since_dispatch_ms));
        assert_eq!((dump.wait, dump.swap), (None, None));
    }
    seam.app.cancel_active_level_load();
    assert_eq!(now(&seam.app), TransitionDump::default());
}

#[test]
fn a_dump_names_every_holder_of_an_open_wait_as_its_event_does() {
    let hub = recording_hub();
    let _scope = postretro_telemetry::scoped::install(Arc::clone(&hub));
    let mut seam = Doorway::loading(|_| ());
    let port = on_the_channel(&mut seam.app, &hub);
    let opened = Instant::now();
    seam.stand_host(INSIDE);
    seam.evaluate(opened);
    let bare = |holder: &str| json!({"holder": holder, "viewer": null, "map": null});
    let wait = &answered(&seam.app, port, DUMP)["dump"]["transition"]["wait"];
    assert_eq!(wait["holders"], json!([bare("not_ready")]));

    seam.deliver(walled);
    seam.finish_frame();
    opening(&mut seam);
    seam.stand_host(INSIDE);
    seam.evaluate(opened + FRAME);
    let dump = answered(&seam.app, port, DUMP);
    let transition = &dump["dump"]["transition"];
    let wait = &transition["wait"];
    assert_eq!(
        [&wait["seam"], &wait["from"], &wait["to"]],
        [DOOR, SOURCE, DESTINATION]
    );
    let eye = json!({"holder": "eye", "viewer": "local", "map": SOURCE});
    assert_eq!(wait["holders"], json!([bare("blocked_arrival"), eye]));
    assert_eq!(transition["held"]["phase"], "ready");
    assert!(transition["swap"].is_null());
    let told = hub.lines().into_iter().rev();
    let mut told = told.map(|line| Envelope::parse_line(&line).unwrap());
    let last = told.find(|event| event.kind == Kind::TransitionWait);
    assert_eq!(last.unwrap().payload["holders"], wait["holders"]);

    // By the clock the dump is asked on, not the last evaluation's.
    let later = seam.app.transition_dump(opened + 90 * FRAME).wait.unwrap();
    assert_eq!(later.since_open_ms, 1440.0);
    // It outlives the load it waited for.
    seam.app.cancel_active_level_load();
    let dump = now(&seam.app);
    assert!(dump.held.is_none() && dump.wait.is_some());
}

/// `stages` in the order they began, one that ran on in several units once.
fn distinct(stages: &[&'static str]) -> Vec<&'static str> {
    let mut stages = stages.to_vec();
    stages.dedup();
    stages
}

#[test]
fn a_dump_in_mid_swap_tells_what_ran_and_what_is_still_to_run() {
    let hub = recording_hub();
    let mut app = crowd_app();
    let ms = Duration::from_millis;
    let ran = pace(&mut app, move |stage| match stage {
        "unload" => ms(2),
        "data_script" => ms(6),
        "level_load" => ms(5),
        _ => Duration::ZERO,
    });
    assert!(app.swap_through_seam(DOOR));
    let generation = app.swap_under_way().unwrap();
    let at_first = now(&app).swap.expect("a swap under way");
    assert_eq!(
        (at_first.stepper_frames, &at_first.slowest_stage),
        (0, &None)
    );

    // Each frame leaves what the frames after it run.
    let mut left = Vec::new();
    ran.borrow_mut().clear();
    let mut before = Vec::new();
    while let Some(swap) = now(&app).swap {
        left.push((ran.borrow().len(), swap));
        app.change_levels();
        before.push(app.swap_under_way());
    }
    assert_eq!(left.len(), 3);
    let all = ran.borrow();
    for (ran_by_then, swap) in &left {
        let to_come = distinct(&all[*ran_by_then..]);
        assert_eq!(swap.next_stage.as_deref(), to_come.first().copied());
        assert_eq!(swap.stages_left, to_come.len(), "{to_come:?}");
    }
    let (_, last) = left.last().unwrap();
    let ended = ended_swap(&app);
    assert_eq!((last.stepper_frames, ended.stepper_frames), (2, 3));

    // In play the way back loads beside the stepper: a dump tells both apart.
    let mut app = crowd_app();
    let _ran = pace(&mut app, move |stage| match stage {
        "unload" => ms(2),
        "data_script" => ms(6),
        _ => Duration::ZERO,
    });
    assert!(app.swap_through_seam(DOOR));
    app.change_levels();
    let next = hold_beyond(&mut app, level_world("next", 1), &[0]);
    let port = on_the_channel(&mut app, &hub);
    let dump = answered(&app, port, DUMP);
    let transition = &dump["dump"]["transition"];
    assert_eq!(dump["dump"]["map"], DESTINATION);
    let swap = &transition["swap"];
    assert_ne!(swap["generation"], next);
    assert_eq!(swap["generation"], generation);
    assert_eq!(
        [&swap["seam"], &swap["from"], &swap["to"]],
        [DOOR, SOURCE, DESTINATION]
    );
    assert_eq!(swap["swap_frame_ms"], 2.0);
    assert_eq!(swap["stepper_frames"], 1);
    assert_eq!(swap["slowest_frame_ms"], 6.0);
    assert_eq!(
        swap["slowest_stage"],
        json!({"name": "data_script", "ms": 6.0})
    );
    assert_eq!(swap["late_spawns"], 0);
    assert_eq!(swap["incomplete_entries"], 0);
    while app.swap_under_way().is_some() {
        app.change_levels();
    }
    assert!(now(&app).swap.is_none());
}

// The crossings are long out of the buffer when it connects.
#[test]
fn a_client_that_connects_late_reads_how_the_last_crossings_went() {
    let hub = recording_hub();
    let _scope = postretro_telemetry::scoped::install(Arc::clone(&hub));
    let mut seam = cross_there_and_back();
    for window in 0..20 {
        postretro_telemetry::emit_with(Kind::CpuTimingWindow, || json!({ "window": window }));
    }
    let port = on_the_channel(&mut seam.app, &hub);
    let reply = answered(
        &seam.app,
        port,
        r#"{"verb":"events","since":0,"max":100,"kinds":["transition_prefetch",
            "transition_wait","transition_fallback","transition_swap"]}"#,
    );
    let mut read: Vec<(Kind, Value)> = Vec::new();
    for event in reply["events"].as_array().unwrap() {
        let kind = Kind::parse(event["kind"].as_str().unwrap()).unwrap();
        read.push((kind, event["payload"].clone()));
    }
    let last_told = |kind: Kind| {
        let told = hub.lines().into_iter().rev();
        let mut told = told.map(|line| Envelope::parse_line(&line).unwrap());
        (kind, told.find(|event| event.kind == kind).unwrap().payload)
    };
    let expected = [
        Kind::TransitionSwap,
        Kind::TransitionWait,
        Kind::TransitionFallback,
        Kind::TransitionPrefetch,
    ];
    assert_eq!(read, expected.map(last_told));
}
