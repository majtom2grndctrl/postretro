//! From a wait or a queued swap to its end: what commits, what drops it, who
//! goes for the seam again, and which of several seams takes the door's table.
//! See: context/lib/entity_model.md §7e (Seamless crossing)

use std::time::{Duration, Instant};

use log::Level;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::components::seam::SeamComponent;
use postretro_entities::data_descriptors::HealthDescriptor;
use postretro_level_format::seams::SeamMode;
use postretro_test_log_capture::LogCapture;

use super::lifecycle_swap_test_fixtures::{ended_swap, pace};
use super::lifecycle_test_fixtures::{script_ctx, telemetry_hub};
use super::seam_doorway_test_fixtures::*;
use super::seam_hold_tests::waits_told;
use super::seam_prefetch_test_fixtures::*;
use super::seam_test_fixtures::*;
use super::*;
use crate::options::ShadowQuality;
use crate::seam_transition::PrefetchEnd;
use crate::startup::LevelRequest;
use crate::startup::level_loads::SetBuild;
use crate::startup::settle_decision::SETTLE_TIMEOUT;

const FRAME: Duration = Duration::from_millis(16);
/// Inside the hatch, and only there.
const IN_THE_HATCH: Vec3 = Vec3::new(60.0, 1.2, 0.0);

/// The host in the door at a level that is ready, and its swap queued.
fn queued() -> Doorway {
    let mut seam = Doorway::shut();
    seam.finish_frame();
    seam.stand_host(INSIDE);
    seam.evaluate(Instant::now());
    assert!(seam.app.seam_transition.swap_queued());
    seam
}

/// The host waits in the door for a level on its way.
fn waiting() -> Doorway {
    let mut seam = Doorway::loading(|_| ());
    seam.stand_host(INSIDE);
    seam.evaluate(Instant::now());
    assert!(seam.app.seam_transition.wait_open());
    seam
}

fn third() -> LevelRequest {
    LevelRequest::Load(LevelSource::Catalog(THIRD.into()))
}

/// How the last wait ended.
fn ends(hub: &postretro_telemetry::Hub) -> Vec<String> {
    let told = waits_told(hub).into_iter();
    told.filter_map(|(_, reason, _)| reason).collect()
}

/// Arm or disarm the door, as a script does.
fn set_armed(seam: &Doorway, armed: bool) {
    let door = seam.app.seam_stage.entity(DOOR_SEAM).expect("it is bound");
    let ctx = script_ctx(&seam.app);
    let mut registry = ctx.registry.borrow_mut();
    let mut component = registry
        .get_component::<SeamComponent>(door)
        .unwrap()
        .clone();
    component.armed = armed;
    registry.set_component(door, component).unwrap();
}

#[test]
fn a_queued_swap_commits_its_own_load_alone_and_its_player_goes_for_the_seam_again() {
    type Goes = fn(&mut Doorway);
    let ends: [(&str, Goes); 3] = [
        ("released", |seam| {
            seam.app.end_prefetch(PrefetchEnd::NeedGrowth);
        }),
        ("released and ready again", |seam| {
            seam.app.end_prefetch(PrefetchEnd::NeedGrowth);
            seam.finish_frame();
            seam.app.dispatch_prefetch_target();
            seam.deliver(|_| ());
        }),
        ("cancelled", |seam| {
            seam.app.cancel_active_level_load();
        }),
    ];
    for (label, goes) in ends {
        let mut seam = queued();
        let log = LogCapture::start();
        goes(&mut seam);
        seam.boundary();
        assert_eq!(seam.runs(), SOURCE, "{label}");
        assert!(!seam.app.seam_transition.swap_queued(), "{label}");
        log.assert_logged_once(Level::Info, "is gone before its swap");
        seam.finish_frame();
        seam.evaluate(Instant::now());
        let transition = &seam.app.seam_transition;
        assert!(
            transition.wait_open() || transition.swap_queued(),
            "{label}"
        );
        assert!(seam.app.level_requests.is_empty(), "{label}");
    }
}

#[test]
fn a_swap_that_is_refused_leaves_its_seam_failed_and_its_player_a_loading_screen() {
    let mut seam = queued();
    // Not a load through any seam, by the time it is asked for.
    seam.app.level_loads.active_mut().unwrap().set_build = SetBuild::AtOnce;
    let log = LogCapture::start();
    seam.boundary();
    assert_eq!(seam.runs(), SOURCE);
    assert_eq!(seam.app.seam_transition.failed(), [DOOR_SEAM]);
    seam.evaluate(Instant::now());
    assert_eq!(seam.app.level_requests.len(), 1);
    log.assert_logged_once(Level::Warn, "crosses behind a loading screen");
}

#[test]
fn a_seam_disarmed_after_its_evaluation_swaps_all_the_same() {
    let (hub, _scope) = telemetry_hub();
    let mut seam = queued();
    set_armed(&seam, false);
    seam.finish_frame();
    seam.boundary();
    assert_eq!(seam.runs(), DESTINATION);
    assert_eq!(ends(&hub), [""; 0]);
}

#[test]
fn a_shadow_tier_changed_on_the_evaluations_frame_swaps_all_the_same() {
    let mut seam = queued();
    let session = seam.app.session.as_mut().unwrap();
    let options = &mut session.player_options;
    options.shadow_quality = match options.shadow_quality {
        ShadowQuality::Low => ShadowQuality::Medium,
        _ => ShadowQuality::Low,
    };
    seam.finish_frame();
    seam.boundary();
    assert_eq!(seam.runs(), DESTINATION);
}

#[test]
fn a_request_or_a_classic_seam_beats_a_queued_swap_whose_wait_ended_ready() {
    type Asks = fn(&mut Doorway);
    let asks: [(&str, Asks); 3] = [
        ("a script's", |seam| {
            seam.app.enqueue_level_request(third());
        }),
        ("an unload", |seam| {
            seam.app.enqueue_level_request(LevelRequest::Unload);
        }),
        ("a classic seam", |seam| {
            // The guest walks into the hatch, classic here, on the same frame.
            seat_guest(&mut seam.app, IN_THE_HATCH, 0.0);
            trigger_tick(&mut seam.app);
            seam.app.pick_seam_level_request();
            assert_eq!(seam.app.level_requests.len(), 1);
        }),
    ];
    for (label, ask) in asks {
        let (hub, _scope) = telemetry_hub();
        let mut seam = Doorway::loading(|world| {
            world.seams.seams[usize::from(HATCH_SEAM)].mode = SeamMode::Classic;
        });
        seam.stand_host(INSIDE);
        seam.evaluate(Instant::now());
        seam.deliver(|_| ());
        seam.finish_frame();
        seam.evaluate(Instant::now());
        assert!(seam.app.seam_transition.swap_queued(), "{label}");
        assert_eq!(ends(&hub), ["ready"], "{label}");
        ask(&mut seam);
        seam.boundary();
        assert_ne!(seam.runs(), DESTINATION, "{label}");
        assert!(!seam.app.seam_transition.swap_queued(), "{label}");
        assert_eq!(seam.app.seam_transition.prefetch(), None, "{label}");
        assert_eq!(ends(&hub), ["ready"], "{label}: it told its one end");
    }
}

#[test]
fn a_request_a_suspend_or_a_left_session_ends_a_wait_that_nobody_gave_up() {
    for (why, told) in [
        (PrefetchEnd::LevelRequest, "level_request"),
        (PrefetchEnd::Suspend, "suspend"),
        (PrefetchEnd::SessionEnd, "session_end"),
    ] {
        let (hub, _scope) = telemetry_hub();
        let mut seam = waiting();
        seam.app.end_prefetch(why);
        assert!(!seam.app.seam_transition.wait_open(), "{told}");
        assert_eq!(ends(&hub), [told]);
    }
}

// The level resumed installs its seams afresh, so whoever stands in one goes for
// it as on any entry.
#[test]
fn a_suspend_leaves_nothing_of_a_crossing_and_tells_of_nobody_giving_up() {
    for (mut seam, told) in [(waiting(), &["suspend"][..]), (queued(), &[])] {
        let (hub, _scope) = telemetry_hub();
        seam.app.suspend_platform();
        assert!(!seam.app.seam_transition.wait_open());
        assert!(!seam.app.seam_transition.swap_queued());
        assert_eq!(seam.app.seam_transition.prefetch(), None);
        assert!(seam.app.seam_stage.record(DOOR_SEAM).is_none(), "no latch");
        assert_eq!(ends(&hub), told);
    }
}

#[test]
fn a_dead_player_waits_on_in_the_seam_and_a_respawn_outside_it_ends_the_wait() {
    let (hub, _scope) = telemetry_hub();
    let mut seam = waiting();
    let now = Instant::now();
    let host = local_pawn(&seam.app);
    let ctx = script_ctx(&seam.app);
    {
        let mut registry = ctx.registry.borrow_mut();
        let mut health = HealthComponent::from_descriptor(&HealthDescriptor {
            max: 100.0,
            ..Default::default()
        });
        (health.current, health.death_handled) = (0.0, true);
        registry.set_component(host, health).unwrap();
    }
    let mut clock = seam.app.seam_transition.wait();
    for step in 1..4 {
        seam.evaluate(now + FRAME * step);
        let holds = seam.app.seam_transition.wait();
        assert!(holds > clock, "{holds:?} after {clock:?}");
        clock = holds;
    }
    seam.stand_host(OUTSIDE);
    seam.evaluate(now + FRAME * 5);
    seam.evaluate(now + FRAME * 6);
    assert!(!seam.app.seam_transition.wait_open());
    assert_eq!(ends(&hub), ["seam_empty"]);
}

#[test]
fn a_wait_whose_seam_disarms_ends_and_one_armed_again_opens_another() {
    let (hub, _scope) = telemetry_hub();
    let mut seam = waiting();
    set_armed(&seam, false);
    seam.evaluate(Instant::now());
    assert_eq!(ends(&hub), ["disarmed"]);
    seam.evaluate(Instant::now());
    assert!(!seam.app.seam_transition.wait_open());
    set_armed(&seam, true);
    seam.app.seam_stage.note_newly_armed(&[DOOR_SEAM]);
    seam.evaluate(Instant::now());
    assert!(seam.app.seam_transition.wait_open());
}

#[test]
fn a_wait_dropped_as_another_seam_is_entered_ends_once_and_that_one_waits() {
    let (hub, _scope) = telemetry_hub();
    let mut seam = waiting();
    seat_guest(&mut seam.app, IN_THE_HATCH, 0.0);
    // Both in a seam: the one loaded for keeps the table, and the other's
    // activation is dropped.
    seam.evaluate(Instant::now());
    assert_eq!(seam.app.seam_transition.wait().unwrap().0, DOOR_SEAM);
    assert_eq!(ends(&hub), [""; 0]);

    // On one tick the host leaves the door as the guest enters the hatch.
    let mut seam = waiting();
    let hub_from = ends(&hub).len();
    seam.stand_host(OUTSIDE);
    seat_guest(&mut seam.app, IN_THE_HATCH, 0.0);
    seam.evaluate(Instant::now());
    assert_eq!(ends(&hub)[hub_from..], ["another_seam"]);
    assert_eq!(seam.app.seam_transition.wait().unwrap().0, HATCH_SEAM);
    // The level is loaded for the seam that waits from the next frame on.
    seam.finish_frame();
    seam.boundary();
    assert_eq!(seam.app.seam_transition.prefetch().unwrap().0, HATCH_SEAM);
}

// The boundary's three steps in their order: the first request leaves the
// level before a swap of it begins, and a swap that begins has done its work for
// that frame, however little it was.
#[test]
fn a_boundary_drains_then_swaps_and_steps_on_the_next() {
    let mut seam = queued();
    seam.app.enqueue_level_request(third());
    seam.boundary();
    assert_eq!(seam.app.level_loads.test.ended_swap, None, "none began");

    let mut seam = queued();
    pace(&mut seam.app, |_| Duration::ZERO);
    seam.boundary();
    assert_eq!(seam.runs(), DESTINATION);
    assert!(seam.app.swap_under_way().is_some());
    seam.boundary();
    assert!(seam.app.swap_under_way().is_some());
    seam.boundary();
    assert_eq!(seam.app.swap_under_way(), None);
    assert_eq!(ended_swap(&seam.app).stepper_frames, 2);
}

fn asked_for(seam: &Doorway) -> Vec<LevelRequest> {
    seam.app.level_requests.iter().cloned().collect()
}

/// The door's own request, for the load ahead of it if there is one.
fn past_the_door(seam: &Doorway) -> LevelRequest {
    let held = seam.app.seam_transition.prefetch();
    LevelRequest::Seam {
        catalog_id: DESTINATION.into(),
        seam: DOOR.into(),
        held: held.map(|(_, generation)| generation),
    }
}

/// A level the mod does not list.
fn unknown() -> LevelRequest {
    LevelRequest::Load(LevelSource::Catalog("no-such-level".into()))
}

#[test]
fn a_seam_that_gives_up_after_a_level_was_asked_for_waits_on_and_asks_once_that_leads_nowhere() {
    let (hub, _scope) = telemetry_hub();
    let mut seam = waiting();
    seam.app.seam_transition.wait_has_lasted(SETTLE_TIMEOUT);
    seam.app.enqueue_level_request(unknown());
    seam.evaluate(Instant::now());
    assert_eq!(asked_for(&seam), [unknown()], "the first one stands");
    assert!(seam.app.seam_transition.wait_open());
    assert_eq!(ends(&hub), [""; 0], "it told no end it did not come to");

    seam.boundary();
    assert_eq!(seam.runs(), SOURCE);
    seam.evaluate(Instant::now());
    assert_eq!(asked_for(&seam), [past_the_door(&seam)]);
    assert_eq!(ends(&hub), ["loading_screen"]);
}

// Nobody waited: its load had failed before they came.
#[test]
fn a_failed_seam_entered_after_a_level_was_asked_for_goes_off_once_that_leads_nowhere() {
    let mut seam = Doorway::loading(|_| ());
    assert!(seam.app.end_prefetch(PrefetchEnd::Failed("unreadable")));
    seam.app.enqueue_level_request(unknown());
    seam.stand_host(INSIDE);
    seam.evaluate(Instant::now());
    assert_eq!(asked_for(&seam), [unknown()]);
    seam.boundary();
    seam.evaluate(Instant::now());
    assert_eq!(asked_for(&seam), [past_the_door(&seam)]);
}

// The queue keeps the last load asked for, and here it is no level at all: the
// player who crossed stands in the door with nothing on its way.
#[test]
fn a_loading_screen_replaced_by_a_level_that_does_not_exist_is_asked_for_again() {
    let mut seam = waiting();
    let evaluate_past_the_clock = |seam: &mut Doorway| {
        seam.app.seam_transition.wait_has_lasted(SETTLE_TIMEOUT);
        seam.evaluate(Instant::now());
        assert_eq!(asked_for(seam), [past_the_door(seam)]);
        assert!(!seam.app.seam_transition.wait_open());
    };
    evaluate_past_the_clock(&mut seam);
    seam.app.enqueue_level_request(unknown());
    assert_eq!(asked_for(&seam), [unknown()]);
    seam.boundary();
    assert_eq!(seam.runs(), SOURCE);
    seam.evaluate(Instant::now());
    assert!(seam.app.seam_transition.wait_open(), "they go for it again");

    // Its own level is unknown by the time the request drains.
    evaluate_past_the_clock(&mut seam);
    seam.app.end_prefetch(PrefetchEnd::NeedGrowth);
    let ctx = script_ctx(&seam.app);
    let maps = ctx.data_registry.borrow().maps.clone();
    ctx.data_registry.borrow_mut().replace_maps(Vec::new());
    seam.boundary();
    ctx.data_registry.borrow_mut().replace_maps(maps);
    seam.evaluate(Instant::now());
    assert!(seam.app.seam_transition.wait_open(), "and again");

    // One that exists leaves the level, and nothing of the crossing stays.
    evaluate_past_the_clock(&mut seam);
    seam.app.enqueue_level_request(third());
    seam.boundary();
    assert_eq!(seam.app.boot_state, BootState::Loading);
}

// The request it lost was made good once: it owes nothing to a later level that is
// not there.
#[test]
fn a_seam_asked_for_again_is_not_asked_for_at_each_level_that_does_not_exist() {
    let mut seam = waiting();
    seam.app.seam_transition.wait_has_lasted(SETTLE_TIMEOUT);
    seam.evaluate(Instant::now());
    for goes_off in [true, false] {
        seam.app.enqueue_level_request(unknown());
        seam.boundary();
        seam.evaluate(Instant::now());
        assert_eq!(seam.app.seam_transition.wait_open(), goes_off);
        seam.app.seam_transition.clear_crossing();
    }
}
