//! What holds a seamless seam shut: a level that is not ready, an arrival that
//! does not fit, an eye that sees past the seam on either side, an NPC left in
//! it; and how long each may.
//! See: context/lib/entity_model.md §7e (Seamless crossing)

use std::time::{Duration, Instant};

use log::Level;
use postretro_entities::components::agent::AgentComponent;
use postretro_entities::components::brain::BrainComponent;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::data_descriptors::HealthDescriptor;
use postretro_entities::{EntityId, MoverCommand, Transform};
use postretro_level_loader::{CellLocatorNodeData, LevelWorld};
use postretro_telemetry::Kind;
use postretro_test_log_capture::LogCapture;

use super::lifecycle_load_tests::TestExit;
use super::lifecycle_test_fixtures::{
    connect_test_app_as_client, lifecycle_events, script_ctx, telemetry_hub,
};
use super::seam_doorway_test_fixtures::*;
use super::seam_prefetch_test_fixtures::*;
use super::seam_test_fixtures::*;
use super::*;
use crate::scripting::builtins::data_archetype_test_fixtures::behavior_enemy_descriptor;
use crate::seam_transition::{Holder, PrefetchEnd, Side, Viewer};
use crate::startup::settle_decision::SETTLE_TIMEOUT;

const FRAME: Duration = Duration::from_millis(16);
const WARNING: &str = "crosses behind a loading screen";

const fn eye(viewer: Viewer, side: Side) -> Holder {
    Holder::Eye { viewer, side }
}

impl Doorway {
    fn holders(&self) -> Vec<Holder> {
        self.app.seam_transition.wait_holders()
    }

    /// Whether a loading screen was asked for.
    fn falls_back(&self) -> bool {
        !self.app.level_requests.is_empty()
    }
}

/// Both levels hide all past the door, and the one beyond has settled.
fn ready() -> Doorway {
    let mut seam = Doorway::shut();
    seam.finish_frame();
    seam
}

/// Every `transition_wait` told: its state, its reason and its holders.
pub(super) fn waits_told(
    hub: &postretro_telemetry::Hub,
) -> Vec<(String, Option<String>, Vec<String>)> {
    let word = |value: &serde_json::Value| value.as_str().map(str::to_owned);
    let events = lifecycle_events(hub).into_iter();
    events
        .filter(|event| event.kind == Kind::TransitionWait)
        .map(|event| {
            let holders = event.payload["holders"].as_array().expect("holders");
            let named = holders.iter().map(|holder| {
                let words = ["holder", "viewer", "map"].map(|key| word(&holder[key]));
                words.into_iter().flatten().collect::<Vec<_>>().join(" ")
            });
            (
                word(&event.payload["state"]).expect("a state"),
                word(&event.payload["reason"]),
                named.collect(),
            )
        })
        .collect()
}

#[test]
fn a_ready_seam_nobody_sees_past_swaps_at_the_next_boundary_and_no_wait_opens() {
    let (hub, _scope) = telemetry_hub();
    let mut seam = ready();
    let (_, generation) = seam.app.seam_transition.prefetch().unwrap();
    let now = Instant::now();
    seam.frame(now);
    assert_eq!(seam.app.seam_transition.queued(), None, "nobody is in it");

    seam.stand_host(INSIDE);
    seam.frame(now + FRAME);
    assert_eq!(
        seam.app.seam_transition.queued(),
        Some((DOOR_SEAM, generation))
    );
    assert_eq!(seam.runs(), SOURCE, "the frame that asked draws on");

    seam.boundary();
    assert_eq!(seam.runs(), DESTINATION);
    assert_eq!(seam.app.boot_state, BootState::Running);
    let host = transform(&seam.app, local_pawn(&seam.app));
    assert!(host.position.distance(arrives_from(INSIDE)) < 1e-3);
    assert!(!seam.app.seam_transition.swap_queued());
    assert_eq!(waits_told(&hub), []);
    assert!(!seam.falls_back());
}

/// Raises a hold with the host at `INSIDE`, and lets go of it.
struct Hold {
    label: &'static str,
    seam: Doorway,
    holder: Holder,
    let_go: fn(&mut Doorway),
}

pub(super) fn walled(world: &mut LevelWorld) {
    let bare = std::mem::replace(world, beyond_the_door());
    *world = wall_at(bare, arrives_from(INSIDE));
}

/// The east door starts to open: the next tick moves it.
pub(super) fn opening(seam: &mut Doorway) {
    seam.tell_east(MoverCommand::Start);
    seam.tick();
}

pub(super) fn shut_again(seam: &mut Doorway) {
    seam.tell_east(MoverCommand::Reverse);
    for _ in 0..8 {
        seam.tick();
    }
    seam.stand_host(INSIDE);
}

/// A guest past the running level's east doorway, still in the seam.
fn guest_in_the_east_room(seam: &mut Doorway) -> Viewer {
    let guest = seat_guest(&mut seam.app, Vec3::new(24.2, 1.2, 1.0), 0.0);
    let level = seam.app.level.as_mut().unwrap();
    let CellLocatorNodeData { plane_distance, .. } = &mut level.cell_locator_nodes[1];
    *plane_distance = 23.0;
    Viewer::Remote(guest)
}

fn guest_pawn(app: &App) -> EntityId {
    let ctx = script_ctx(app);
    let registry = ctx.registry.borrow();
    let seats = app.session.as_ref().unwrap().seat_table.as_ref().unwrap();
    let local = registry.local_player_pawn();
    let mut pawns = seats
        .seats()
        .into_iter()
        .filter_map(|seat| registry.pawn_for_seat(seat));
    pawns.find(|&pawn| Some(pawn) != local).expect("a guest")
}

fn holds() -> Vec<Hold> {
    let mut open = ready();
    opening(&mut open);
    let mut watched = ready();
    let guest = guest_in_the_east_room(&mut watched);
    let mut haunted = ready();
    npc_at(&mut haunted.app, INSIDE + Vec3::Z, 100.0);
    let mut blocked = Doorway::with(|_| (), walled);
    blocked.finish_frame();
    vec![
        Hold {
            label: "the level is on its way",
            seam: Doorway::loading(|_| ()),
            holder: Holder::NotReady,
            let_go: |seam| {
                seam.deliver(|_| ());
                seam.finish_frame();
            },
        },
        Hold {
            label: "a wall where the host arrives",
            seam: blocked,
            holder: Holder::BlockedArrival,
            let_go: |seam| seam.stand_host(INSIDE - Vec3::X * 3.0),
        },
        Hold {
            label: "a door open on the host",
            seam: open,
            holder: eye(Viewer::Local, Side::Running),
            let_go: shut_again,
        },
        Hold {
            label: "a guest past a doorway",
            seam: watched,
            holder: eye(guest, Side::Running),
            let_go: |seam| {
                let pawn = guest_pawn(&seam.app);
                place(&seam.app, pawn, OUTSIDE, 0.0, Vec3::ZERO);
            },
        },
        Hold {
            label: "an NPC in the seam",
            seam: haunted,
            holder: Holder::Npc,
            let_go: |seam| {
                let ctx = script_ctx(&seam.app);
                let mut registry = ctx.registry.borrow_mut();
                let npcs: Vec<EntityId> = registry
                    .iter_with_kind(postretro_entities::ComponentKind::Brain)
                    .map(|(npc, _)| npc)
                    .collect();
                for npc in npcs {
                    registry.despawn(npc).unwrap();
                }
            },
        },
    ]
}

#[test]
fn each_hold_opens_a_wait_that_names_it_and_the_seam_swaps_once_it_lets_go() {
    for Hold {
        label,
        mut seam,
        holder,
        let_go,
    } in holds()
    {
        let (hub, _scope) = telemetry_hub();
        let mut now = Instant::now();
        seam.stand_host(INSIDE);
        for _ in 0..3 {
            now += FRAME;
            seam.evaluate(now);
            seam.stand_host(INSIDE);
            assert_eq!(seam.holders(), [holder], "{label}");
            assert!(!seam.app.seam_transition.swap_queued(), "{label}");
        }
        let_go(&mut seam);
        seam.evaluate(now + FRAME);
        assert!(!seam.app.seam_transition.wait_open(), "{label}");
        assert!(seam.app.seam_transition.swap_queued(), "{label}");
        seam.boundary();
        assert_eq!(seam.runs(), DESTINATION, "{label}");
        let told: Vec<_> = waits_told(&hub)
            .into_iter()
            .map(|(state, reason, _)| (state, reason))
            .collect();
        let ready = ("ended".to_owned(), Some("ready".to_owned()));
        assert_eq!(told, [("opened".to_owned(), None), ready], "{label}");
        assert!(!seam.falls_back(), "{label}");
    }
}

fn npc_at(app: &mut App, position: Vec3, hp: f32) -> EntityId {
    let graph = behavior_enemy_descriptor("sentry").behavior.unwrap();
    let ctx = script_ctx(app);
    let mut registry = ctx.registry.borrow_mut();
    let npc = registry.spawn(Transform {
        position,
        ..Transform::default()
    });
    registry
        .set_component(npc, BrainComponent::from_graph(&graph))
        .unwrap();
    let agent = AgentComponent::new(0.4, 1.6, 0.3, 3.5);
    registry.set_component(npc, agent).unwrap();
    let mut health = HealthComponent::from_descriptor(&HealthDescriptor {
        max: 100.0,
        ..Default::default()
    });
    health.current = hp;
    registry.set_component(npc, health).unwrap();
    npc
}

// A corpse the engine is done with has nothing left to do in the level left.
#[test]
fn an_npc_holds_the_seam_until_its_death_is_settled_or_it_is_out() {
    let mut seam = ready();
    seam.stand_host(INSIDE);
    let npc = npc_at(&mut seam.app, INSIDE + Vec3::X * 2.0, 100.0);
    let holds = |seam: &mut Doorway| {
        seam.evaluate(Instant::now());
        let queued = seam.app.seam_transition.swap_queued();
        let held = seam.holders() == [Holder::Npc];
        assert_ne!(queued, held);
        seam.app.seam_transition.clear_crossing();
        seam.app.seam_stage.note_newly_armed(&[DOOR_SEAM]);
        let host = local_pawn(&seam.app);
        place(&seam.app, host, OUTSIDE, 0.0, Vec3::ZERO);
        trigger_tick(&mut seam.app);
        place(&seam.app, host, INSIDE, 0.0, Vec3::ZERO);
        held
    };
    let edit = |seam: &Doorway, edit: &dyn Fn(&mut HealthComponent)| {
        let ctx = script_ctx(&seam.app);
        let mut registry = ctx.registry.borrow_mut();
        let mut health = registry
            .get_component::<HealthComponent>(npc)
            .unwrap()
            .clone();
        edit(&mut health);
        registry.set_component(npc, health).unwrap();
    };
    assert!(holds(&mut seam), "alive");
    edit(&seam, &|health| health.current = 0.0);
    assert!(holds(&mut seam), "killed since the last tick's sweep");
    edit(&seam, &|health| health.death_handled = true);
    assert!(!holds(&mut seam), "a corpse");
    edit(&seam, &|health| {
        (health.current, health.death_handled) = (100.0, false);
    });
    assert!(holds(&mut seam), "up again");
    let ctx = script_ctx(&seam.app);
    let away = Transform {
        position: OUTSIDE,
        ..Transform::default()
    };
    ctx.registry.borrow_mut().set_component(npc, away).unwrap();
    assert!(!holds(&mut seam), "gone");
}

// Its first frame lands where the host does; the guest falls back when they get
// there.
#[test]
fn a_guests_blocked_arrival_holds_nothing() {
    let mut seam = Doorway::with(|_| (), walled);
    seat_guest(&mut seam.app, INSIDE, 0.0);
    seam.stand_host(INSIDE - Vec3::X * 3.0);
    seam.finish_frame();
    seam.evaluate(Instant::now());
    assert!(seam.app.seam_transition.swap_queued());
}

#[test]
fn a_door_beyond_that_sets_off_by_itself_holds_the_seam_for_as_long_as_it_takes() {
    let edit = |world: &mut LevelWorld| {
        world.kinematic_geometry.movers[1].start_on_spawn = true;
    };
    let mut seam = Doorway::with(|_| (), edit);
    seam.finish_frame();
    let log = LogCapture::start();
    seam.stand_host(INSIDE);
    let now = Instant::now();
    for seconds in 0..60 {
        seam.frame(now + Duration::from_secs(seconds));
        assert_eq!(seam.holders(), [eye(Viewer::Local, Side::Held)]);
        assert_eq!(seam.app.seam_transition.wait(), Some((DOOR_SEAM, None)));
    }
    assert_eq!(seam.runs(), SOURCE);
    log.assert_logged_once(Level::Info, "waits: ");
    log.assert_logged_once(
        Level::Info,
        "`seam-source` to `seam-destination`, waits: the local player sees past the seam in \
         `seam-destination`",
    );
    log.assert_not_logged(Level::Warn, WARNING);
}

// Its door shut or not, the far seam does not take in where this eye lands.
#[test]
fn an_eye_that_lands_outside_the_far_seam_holds_and_moving_on_ends_the_wait() {
    let offset = |world: &mut LevelWorld| {
        world.seam_windows = windows(&[&[EAST]]);
    };
    let mut seam = Doorway::with(|_| (), offset);
    seam.finish_frame();
    let log = LogCapture::start();
    seam.stand_host(INSIDE);
    let now = Instant::now();
    for seconds in [0, 30, 60] {
        seam.evaluate(now + Duration::from_secs(seconds));
        assert_eq!(seam.holders(), [eye(Viewer::Local, Side::Held)]);
    }
    seam.stand_host(OUTSIDE);
    seam.evaluate(now + Duration::from_secs(61));
    assert!(!seam.app.seam_transition.wait_open());
    log.assert_logged_once(Level::Info, "sees past the seam in `seam-destination`");
    log.assert_logged_once(Level::Info, "seam `door` waited 61000.0ms: seam empty");
    log.assert_not_logged(Level::Warn, WARNING);
}

#[test]
fn a_walk_that_cannot_tell_holds_the_seam_on_either_side() {
    let solid = |world: &mut LevelWorld| world.cells[MIDDLE as usize].is_solid = true;
    let mut running = ready();
    solid(running.app.level.as_mut().unwrap());
    let mut held = Doorway::with(|_| (), solid);
    held.finish_frame();
    for (mut seam, side) in [(running, Side::Running), (held, Side::Held)] {
        seam.stand_host(INSIDE);
        seam.evaluate(Instant::now());
        // Nor does a body fit in solid rock.
        assert_eq!(seam.holders().last(), Some(&eye(Viewer::Local, side)));
    }
}

// The last tick's doors are what counts, however many the frame ran.
#[test]
fn a_seam_blind_on_an_early_tick_of_a_frame_and_not_on_its_last_does_not_swap() {
    let mut seam = ready();
    seam.boundary();
    seam.stand_host(INSIDE);
    seam.tick();
    let arrivals = seam.app.mapped_arrivals(DOOR_SEAM).unwrap();
    let mut doors = seam.app.live_doors().unwrap();
    let sight = seam.app.seam_sight(DOOR_SEAM, &arrivals[0], &mut doors);
    assert!(sight.unwrap().is_blind_in(Side::Running), "tick 1");
    drop(doors);
    seam.tell_east(MoverCommand::Start);
    seam.tick();
    let _ = seam.app.evaluate_seams(Instant::now());
    assert!(!seam.app.seam_transition.swap_queued());
    assert_eq!(seam.holders(), [eye(Viewer::Local, Side::Running)]);
}

#[test]
fn a_wait_tells_each_change_of_what_holds_it_once_and_names_all_that_does() {
    let (hub, _scope) = telemetry_hub();
    let log = LogCapture::start();
    let mut seam = ready();
    opening(&mut seam);
    let npc = npc_at(&mut seam.app, INSIDE + Vec3::Z, 100.0);
    seam.stand_host(INSIDE);
    let mut now = Instant::now();
    let mut evaluate = |seam: &mut Doorway| {
        for _ in 0..3 {
            now += FRAME;
            seam.evaluate(now);
        }
    };
    evaluate(&mut seam);
    shut_again(&mut seam);
    evaluate(&mut seam);
    assert_eq!(
        seam.holders(),
        [Holder::Npc],
        "it stays once the eye is off"
    );
    let ctx = script_ctx(&seam.app);
    ctx.registry.borrow_mut().despawn(npc).unwrap();
    evaluate(&mut seam);

    let named = |words: &[&str]| {
        words
            .iter()
            .map(|&word| word.to_owned())
            .collect::<Vec<_>>()
    };
    let sees = "eye local seam-source";
    let expected = [
        ("opened".to_owned(), None, named(&[sees, "npc"])),
        ("holders".to_owned(), None, named(&["npc"])),
        (
            "ended".to_owned(),
            Some("ready".to_owned()),
            named(&["npc"]),
        ),
    ];
    assert_eq!(waits_told(&hub), expected);
    log.assert_logged_once(
        Level::Info,
        "seam `door`, `seam-source` to `seam-destination`, waits: the local player sees past \
         the seam in `seam-source`; an NPC is in the seam",
    );
    log.assert_logged_once(
        Level::Debug,
        "seam `door` still waits: an NPC is in the seam",
    );
    log.assert_logged_once(Level::Info, "ms: ready");
}

// The clock is the wait's: what ends a load beside the level leaves it running.
#[test]
fn a_wait_outlives_its_load_and_no_end_of_one_moves_its_clock() {
    use PrefetchEnd::*;
    for why in [WindowEmpty, NeedGrowth, TierRestart, Superseded, LevelGone] {
        let mut seam = Doorway::loading(|_| ());
        seam.stand_host(INSIDE);
        let from = Instant::now();
        seam.evaluate(from);
        let waits = |step: u32| Some((DOOR_SEAM, Some(FRAME * step)));
        assert_eq!(seam.app.seam_transition.wait(), waits(0));
        for step in 1..4 {
            assert!(seam.app.end_prefetch(why), "{why:?}");
            let wait = seam.app.seam_transition.wait();
            assert_eq!(wait, waits(step - 1), "{why:?}");
            seam.evaluate(from + FRAME * step);
            seam.finish_frame();
            assert_eq!(seam.app.seam_transition.wait(), waits(step), "{why:?}");
            seam.boundary();
            assert!(seam.app.seam_transition.prefetch().is_some(), "{why:?}");
        }
        seam.deliver(|_| ());
        seam.finish_frame();
        seam.frame(from + Duration::from_secs(5));
        seam.boundary();
        assert_eq!(seam.runs(), DESTINATION, "{why:?}: it swaps in time");
    }
}

#[test]
fn a_hold_on_a_ready_level_runs_no_clock_and_a_restart_in_it_starts_one_afresh() {
    let mut seam = ready();
    opening(&mut seam);
    let log = LogCapture::start();
    let from = Instant::now();
    let at = |seconds| from + Duration::from_secs(seconds);
    seam.stand_host(INSIDE);
    seam.evaluate(at(0));
    seam.evaluate(at(60));
    assert_eq!(seam.app.seam_transition.wait(), Some((DOOR_SEAM, None)));

    // The player's shadow tier changes: the level is loaded once more.
    assert!(seam.app.end_prefetch(PrefetchEnd::TierRestart));
    seam.finish_frame();
    seam.frame(at(61));
    let clock = seam.app.seam_transition.wait().unwrap().1;
    assert_eq!(clock, Some(Duration::ZERO), "not from the wait's opening");
    seam.boundary();
    seam.deliver(|_| ());
    seam.finish_frame();
    seam.evaluate(at(70));
    assert_eq!(seam.app.seam_transition.wait(), Some((DOOR_SEAM, None)));
    seam.evaluate(at(90));
    assert!(seam.app.seam_transition.wait_open());
    assert!(!seam.falls_back());
    log.assert_not_logged(Level::Warn, WARNING);
}

#[test]
fn a_level_not_ready_in_ten_seconds_is_crossed_to_behind_a_loading_screen() {
    let blocked = || {
        let mut seam = Doorway::with(|_| (), walled);
        seam.finish_frame();
        seam
    };
    let cases = [
        ("`seam-destination` is not ready", Doorway::loading(|_| ())),
        ("stands where the host arrives", blocked()),
    ];
    for (why, mut seam) in cases {
        let (hub, _scope) = telemetry_hub();
        let log = LogCapture::start();
        let held = seam.app.seam_transition.prefetch();
        let from = Instant::now();
        seam.stand_host(INSIDE);
        seam.evaluate(from);
        seam.evaluate_over(from, from + SETTLE_TIMEOUT - FRAME);
        assert!(seam.app.seam_transition.wait_open() && !seam.falls_back());
        log.assert_not_logged(Level::Warn, WARNING);
        seam.evaluate(from + SETTLE_TIMEOUT);
        assert!(!seam.app.seam_transition.wait_open(), "{why}");
        let requests: Vec<_> = seam.app.level_requests.iter().cloned().collect();
        let crossing = crate::startup::LevelRequest::Seam {
            catalog_id: DESTINATION.into(),
            seam: DOOR.into(),
            held: held.map(|(_, generation)| generation),
        };
        assert_eq!(requests, [crossing], "{why}");
        log.assert_logged_once(
            Level::Warn,
            "seamless seam `door` crosses behind a loading screen: it waited 10 s; ",
        );
        log.assert_logged_once(Level::Warn, why);
        let ended = waits_told(&hub).pop().unwrap();
        assert_eq!(
            (&*ended.0, ended.1.as_deref()),
            ("ended", Some("loading_screen"))
        );

        // The next frames ask no more: the level is on its way.
        seam.frame(from + SETTLE_TIMEOUT + FRAME);
        assert!(!seam.app.level_loads.active().unwrap().is_beside());
        assert!(!seam.app.seam_transition.wait_open());
        log.assert_logged_once(Level::Warn, WARNING);
    }
}

/// How often a warning told of the door's loading screen or its load.
fn warnings(log: &LogCapture) -> Vec<String> {
    let records = log.records().into_iter();
    records
        .filter(|record| record.level == Level::Warn)
        .map(|record| record.message)
        .filter(|line| line.contains("seam `door`") || line.contains("loading screen"))
        .collect()
}

#[test]
fn a_seam_whose_load_failed_crosses_behind_a_loading_screen_at_once_with_one_warning() {
    // Before anyone is at the door, and with them waiting there.
    for waits in [false, true] {
        let mut seam = Doorway::loading(|_| ());
        let log = LogCapture::start();
        let from = Instant::now();
        if waits {
            seam.stand_host(INSIDE);
            seam.evaluate(from);
            assert!(seam.app.seam_transition.wait_open());
        }
        assert!(
            seam.app
                .end_prefetch(PrefetchEnd::Failed("it is unreadable"))
        );
        seam.stand_host(INSIDE);
        seam.evaluate(from + FRAME);
        assert!(seam.falls_back(), "waits: {waits}");
        assert!(!seam.app.seam_transition.wait_open());
        let warned = warnings(&log);
        assert_eq!(warned.len(), 1, "waits: {waits}: {warned:?}");
        assert!(warned[0].contains("could not be loaded ahead of it"));
    }
}

// Its dropped load said why; its crossing has nothing to add.
#[test]
fn a_seam_whose_far_side_has_no_window_warns_once_in_all() {
    let log = LogCapture::start();
    let mut seam = Doorway::loading(|_| ());
    let mut world = beyond_the_door();
    world.seam_windows = None;
    deliver(&mut seam.app, world, None);
    seam.app.poll_beside_level_load(&TestExit::default());
    assert_eq!(seam.app.seam_transition.failed(), [DOOR_SEAM]);
    seam.stand_host(INSIDE);
    seam.frame(Instant::now());
    assert!(seam.falls_back());
    let warned = warnings(&log);
    assert_eq!(warned.len(), 1, "{warned:?}");
    assert!(warned[0].contains("has no window at seam `door`"));
}

// Whoever is hidden from both levels still waits for the start they would take.
#[test]
fn a_host_who_steps_out_as_a_guest_goes_through_waits_for_the_start_they_would_take() {
    let mut seam = ready();
    seat_guest(&mut seam.app, INSIDE, 0.0);
    seam.stand_host(OUTSIDE);
    let now = Instant::now();
    seam.evaluate(now);
    assert_eq!(
        seam.holders(),
        [Holder::NotReady],
        "it settled for the seam"
    );
    seam.finish_frame();
    seam.evaluate(now + FRAME);
    assert!(
        seam.app.seam_transition.swap_queued(),
        "their start settled"
    );
}

// No eye is in the seam's region: the wait alone asks for the level, again too
// once a growth released it.
#[test]
fn a_wait_loads_its_level_with_nobodys_eye_in_the_region() {
    let app = two_seam_app();
    let host = local_pawn(&app);
    place(&app, host, INSIDE, 0.0, Vec3::ZERO);
    let mut seam = Doorway { app, cell: CLEAR };
    let from = Instant::now();
    let mut loads = Vec::new();
    for step in 0..4 {
        seam.frame(from + FRAME * step);
        let waits = Some((DOOR_SEAM, Some(FRAME * step)));
        assert_eq!(seam.app.seam_transition.wait(), waits);
        seam.boundary();
        let (at, load) = seam.app.seam_transition.prefetch().expect("a load");
        assert_eq!(at, DOOR_SEAM);
        loads.push(load);
        seam.app.end_prefetch(PrefetchEnd::NeedGrowth);
    }
    assert!(loads.is_sorted_by(|a, b| a < b), "a load each: {loads:?}");

    // Nor does an eye at the other seam take it from a wait that has it.
    seam.boundary();
    seam.app.step_seams(HATCH_REGION);
    seam.boundary();
    let (at, _) = seam.app.seam_transition.prefetch().expect("a load");
    assert_eq!(at, DOOR_SEAM);
}

#[test]
fn a_client_and_a_level_nobody_plays_evaluate_no_seam() {
    let mut client = ready();
    connect_test_app_as_client(&mut client.app);
    let mut backdrop = ready();
    let seams = &backdrop.app.level.as_ref().unwrap().seams;
    backdrop.app.seam_stage = postretro_sim::seam_stage::SeamStage::install(seams, true);
    for mut seam in [client, backdrop] {
        seam.stand_host(INSIDE);
        seam.evaluate(Instant::now());
        assert!(!seam.app.seam_transition.swap_queued());
        assert!(!seam.app.seam_transition.wait_open());
    }
}

#[test]
fn a_seamless_seam_to_no_level_of_the_mods_warns_once_and_does_nothing() {
    let mut seam = ready();
    let ctx = script_ctx(&seam.app);
    ctx.data_registry.borrow_mut().replace_maps(Vec::new());
    let log = LogCapture::start();
    for _ in 0..2 {
        seam.stand_host(INSIDE);
        seam.evaluate(Instant::now());
        assert!(!seam.app.seam_transition.swap_queued());
        assert!(!seam.app.seam_transition.wait_open());
        assert!(seam.app.level_requests.is_empty());
        seam.stand_host(OUTSIDE);
        seam.evaluate(Instant::now());
    }
    log.assert_logged_once(Level::Warn, "targets unknown map id");
}
