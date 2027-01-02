//! What a guest's own screen says their next press would do.

use super::*;

const SHELF: Spot = [160, 0];
const KIT: Spot = [288, 0];
const PRICE: [(&str, &str); 2] = [("price", "50"), ("price_resource", "cash")];

fn shop() -> Coop {
    let mut map = room();
    add_point(&mut map, "shotgun", SHELF, &PRICE);
    add_point(&mut map, "medkit", KIT, &[]);
    let source = mod_of("{ loadout: [pistol], slots: 3 }", "");
    Coop::with(source, map, &[Some(1), Some(2)])
}

fn offers(kind: &str, item: &str) -> (String, String) {
    (kind.into(), item.into())
}

#[test]
fn a_guest_alone_reads_what_is_for_sale_to_them_and_it_goes_with_the_item() {
    let mut coop = shop();
    coop.face(1, SHELF);
    assert_eq!(coop.action(1), offers("item", "shotgun"));
    assert_eq!(coop.text(1, "player.action.label"), "Shotgun");
    assert_eq!(coop.number(1, "player.action.price"), 50.0);
    assert_eq!(coop.text(1, "player.action.priceResource"), "cash");
    for other in [HOST, 2] {
        assert_eq!(coop.action(other), offers("none", ""), "player {other}");
        assert_eq!(coop.number(other, "player.action.price"), 0.0);
    }

    // A press that cannot pay changes nothing, and the price stays up.
    coop.tap(1, KeyCode::KeyE);
    assert_eq!(coop.arms(1), ["pistol"]);
    assert_eq!(coop.action(1), offers("item", "shotgun"));
    let affords = |coop: &Coop| {
        coop.number(1, "player.resource.cash") >= coop.number(1, "player.action.price")
    };
    assert!(!affords(&coop));
    coop.give(1, "cash", 60);
    coop.frames(ROUND_TRIP);
    assert!(affords(&coop), "while they still look at it");
    assert_eq!(coop.action(1), offers("item", "shotgun"));

    // Somebody else buys it.
    coop.give(HOST, "cash", 50);
    coop.face(HOST, SHELF);
    coop.tap(HOST, KeyCode::KeyE);
    assert_eq!(coop.arms(HOST), ["pistol", "shotgun"]);
    assert_eq!(coop.action(1), offers("none", ""));
    assert_eq!(coop.number(1, "player.action.price"), 0.0);
    assert_eq!(coop.text(1, "player.action.priceResource"), "");
}

#[test]
fn an_item_without_a_label_goes_by_its_name_and_one_of_no_use_is_not_offered() {
    let mut coop = shop();
    coop.face(1, KIT);
    assert_eq!(coop.action(1), offers("none", ""), "in full health");
    coop.set_health(1, 50.0);
    coop.frames(ROUND_TRIP);
    assert_eq!(coop.action(1), offers("item", "medkit"));
    assert_eq!(coop.text(1, "player.action.label"), "medkit");
    assert_eq!(coop.number(1, "player.action.price"), 0.0);
}
