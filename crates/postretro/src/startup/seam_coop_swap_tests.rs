//! A party through a seamless seam: the host swaps, each guest crosses behind a
//! loading screen of its own, once, and they play on together. Whoever comes,
//! goes or dies on the way changes that for no one else.
//! See: context/lib/entity_model.md §7e (Seamless crossing) ·
//! context/lib/networking.md §Slot lifecycle

use postretro_net::harness::LinkConfig;
use postretro_net::wire;
use postretro_test_log_capture::LogCapture;

use super::lifecycle_test_fixtures::script_ctx;
use super::seam_doorway_test_fixtures::{INSIDE, OUTSIDE, arrives_from};
use super::seam_party_test_fixtures::*;
use super::seam_test_fixtures::*;
use super::spawn_pose_handoff_fixtures::Naming;
use super::*;
use crate::seam_transition::{Holder, Side, Viewer};
use crate::startup::LevelRequest;

const NEAR: u64 = 41;
const FAR: u64 = 42;
const LATE: u64 = 43;

/// How the party gets past the door.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Route {
    /// No loading screen for the host.
    Swap,
    /// The seam gave up on one.
    Fallback,
    /// As a classic seam crosses.
    Classic,
}

/// The host and `inside` go through the door by `route`, and everyone plays on.
fn cross(party: &mut Party, inside: &[u64], route: Route) {
    match route {
        Route::Swap => party.swap(inside),
        Route::Fallback => {
            party.wait(inside);
            party.outlast_the_wait();
        }
        Route::Classic => {
            party.reads_ahead = false;
            party.stand_in_the_door(inside);
            party.app().enqueue_level_request(LevelRequest::Seam {
                catalog_id: DESTINATION.into(),
                seam: DOOR.into(),
                held: None,
            });
            party.frame();
        }
    }
    party.until_all_play();
}

#[test]
fn each_guest_is_told_of_the_level_once_on_the_steppers_last_frame() {
    let mut party = Party::of(&[NEAR, FAR]);
    party.swap(&[NEAR]);
    let before = [NEAR, FAR].map(|id| party.relay.naming(id).len());
    let mut frames = 0;
    while party.relay.app.swap_under_way().is_some() {
        assert_eq!(party.relay.server().revealed_level(), None);
        for (id, before) in [NEAR, FAR].into_iter().zip(before) {
            assert_eq!(party.relay.naming(id).len(), before, "it is not whole");
            assert!(!party.relay.participating(id));
        }
        party.frame();
        frames += 1;
    }
    assert!(frames > 5, "{frames}");
    for (id, before) in [NEAR, FAR].into_iter().zip(before) {
        let naming = party.relay.naming(id).split_off(before);
        assert!(
            matches!(naming[..], [Naming::Relevel(life), Naming::Hint(ref hint)]
                if hint.level_life == Some(life)),
            "on that very frame: {naming:?}"
        );
    }
    party.until_all_play();
    party.assert_together("a swap");
    party.assert_arrived(NEAR, beside_the_host(0), "a swap");
    for (id, before) in [NEAR, FAR].into_iter().zip(before) {
        let naming = party.relay.naming(id).split_off(before);
        assert_eq!(naming.len(), 3, "and only let in since: {naming:?}");
        assert_eq!(naming[2], Naming::Marker);
        assert_eq!(party.guest(id).loads, [SOURCE, DESTINATION]);
    }
}

#[test]
fn a_party_crosses_whole_over_a_link_that_delays_and_loses() {
    for seed in 0..6 {
        let mut party = Party::of(&[NEAR, FAR]);
        for id in [NEAR, FAR] {
            let link = LinkConfig {
                delay: 60,
                jitter: 90,
                loss_probability: 0.2,
                seed: seed * 2 + id,
            };
            party.relay.condition(id, link);
        }
        party.swap(&[NEAR]);
        party.until_all_play();
        party.assert_together(&format!("seed {seed}"));
        party.assert_arrived(NEAR, beside_the_host(0), &format!("seed {seed}"));
    }
}

/// What a guest does on the way.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Does {
    Leaves,
    /// Leaves, and is back on a new connection.
    Rejoins,
    /// One more comes.
    Joins,
    Dies,
}

/// When it does.
#[derive(Debug, Clone, Copy, PartialEq)]
enum When {
    WhileTheSeamWaits,
    AsTheHostSwaps,
    WhileTheStepperRuns,
    WhileTheHostLoads,
}

#[test]
fn whoever_comes_goes_or_dies_on_the_way_changes_it_for_no_one_else() {
    use Does::*;
    use When::*;
    let cases = [
        (WhileTheSeamWaits, &[Leaves, Rejoins, Joins, Dies][..]),
        (AsTheHostSwaps, &[Leaves, Rejoins, Joins, Dies]),
        // Their pawns went with the level left.
        (WhileTheStepperRuns, &[Leaves, Rejoins, Joins]),
        (WhileTheHostLoads, &[Leaves, Rejoins, Joins]),
    ];
    for (when, does) in cases {
        for &does in does {
            let what = format!("one {does:?} {when:?}");
            let mut party = Party::of(&[NEAR, FAR]);
            match when {
                WhileTheSeamWaits => party.wait(&[NEAR, FAR]),
                AsTheHostSwaps => {
                    party.stand_in_the_door(&[NEAR, FAR]);
                    party.until("a queued swap", |party| {
                        party.relay.app.seam_transition.swap_queued()
                    });
                }
                WhileTheStepperRuns => {
                    party.swap(&[NEAR, FAR]);
                    party.frame();
                }
                WhileTheHostLoads => {
                    party.wait(&[NEAR, FAR]);
                    party.outlast_the_wait();
                }
            }
            match does {
                Leaves => party.leave(NEAR),
                Rejoins => {
                    party.leave(NEAR);
                    party.join_as(LATE, NEAR);
                }
                Joins => party.join(LATE),
                Dies => {
                    let pawn = party.relay.pawn(NEAR).unwrap();
                    party.wound(pawn, 0.0);
                }
            }
            party.frames(3);
            party.reads_ahead = true;
            party.until_all_play_at(DESTINATION);
            party.assert_together(&what);
            party.assert_arrived(FAR, beside_the_host(1), &what);
            // Whoever had not come back in time still comes through the door.
            if does == Rejoins && matches!(when, WhileTheStepperRuns | WhileTheHostLoads) {
                party.assert_arrived(LATE, beside_the_host(0), &what);
            }
        }
    }
}

#[test]
fn a_guest_admitted_while_the_stepper_runs_is_told_on_its_last_frame_and_loads_once() {
    let mut party = Party::of(&[NEAR]);
    party.swap(&[NEAR]);
    party.join(LATE);
    let mut seated = false;
    while party.relay.app.swap_under_way().is_some() {
        seated |= party.relay.seat(LATE).is_some();
        assert_eq!(party.relay.naming(LATE), []);
        party.frame();
    }
    assert!(seated, "it was admitted in time");
    let naming = party.relay.naming(LATE);
    assert!(
        matches!(naming[..], [Naming::Relevel(_), Naming::Hint(_)]),
        "{naming:?}"
    );
    party.until_all_play();
    party.assert_together("one joined");
    assert_eq!(party.guest(LATE).loads, [DESTINATION]);
}

#[test]
fn a_level_given_up_before_it_is_whole_is_named_to_no_guest() {
    let mut party = Party::of(&[NEAR]);
    party.swap(&[NEAR]);
    party.frame();
    let before = party.relay.naming(NEAR).len();
    let next = LevelRequest::Load(LevelSource::Catalog(THIRD.into()));
    party.app().enqueue_level_request(next);
    party.until_all_play();
    assert_eq!(party.relay.naming(NEAR).len(), before + 3);
    assert_eq!(party.guest(NEAR).loads, [SOURCE, THIRD]);

    let mut party = Party::of(&[NEAR]);
    party.swap(&[NEAR]);
    party.frame();
    let before = party.relay.naming(NEAR);
    party.app().suspend_platform();
    party.relay.world_less = true;
    party.relay.settle();
    assert_eq!(party.relay.naming(NEAR), before);
}

// Seat 0's is the host's own, and no message carries it.
#[test]
fn each_guests_loadout_reaches_it_once_as_a_classic_crossing_sends_it() {
    for route in [Route::Classic, Route::Fallback, Route::Swap] {
        let mut party = Party::of(&[NEAR, FAR]);
        let host = local_pawn(&party.relay.app);
        party.wound(host, 50.0);
        let carried = [(NEAR, 37.0), (FAR, 61.0)];
        for (id, health) in carried {
            party.wound(party.relay.pawn(id).unwrap(), health);
        }
        let before = carried.map(|(id, _)| party.loadouts(id).len());
        cross(&mut party, &[NEAR], route);
        party.assert_together(&format!("{route:?}"));
        for ((id, health), before) in carried.into_iter().zip(before) {
            let sent = party.loadouts(id).split_off(before);
            let healths: Vec<_> = sent.iter().map(|loadout| loadout.health_centi).collect();
            assert_eq!(healths, [Some(health as i32 * 100)], "{route:?}: {id}");
            let pawn = party.relay.pawn(id).unwrap();
            assert_eq!(
                party.health(pawn),
                health,
                "{route:?}: {id} plays on with it"
            );
        }
        let host = local_pawn(&party.relay.app);
        assert_eq!(party.health(host), 50.0, "{route:?}");
    }
}

// A guest crosses as behind a loading screen, so what a mod wrote on them ends
// with the level.
#[test]
fn a_mods_numbers_cross_with_the_host_and_with_no_guest() {
    for (route, hosts) in [(Route::Swap, Some(3.0)), (Route::Classic, None)] {
        let mut party = Party::of(&[NEAR]);
        let players = |party: &Party| {
            let guest = party.relay.pawn(NEAR).unwrap();
            [local_pawn(&party.relay.app), guest]
        };
        for player in players(&party) {
            let ctx = script_ctx(&party.relay.app);
            let mut registry = ctx.registry.borrow_mut();
            registry.entity_state_mut(player).unwrap().set("hits", 3.0);
        }
        cross(&mut party, &[NEAR], route);
        let ctx = script_ctx(&party.relay.app);
        let hits = players(&party).map(|player| {
            let mut registry = ctx.registry.borrow_mut();
            registry.entity_state_mut(player).unwrap().get_opt("hits")
        });
        assert_eq!(hits, [hosts, None], "{route:?}");
    }
}

// The level clock starts again with the level. A guest who read the old one
// would land what `levelLoad` waits for at the wrong time.
#[test]
fn no_guest_reads_the_clock_of_the_level_left_behind() {
    let mut party = Party::of(&[NEAR]);
    let clock = |party: &Party| {
        let session = party.relay.app.session.as_ref().unwrap();
        session.scripting.scheduler.level_tick()
    };
    party.frames(120);
    assert!(clock(&party) > 120);
    party.swap(&[NEAR]);
    party.relay.client(NEAR).drain_snapshots();
    let mut read = Vec::new();
    for _ in 0..200 {
        party.frame();
        let whole = party.relay.app.swap_under_way().is_none();
        for snapshot in party.relay.client(NEAR).drain_snapshots() {
            assert!(whole, "nothing is sent of a level that is not whole");
            let raw: wire::RawSnapshotMessage = wire::decode(&snapshot).unwrap();
            assert!(u64::from(raw.level_tick) <= clock(&party));
            read.push(raw.level_tick);
        }
    }
    assert!(read.len() > 10, "it plays: {read:?}");
    assert!(read.is_sorted() && read[0] < 120, "{read:?}");
}

#[test]
fn a_guest_near_the_door_alone_loads_the_next_level() {
    let mut party = Party::of(&[NEAR]);
    party.frames(10);
    assert_eq!(party.relay.app.seam_transition.prefetch(), None);
    // Clear of the seam, in the room it reaches into.
    party.stand(NEAR, INSIDE + Vec3::new(-4.5, 0.0, 6.0));
    party.until_held();
    assert!(!party.relay.app.seam_transition.wait_open());
    assert_eq!(party.guest(NEAR).loads, [SOURCE], "the host alone loads it");
}

#[test]
fn a_guest_alone_in_the_seam_takes_the_host_along() {
    let mut party = Party::of(&[NEAR, FAR]);
    party.stand(NEAR, INSIDE);
    party.until_all_play_at(DESTINATION);
    party.assert_together("a guest led");
    party.assert_arrived(NEAR, INSIDE, "a guest led");
    let host = local_pawn(&party.relay.app);
    assert!(party.position(host).distance(arrives_from(INSIDE)) > 10.0);
}

// Between frames the host's guests stand a few ticks behind, where it draws
// them: still short of the seam they have just stepped into.
#[test]
fn a_guest_who_steps_into_the_seam_alone_crosses_from_there() {
    let (short, in_it) = (INSIDE - Vec3::X * 5.6, INSIDE - Vec3::X * 5.2);
    for levels in [classic as Levels, level] {
        let mut party = Party::among(levels, &[NEAR]);
        party.stand(NEAR, short);
        party.frames(30);
        assert_eq!(party.guest(NEAR).loads, [SOURCE], "short of it");

        party.stand(NEAR, in_it);
        party.until_all_play_at(DESTINATION);
        party.assert_together("they stepped in");
        party.assert_arrived(NEAR, in_it, "they stepped in");
    }
}

#[test]
fn a_guest_who_sees_past_the_seam_holds_the_swap_until_they_do_not() {
    let mut party = Party::of(&[NEAR]);
    party.split_the_door_at(23.0);
    party.stand_host(INSIDE);
    party.stand(NEAR, Vec3::new(24.2, 1.2, 1.0));
    party.until_held();
    party.frames(20);
    let sees = Holder::Eye {
        viewer: Viewer::Remote(party.seat(NEAR)),
        side: Side::Running,
    };
    assert_eq!(party.relay.app.seam_transition.wait_holders(), [sees]);
    assert_eq!(party.guest(NEAR).loads, [SOURCE]);

    party.stand(NEAR, beside_the_host(0));
    party.until_all_play_at(DESTINATION);
    party.assert_together("they looked away");
}

#[test]
fn a_dead_guest_waits_on_in_the_seam_and_a_respawn_outside_it_ends_the_wait() {
    let mut party = Party::of(&[NEAR]);
    party.reads_ahead = false;
    party.stand(NEAR, INSIDE);
    party.until("a wait", |party| {
        party.relay.app.seam_transition.wait_open()
    });
    let wait = party.relay.app.seam_transition.wait();
    let pawn = party.relay.pawn(NEAR).unwrap();
    party.wound(pawn, 0.0);
    party.frames(10);
    let goes_on = party.relay.app.seam_transition.wait();
    assert!(goes_on > wait, "{goes_on:?} after {wait:?}");
    party.stand(NEAR, OUTSIDE + Vec3::Z * 3.0);
    party.wound(pawn, FULL);
    party.frames(2);
    assert!(!party.relay.app.seam_transition.wait_open());
    assert_eq!(party.guest(NEAR).loads, [SOURCE]);
}

// The verb runs after the frame's evaluation passed for the guest alone.
#[test]
fn a_session_ended_on_the_frame_of_a_guests_swap_crosses_only_a_host_who_is_inside() {
    for (host_at, runs) in [(OUTSIDE, SOURCE), (INSIDE - Vec3::X * 3.0, DESTINATION)] {
        let mut party = Party::of(&[NEAR]);
        party.stand_host(host_at);
        party.stand(NEAR, INSIDE);
        party.until("a swap is queued", |party| {
            party.relay.app.seam_transition.swap_queued()
        });
        let app = party.app();
        app.end_session();
        app.change_levels();
        assert_eq!(app.running_level_identity(), identity(runs));
        assert_eq!(app.boot_state, BootState::Running);
        assert!(!app.seam_transition.swap_queued());
    }
}

const BLOCKED: &str = "seam `door` arrival blocked";
const GIVES_UP: &str = "crosses behind a loading screen";

#[test]
fn a_wall_where_the_host_arrives_holds_the_party_and_then_all_cross_by_a_loading_screen() {
    let log = LogCapture::start();
    let mut party = Party::among(walled, &[NEAR]);
    party.stand_host(INSIDE);
    let clear = INSIDE - Vec3::X * 3.0;
    party.stand(NEAR, clear);
    party.until_held();
    party.frames(10);
    let holders = party.relay.app.seam_transition.wait_holders();
    assert_eq!(holders, [Holder::BlockedArrival]);
    log.assert_not_logged(log::Level::Warn, GIVES_UP);

    party.outlast_the_wait();
    party.until_all_play();
    party.assert_together("it gave up");
    party.assert_arrived(NEAR, clear, "it gave up");
    let host = local_pawn(&party.relay.app);
    assert!(party.position(host).distance(arrives_from(INSIDE)) > 10.0);
    log.assert_logged_once(log::Level::Warn, GIVES_UP);
}

#[test]
fn a_wall_where_a_guest_arrives_holds_nobody_and_they_take_a_start() {
    let log = LogCapture::start();
    let mut party = Party::among(walled, &[NEAR, FAR]);
    let clear = INSIDE - Vec3::X * 3.0;
    party.stand_host(clear);
    party.stand(NEAR, INSIDE);
    party.until("the guests are told where they arrive", |party| {
        let app = &party.relay.app;
        app.running_level_identity() == identity(DESTINATION) && app.swap_under_way().is_none()
    });
    log.assert_logged_once(log::Level::Warn, BLOCKED);
    assert!(party.relay.pawn(NEAR).is_none(), "they still load");
    party.until_all_play_at(DESTINATION);
    party.assert_together("a guest was blocked");
    let host = local_pawn(&party.relay.app);
    assert!(party.position(host).distance(arrives_from(clear)) < 0.1);
    let pawn = party.relay.pawn(NEAR).unwrap();
    assert!(party.position(pawn).distance(arrives_from(INSIDE)) > 10.0);
    log.assert_logged_once(log::Level::Warn, BLOCKED);
    log.assert_not_logged(log::Level::Warn, GIVES_UP);
}

// Guests load while the host plays on: a host who has walked onto the spot one
// will arrive at is gone from it by then.
#[test]
fn a_host_who_crosses_a_guests_spot_while_they_load_takes_it_from_nobody() {
    let log = LogCapture::start();
    let mut party = Party::of(&[NEAR]);
    party.swap(&[NEAR]);
    let from = beside_the_host(0);
    party.stand_host(arrives_from(from));
    party.until("the guest is told where they arrive", |party| {
        party.relay.app.swap_under_way().is_none()
    });
    assert!(party.relay.pawn(NEAR).is_none(), "they still load");
    party.stand_host(arrives_from(INSIDE));
    party.until_all_play();
    party.assert_together("the host walked on");
    party.assert_arrived(NEAR, from, "the host walked on");
    log.assert_not_logged(log::Level::Warn, BLOCKED);
}

// The frame that names the level hashes none of it: it says what the load's
// worker made of its collision.
#[test]
fn a_swapped_level_is_named_by_the_digest_its_load_brought() {
    let mut party = Party::of(&[NEAR]);
    party.stand_in_the_door(&[NEAR]);
    party.until_held();
    let held = party.app().level_loads.held_bundle_mut().unwrap();
    held.collision.content_digest = [7; 32];
    party.until("the guest loads what the host plays", |party| {
        party.relay.app.swap_under_way().is_none()
            && party.guest(NEAR).runs() == Some(identity(DESTINATION))
    });
    party.frames(24);
    assert!(party.relay.pawn(NEAR).is_none(), "their level is another");
}
