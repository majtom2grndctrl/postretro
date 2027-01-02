//! One item and several players who could have it.

use super::*;

const BOX: Spot = [160, 0];
const SUPPLY: Spot = [288, 0];
/// Where two players stand on one item together.
const SIDES: [i32; 2] = [-12, 12];

fn supplied(characters: &[Option<u8>]) -> Coop {
    let mut map = room();
    add_point(&mut map, "shell_box", BOX, &[]);
    add_point(&mut map, "team_supply", SUPPLY, &[]);
    Coop::with(mod_of("{ loadout: [], slots: 2 }", ""), map, characters)
}

fn stand_together(coop: &mut Coop, at: Spot) {
    for (who, side) in SIDES.into_iter().enumerate() {
        coop.stand(who, [at[0], at[1] + side]);
    }
}

#[test]
fn two_players_on_one_tick_get_one_take_of_one_item() {
    let mut coop = supplied(&[Some(1)]);
    assert_eq!(coop.who_sees("shell_box", BOX), [0, 1]);
    stand_together(&mut coop, BOX);
    coop.frames(ROUND_TRIP);

    let mut shells = [0, 1].map(|who| coop.carries(who, "shells").0);
    shells.sort_unstable();
    assert_eq!(shells, [0, 8]);
    assert_eq!(coop.takes("shell_box"), 1);
    assert!(coop.who_sees("shell_box", BOX).is_empty());
    coop.assert_counts_agree("one box between two");
}

#[test]
fn a_supply_for_everyone_credits_each_once_up_to_their_limit() {
    // Either the one who touches it is at their limit, or a teammate is.
    for full in [HOST, 1] {
        let mut coop = supplied(&[Some(1)]);
        let short = 1 - full;
        coop.give(full, "shells", 50);
        coop.set_health(full, 100.0);
        coop.set_health(short, 50.0);
        stand_together(&mut coop, SUPPLY);
        coop.frames(ROUND_TRIP);

        for who in [HOST, 1] {
            assert_eq!(coop.carries(who, "cash").0, 10, "player {who}, {full} full");
        }
        assert_eq!(coop.carries(full, "shells").0, 50);
        assert_eq!(coop.carries(short, "shells").0, 8);
        assert_eq!(coop.health(short), 75.0);
        assert!(coop.who_sees("team_supply", SUPPLY).is_empty());
        coop.assert_counts_agree("a supply for everyone");
    }
}

#[test]
fn a_supply_nobody_can_use_stays() {
    let mut coop = supplied(&[Some(1)]);
    for who in [HOST, 1] {
        coop.give(who, "shells", 50);
        coop.give(who, "cash", 999);
    }
    coop.stand(HOST, SUPPLY);
    coop.frames(ROUND_TRIP);
    assert_eq!(coop.who_sees("team_supply", SUPPLY), [0, 1]);
}

#[test]
fn a_dead_teammate_gets_the_cash_and_shells_of_a_supply_and_no_health() {
    let mut coop = supplied(&[Some(1), Some(2)]);
    coop.set_health(2, 0.0);
    coop.stand(1, SUPPLY);
    coop.until("the supply is taken", |coop| coop.takes("team_supply") == 1);
    let got = ["cash", "shells"].map(|resource| coop.carries(2, resource).0);
    assert_eq!((got, coop.health(2)), ([10, 8], 0.0));
}
