//! Two players step onto one selling plate in the same tick.

use super::*;

const SEEN: [&str; 4] = ["cash", "snacks", "sold", "denied"];

const PAIRS: [[Who; 2]; 2] = [
    [Who::Host, Who::Guest(NEAR)],
    [Who::Guest(NEAR), Who::Guest(FAR)],
];

/// `pair`, each holding the `cash` of their index, side by side on the plate `tag` for the one tick
/// that has just run.
fn step_on_together(tag: &str, pair: [Who; 2], cash: impl Fn(usize) -> u32) -> Party {
    let mut party = open(&[NEAR, FAR]);
    for (index, who) in pair.into_iter().enumerate() {
        hold(&party, who, "cash", cash(index));
        let side = Vec3::Z * (3.0 * index as f32 - 1.5);
        stand_at(&mut party, who, on_plate(tag) + side);
    }
    party.frame();
    party
}

#[test]
fn two_on_a_vending_plate_each_pay_for_their_own_on_one_tick() {
    for pair in PAIRS {
        let mut party = step_on_together("machine", pair, |_| 50);
        let each = [0, 1, 1, 0];
        let seen = pair.map(|who| counts(&party, who, SEEN));
        assert_eq!(seen, [each, each], "{pair:?}");

        party.frames(6);
        let after = pair.map(|who| counts(&party, who, SEEN));
        assert_eq!(
            after, seen,
            "{pair:?}: once a step, however long they stand"
        );
    }
}

#[test]
fn of_two_on_a_vending_plate_only_the_one_who_can_pay_is_supplied() {
    for pair in PAIRS {
        for short in [0, 1] {
            let party = step_on_together("machine", pair, |index| 50 - u32::from(index == short));
            let mut expected = [[0, 1, 1, 0]; 2];
            expected[short] = [49, 0, 0, 1];
            let seen = pair.map(|who| counts(&party, who, SEEN));
            assert_eq!(seen, expected, "{pair:?}, {short} short");
        }
    }
}

#[test]
fn two_on_a_plate_that_sells_once_cost_one_of_them_the_price() {
    for pair in PAIRS {
        let party = step_on_together("gate", pair, |_| 100);
        let seen = pair.map(|who| counts(&party, who, SEEN));
        let (paid, refused) = ([0, 0, 1, 0], [100, 0, 0, 1]);
        assert!(
            seen == [paid, refused] || seen == [refused, paid],
            "{pair:?}: {seen:?}"
        );
        assert_eq!(shared(&party, "stock.pass"), 1.0, "{pair:?}");
    }
}
