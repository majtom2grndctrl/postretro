//! What a guest's own keys take, trade and revive, in the host's world.

use super::*;

const GUN: Spot = [160, 0];
const KIT: Spot = [160, 24];
const LEAVE: &str = "{ loadout: [pistol], slots: 1 }";
const TRADE: &str = r#"{ loadout: [pistol], slots: 1, whenFull: "trade" }"#;

fn nothing() -> (String, String) {
    ("none".into(), String::new())
}

/// A shotgun and a medkit side by side, and two guests who can fall.
fn armory(inventory: &str) -> Coop {
    let mut map = room();
    add_point(&mut map, "shotgun", GUN, &[]);
    add_point(&mut map, "medkit", KIT, &[]);
    let source = mod_ending(&format!(
        "export default defineMod({{ ...base, entities: [...items, body({inventory}, {STATES_TS})] }});"
    ));
    Coop::with(source, map, &[Some(1), Some(2)])
}

#[test]
fn a_guests_use_trades_where_the_mod_says_so_and_trades_back() {
    let mut coop = armory(TRADE);
    coop.face(1, GUN);
    assert!(coop.flag(1, "player.action.trades"));
    coop.tap(1, KeyCode::KeyE);
    assert_eq!(coop.arms(1), ["shotgun"]);
    let pistol = coop.spot_of(coop.dropped());
    assert_eq!(coop.who_sees("pistol", pistol), [0, 1, 2]);

    coop.face(1, pistol);
    coop.tap(1, KeyCode::KeyE);
    assert_eq!(coop.arms(1), ["pistol"]);
    assert!(coop.who_sees("pistol", pistol).is_empty());
}

#[test]
fn a_guests_use_leaves_a_weapon_that_does_not_fit_and_trade_takes_it() {
    let mut coop = armory(LEAVE);
    coop.face(1, GUN);
    assert_eq!(coop.action(1), nothing());
    assert!(coop.flag(1, "player.trade.available"));
    assert_eq!(coop.text(1, "player.trade.label"), "Shotgun");
    coop.tap(1, KeyCode::KeyE);
    assert_eq!(coop.arms(1), ["pistol"]);
    coop.tap(1, KeyCode::KeyT);
    assert_eq!(coop.arms(1), ["shotgun"]);
    assert_eq!(coop.dropped_count(), 1);
}

/// Well past the second after which a guest tells the host what is in their hand.
const RESYNCED: usize = 120;

/// What `who` carries and holds, on their own screen and in the host's world,
/// then and once the two have had time to settle.
#[track_caller]
fn assert_holds(coop: &mut Coop, who: usize, arms: [&str; 2], slot: usize, when: &str) {
    for later in [0, RESYNCED] {
        coop.frames(later);
        let when = format!("{when}, {later} frames later");
        assert_eq!(coop.arms(who), arms, "{when}");
        assert_eq!(coop.slots_in_hand(who), [slot; 2], "{when}");
        assert_eq!(coop.in_hand(who).0, arms[slot], "{when}");
        let own = coop.text(who, "player.weapon.current");
        assert_eq!(own, arms[slot], "{when}: their own screen");
    }
}

#[test]
fn a_guest_with_two_weapons_holds_what_they_trade_for_in_either_slot() {
    let mut coop = armory(r#"{ loadout: [pistol, plasma], slots: 2, whenFull: "trade" }"#);
    coop.face(1, GUN);
    coop.tap(1, KeyCode::KeyE);
    assert_holds(&mut coop, 1, ["shotgun", "plasma"], 0, "the first slot");

    let pistol = coop.spot_of(coop.dropped());
    coop.tap(1, KeyCode::Digit2);
    assert_holds(&mut coop, 1, ["shotgun", "plasma"], 1, "switched");
    coop.face(1, pistol);
    coop.tap(1, KeyCode::KeyE);
    assert_holds(&mut coop, 1, ["shotgun", "pistol"], 1, "the second slot");
}

/// The trade gives up the weapon in hand, which is still the one going down.
#[test]
fn a_trade_over_a_switch_leaves_a_guest_and_the_host_with_one_weapon_in_hand() {
    for between in [0, 6] {
        let source = mod_ending(
            r#"
            const heavy = defineEntity({
              canonicalName: "heavy",
              components: {
                weapon: {
                  damage: 1, range: 64, resolution: "hitscan", primary: shot, lowerMs: 400,
                },
                touchable: { mode: "press", radius: 2 },
              },
            });
            export default defineMod({
              ...base, entities: [...items, heavy, body({ loadout: [heavy, plasma], slots: 2 })],
            });
            "#,
        );
        let mut map = room();
        add_point(&mut map, "shotgun", GUN, &[]);
        let mut coop = Coop::with(source, map, &[Some(1)]);
        coop.face(1, GUN);
        coop.set_key(1, KeyCode::Digit2, true);
        coop.frames(between);
        coop.set_key(1, KeyCode::KeyT, true);
        coop.frames(4);
        coop.set_key(1, KeyCode::Digit2, false);
        coop.set_key(1, KeyCode::KeyT, false);
        coop.frames(ROUND_TRIP);
        let when = format!("{between} frames into the switch");
        assert_holds(&mut coop, 1, ["shotgun", "plasma"], 0, &when);
    }
}

#[test]
fn a_guests_trade_press_fills_a_free_slot_and_gives_nothing_up() {
    let mut coop = armory("{ loadout: [pistol], slots: 2 }");
    coop.face(1, GUN);
    assert_eq!(coop.action(1), ("item".into(), "shotgun".into()));
    assert!(!coop.flag(1, "player.trade.available"));
    coop.tap(1, KeyCode::KeyT);
    assert_eq!(coop.arms(1), ["pistol", "shotgun"]);
    assert_eq!(coop.dropped_count(), 0);
}

#[test]
fn one_key_taps_to_take_holds_to_trade_and_revives_beside_a_fallen_teammate() {
    // Just under and just over the second a hold takes.
    let (short, long) = (50, 72);
    let mut coop = armory(LEAVE);
    bind_trade(coop.app(1), ActivatorKind::Hold, KeyCode::KeyE);
    coop.set_health(1, 50.0);
    coop.face(1, GUN);
    for held in [4, short] {
        coop.set_health(1, 50.0);
        coop.fire("medkit");
        coop.frames(ROUND_TRIP);
        coop.hold_key(1, KeyCode::KeyE, held);
        assert_eq!(coop.health(1), 75.0, "held for {held} frames");
        assert_eq!(coop.arms(1), ["pistol"]);
    }
    coop.fire("medkit");
    coop.frames(ROUND_TRIP);
    coop.hold_key(1, KeyCode::KeyE, long);
    assert_eq!(coop.arms(1), ["shotgun"]);
    assert_eq!(coop.health(1), 75.0, "a hold takes nothing besides");

    coop.stand(2, [GUN[0] - 40, GUN[1] - 24]);
    coop.enter(2, "down");
    coop.frames(ROUND_TRIP);
    assert!(coop.flag(1, "player.assistAvailable"));
    coop.set_key(1, KeyCode::KeyE, true);
    coop.frames(ROUND_TRIP);
    assert!(coop.number(1, "player.assistProgress") > 0.0);
    coop.frames(long);
    assert_eq!(
        (coop.arms(1), coop.health(1)),
        (vec!["shotgun".into()], 75.0)
    );
    coop.set_key(1, KeyCode::KeyE, false);
    coop.frames(ROUND_TRIP);
    assert_eq!(
        (coop.arms(1), coop.health(1)),
        (vec!["shotgun".into()], 75.0)
    );
}

#[test]
fn a_guest_reads_item_use_or_none_and_a_press_on_none_changes_nothing() {
    const SWITCH: Spot = [320, 0];
    let mut map = room();
    add_point(&mut map, "medkit", GUN, &[]);
    add_machine(&mut map, "vend", "use", SWITCH);
    let source = mod_ending(&format!(
        "export default defineMod({{ ...base, entities: [...items, body({LEAVE}, {STATES_TS})] }});"
    ));
    let mut coop = Coop::with(source, map, &[Some(1), Some(2)]);
    coop.give(1, "cash", 50);

    coop.face(1, GUN);
    assert_eq!(coop.action(1), nothing(), "in full health");
    coop.tap(1, KeyCode::KeyE);
    assert_eq!(coop.who_sees("medkit", GUN), [0, 1, 2]);
    assert_eq!((coop.health(1), coop.carries(1, "cash").0), (100.0, 50));

    coop.set_health(1, 50.0);
    coop.frames(ROUND_TRIP);
    assert_eq!(coop.action(1).0, "item");
    // Beside a fallen teammate the same key revives, and says nothing else.
    coop.stand(2, [GUN[0] - 40, GUN[1] - 24]);
    coop.enter(2, "down");
    coop.frames(ROUND_TRIP);
    assert_eq!(coop.action(1), nothing());
    assert!(coop.flag(1, "player.assistAvailable"));
    coop.enter(2, "alive");
    coop.stand(2, ASIDE[2]);
    coop.frames(ROUND_TRIP);
    assert_eq!(coop.action(1).0, "item");
    assert!(!coop.flag(1, "player.assistAvailable"));

    coop.stand(1, SWITCH);
    coop.frames(ROUND_TRIP);
    assert_eq!(coop.action(1), ("use".into(), String::new()));
    coop.tap(1, KeyCode::KeyE);
    let sale = ["cash", "shells"].map(|resource| coop.carries(1, resource).0);
    assert_eq!(sale, [0, 8]);
}

#[test]
fn a_guest_who_is_down_or_dead_is_offered_nothing_and_takes_nothing() {
    let mut coop = armory("{ loadout: [], slots: 2 }");
    coop.set_health(1, 50.0);
    coop.face(1, GUN);
    assert_eq!(coop.action(1).0, "item");
    coop.enter(1, "down");
    coop.frames(ROUND_TRIP);
    assert_eq!(coop.action(1), nothing());
    assert!(!coop.flag(1, "player.trade.available"));
    for key in [KeyCode::KeyE, KeyCode::KeyT] {
        coop.tap(1, key);
    }
    assert!(coop.arms(1).is_empty());
    assert_eq!(coop.who_sees("shotgun", GUN), [0, 1, 2]);
    assert_eq!(coop.who_sees("medkit", KIT), [0, 1, 2]);
}
