use postretro_entities::slot_table::SlotValue;

use super::*;

#[test]
fn dynamic_vigor_cost_scales_and_refuses_at_range_top() {
    let mut shop = Shop::open("raiseVigor", false);
    let vigor = |shop: &Shop| {
        let ctx = &shop.level.ctx;
        let seat = ctx.registry.borrow().seat_for_pawn(shop.level.pawn);
        let table = ctx.slot_table.borrow();
        let record = table.get("skills.vigor").unwrap();
        let value = seat.and_then(|seat| record.per_seat_value(seat));
        match value.or(record.value.as_ref()) {
            Some(SlotValue::Number(value)) => *value,
            other => panic!("vigor is {other:?}"),
        }
    };
    shop.hold("xp", 350);
    for (left, level) in [(250, 1.0), (50, 2.0)] {
        shop.step_on();
        assert_eq!((shop.count("xp"), vigor(&shop)), (left, level));
    }
    shop.hold("xp", 900);
    shop.step_on();
    assert_eq!((shop.count("xp"), vigor(&shop)), (900, 2.0));
    assert_eq!(shop.counts(["sold", "denied"]), [2, 1]);
}
