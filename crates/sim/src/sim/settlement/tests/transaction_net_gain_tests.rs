use super::*;

#[test]
fn paying_twenty_shells_for_owned_shotgun_giving_eight_is_refused() {
    let gives = [weapon("shotgun")];
    let mut shop = Shop::with_players(1);
    assert!(shop.sell(0, &Sale::of(&[], &gives)).is_ok());
    shop.hold(0, "shells", 30);

    assert_eq!(
        shop.sell(0, &Sale::of(&[shells(20.0)], &gives)),
        Err(Refusal::NothingGained)
    );
    assert_eq!(shop.holdings(0).shells, 30);

    // Cheaper than what it gives back, it is a gain.
    assert!(
        shop.sell(0, &Sale::of(&[shells(7.0)], &gives)).is_ok(),
        "30 - 7 + 8 is more than 30"
    );
    assert_eq!(shop.holdings(0).shells, 31);
}
