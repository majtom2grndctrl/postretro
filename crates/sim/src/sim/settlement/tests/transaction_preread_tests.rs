use super::*;

#[test]
fn all_amounts_read_before_payment_or_first_give() {
    // Every shell, for three cash each.
    let every_shell = || input("player.resource.shells");
    let mut shop = Shop::with_players(1);
    shop.hold(0, "shells", 20);
    let cost = [resource("shells", expr(every_shell()))];
    let gives = [resource("cash", expr(mul(every_shell(), constant(3.0))))];
    assert!(shop.sell(0, &Sale::of(&cost, &gives)).is_ok());
    let after = shop.holdings(0);
    assert_eq!((after.shells, after.cash), (0, 60));

    // The second cost reads what the first pays.
    let mut shop = Shop::with_players(1);
    shop.hold(0, "shells", 10);
    shop.hold(0, "cash", 100);
    let cost = [shells(4.0), resource("cash", expr(every_shell()))];
    let gives = [slot("skills.vigor", lit(1.0))];
    assert!(shop.sell(0, &Sale::of(&cost, &gives)).is_ok());
    let after = shop.holdings(0);
    assert_eq!((after.shells, after.cash), (6, 90));

    // The second give reads what the first raises.
    let mut shop = Shop::with_players(1);
    shop.hold(0, "shells", 10);
    let gives = [shells(5.0), resource("cash", expr(every_shell()))];
    assert!(shop.sell(0, &Sale::of(&[], &gives)).is_ok());
    let after = shop.holdings(0);
    assert_eq!((after.shells, after.cash), (15, 10));
}
