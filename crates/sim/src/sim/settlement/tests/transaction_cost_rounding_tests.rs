use postretro_test_log_capture::LogCapture;

use super::*;
use crate::sim::defense_parameter_tests::div;

fn idle_ms(shop: &Shop) -> f32 {
    let registry = shop.ctx.registry.borrow();
    registry
        .get_component::<AmmoReserve>(shop.players[0])
        .unwrap()
        .entry("cash")
        .unwrap()
        .idle_ms()
}

#[test]
fn fractional_cost_ceils_zero_free_and_negative_or_non_finite_refuses_with_warning() {
    let gives = [shells(1.0)];
    let mut shop = Shop::with_players(1);
    shop.hold(0, "cash", 100);

    let fraction = [resource("cash", expr(constant(49.2)))];
    assert!(shop.sell(0, &Sale::of(&fraction, &gives)).is_ok());
    assert_eq!(shop.holdings(0).cash, 50);

    let free = [resource("cash", expr(constant(0.0)))];
    assert!(shop.sell(0, &Sale::of(&free, &gives)).is_ok());
    assert_eq!(shop.holdings(0).cash, 50);

    for bad in [constant(-5.0), div(constant(1.0), constant(0.0))] {
        let capture = LogCapture::start();
        shop.ctx.sales.borrow_mut().warnings.clear();
        let cost = [shells(0.0), resource("cash", expr(bad))];
        for _ in 0..3 {
            assert_eq!(
                shop.sell(0, &Sale::of(&cost, &gives)),
                Err(Refusal::BadCost)
            );
        }
        capture.assert_logged_once(log::Level::Warn, "`sale`: `cost[1]`");
    }
}

#[test]
fn only_a_cost_that_is_paid_restarts_the_refill_delay() {
    let mut shop = Shop::with_players(1);
    shop.hold(0, "cash", 40);
    let rested = idle_ms(&shop);
    assert!(rested > 0.0);

    let gives = [shells(8.0)];
    assert_eq!(
        shop.sell(0, &Sale::of(&[cash(41.0)], &gives)),
        Err(Refusal::CannotPay)
    );
    assert_eq!(idle_ms(&shop), rested, "a refused sale");
    assert!(shop.sell(0, &Sale::of(&[cash(0.0)], &gives)).is_ok());
    assert_eq!(idle_ms(&shop), rested, "a free one");
    assert!(shop.sell(0, &Sale::of(&[cash(1.0)], &gives)).is_ok());
    assert_eq!(idle_ms(&shop), 0.0, "a paid one");
}

/// Regression: a slot's price below what its number can show moved nothing, and
/// the sale went through for free.
#[test]
fn a_cost_too_small_to_take_off_a_slot_is_not_paid() {
    let mut shop = Shop::with_players(1);
    shop.set_slot(0, "skills.xp", 1000.0);
    let speck = [slot("skills.xp", lit(1.0e-6))];
    assert_eq!(
        shop.sell(0, &Sale::of(&speck, &[shells(8.0)])),
        Err(Refusal::CannotPay)
    );
    assert_eq!(shop.slot(0, "skills.xp"), 1000.0);
    assert_eq!(shop.holdings(0).shells, 0);
}
