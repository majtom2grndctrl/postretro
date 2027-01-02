use postretro_entities::ComponentKind;
use postretro_entities::data_descriptors::WhenFull;
use postretro_test_log_capture::LogCapture;

use super::*;

#[test]
fn bought_shotgun_fills_a_slot_gives_an_owner_if_owned_and_never_trades() {
    let shotgun = [weapon("shotgun")];
    let price = [cash(100.0)];
    let mut shop = Shop::with_players(1);
    shop.hold(0, "cash", 400);

    let sold = shop.sell(0, &Sale::of(&price, &shotgun)).unwrap();
    assert_eq!(sold.armed, [shop.players[0]]);
    let after = shop.holdings(0);
    assert_eq!(after.weapons, ["shotgun"]);
    assert_eq!((after.cash, after.shells), (300, 0));

    // An owner gets the `ifOwned` shells until they are full.
    assert!(shop.sell(0, &Sale::of(&price, &shotgun)).is_ok());
    assert_eq!(shop.holdings(0).shells, 8);
    shop.hold(0, "shells", 50);
    assert_eq!(
        shop.sell(0, &Sale::of(&price, &shotgun)),
        Err(Refusal::NothingGained)
    );

    // With slots full it sells nothing but what else helps.
    let mut shop = Shop::with_players(1);
    shop.hold(0, "cash", 400);
    let both = [weapon("rifle"), weapon("launcher")];
    assert!(shop.sell(0, &Sale::of(&[], &both)).is_ok());
    assert_eq!(
        shop.sell(0, &Sale::of(&price, &shotgun)),
        Err(Refusal::NothingGained)
    );
    let bundle = [weapon("shotgun"), shells(8.0)];
    assert!(shop.sell(0, &Sale::of(&price, &bundle)).is_ok());
    let after = shop.holdings(0);
    assert_eq!(after.weapons, ["rifle", "launcher"]);
    assert_eq!((after.cash, after.shells), (300, 8));
}

#[test]
fn a_weapon_listed_twice_finds_its_player_an_owner_the_second_time() {
    let mut shop = Shop::with_players(1);
    let twice = [weapon("shotgun"), weapon("shotgun")];
    assert!(shop.sell(0, &Sale::of(&[], &twice)).is_ok());
    let after = shop.holdings(0);
    assert_eq!(after.weapons, ["shotgun"]);
    assert_eq!(after.shells, 8);
}

#[test]
fn a_fresh_weapon_goes_in_hand_only_when_the_hands_are_empty() {
    let mut shop = Shop::with_players(1);
    for name in ["rifle", "shotgun"] {
        assert!(shop.sell(0, &Sale::of(&[], &[weapon(name)])).is_ok());
    }
    let registry = shop.ctx.registry.borrow();
    let inventory = registry
        .get_component::<Inventory>(shop.players[0])
        .unwrap();
    assert_eq!(inventory.active_slot, 0);
}

#[test]
fn a_fresh_weapon_comes_to_hand_from_a_lower_slot_when_all_are_empty() {
    let mut shop = Shop::with_players(1);
    let pawn = shop.players[0];
    let empty = Inventory {
        active_slot: 1,
        max_slots: 2,
        ..Inventory::default()
    };
    {
        let mut registry = shop.ctx.registry.borrow_mut();
        registry.set_component(pawn, empty).unwrap();
    }
    assert!(shop.sell(0, &Sale::of(&[], &[weapon("shotgun")])).is_ok());
    let registry = shop.ctx.registry.borrow();
    let inventory = registry.get_component::<Inventory>(pawn).unwrap();
    assert!(inventory.wieldables[inventory.active_slot].is_some());
}

#[test]
fn full_slots_refuse_a_bought_weapon_where_use_would_trade_too() {
    let mut shop = Shop::with_players(1);
    shop.ctx.data_registry.borrow_mut().entities[0]
        .inventory
        .as_mut()
        .unwrap()
        .when_full = WhenFull::Trade;
    shop.hold(0, "cash", 400);
    let both = [weapon("rifle"), weapon("launcher")];
    assert!(shop.sell(0, &Sale::of(&[], &both)).is_ok());
    assert_eq!(
        shop.sell(0, &Sale::of(&[cash(100.0)], &[weapon("shotgun")])),
        Err(Refusal::NothingGained)
    );
    let after = shop.holdings(0);
    assert_eq!(after.weapons, ["rifle", "launcher"]);
    assert_eq!(after.cash, 400);
}

#[test]
fn a_weapon_that_cannot_spawn_undoes_the_whole_sale_and_warns_once() {
    let capture = LogCapture::start();
    let mut shop = Shop::with_players(1);
    shop.hold(0, "cash", 100);
    {
        let mut registry = shop.ctx.registry.borrow_mut();
        let one_more = registry.slot_count() + 1;
        registry.set_test_capacity_limit(one_more);
    }
    let gives = [shells(8.0), weapon("rifle"), weapon("launcher")];
    let before = shop.snapshot();

    for _ in 0..3 {
        let sold = shop.run(0, &Sale::of(&[cash(100.0)], &gives), settle);
        assert_eq!(sold, Err(Refusal::SpawnFailed));
        assert_eq!(before, shop.snapshot());
    }

    let registry = shop.ctx.registry.borrow();
    assert_eq!(
        registry.iter_with_kind(ComponentKind::Weapon).count(),
        0,
        "the rifle that did spawn is gone"
    );
    capture.assert_logged_once(log::Level::Warn, "cannot give `launcher`");
}
