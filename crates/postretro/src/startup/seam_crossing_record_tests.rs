//! Two crossings as the engine tells them, written to the file the telemetry
//! reducer's tests read: what an event names or drops shows there or here, not
//! first in someone's run.
//! See: context/lib/testing_guide.md §3 (Telemetry assertions) · tools/telemetry_reduce.py

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use postretro_telemetry::{ExitReason, Hub, HubConfig, Kind, RingCaps, Source};
use serde_json::{Value, json};

use super::lifecycle_swap_test_fixtures::{pace, step_to_the_end};
use super::seam_doorway_test_fixtures::*;
use super::seam_hold_tests::{opening, shut_again};
use super::seam_prefetch_test_fixtures::*;
use super::seam_test_fixtures::*;
use super::*;
use crate::seam_transition::PrefetchEnd;
use crate::startup::settle_decision::SETTLE_TIMEOUT;

/// Set to `1` to write the fixture from this run instead of comparing.
const BLESS_ENV: &str = "POSTRETRO_BLESS_FIXTURES";
/// From the workspace root.
const FIXTURE: &str = "crates/telemetry/tests/fixtures/seam_crossings.jsonl";

const SECOND: Duration = Duration::from_secs(1);

/// A hub whose ring keeps a few events beside the pinned ones, and every line.
pub(super) fn recording_hub() -> Arc<Hub> {
    Arc::new(Hub::start(HubConfig {
        memory: true,
        ring: Some(RingCaps {
            event_count: 4,
            ..RingCaps::DEFAULT
        }),
        ..HubConfig::new(Source::Engine, "test")
    }))
}

/// The door from both sides. The eye turns away from the first load and the
/// player's shadow tier ends the second. The third waits at the door, for the
/// level and then for a door to shut, and swaps. The way back never gets ready,
/// and goes on behind a loading screen.
pub(super) fn cross_there_and_back() -> Doorway {
    let load_again = |seam: &mut Doorway, why| {
        assert!(seam.app.end_prefetch(why));
        seam.finish_frame();
        seam.boundary();
    };
    let mut seam = Doorway::loading(|_| ());
    load_again(&mut seam, PrefetchEnd::WindowEmpty);
    load_again(&mut seam, PrefetchEnd::TierRestart);

    let came = Instant::now();
    seam.stand_host(INSIDE);
    seam.evaluate(came);
    seam.deliver(|_| ());
    seam.app.seam_transition.dispatched_ago(3 * SECOND);
    opening(&mut seam);
    seam.stand_host(INSIDE);
    seam.boundary();
    seam.finish_frame();
    seam.evaluate(came + SECOND);
    shut_again(&mut seam);
    seam.evaluate(came + 4 * SECOND);
    assert!(seam.app.seam_transition.swap_queued());
    let ran = pace(&mut seam.app, |stage| match stage {
        "unload" => Duration::from_millis(2),
        "level_world" => Duration::from_millis(1),
        "data_script" => Duration::from_millis(5),
        "level_load" => Duration::from_millis(3),
        _ => Duration::ZERO,
    });
    seam.app.seam_transition.dispatched_ago(7 * SECOND);
    seam.boundary();
    assert_eq!(seam.runs(), DESTINATION);
    step_to_the_end(&mut seam.app, &ran);

    // Out of the door they came by, and back into it.
    let came = Instant::now();
    let door = arrives_from(INSIDE);
    seam.stand_host(OUTSIDE);
    seam.evaluate(came);
    seam.finish_frame();
    seam.boundary();
    seam.stand_host(door);
    seam.evaluate(came);
    seam.evaluate_over(came, came + SETTLE_TIMEOUT);
    seam.app.seam_transition.dispatched_ago(12 * SECOND);
    seam.boundary();
    assert_eq!(seam.app.boot_state, BootState::Loading);
    deliver(&mut seam.app, two_seam_world(THIRD), Some(&[DOOR_REGION]));
    seam.app.commit_held_level_without_renderer();
    assert_eq!(seam.runs(), SOURCE);
    seam
}

/// `line` with what the clock and the machine put in it pinned: the run id, the
/// time of each event, the time since a load's dispatch to the whole second the
/// run set, and the folder of a level.
fn pinned(mut event: Value) -> String {
    event["run"] = json!("fixture-run");
    event["t_ms"] = json!(event["seq"].as_u64().unwrap() * 1000);
    if let Some(map) = event["level"]["map"].as_str() {
        let name = Path::new(map).file_name().unwrap().to_str().unwrap();
        event["level"]["map"] = json!(format!("maps/{name}"));
    }
    let payload = event["payload"].as_object_mut().expect("a payload");
    if let Some(prl) = payload.get("prl").and_then(Value::as_str) {
        let name = Path::new(prl).file_name().unwrap().to_str().unwrap();
        let prl = json!(format!("maps/{name}"));
        payload.insert("prl".into(), prl);
    }
    if payload.contains_key("epoch_ms") {
        payload.insert("epoch_ms".into(), json!(0));
    }
    if payload.contains_key("unload_ms") {
        payload.insert("unload_ms".into(), json!(1.0));
    }
    if let Some(since) = payload.get("since_dispatch_ms").and_then(Value::as_f64) {
        let whole = (since / 1000.0).floor() * 1000.0;
        payload.insert("since_dispatch_ms".into(), json!(whole));
    }
    event.to_string()
}

fn recorded() -> String {
    let hub = recording_hub();
    let _scope = postretro_telemetry::scoped::install(Arc::clone(&hub));
    let _ = cross_there_and_back();
    hub.end_run(ExitReason::Clean, None);
    let mut stream = String::new();
    for line in hub.lines() {
        let event: Value = serde_json::from_str(&line).expect("an envelope");
        // The first level is put in place here, under no load of its own.
        if event["kind"] != Kind::LoadPhases.as_str() {
            stream += &(pinned(event) + "\n");
        }
    }
    stream
}

// Run with POSTRETRO_BLESS_FIXTURES=1 to write the file again after an intended
// change to what the engine tells.
#[test]
fn the_crossings_the_reducers_tests_read_are_what_the_engine_tells() {
    let stream = recorded();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let path = root.join(FIXTURE);
    if std::env::var_os(BLESS_ENV).is_some_and(|value| value == "1") {
        std::fs::write(&path, &stream).expect("the fixture is writable");
        return;
    }
    let checked_in = std::fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!("{FIXTURE}: {error}; run this test with {BLESS_ENV}=1 to write it")
    });
    assert_eq!(
        checked_in.replace("\r\n", "\n"),
        stream,
        "{FIXTURE} differs from what the engine tells; if the change is intended, run this \
         test with {BLESS_ENV}=1"
    );
    for kind in [
        Kind::TransitionPrefetch,
        Kind::TransitionWait,
        Kind::TransitionSwap,
        Kind::TransitionFallback,
    ] {
        assert!(stream.contains(kind.as_str()), "{}", kind.as_str());
    }
}
