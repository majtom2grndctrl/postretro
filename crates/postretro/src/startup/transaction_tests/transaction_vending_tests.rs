use super::*;

#[test]
fn a_vending_machine_sells_for_the_exact_price_and_refuses_the_short_and_the_full() {
    let mut shop = Shop::open("vend", false);
    let seen = ["cash", "slugs", "sold", "denied"];
    shop.hold("cash", 50);
    shop.step_on();
    assert_eq!(shop.counts(seen), [0, 8, 1, 0]);

    shop.hold("cash", 49);
    shop.step_on();
    assert_eq!(shop.counts(seen), [49, 8, 1, 1], "a cash short");

    shop.hold("cash", 50);
    shop.hold("slugs", 50);
    shop.step_on();
    assert_eq!(shop.counts(seen), [50, 50, 1, 2], "no room");

    shop.hold("slugs", 49);
    shop.step_on();
    assert_eq!(shop.counts(seen), [0, 50, 2, 2], "room for one of eight");
}
