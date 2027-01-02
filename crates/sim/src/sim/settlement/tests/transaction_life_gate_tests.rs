use postretro_foundation::{LifeStateProfile, PlayerMovementComponent, enter_life_state};

use super::*;

#[test]
fn dead_or_touch_forbidden_player_buys_nothing_by_ask() {
    for forbidden in [false, true] {
        let shop = Shop::with_players(1);
        shop.list("vend", &Sale::of(&[cash(50.0)], &[shells(8.0)]));
        shop.hold(0, "cash", 50);
        let pawn = shop.players[0];
        if forbidden {
            let mut registry = shop.ctx.registry.borrow_mut();
            let mut movement = registry
                .get_component::<PlayerMovementComponent>(pawn)
                .unwrap()
                .clone();
            let profile = LifeStateProfile {
                touch: false,
                ..LifeStateProfile::default()
            };
            enter_life_state(&mut movement, 1, &profile, 1);
            registry.set_component(pawn, movement).unwrap();
        } else {
            shop.set_health(0, 0.0);
        }
        assert!(!shop.ask(0, "vend"), "forbidden: {forbidden}");
        let held = shop.holdings(0);
        assert_eq!((held.cash, held.shells), (50, 0), "forbidden: {forbidden}");
    }
}
