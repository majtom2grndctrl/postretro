use super::*;

#[test]
fn sequential_gives_see_prior_limit_changes_and_cost_paid_before_gives() {
    // A belt level before shells makes room for them at the old limit.
    let mut shop = Shop::with_players(1);
    shop.hold(0, "shells", 50);
    let belt_first = [slot("skills.belt", lit(1.0)), shells(8.0)];
    assert!(shop.sell(0, &Sale::of(&[], &belt_first)).is_ok());
    assert_eq!(shop.holdings(0).shells, 58);

    let mut shop = Shop::with_players(1);
    shop.hold(0, "shells", 50);
    let shells_first = [shells(8.0), slot("skills.belt", lit(1.0))];
    assert!(shop.sell(0, &Sale::of(&[], &shells_first)).is_ok());
    assert_eq!(shop.holdings(0).shells, 50, "no room yet when given first");

    // A vigor level before health heals into the new maximum.
    let mut shop = Shop::with_players(1);
    let vigor_first = [slot("skills.vigor", lit(1.0)), health_give(50.0)];
    assert!(shop.sell(0, &Sale::of(&[], &vigor_first)).is_ok());
    assert_eq!(shop.holdings(0).health, 125.0);

    // A cost that lowers a limit is paid first.
    let mut shop = Shop::with_players(1);
    shop.set_slot(0, "skills.belt", 1.0);
    shop.hold(0, "shells", 60);
    let belt_back = [slot("skills.belt", lit(1.0))];
    assert_eq!(
        shop.sell(0, &Sale::of(&belt_back, &[shells(8.0)])),
        Err(Refusal::NothingGained)
    );
    shop.hold(0, "shells", 45);
    assert!(shop.sell(0, &Sale::of(&belt_back, &[shells(8.0)])).is_ok());
    assert_eq!(shop.holdings(0).shells, 50, "up to the lowered limit");
}

#[test]
fn a_slots_upgrade_before_a_weapon_makes_room_for_it() {
    let full = || {
        let mut shop = Shop::with_players(1);
        let both = [weapon("rifle"), weapon("launcher")];
        assert!(shop.sell(0, &Sale::of(&[], &both)).is_ok());
        shop
    };
    let pocket = || slot("skills.pockets", lit(1.0));

    let mut shop = full();
    let pocket_first = [pocket(), weapon("shotgun")];
    assert!(shop.sell(0, &Sale::of(&[], &pocket_first)).is_ok());
    assert_eq!(
        shop.holdings(0).weapons,
        ["rifle", "launcher", "shotgun"],
        "the third slot opens before the weapon arrives"
    );

    let mut shop = full();
    let weapon_first = [weapon("shotgun"), pocket()];
    assert!(shop.sell(0, &Sale::of(&[], &weapon_first)).is_ok());
    assert_eq!(shop.holdings(0).weapons, ["rifle", "launcher"]);
    assert_eq!(shop.slot(0, "skills.pockets"), 1.0);
}
