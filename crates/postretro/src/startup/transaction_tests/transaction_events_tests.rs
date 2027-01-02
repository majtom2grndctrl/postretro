use postretro_entities::DescriptorProvenance;

use super::super::item_level_fixture_tests::carries;
use super::*;

const EVENTS: [&str; 6] = [
    "sold",
    "vended",
    "denied",
    "machineDenied",
    "rackDenied",
    "racked",
];

#[test]
fn a_sale_and_a_refusal_are_each_heard_once_by_who_asks_for_them_and_by_who_hears_all() {
    let mut shop = Shop::open("vend", false);
    shop.step_on();
    assert_eq!(shop.counts(EVENTS), [0, 0, 1, 1, 0, 0]);
    shop.hold("cash", 50);
    shop.step_on();
    assert_eq!(shop.counts(EVENTS), [1, 1, 1, 1, 0, 0]);
    // Nobody at the machine, nothing heard.
    shop.level.run(10);
    assert_eq!(shop.counts(EVENTS), [1, 1, 1, 1, 0, 0]);
}

#[test]
fn a_shelf_sale_is_picked_up_and_sold_once_and_an_unpaid_press_is_refused() {
    let mut shop = Shop::open("penny", true);
    stand_on(&shop.level, PLATE);
    shop.level.run(3);
    let before = shop.count("denied");
    shop.level.use_pressed = true;
    shop.level.run(2);
    assert_eq!(carries(&shop.level, "rack_gun"), 0);
    assert_eq!(shop.counts(EVENTS), [0, 0, before + 1, 0, 1, 0]);

    shop.hold("cash", 400);
    shop.level.use_pressed = true;
    shop.level.run(2);
    assert_eq!(carries(&shop.level, "rack_gun"), 1);
    assert_eq!(shop.counts(EVENTS), [1, 0, before + 1, 0, 1, 1]);
    assert_eq!(shop.count("cash"), 0);
}

#[test]
fn a_free_item_left_lying_is_no_refusal() {
    let mut map = RoomMap::for_copies(1);
    map.entity(
        &[
            ("classname", "item_spawn"),
            ("origin", "-32 0 32"),
            ("item", "medkit"),
        ],
        "",
    );
    let source = mod_with(&format!("{SHOP_TS}\nexport default shopWith([], []);"));
    let mut level = install(&source, map.compile());
    stand_on(&level, [-32, 0]);
    level.run(3);
    level.use_pressed = true;
    level.run(3);
    let shop = Shop { level };
    assert_eq!(shop.counts(EVENTS), [0; 6], "full health, so it lies there");
    let registry = shop.level.ctx.registry.borrow();
    assert!(
        registry
            .iter_with_kind(postretro_entities::ComponentKind::Touchable)
            .any(|(id, _)| registry
                .get_component::<DescriptorProvenance>(id)
                .is_ok_and(|provenance| provenance.canonical_name == "medkit"))
    );
}

/// The plate takes 50 of the 400 before the shelf is paid.
#[test]
fn a_machine_stepped_on_while_pressing_for_a_gun_sells_first() {
    let mut shop = Shop::open("vend", true);
    shop.hold("cash", 400);
    stand_on(&shop.level, PLATE);
    shop.level.use_pressed = true;
    shop.level.run(1);
    assert_eq!(carries(&shop.level, "rack_gun"), 0);
    assert_eq!(shop.counts(["cash", "slugs"]), [350, 8]);
    assert_eq!(shop.counts(EVENTS), [1, 1, 1, 0, 1, 0]);
}
