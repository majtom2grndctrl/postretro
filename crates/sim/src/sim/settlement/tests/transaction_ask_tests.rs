//! Players asking for transactions through the one entry every route uses.

use super::*;

#[test]
fn each_of_two_players_at_one_machine_pays_for_their_own() {
    let shop = Shop::with_players(2);
    shop.list("vend", &Sale::of(&[cash(50.0)], &[shells(8.0)]));
    shop.hold(0, "cash", 50);
    shop.hold(1, "cash", 49);
    assert!(shop.ask(0, "vend"));
    assert!(!shop.ask(1, "vend"));
    let held = [0, 1].map(|player| shop.holdings(player));
    assert_eq!((held[0].cash, held[0].shells), (0, 8));
    assert_eq!((held[1].cash, held[1].shells), (49, 0));
}

#[test]
fn p21_of_two_players_on_a_paid_plate_one_pays() {
    let shop = Shop::with_players(2);
    let open = slot("vault.stock", lit(1.0));
    shop.set_slot(0, "vault.stock", 2.0);
    shop.list("openVault", &Sale::of(&[cash(500.0)], &[open]));
    shop.hold(0, "cash", 500);
    shop.hold(1, "cash", 500);
    assert!(shop.ask(0, "openVault"));
    assert!(!shop.ask(1, "openVault"));
    assert_eq!(shop.holdings(0).cash, 0);
    assert_eq!(shop.holdings(1).cash, 500);
    assert_eq!(shop.slot(0, "vault.stock"), 3.0);
}

#[test]
fn a_sold_weapon_is_mounted_for_each_player_who_got_it() {
    let shop = Shop::with_players(1);
    shop.list(
        "buyShotgun",
        &Sale::of(&[cash(100.0)], &[weapon("shotgun")]),
    );
    shop.hold(0, "cash", 100);
    assert!(shop.ask(0, "buyShotgun"));
    assert_eq!(shop.ctx.sales.borrow_mut().take_armed(), shop.players);
}
