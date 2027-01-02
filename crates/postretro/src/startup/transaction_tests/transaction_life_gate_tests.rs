use postretro_sim::life_state_commands::set_life_state;

use super::super::item_level_fixture_tests::{carries, set_health};
use super::*;

const WITH_STATES: &str = r#"
const whole = body([]);
export default shopWith([], [], defineEntity({
  ...whole,
  components: {
    ...whole.components,
    lifeStates: { initial: "up", states: { up: {}, down: { touch: false } } },
  },
}) as never);
"#;

#[test]
fn a_dead_player_on_a_plate_is_refused_and_keeps_their_cash() {
    let mut shop = Shop::open("vend", false);
    let seen = ["cash", "slugs", "sold", "denied"];
    shop.hold("cash", 50);
    set_health(&shop.level, 0.0);
    shop.step_on();
    assert_eq!(shop.counts(seen), [50, 0, 0, 1]);
    set_health(&shop.level, 100.0);
    shop.step_on();
    assert_eq!(shop.counts(seen), [0, 8, 1, 1]);
}

/// Their state lets them work a switch, and neither a switch nor a press on a
/// shelf sells to them.
#[test]
fn a_player_whose_state_forbids_touch_buys_at_no_switch_and_no_shelf() {
    for shelf in [false, true] {
        let world = level_worked_by("use", "vend", shelf);
        let mut shop = Shop::open_in(world, WITH_STATES);
        let enter = |shop: &Shop, state: &str| {
            let ctx = &shop.level.ctx;
            let mut registry = ctx.registry.borrow_mut();
            set_life_state(ctx, &mut registry, &[shop.level.pawn], state);
        };
        shop.hold("cash", 400);
        stand_on(&shop.level, PLATE);
        enter(&shop, "down");
        shop.level.run(2);
        shop.level.use_pressed = true;
        shop.level.run(2);
        let seen = ["cash", "slugs", "sold", "machineDenied"];
        assert_eq!(shop.counts(seen), [400, 0, 0, 1], "shelf: {shelf}");
        assert_eq!(carries(&shop.level, "rack_gun"), 0);

        // The same press, back on their feet.
        enter(&shop, "up");
        shop.level.run(2);
        shop.level.use_pressed = true;
        shop.level.run(2);
        let bought = if shelf { [0, 0, 1, 1] } else { [350, 8, 1, 1] };
        assert_eq!(shop.counts(seen), bought, "shelf: {shelf}");
        assert_eq!(carries(&shop.level, "rack_gun"), usize::from(shelf));
    }
}
