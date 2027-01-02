use super::*;
use crate::session::occupancy_families::mod_scope_references;

const SEEN: [&str; 4] = ["cash", "xp", "sold", "denied"];

fn shop_with_plates(plates: &[&str]) -> Shop {
    let mut map = RoomMap::for_copies(3);
    for tags in plates {
        add_plate(&mut map, "touch", tags);
    }
    let mut shop = Shop::open_in(sells_by_plate(map), "export default shopWith([], []);");
    let ctx = &shop.level.ctx;
    let references = mod_scope_references(ctx, []);
    for tag in ["counter", "queue"] {
        assert!(references.keys.contains(tag), "a transaction reads `{tag}`");
    }
    let families = &mut shop.level.app.session.as_mut().unwrap().occupancy_families;
    families.commit_mod(&references, &mut ctx.slot_table.borrow_mut());
    shop
}

#[test]
fn a_sale_at_a_counter_goes_to_who_is_inside_it_on_the_tick_they_step_in() {
    let mut shop = shop_with_plates(&["atCounter", "counter"]);
    shop.hold("cash", 20);
    shop.step_on();
    assert_eq!(shop.counts(SEEN), [10, 1, 1, 0]);

    let mut shop = shop_with_plates(&["atCounter"]);
    shop.hold("cash", 20);
    shop.step_on();
    assert_eq!(shop.counts(SEEN), [20, 0, 0, 1], "no counter here");
}
