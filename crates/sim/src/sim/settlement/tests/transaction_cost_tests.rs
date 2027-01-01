use super::*;

#[test]
fn multi_resource_cost_is_all_or_nothing() {
    let cost = [cash(50.0), shells(10.0)];
    let gives = [armor(25.0)];
    for (held_cash, held_shells, sells) in [(50, 10, true), (50, 9, false), (49, 10, false)] {
        let mut shop = Shop::with_players(1);
        shop.break_armor(0, 50.0);
        shop.hold(0, "cash", held_cash);
        shop.hold(0, "shells", held_shells);

        let sold = shop.sell(0, &Sale::of(&cost, &gives));

        let after = shop.holdings(0);
        if sells {
            assert!(sold.is_ok(), "{sold:?}");
            assert_eq!((after.cash, after.shells, after.armor), (0, 0, 75.0));
        } else {
            assert_eq!(sold, Err(Refusal::CannotPay));
            assert_eq!((after.cash, after.shells), (held_cash, held_shells));
        }
    }
}

#[test]
fn a_slot_is_spent_down_to_the_bottom_of_its_range_and_no_further() {
    let cost = [slot("skills.xp", lit(100.0))];
    let gives = [slot("skills.vigor", lit(1.0))];
    let mut shop = Shop::with_players(1);
    shop.set_slot(0, "skills.xp", 199.0);

    assert!(shop.sell(0, &Sale::of(&cost, &gives)).is_ok());
    assert_eq!(shop.slot(0, "skills.xp"), 99.0);
    assert_eq!(
        shop.sell(0, &Sale::of(&cost, &gives)),
        Err(Refusal::CannotPay)
    );
    assert_eq!(shop.slot(0, "skills.vigor"), 1.0);
}

#[test]
fn a_slot_at_the_top_of_its_range_refuses_and_keeps_the_cost() {
    let cost = [slot("skills.xp", lit(100.0))];
    let gives = [slot("skills.vigor", lit(3.0))];
    let mut shop = Shop::with_players(1);
    shop.set_slot(0, "skills.xp", 500.0);
    shop.set_slot(0, "skills.vigor", 4.0);

    assert!(shop.sell(0, &Sale::of(&cost, &gives)).is_ok());
    assert_eq!(shop.slot(0, "skills.vigor"), 5.0, "raised to the top");
    assert_eq!(
        shop.sell(0, &Sale::of(&cost, &gives)),
        Err(Refusal::NothingGained)
    );
    assert_eq!(shop.slot(0, "skills.xp"), 400.0);
}

#[test]
fn a_false_or_unreadable_when_refuses() {
    let gives = [shells(8.0)];
    let mut shop = Shop::with_players(1);
    let rich = || IrNode::Ge {
        a: Box::new(input("player.resource.cash")),
        b: Box::new(constant(100.0)),
    };
    let sale = Sale {
        when: Some(rich()),
        ..Sale::of(&[], &gives)
    };

    assert_eq!(shop.sell(0, &sale), Err(Refusal::Condition));
    shop.hold(0, "cash", 100);
    assert!(shop.sell(0, &sale).is_ok());

    let unreadable = Sale {
        when: Some(input("no.such.slot")),
        ..Sale::of(&[], &gives)
    };
    assert_eq!(shop.sell(0, &unreadable), Err(Refusal::Condition));
}
