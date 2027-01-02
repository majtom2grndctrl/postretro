use super::super::item_level_fixture_tests::place;
use super::*;

const LYING: [i32; 2] = [-32, 0];

#[test]
fn p25_an_item_and_a_sale_read_every_amount_before_they_change_one() {
    let mut map = RoomMap::for_copies(1);
    place(&mut map, "item_spawn", LYING, &[("item", "bundle")]);
    let mut shop = Shop::open_in(map.compile(), "export default shopWith([], []);");
    shop.hold("slugs", 10);
    stand_on(&shop.level, LYING);
    shop.level.run(2);
    assert_eq!(shop.counts(["slugs", "xp"]), [15, 10]);

    let mut shop = Shop::open("sellBundle", false);
    shop.hold("slugs", 10);
    shop.step_on();
    assert_eq!(shop.counts(["slugs", "cash", "xp"]), [8, 5, 10]);
}
