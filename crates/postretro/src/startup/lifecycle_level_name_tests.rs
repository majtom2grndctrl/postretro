//! When a host's level is named to its clients, in host and client pairs over
//! relay: a real held load on each side, and the client's Control stream read in
//! arrival order. Each test counts Relevels, hints, level lives and the
//! client's loads.
//! See: context/lib/networking.md §Slot lifecycle · context/lib/boot_sequence.md §3

use std::time::{Duration, Instant};

use postretro_net::wire::{DivergenceReason, HoldingCause, ServerControlMessage};
use postretro_sim::scripting::map_entity::MapEntity;
use postretro_test_log_capture::LogCapture;

use super::super::lifecycle_test_fixtures::{drop_in_flight_load, script_ctx};
use super::super::spawn_pose_handoff_fixtures::{
    LEVEL, Naming, Relay, descriptors, hint_pose_of, pose, spawn_points,
};
use super::super::spawn_pose_stand_in_fixtures::{
    ClientView, OTHER_LEVEL, assert_pose, hint_pose, without_hints, world_with_starts,
};
use super::*;
use crate::startup::LevelRequest;
use crate::startup::settle_decision::SETTLE_TIMEOUT;
use crate::startup::settle_hold::SettleHold;
use crate::startup::settle_test_fixtures::{ExitFlag, SETTLED, hold_level, unsettled};

const CLIENT: u64 = 41;
const LATER: u64 = 42;

fn load_of(catalog_id: &str) -> InFlightLevelLoad {
    InFlightLevelLoad {
        map_path: PathBuf::from(format!("content/dev/maps/{catalog_id}.prl")),
        content_root: PathBuf::from("content/dev"),
        entry: LevelLoadEntry {
            catalog_id: Some(catalog_id.to_string()),
            path: format!("maps/{catalog_id}.prl"),
            name: catalog_id.to_string(),
            tags: Vec::new(),
            loading_tree: Vec::new(),
        },
        host_named: false,
    }
}

/// A listen host whose loads are held and committed as production holds and
/// commits them, and a client App on its relay.
struct Pair {
    relay: Relay,
    client: ClientView,
    points: Vec<MapEntity>,
    /// Loads the host's Relevels made the client begin.
    loads: usize,
}

impl Pair {
    fn new(points: Vec<MapEntity>) -> Self {
        Self::over(Relay::admitted(&[CLIENT]), points)
    }

    /// [`Self::new`] with the client not connected yet.
    fn before_admission(points: Vec<MapEntity>) -> Self {
        Self::over(Relay::host(), points)
    }

    fn over(relay: Relay, points: Vec<MapEntity>) -> Self {
        Self {
            relay,
            client: ClientView::new(points.clone()),
            points,
            loads: 0,
        }
    }

    /// The host leaves any level it runs and holds `catalog_id`'s bundle.
    fn host_holds(&mut self, catalog_id: &str) {
        if self.relay.app.has_installed_level() {
            self.relay.unload();
        }
        drop_in_flight_load(&mut self.relay.app);
        let world = world_with_starts(&self.points);
        self.relay.level_digest =
            crate::runtime_movers::level_content_digest(&world.kinematic_geometry, &world);
        hold_level(
            &mut self.relay.app,
            load_of(catalog_id),
            world,
            Instant::now(),
        );
        self.relay.world_less = true;
        self.relay.settle();
    }

    fn host_commits(&mut self) {
        let app = &mut self.relay.app;
        app.advance_settle(SETTLED, Instant::now());
        assert!(app.settle_release_decided());
        app.commit_held_level_without_renderer();
        assert_eq!(app.boot_state, BootState::Running);
        self.relay.world_less = false;
        self.relay.settle();
    }

    #[track_caller]
    fn assert_host_still_holds(&self) {
        let app = &self.relay.app;
        assert!(app.held_level().is_some() && app.level.is_none());
        assert_eq!(app.boot_state, BootState::Loading);
    }

    /// The client drains `messages`, then its level requests: a load it begins
    /// counts.
    fn client_drains(&mut self, messages: Vec<ServerControlMessage>) {
        self.client.drain(messages);
        self.loads += self.client.app.level_requests.len();
        if !self.client.app.level_requests.is_empty() {
            self.client.app.drain_level_requests();
            assert!(self.client.app.level_load_in_flight());
        }
    }

    fn client_follows(&mut self) {
        let messages = self.relay.forward(CLIENT);
        self.client_drains(messages);
    }

    /// The client's settled level commits, and what it declares reaches the
    /// host.
    fn client_commits(&mut self) {
        self.client.commit_edge();
        self.client.drain(Vec::new());
        self.declare_reveal();
    }

    fn declare_reveal(&mut self) {
        let revealed = self.client.declared_reveal().expect("a revealed level");
        self.relay
            .reveal_as(CLIENT, &revealed.identity, revealed.level_life);
        self.relay.settle();
    }

    /// The last thing the host said of why it holds `client_id`.
    fn holding_cause(&self, client_id: u64) -> Option<HoldingCause> {
        self.relay
            .received(client_id)
            .into_iter()
            .rev()
            .find_map(|message| match message {
                ServerControlMessage::Divergence(DivergenceReason::Holding(cause)) => Some(cause),
                _ => None,
            })
    }

    fn life(&mut self) -> Option<u64> {
        self.relay.server().installed_level_life()
    }

    /// A mod reload changes how high a `player`'s eye sits.
    fn raise_player_eyes(&mut self) {
        let mut raised = descriptors();
        for descriptor in &mut raised {
            if descriptor.canonical_name.as_deref() == Some("player") {
                descriptor.movement.as_mut().unwrap().capsule.eye_height += 0.1;
            }
        }
        script_ctx(&self.relay.app)
            .data_registry
            .borrow_mut()
            .entities = raised;
    }
}

/// `naming` as its kinds, lives and hint lives in arrival order.
fn kinds(naming: &[Naming]) -> Vec<(&'static str, Option<u64>)> {
    naming
        .iter()
        .map(|entry| match entry {
            Naming::Relevel(life) => ("relevel", Some(*life)),
            Naming::Hint(hint) => ("hint", hint.level_life),
            Naming::Marker => ("marker", None),
        })
        .collect()
}

// The host's settle and the client's load overlap, and the commit adds nothing
// a client was already told: no second Relevel, no second life, and no hint for
// a pose bit-equal to the one already named.
#[test]
fn a_client_begins_its_load_while_its_host_still_holds_and_the_commit_repeats_nothing() {
    let mut pair = Pair::new(spawn_points(3));
    pair.host_holds(LEVEL);
    pair.client_follows();
    pair.assert_host_still_holds();
    assert_eq!(pair.loads, 1, "the client loads");
    assert_eq!(pair.relay.server().revealed_level(), None);
    let life = pair.life();
    assert!(life.is_some());
    let named = pair.relay.naming(CLIENT);
    assert_eq!(kinds(&named), [("relevel", life), ("hint", life)]);
    assert_eq!(
        pose(&pair.relay.hints(CLIENT)[0]),
        hint_pose_of(&pair.points, 1),
        "the start after the host's own"
    );

    pair.host_commits();
    assert_eq!(pair.life(), life, "one life a load");
    assert_eq!(pair.relay.naming(CLIENT), named, "the commit names nothing");
    assert_eq!(pair.relay.placement(CLIENT), Some(1));
}

// A plain level change: the client plays one level, is held through the whole
// of its host's next load, is told of that level at its bundle-ready and plays
// it after both commits, having never been promoted between.
#[test]
fn a_level_change_holds_a_playing_client_until_both_peers_reveal_the_next_level() {
    let mut pair = Pair::new(spawn_points(3));
    pair.host_holds(LEVEL);
    let first = pair.life();
    pair.client_follows();
    pair.client.hold();
    pair.client_commits();
    pair.host_commits();
    assert!(pair.relay.participating(CLIENT));

    pair.host_holds(OTHER_LEVEL);
    let second = pair.life();
    assert!(!pair.relay.participating(CLIENT));
    pair.client_follows();
    pair.assert_host_still_holds();
    assert_eq!(pair.loads, 2, "it loads the next level already");
    pair.host_commits();
    assert!(
        !pair.relay.participating(CLIENT),
        "its reveal is the old one"
    );
    pair.client.hold();
    pair.client_commits();
    assert!(pair.relay.participating(CLIENT));
    assert_eq!(
        kinds(&pair.relay.naming(CLIENT)),
        [
            ("relevel", first),
            ("hint", first),
            ("marker", None),
            ("relevel", second),
            ("hint", second),
            ("marker", None),
        ]
    );
    assert_eq!(pair.loads, 2);
}

// P15: the commit resolves another pose for one seat. That seat alone is
// hinted again, on the same life, and the client settles there.
#[test]
fn p15_a_commit_that_moves_one_seats_pose_hints_that_seat_again_and_no_other() {
    let mut points = spawn_points(3);
    points[2]
        .key_values
        .insert("entity_class".into(), "scout".into());
    let mut pair = Pair::over(Relay::admitted(&[CLIENT, LATER]), points);
    pair.host_holds(LEVEL);
    let life = pair.life();
    let on_player_start = [CLIENT, LATER]
        .into_iter()
        .find(|client| pair.relay.placement(*client) == Some(1))
        .unwrap();
    let on_scout_start = CLIENT + LATER - on_player_start;
    assert_eq!(pair.relay.placement(on_scout_start), Some(2));
    let silent = pair.relay.naming(on_scout_start);

    pair.raise_player_eyes();
    pair.host_commits();
    assert_eq!(
        kinds(&pair.relay.naming(on_player_start)),
        [("relevel", life), ("hint", life), ("hint", life)]
    );
    let hints = pair.relay.hints(on_player_start);
    let raised = hints[1].eye[1] - hints[0].eye[1];
    assert!((raised - 0.1).abs() < 1e-4, "the new eye: {raised}");
    assert_eq!(pair.relay.naming(on_scout_start), silent, "bit-equal");
}

// P15: the first player's own differing pose is one warning, whatever seats
// were hinted again.
#[test]
fn p15_the_hosts_own_moved_pose_warns_once() {
    let mut pair = Pair::new(spawn_points(3));
    pair.host_holds(LEVEL);
    let capture = LogCapture::start();
    assert!(pair.relay.app.step_held_bundle(&ExitFlag::default()));
    pair.raise_player_eyes();
    pair.relay.app.commit_held_level_without_renderer();
    capture.assert_logged_once(log::Level::Warn, "the level settled toward");
}

// P3: the host's resend reaches a client that already settles from its first
// hint: its held pose moves, its deadline does not, and its first Running frame
// presents the latest.
#[test]
fn p3_a_resent_hint_moves_a_clients_hold_and_keeps_its_deadline() {
    let mut pair = Pair::new(spawn_points(3));
    pair.host_holds(LEVEL);
    pair.client_follows();
    pair.client.hold();
    let first = hint_pose(&pair.relay.hints(CLIENT)[0]);
    assert_pose(pair.client.held_pose(), first, "the first hint");
    let started = Instant::now() - Duration::from_millis(9_500);
    *pair.client.app.level_loads.settle_hold_mut().unwrap() = SettleHold::new(started);

    pair.raise_player_eyes();
    pair.host_commits();
    pair.client_follows();
    let hints = pair.relay.hints(CLIENT);
    assert_eq!(hints.len(), 2);
    let latest = hint_pose(&hints[1]);
    assert!(latest.position.distance(first.position) > 0.05);
    assert_pose(pair.client.held_pose(), latest, "the resent hint");

    pair.client
        .app
        .advance_settle(unsettled(1), started + SETTLE_TIMEOUT);
    assert!(pair.client.app.settle_release_decided(), "its own deadline");
    pair.client.app.commit_held_level_without_renderer();
    pair.client.assert_at(latest, "the first Running frame");
    assert_eq!(pair.loads, 1);
}

// P88: the client commits and declares its reveal while its host still settles.
// It is held, and the host's commit promotes it on what it already sent.
#[test]
fn p88_a_client_that_commits_before_its_host_is_held_then_promoted_by_the_hosts_commit() {
    let mut pair = Pair::new(spawn_points(3));
    pair.host_holds(LEVEL);
    pair.client_follows();
    pair.client.hold();
    pair.client_commits();
    pair.assert_host_still_holds();
    assert!(!pair.relay.participating(CLIENT));
    assert!(!pair.relay.server().is_closed(CLIENT), "held, not refused");
    assert!(matches!(
        pair.holding_cause(CLIENT),
        Some(HoldingCause::HostNotRevealed { .. })
    ));

    let life = pair.life();
    pair.host_commits();
    let pawn = pair.relay.pawn(CLIENT).expect("promoted with its pawn");
    pair.relay
        .assert_pawn_at_hint(pawn, &pair.relay.hints(CLIENT)[0]);
    assert_eq!(
        kinds(&pair.relay.naming(CLIENT)),
        [("relevel", life), ("hint", life), ("marker", None)]
    );
    pair.client_follows();
    assert_eq!(pair.loads, 1, "one load in all");
}

/// A client admitted while its host holds: its Relevel is admission's, and it
/// loads at once.
fn admitted_during_the_hold() -> (Pair, Option<u64>) {
    let mut pair = Pair::before_admission(spawn_points(3));
    pair.host_holds(LEVEL);
    let life = pair.life();
    pair.relay.admit(&[CLIENT]);
    pair.relay.settle();
    pair.assert_host_still_holds();
    assert_eq!(
        kinds(&pair.relay.naming(CLIENT)),
        [("relevel", life)],
        "no hint before the commit"
    );
    pair.client_follows();
    assert_eq!(pair.loads, 1);
    pair.client.hold();
    (pair, life)
}

// P44, the client commits first: on its stand-in pose, held. The host's commit
// sends its hint, which moves its view once before its pawn arms.
#[test]
fn p44_a_client_admitted_during_the_hold_that_commits_first_is_hinted_then_promoted() {
    let (mut pair, life) = admitted_during_the_hold();
    pair.client_commits();
    let stand_in = pair.client.first_spawn_pose();
    pair.client.assert_at(stand_in, "no hint yet");
    pair.assert_host_still_holds();
    assert!(!pair.relay.participating(CLIENT));

    pair.host_commits();
    assert!(pair.relay.participating(CLIENT));
    assert_eq!(
        kinds(&pair.relay.naming(CLIENT)),
        [("relevel", life), ("hint", life), ("marker", None)]
    );
    pair.client_follows();
    let hinted = hint_pose(&pair.relay.hints(CLIENT)[0]);
    assert!(hinted.position.distance(stand_in.position) > 1.0);
    pair.client.assert_at(hinted, "unarmed, it takes the hint");
    assert_eq!(pair.loads, 1);
}

// P44, the host commits first: the hint reaches a client still settling.
#[test]
fn p44_a_client_admitted_during_the_hold_that_commits_last_settles_at_its_hint() {
    let (mut pair, life) = admitted_during_the_hold();
    pair.host_commits();
    assert!(!pair.relay.participating(CLIENT), "it has not revealed");
    pair.client_follows();
    let hinted = hint_pose(&pair.relay.hints(CLIENT)[0]);
    assert_pose(pair.client.held_pose(), hinted, "still settling");

    pair.client_commits();
    assert!(pair.relay.participating(CLIENT));
    assert_eq!(
        kinds(&pair.relay.naming(CLIENT)),
        [("relevel", life), ("hint", life), ("marker", None)]
    );
    assert_eq!(pair.loads, 1);
}

// P91, no hint ever: a level with no `player_spawn`. The client settles and
// commits on its stand-in, and is promoted.
#[test]
fn p91_a_level_that_hints_no_one_settles_and_promotes_its_client_on_its_stand_in() {
    let mut pair = Pair::new(Vec::new());
    pair.host_holds(LEVEL);
    let life = pair.life();
    pair.client_follows();
    pair.client.hold();
    let stand_in = pair.client.held_pose();
    assert!(pair.client.app.level_loads.settle_hold().is_some());
    pair.client_commits();
    pair.client.assert_at(stand_in, "the stand-in");

    pair.host_commits();
    assert!(pair.relay.participating(CLIENT));
    assert_eq!(
        kinds(&pair.relay.naming(CLIENT)),
        [("relevel", life), ("marker", None)]
    );
    assert_eq!(pair.loads, 1);
}

// P91, a late one: the bundle is ready before the hint lands. The settle starts
// at once from the stand-in, and the hint moves it.
#[test]
fn p91_a_late_hint_moves_a_client_already_settling_from_its_stand_in() {
    let mut pair = Pair::new(spawn_points(3));
    pair.host_holds(LEVEL);
    let messages = pair.relay.forward(CLIENT);
    pair.client_drains(without_hints(&messages));
    pair.client.hold();
    let stand_in = pair.client.first_spawn_pose();
    assert_pose(pair.client.held_pose(), stand_in, "it settles at once");

    let hint = pair.relay.hints(CLIENT)[0].clone();
    pair.client_drains(vec![ServerControlMessage::SpawnPoseHint(hint.clone())]);
    assert_pose(pair.client.held_pose(), hint_pose(&hint), "the late hint");
    pair.assert_host_still_holds();
    pair.client.commit_edge();
    pair.client.assert_at(hint_pose(&hint), "committed there");
    assert_eq!((pair.loads, pair.relay.hints(CLIENT).len()), (1, 1));
}

type CancelRoute = (&'static str, fn(&mut App));

/// Each way a load that holds its bundle ends uncommitted on a live host.
fn cancel_routes() -> [CancelRoute; 4] {
    [
        ("an unload request", |app| {
            app.enqueue_level_request(LevelRequest::Unload);
            app.drain_level_requests();
            assert_eq!(app.boot_state, BootState::Frontend);
        }),
        ("a superseding load", |app| {
            app.begin_level_load(load_of(OTHER_LEVEL));
        }),
        ("a failure while held", |app| {
            app.finish_level_failure("a GPU error".into(), &ExitFlag::default());
        }),
        ("suspend", |app| {
            app.suspend_platform();
            app.reset_boot_state_after_suspend();
        }),
    ]
}

// P2. The client already committed and revealed the cancelled level, the worst
// case: nothing promotes it there, its start is free, and whoever is admitted
// before the next level is named nothing. The next load is a new life, loaded
// once by each.
#[test]
fn p2_a_level_cancelled_after_it_was_named_promotes_no_one_and_the_next_is_a_new_life() {
    for (route, cancel) in cancel_routes() {
        let mut pair = Pair::new(spawn_points(3));
        pair.host_holds(LEVEL);
        let cancelled = pair.life().unwrap();
        assert_eq!(pair.relay.placement(CLIENT), Some(1), "{route}");
        pair.client_follows();
        pair.client.hold();
        pair.client_commits();

        cancel(&mut pair.relay.app);
        pair.relay.settle();
        assert_eq!(pair.relay.placement(CLIENT), None, "{route}: its start");
        assert_eq!(pair.life(), None, "{route}");
        assert_eq!(pair.relay.app.published_level_identity, None, "{route}");
        assert!(!pair.relay.participating(CLIENT), "{route}");
        assert_eq!(
            pair.holding_cause(CLIENT),
            Some(HoldingCause::HostLevelAbsent),
            "{route}"
        );
        pair.relay.admit(&[LATER]);
        pair.relay.settle();
        assert!(!pair.relay.server().is_closed(LATER), "{route}: admitted");
        assert_eq!(pair.relay.naming(LATER), [], "{route}: no level to name");

        pair.host_holds(LEVEL);
        let next = pair.life();
        assert!(next > Some(cancelled), "{route}: a new life");
        assert_eq!(
            kinds(&pair.relay.naming(LATER)),
            [("relevel", next), ("hint", next)],
            "{route}"
        );
        // The reveal it made of the cancelled level never counts here.
        pair.host_commits();
        assert!(!pair.relay.participating(CLIENT), "{route}: a stale reveal");
        pair.client_follows();
        assert_eq!(pair.loads, 2, "{route}: one load a life");
        pair.client.hold();
        pair.client_commits();
        assert!(pair.relay.participating(CLIENT), "{route}");
        assert_eq!(
            kinds(&pair.relay.naming(CLIENT)),
            [
                ("relevel", Some(cancelled)),
                ("hint", Some(cancelled)),
                ("relevel", next),
                ("hint", next),
                ("marker", None),
            ],
            "{route}"
        );
    }
}

// P2 for a client still loading: the next Relevel names the same map, so the
// load under way serves it under the new life.
#[test]
fn p2_a_client_still_loading_the_cancelled_level_follows_the_next_relevel() {
    for (next_level, loads) in [(LEVEL, 1), (OTHER_LEVEL, 2)] {
        let mut pair = Pair::new(spawn_points(3));
        pair.host_holds(LEVEL);
        pair.client_follows();
        pair.host_holds(next_level);
        pair.host_commits();
        pair.client_follows();
        assert_eq!(pair.loads, loads, "{next_level}");
        pair.client.hold();
        pair.client_commits();
        assert!(pair.relay.participating(CLIENT), "{next_level}");
        assert_eq!(
            pair.client.app.followed_level_life(),
            pair.life(),
            "{next_level}"
        );
    }
}

// A suspend leaves its level where it was, with no unload: the resumed host's
// load is still named, hints included, when its bundle is ready.
#[test]
fn a_resumed_hosts_level_is_named_when_its_bundle_is_ready() {
    let mut pair = Pair::new(spawn_points(3));
    pair.host_holds(LEVEL);
    pair.host_commits();
    pair.relay.app.suspend_platform();
    pair.relay.app.reset_boot_state_after_suspend();
    assert!(pair.relay.app.level.is_some(), "nothing unloaded it");
    let before = pair.relay.naming(CLIENT).len();

    pair.host_holds(LEVEL);
    let life = pair.life();
    assert_eq!(
        kinds(&pair.relay.naming(CLIENT)[before..]),
        [("relevel", life), ("hint", life)]
    );
}

// Naming at bundle-ready is a host's, for a level it will play: off a host the
// commit's own net half runs, and a backdrop names no level at either.
#[test]
fn only_a_host_names_a_held_level_and_never_its_backdrop() {
    let points = spawn_points(3);
    let mut single = ClientView::single_player(points.clone());
    single.hold();
    assert_eq!(single.app.published_level_identity, None);

    let mut client = ClientView::new(points.clone());
    client.hold();
    assert_eq!(client.app.published_level_identity, None);
    client.commit_edge();
    assert!(client.app.published_level_identity.is_some());

    let mut pair = Pair::new(points);
    let session = pair.relay.app.session.as_mut().unwrap();
    session.modal_stack.registry_mut().register(
        "mainMenu",
        postretro_ui::demo::build_frontend_menu_descriptor(),
        postretro_ui::modal_stack::ScopeTier::Mod,
        false,
    );
    session.frontend = Some(postretro_scripting_core::runtime::Frontend {
        menu_tree: "mainMenu".to_string(),
        background_level: Some(LEVEL.to_string()),
        camera: super::super::spawn_pose_stand_in_fixtures::menu_camera(),
    });
    pair.relay.app.present_frontend_menu();
    pair.host_holds(LEVEL);
    pair.host_commits();
    assert_eq!(pair.relay.naming(CLIENT), []);
    assert_eq!(pair.life(), None);
    assert_eq!(pair.relay.placement(CLIENT), None);
}
