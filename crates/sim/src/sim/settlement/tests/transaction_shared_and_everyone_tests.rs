use super::*;

#[test]
fn shared_pool_debit_credits_everyone_zero_hp_heal_refusal_and_stock_floor() {
    // One charge to the pool supplies each player.
    let mut shop = Shop::with_players(3);
    let cost = [slot("team.pool", lit(200.0))];
    let gives = [shells(8.0)];
    assert!(shop.sell(1, &Sale::for_everyone(&cost, &gives)).is_ok());
    assert_eq!(shop.slot(0, "team.pool"), 100.0);
    for player in 0..3 {
        assert_eq!(shop.holdings(player).shells, 8, "player {player}");
    }
    assert_eq!(
        shop.sell(0, &Sale::for_everyone(&cost, &gives)),
        Err(Refusal::CannotPay),
        "the pool is short"
    );

    // A heal that would help only a player at zero health is refused.
    let mut shop = Shop::with_players(2);
    shop.set_health(1, 0.0);
    let heal = [health_give(50.0)];
    assert_eq!(
        shop.sell(0, &Sale::for_everyone(&[], &heal)),
        Err(Refusal::NothingGained)
    );
    let heal_and_shells = [health_give(50.0), shells(8.0)];
    assert!(
        shop.sell(0, &Sale::for_everyone(&[], &heal_and_shells))
            .is_ok()
    );
    let fallen = shop.holdings(1);
    assert_eq!((fallen.health, fallen.shells), (0.0, 8));

    // The stock sells once.
    let cost = [slot("vault.stock", lit(1.0))];
    let mut shop = Shop::with_players(2);
    assert!(shop.sell(0, &Sale::of(&cost, &gives)).is_ok());
    assert_eq!(
        shop.sell(1, &Sale::of(&cost, &gives)),
        Err(Refusal::CannotPay)
    );
}

#[test]
fn everyone_reads_their_own_amount_but_a_shared_slot_rises_once_by_the_payers() {
    let mut shop = Shop::with_players(3);
    for (player, xp) in [(0, 10.0), (1, 20.0), (2, 30.0)] {
        shop.set_slot(player, "skills.xp", xp);
    }
    let own_xp = || expr(input("skills.xp"));
    let gives = [resource("cash", own_xp()), slot("team.pool", own_xp())];

    assert!(shop.sell(1, &Sale::for_everyone(&[], &gives)).is_ok());

    for (player, cash) in [(0, 10), (1, 20), (2, 30)] {
        assert_eq!(shop.holdings(player).cash, cash, "player {player}");
    }
    assert_eq!(shop.slot(0, "team.pool"), 320.0);
}

#[test]
fn a_shared_slot_in_if_owned_rises_once_for_all_its_owners() {
    let mut shop = Shop::with_players(3);
    let shotgun = [weapon("shotgun")];
    for owner in [1, 2] {
        assert!(shop.sell(owner, &Sale::of(&[], &shotgun)).is_ok());
    }
    shop.ctx.data_registry.borrow_mut().entities[1]
        .touchable
        .as_mut()
        .unwrap()
        .if_owned = Some(vec![slot("team.pool", lit(25.0))]);

    let sold = shop.sell(0, &Sale::for_everyone(&[], &shotgun)).unwrap();

    assert_eq!(sold.armed, [shop.players[0]], "only the one without it");
    assert_eq!(shop.slot(0, "team.pool"), 325.0);
}

#[test]
fn everyone_sells_when_it_helps_a_teammate_alone() {
    let mut shop = Shop::with_players(2);
    shop.hold(0, "shells", 50);
    shop.hold(0, "cash", 10);
    let sold = shop.sell(0, &Sale::for_everyone(&[cash(10.0)], &[shells(8.0)]));
    assert!(sold.is_ok(), "{sold:?}");
    assert_eq!(shop.holdings(0).shells, 50);
    assert_eq!(shop.holdings(0).cash, 0);
    assert_eq!(shop.holdings(1).shells, 8);
}

#[test]
fn everyone_gets_a_fresh_weapon_of_their_own() {
    let mut shop = Shop::with_players(3);
    shop.hold(1, "cash", 100);
    let (cost, gives) = ([cash(100.0)], [weapon("rifle")]);
    let sale = Sale::for_everyone(&cost, &gives);
    assert_eq!(shop.sell(1, &sale).unwrap().armed, shop.players);
    let registry = shop.ctx.registry.borrow();
    let rifles: std::collections::BTreeSet<EntityId> = shop
        .players
        .iter()
        .map(|&pawn| {
            let inventory = registry.get_component::<Inventory>(pawn).unwrap();
            inventory.wieldables[0].unwrap()
        })
        .collect();
    assert_eq!(rifles.len(), 3, "one each");
}
