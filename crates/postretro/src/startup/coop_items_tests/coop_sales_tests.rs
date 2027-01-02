//! Sales a guest is part of: who pays, who gets, who is refused, and what each
//! screen then says.

use log::Level;
use postretro_foundation::asks::Ask;
use postretro_test_log_capture::LogCapture;

use super::super::menu_ask_tests::{press_at, shown_numbers};
use super::*;

const MACHINE: Spot = [160, 0];

fn beside(transaction: &str, characters: &[Option<u8>]) -> Coop {
    let mut map = room();
    add_machine(&mut map, transaction, "touch", MACHINE);
    Coop::with(mod_of("{ loadout: [], slots: 2 }", ""), map, characters)
}

#[test]
fn of_two_on_one_machine_the_one_with_cash_buys_and_the_other_alone_is_refused() {
    let mut coop = beside("vend", &[Some(1), Some(2)]);
    coop.give(1, "cash", 50);
    coop.frames(ROUND_TRIP);
    for who in [1, 2] {
        coop.stand(who, MACHINE);
    }
    coop.frames(ROUND_TRIP);
    let counts = |who: usize| ["cash", "shells", "buzzed"].map(|name| coop.carries(who, name).0);
    assert_eq!(counts(1), [0, 8, 0]);
    assert_eq!(counts(2), [0, 0, 1]);
    assert_eq!(counts(HOST), [0, 0, 0]);
    coop.assert_counts_agree("one sale and one refusal");
}

#[test]
fn a_shared_pool_pays_once_for_everyone_and_every_screen_shows_it() {
    let mut coop = beside("teamOrder", &[Some(1), Some(2)]);
    // A third order finds less in the pool than it asks for.
    for (buyer, pool, shells) in [(1, 60.0, 8), (2, 20.0, 16), (1, 20.0, 16)] {
        coop.stand(buyer, MACHINE);
        coop.frames(ROUND_TRIP);
        coop.stand(buyer, ASIDE[buyer]);
        coop.frames(ROUND_TRIP);
        for who in 0..=2 {
            assert_eq!(coop.number(who, "pool.scrap"), pool, "player {who}");
            assert_eq!(coop.carries(who, "shells").0, shells, "player {who}");
        }
        coop.assert_counts_agree("a team order");
    }
    let buzzed = [1, 2].map(|who| coop.number(who, "player.resource.buzzed"));
    assert_eq!(buzzed, [1.0, 0.0], "only whoever asked hears no");
}

#[test]
fn a_team_heal_that_would_help_only_a_player_at_zero_health_sells_nothing() {
    let mut coop = beside("teamHeal", &[Some(1), Some(2)]);
    coop.set_health(2, 0.0);
    for (health, pool) in [(100.0, 100.0), (60.0, 60.0)] {
        coop.set_health(1, health);
        coop.stand(1, MACHINE);
        coop.frames(ROUND_TRIP);
        coop.stand(1, ASIDE[1]);
        coop.frames(ROUND_TRIP);
        for who in 0..=2 {
            assert_eq!(coop.number(who, "pool.scrap"), pool, "player {who}");
        }
        assert_eq!(coop.number(1, "player.resource.buzzed"), 1.0);
        assert_eq!(coop.number(1, "player.health"), 100.0);
        assert_eq!(coop.number(2, "player.health"), 0.0, "never revived");
    }
}

#[test]
fn a_menus_price_follows_its_readers_own_level_and_the_host_refuses_past_the_last() {
    let source = mod_of("{ loadout: [], slots: 2 }", "");
    let mut coop = Coop::with(source, room(), &[Some(1), Some(2)]);
    coop.give(1, "cash", 350);
    coop.frames(ROUND_TRIP);
    for (price, left, next) in [("100", 250, "200"), ("200", 50, "300")] {
        assert_eq!(shown_numbers(coop.app(1), "gym"), price);
        press_at(coop.app(1), "gym", "raiseVigor");
        coop.frames(ROUND_TRIP);
        assert_eq!(coop.carries(1, "cash").0, left);
        assert_eq!(shown_numbers(coop.app(1), "gym"), next, "paid {price}");
        for who in [HOST, 2] {
            assert_eq!(shown_numbers(coop.app(who), "gym"), "100", "player {who}");
        }
    }

    coop.set_own(1, "skills.vigor", 10.0);
    coop.give(1, "cash", 999);
    coop.frames(ROUND_TRIP);
    press_at(coop.app(1), "gym", "raiseVigor");
    coop.frames(ROUND_TRIP);
    assert_eq!(coop.carries(1, "cash").0, 999, "the last there is");
    assert_eq!(coop.number(1, "player.resource.buzzed"), 1.0);
}

#[test]
fn what_a_friend_asks_for_before_the_host_lets_them_in_warns_once_and_is_not_sent() {
    let coop = Coop::hosting(mod_of("{ loadout: [pistol] }", ""), room());
    let mut friend = coop.friend_joining(Some(1), None);
    let log = LogCapture::start();
    for _ in 0..3 {
        friend.guest.view.app.raise_ask(Ask::transaction("vend"));
    }
    log.assert_logged_once(Level::Warn, "transaction `vend` sold nothing");
}
