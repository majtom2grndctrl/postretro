// A charged strike: what its press decides, and what its release does.

use super::*;
use crate::sim::defense_parameter_tests::{expr, input, set_global, slot};

/// The blade charging its first action over 60 ticks, 12 at the least; charge
/// scales what a swing hurts and how far it reaches.
fn charged() -> Value {
    let by_charge = json!({ "op": "input", "name": "charge" });
    blade_with(|blade| {
        blade["primary"]["charge"] = json!({ "minMs": 200, "fullMs": 1000 });
        for step in 0..2 {
            blade["primary"]["steps"][step]["scale"] =
                json!({ "damage": by_charge.clone(), "reach": by_charge.clone() });
        }
    })
}

/// Holds the attack from tick `from` to just before `until`.
fn hold(from: u32, until: u32) -> impl Fn(u32) -> Hands {
    move |tick| {
        if (from..until).contains(&tick) {
            PRESS
        } else {
            OPEN
        }
    }
}

#[test]
fn a_charged_strike_sweeps_and_chains_from_its_release() {
    let release = 60;
    let mut host = Host::new(charged());
    let swept = host.sweeps(release + OPENS - 1, hold(0, release));
    let window: Vec<_> = WINDOW.map(|tick| release + tick).collect();
    assert_eq!(swept, window, "nothing while it charges");

    // The chain and recovery count from there too.
    for (press, next) in [
        (release + LAST, (release + LAST, 1)),
        (release + LAST + 1, (release + RECOVERY, 0)),
    ] {
        let mut host = Host::new(charged());
        host.play(release + RECOVERY + 5, |tick| {
            if tick < release || tick >= press {
                PRESS
            } else {
                OPEN
            }
        });
        assert_eq!(host.started(), [(0, 0), next], "pressed on {press}");
    }
}

#[test]
fn a_charged_strike_hurts_and_reaches_by_its_charge() {
    for (release, near_damage, hits_far) in [(30, 15.0, false), (60, 30.0, true)] {
        let mut host = Host::new(charged());
        let near = host.body(0.9);
        let far = host.body(1.6);
        host.play(release + OPENS, hold(0, release));
        assert!((host.damage(near) - near_damage).abs() < 1e-3);
        assert_eq!(host.damage(far) > 0.0, hits_far, "released on {release}");
    }
}

#[test]
fn a_charge_released_before_its_minimum_swings_nothing() {
    let mut host = Host::new(charged());
    let swept = host.sweeps(60, hold(0, 11));
    assert!(swept.is_empty(), "{swept:?}");
    let weapon = host.weapon(BLADE);
    assert_eq!(weapon.state, WieldableState::Idle);
    assert!(weapon.cooldown_remaining_ms <= 0.0, "and owes no recovery");
}

// Pinned ordering P46: the press latches the speed.
#[test]
fn a_charge_swings_at_the_speed_its_press_latched() {
    let mut host = Host::new(charged());
    host.ctx
        .slot_table
        .borrow_mut()
        .insert("tune.speed".to_string(), slot(2.0, false))
        .unwrap();
    host.author_speed(Some(WeaponSpeedDescriptor {
        attack: Some(expr(input("tune.speed"))),
        ..Default::default()
    }));
    let release = 60;
    host.play(5, |_| PRESS);
    set_global(&host.ctx, "tune.speed", 0.5);
    let swept = host.sweeps(release + 30, hold(0, release));
    assert_eq!(swept, (release + 3..=release + 6).collect::<Vec<_>>());
}

// A tap kept through recovery finds its trigger already up: the charge ends at
// once, short of its minimum, and never hangs.
#[test]
fn a_kept_tap_on_a_charged_action_does_not_leave_it_charging() {
    let mut host = Host::new(charged());
    host.play(60 + LAST + 1, hold(0, 60));
    host.step(PRESS);
    host.tap(60 + RECOVERY + 30, &[]);
    assert_eq!(host.weapon(BLADE).state, WieldableState::Idle);
    assert_eq!(host.weapon(BLADE).shells_fired, 1);
}
