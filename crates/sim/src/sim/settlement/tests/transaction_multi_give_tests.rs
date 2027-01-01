use super::*;

#[test]
fn field_kit_sells_when_either_part_helps_and_refuses_when_both_full() {
    let cost = [cash(75.0)];
    let gives = [health_give(50.0), armor(50.0)];
    for (health, armor_left, sells) in [
        (100.0, 20.0, true),
        (30.0, 100.0, true),
        (100.0, 100.0, false),
    ] {
        let mut shop = Shop::with_players(1);
        shop.hold(0, "cash", 100);
        shop.set_health(0, health);
        shop.break_armor(0, armor_left);

        let sold = shop.sell(0, &Sale::of(&cost, &gives));

        let after = shop.holdings(0);
        if sells {
            assert!(sold.is_ok(), "{sold:?}");
            assert_eq!(after.cash, 25, "the full price");
            assert_eq!(after.health, (health + 50.0).min(100.0));
            assert_eq!(after.armor, (armor_left + 50.0).min(100.0));
        } else {
            assert_eq!(sold, Err(Refusal::NothingGained));
            assert_eq!(after.cash, 100);
        }
    }
}

#[test]
fn a_resource_give_rounds_down_and_below_one_or_without_a_value_changes_nothing() {
    for (amount, gained) in [(3.9, 3), (0.9, 0), (f32::INFINITY, 0), (-4.0, 0)] {
        let mut shop = Shop::with_players(1);
        let gives = [resource("shells", lit(amount))];
        let sold = shop.sell(0, &Sale::of(&[], &gives));
        assert_eq!(sold.is_ok(), gained > 0, "{amount}");
        assert_eq!(shop.holdings(0).shells, gained, "{amount}");
    }
}
