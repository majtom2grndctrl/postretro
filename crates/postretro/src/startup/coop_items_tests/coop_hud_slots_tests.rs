//! What a player's own screen has to draw a loadout, a charge bar and a shelf
//! with: the same on the host and on a guest.

use super::*;

const GUN: Spot = [160, 0];
const STRAP: Spot = [288, 0];
const BELT: Spot = [416, 0];

const EACH: (&str, &str) = ("per_player", "1");

/// Carried weapons and the limit on them, as `who`'s screen has them.
fn weapon_slots(coop: &Coop, who: usize) -> [f32; 2] {
    ["player.weaponSlots.current", "player.weaponSlots.max"].map(|slot| coop.number(who, slot))
}

#[test]
fn weapon_slots_and_the_charge_bar_follow_pickups_and_upgrades() {
    let mut map = room();
    for (item, at) in [("shotgun", GUN), ("strap", STRAP), ("belt", BELT)] {
        add_point(&mut map, item, at, &[EACH]);
    }
    let source = mod_of(
        "{ loadout: [pistol], slots: read(skills.straps).plus(2) }",
        "",
    );
    let mut coop = Coop::with(source, map, &[Some(1)]);
    for who in [HOST, 1] {
        assert_eq!(weapon_slots(&coop, who), [1.0, 2.0], "player {who}");
        assert_eq!(coop.slot(who, "player.ammoReserveMax"), None, "a pistol");

        coop.face(who, GUN);
        coop.tap(who, KeyCode::KeyE);
        assert_eq!(weapon_slots(&coop, who), [2.0, 2.0], "player {who}");
        coop.stand(who, STRAP);
        coop.frames(ROUND_TRIP);
        assert_eq!(weapon_slots(&coop, who), [2.0, 3.0], "player {who}");

        coop.tap(who, KeyCode::Digit2);
        coop.frames(ROUND_TRIP);
        assert_eq!(coop.in_hand(who).0, "shotgun");
        coop.give(who, "shells", 30);
        coop.frames(ROUND_TRIP);
        let bar = |coop: &Coop| {
            ["player.ammoReserve", "player.ammoReserveMax"].map(|slot| coop.number(who, slot))
        };
        assert_eq!(bar(&coop), [30.0, 50.0], "player {who}");
        coop.stand(who, BELT);
        coop.frames(ROUND_TRIP);
        assert_eq!(bar(&coop), [30.0, 60.0], "player {who}");
        coop.stand(who, ASIDE[who]);
    }
    coop.frames(ROUND_TRIP);
    coop.assert_counts_agree("with a belt each");
}

#[test]
fn a_priced_weapon_reads_the_same_for_a_press_and_for_a_trade() {
    let mut map = room();
    let price = [EACH, ("price", "30"), ("price_resource", "cash")];
    add_point(&mut map, "shotgun", GUN, &price);
    let source = mod_of(r#"{ loadout: [pistol], slots: 1, whenFull: "trade" }"#, "");
    let mut coop = Coop::with(source, map, &[Some(1)]);
    for who in [HOST, 1] {
        coop.face(who, GUN);
        assert_eq!(coop.action(who), ("item".into(), "shotgun".into()));
        assert!(coop.flag(who, "player.action.trades"));
        assert!(coop.flag(who, "player.trade.available"));
        for press in ["action", "trade"] {
            let of = |part: &str| format!("player.{press}.{part}");
            assert_eq!(coop.text(who, &of("label")), "Shotgun", "player {who}");
            assert_eq!(coop.number(who, &of("price")), 30.0, "player {who}");
            assert_eq!(coop.text(who, &of("priceResource")), "cash");
        }
        coop.stand(who, ASIDE[who]);
        coop.frames(ROUND_TRIP);
        assert!(!coop.flag(who, "player.trade.available"));
    }
}
