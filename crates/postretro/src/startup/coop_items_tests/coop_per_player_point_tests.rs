//! Points that hand one to each player: who still sees the item, who may have
//! it again, and what a player who leaves is remembered by.

use super::coop_dropped_weapon_tests::{KEPT_FOR_ITS_DROPPER, drop_here};
use super::*;

const AT: Spot = [160, 0];
const ALSO: Spot = [288, 0];

/// A point for each of `items` that hands one to each player, with `keys`.
fn one_each(items: &[(&str, Spot)], keys: &[(&str, &str)], characters: &[Option<u8>]) -> Coop {
    let mut map = room();
    for &(item, at) in items {
        add_point(&mut map, item, at, keys);
    }
    let source = mod_of(
        "{ loadout: [], slots: 2 }",
        "itemSpawns: { perPlayer: true }",
    );
    Coop::with(source, map, characters)
}

/// `who` steps to `at` and back out of reach.
pub(super) fn visit(coop: &mut Coop, who: usize, at: Spot) {
    coop.stand(who, at);
    coop.frames(ROUND_TRIP);
    coop.stand(who, ASIDE[who]);
    coop.frames(ROUND_TRIP);
}

#[test]
fn an_item_goes_for_its_taker_alone_and_is_there_for_whoever_joins_later() {
    let mut coop = one_each(&[("shell_box", AT)], &[], &[Some(1), Some(2)]);
    assert_eq!(coop.who_sees("shell_box", AT), [0, 1, 2]);
    visit(&mut coop, HOST, AT);
    assert_eq!(
        coop.who_sees("shell_box", AT),
        [1, 2],
        "off the host's screen"
    );
    visit(&mut coop, 1, AT);
    assert_eq!(coop.who_sees("shell_box", AT), [2]);
    for who in [HOST, 1] {
        visit(&mut coop, who, AT);
        assert_eq!(coop.carries(who, "shells").0, 8, "player {who} takes once");
    }

    let late = coop.join(Some(3));
    coop.frames(ROUND_TRIP);
    assert_eq!(coop.who_sees("shell_box", AT), [2, late]);
    visit(&mut coop, late, AT);
    assert_eq!(coop.carries(late, "shells").0, 8);

    // The same player, back from a dropped connection with a fresh engine.
    coop.leave(1);
    coop.rejoin(1);
    coop.frames(ROUND_TRIP);
    assert_eq!(coop.who_sees("shell_box", AT), [2]);
    visit(&mut coop, 1, AT);
    assert_eq!(coop.carries(1, "shells").0, 8);
    coop.assert_counts_agree("after a rejoin");
}

#[test]
fn a_released_seat_forgets_a_player_without_a_character_and_no_other() {
    let mut coop = one_each(&[("shell_box", AT)], &[], &[Some(1), None]);
    for who in [1, 2] {
        visit(&mut coop, who, AT);
        visit(&mut coop, who, AT);
        assert_eq!(coop.carries(who, "shells").0, 8, "player {who} takes once");
    }
    coop.leave(1);
    coop.leave(2);
    coop.frames(ROUND_TRIP);
    assert_eq!(coop.takes("shell_box"), 2, "both seats are kept");
    coop.outlast_the_holds();
    assert_eq!(coop.takes("shell_box"), 1);

    coop.rejoin(1);
    coop.rejoin(2);
    coop.frames(ROUND_TRIP);
    assert_eq!(coop.who_sees("shell_box", AT), [0, 2]);
    visit(&mut coop, 1, AT);
    visit(&mut coop, 2, AT);
    let shells = [1, 2].map(|who| coop.carries(who, "shells").0);
    assert_eq!(shells[1], 8);
    assert_eq!(coop.takes("shell_box"), 2);
}

#[test]
fn a_key_kept_in_an_unsaved_slot_can_be_taken_again_once_the_seat_that_held_it_is_gone() {
    let mut coop = one_each(&[("red_key", AT), ("shell_box", ALSO)], &[], &[Some(1)]);
    visit(&mut coop, 1, AT);
    visit(&mut coop, 1, ALSO);
    assert_eq!(coop.number(1, "keys.red"), 1.0);

    coop.leave(1);
    coop.rejoin(1);
    coop.frames(ROUND_TRIP);
    assert_eq!(coop.number(1, "keys.red"), 1.0, "their seat was kept");
    assert_eq!(coop.who_sees("red_key", AT), [0]);

    coop.leave(1);
    coop.outlast_the_holds();
    coop.rejoin(1);
    coop.frames(ROUND_TRIP);
    assert_eq!(coop.number(1, "keys.red"), 0.0);
    assert_eq!(coop.who_sees("red_key", AT), [0, 1]);
    assert_eq!(coop.who_sees("shell_box", ALSO), [0], "what was no key");
    visit(&mut coop, 1, AT);
    assert_eq!(coop.number(1, "keys.red"), 1.0);
}

#[test]
fn a_player_who_was_back_before_the_host_missed_them_has_taken_what_they_took() {
    let mut coop = one_each(&[("shell_box", AT), ("red_key", ALSO)], &[], &[Some(1)]);
    visit(&mut coop, 1, AT);
    visit(&mut coop, 1, ALSO);
    let old = coop.crash_and_rejoin(1);
    let seat = coop.seat(1);

    coop.find_dead(old);
    assert_eq!(coop.seat(1), seat, "they play on where they are");
    assert_eq!(coop.who_sees("shell_box", AT), [0]);
    assert_eq!(coop.number(1, "keys.red"), 0.0);
    let who_sees_key = coop.who_sees("red_key", ALSO);
    assert_eq!(who_sees_key, [0, 1], "theirs went with the old seat");
    visit(&mut coop, 1, AT);
    assert_eq!(coop.takes("shell_box"), 1);
}

// The new seat is held already as the old connection is found dead. It alone is
// theirs to come back to, and their own machine saves nothing of the old one.
#[test]
fn a_player_who_had_left_again_before_the_host_missed_them_comes_back_as_they_left() {
    let dir = tempfile::tempdir().unwrap();
    let mut coop = one_each(&[("shell_box", AT)], &[], &[]);
    let who = coop.join_saving(Some(1), Some(dir.path().to_path_buf()));
    coop.give(who, "cash", 50);
    let old = coop.crash_and_rejoin(who);
    let seat = coop.seat(who);
    coop.give(who, "cash", 7);
    visit(&mut coop, who, AT);
    coop.leave_with_their_character(who);
    coop.find_dead(old);

    let holds = |coop: &Coop| ["cash", "shells"].map(|name| coop.carries(who, name).0);
    coop.rejoin(who);
    coop.frames(ROUND_TRIP);
    assert_eq!(coop.seat(who), seat);
    assert_eq!(holds(&coop), [7, 8]);
    assert_eq!(coop.who_sees("shell_box", AT), [HOST]);

    coop.leave_with_their_character(who);
    coop.outlast_the_holds();
    coop.rejoin(who);
    coop.frames(ROUND_TRIP);
    assert_ne!(coop.seat(who), seat);
    assert_eq!(holds(&coop), [7, 8], "as their own machine saved it");
    assert_eq!(coop.who_sees("shell_box", AT), [HOST]);
}

#[test]
fn the_only_key_is_there_for_the_others_once_the_seat_that_held_it_is_gone() {
    let mut coop = one_each(&[("red_key", AT)], &[("per_player", "0")], &[Some(1)]);
    visit(&mut coop, 1, AT);
    assert!(coop.who_sees("red_key", AT).is_empty());

    coop.leave(1);
    coop.rejoin(1);
    coop.frames(ROUND_TRIP);
    assert_eq!(coop.number(1, "keys.red"), 1.0, "their seat was kept");
    assert!(coop.who_sees("red_key", AT).is_empty());

    coop.leave(1);
    coop.outlast_the_holds();
    coop.rejoin(1);
    coop.frames(ROUND_TRIP);
    assert_eq!(coop.who_sees("red_key", AT), [0, 1]);
    visit(&mut coop, HOST, AT);
    assert_eq!(coop.number(HOST, "keys.red"), 1.0);
}

#[test]
fn an_item_comes_back_for_each_taker_by_their_own_wait() {
    let keys = [("respawn_ms", "3000")];
    let mut coop = one_each(&[("shell_box", AT)], &keys, &[Some(1), Some(2)]);
    visit(&mut coop, 1, AT);
    visit(&mut coop, 2, AT);
    assert_eq!(coop.who_sees("shell_box", AT), [0]);
    coop.until("the first taker's is back", |coop| {
        coop.who_sees("shell_box", AT) == [0, 1]
    });
    coop.until("the second taker's is back", |coop| {
        coop.who_sees("shell_box", AT) == [0, 1, 2]
    });
    visit(&mut coop, 1, AT);
    assert_eq!(coop.carries(1, "shells").0, 16);
}

#[test]
fn two_players_who_press_together_each_buy_their_own() {
    let price = [("price", "50"), ("price_resource", "cash")];
    let mut coop = one_each(&[("medkit", AT)], &price, &[Some(1), Some(2)]);
    for who in [1, 2] {
        coop.give(who, "cash", 80);
        coop.set_health(who, 50.0);
        coop.face(who, AT);
    }
    for down in [true, false] {
        for who in [1, 2] {
            coop.set_key(who, KeyCode::KeyE, down);
        }
        coop.frames(4);
    }
    coop.frames(ROUND_TRIP);
    for who in [1, 2] {
        let paid = (coop.health(who), coop.carries(who, "cash").0);
        assert_eq!(paid, (75.0, 30), "player {who}");
    }
    assert_eq!(coop.who_sees("medkit", AT), [0]);
    coop.assert_counts_agree("two sales");
}

#[test]
fn a_weapon_from_such_a_point_goes_to_one_player_once_dropped() {
    let mut coop = one_each(&[("pistol", AT)], &[], &[Some(1), Some(2)]);
    coop.face(1, AT);
    coop.tap(1, KeyCode::KeyE);
    assert_eq!(coop.arms(1), ["pistol"]);
    assert_eq!(coop.who_sees("pistol", AT), [0, 2]);

    coop.stand(1, ALSO);
    coop.frames(ROUND_TRIP);
    coop.tap(1, KeyCode::KeyG);
    let lies = coop.spot_of(coop.dropped());
    coop.stand(1, ASIDE[1]);
    coop.frames(ROUND_TRIP);
    assert_eq!(coop.who_sees("pistol", lies), [0, 1, 2]);

    coop.face(2, lies);
    coop.tap(2, KeyCode::KeyE);
    assert_eq!(coop.arms(2), ["pistol"]);
    assert!(coop.who_sees("pistol", lies).is_empty());
    assert_eq!(coop.who_sees("pistol", AT), [0, 2], "the point's own");
}

#[test]
fn what_credits_everyone_is_gone_for_everyone_after_one_take() {
    let keys = [("per_player", "1")];
    let mut coop = one_each(&[("team_supply", AT)], &keys, &[Some(1)]);
    visit(&mut coop, 1, AT);
    assert!(coop.who_sees("team_supply", AT).is_empty());
    for who in [HOST, 1] {
        assert_eq!(coop.carries(who, "cash").0, 10);
    }
}

/// The host leaves the level with everyone, and comes back to it.
fn there_and_back(coop: &mut Coop) {
    coop.go_to(DESTINATION);
    coop.go_to(SOURCE);
}

// Who took from a point that keeps its takes is remembered past the level, on
// their own screen too.
#[test]
fn whoever_took_from_a_kept_point_finds_nothing_there_on_their_return() {
    let keys = [("keep_taken", "1")];
    let mut coop = one_each(&[("shell_box", AT)], &keys, &[Some(1), Some(2)]);
    visit(&mut coop, HOST, AT);
    visit(&mut coop, 1, AT);
    there_and_back(&mut coop);
    assert_eq!(coop.who_sees("shell_box", AT), [2]);
    for who in 0..=2 {
        visit(&mut coop, who, AT);
        assert_eq!(coop.carries(who, "shells").0, 8, "player {who} has one");
    }
}

// The host finds them out a level later, when only the run still knows what they
// did in this one.
#[test]
fn a_player_known_again_a_level_later_finds_what_they_did_before_it_was_theirs() {
    let mut map = room();
    let keys = [("per_player", "1"), ("keep_taken", "1")];
    add_point(&mut map, "shell_box", ALSO, &keys);
    let source = mod_of("{ loadout: [pistol], slots: 2 }", KEPT_FOR_ITS_DROPPER);
    let mut coop = Coop::with(source, map, &[Some(1)]);
    let old = coop.crash_and_rejoin(1);
    visit(&mut coop, 1, ALSO);
    let lies = drop_here(&mut coop, 1);
    coop.go_to(DESTINATION);
    coop.find_dead(old);
    coop.go_to(SOURCE);
    assert_eq!(coop.who_sees("shell_box", ALSO), [HOST]);
    assert_eq!(coop.who_sees("pistol", lies), [1]);
}

#[test]
fn a_return_fills_a_point_that_does_not_keep_its_takes() {
    let mut coop = one_each(&[("shell_box", AT)], &[], &[Some(1)]);
    visit(&mut coop, 1, AT);
    there_and_back(&mut coop);
    assert_eq!(coop.who_sees("shell_box", AT), [0, 1]);
}

// One take is all such a point gives, and nobody is its taker.
#[test]
fn a_kept_point_that_credited_everyone_is_empty_for_everyone_on_return() {
    let keys = [("keep_taken", "1")];
    let mut coop = one_each(&[("team_supply", AT)], &keys, &[Some(1)]);
    visit(&mut coop, 1, AT);
    there_and_back(&mut coop);
    assert!(coop.who_sees("team_supply", AT).is_empty());
    for who in [HOST, 1] {
        visit(&mut coop, who, AT);
        assert_eq!(coop.carries(who, "cash").0, 10);
    }
}

// Nothing but their seat says who they are, so the run knows them while it is
// kept, at whatever level it is then, and no longer.
#[test]
fn a_take_without_a_character_outlasts_the_level_as_long_as_their_seat() {
    let keys = [("keep_taken", "1")];
    let mut coop = one_each(&[("shell_box", AT)], &keys, &[Some(1), None]);
    visit(&mut coop, 2, AT);
    there_and_back(&mut coop);
    assert_eq!(coop.who_sees("shell_box", AT), [0, 1]);
    visit(&mut coop, 2, AT);
    assert_eq!(coop.carries(2, "shells").0, 8, "they take once");
    assert_eq!(coop.takes("shell_box"), 1);

    coop.go_to(DESTINATION);
    coop.leave(2);
    coop.outlast_the_holds();
    coop.friends.pop();
    coop.go_to(SOURCE);
    assert_eq!(coop.takes("shell_box"), 0);
}
