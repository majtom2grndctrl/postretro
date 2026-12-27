// Attack speed on a host's swings.

use super::*;
use crate::sim::defense_parameter_tests::{expr, input, lit, set_global, slot};
use postretro_foundation::NumberOrIr;

pub(super) fn attack(speed: NumberOrIr) -> Option<WeaponSpeedDescriptor> {
    Some(WeaponSpeedDescriptor {
        attack: Some(speed),
        ..Default::default()
    })
}

#[test]
fn attack_speed_divides_swing_window_chain_and_recovery_each_from_its_own_baseline() {
    for (speed, window, opens, last, recovery) in [
        // 260 / 0.7 = 371 ms and so on, each rounded on its own.
        (0.7, 10..=17, 22, 55, 60),
        (0.8, 9..=15, 19, 48, 53),
        (2.0, 3..=6, 7, 19, 21),
    ] {
        let swing = |presses: &[u32]| {
            let mut host = Host::with_speed(blade(), attack(lit(speed)));
            let swept = host.sweeps(opens - 1, taps(&[0], &[]));
            host.tap(recovery + 5, presses);
            (swept, host.started()[1..].to_vec())
        };
        let (swept, next) = swing(&[opens]);
        assert_eq!(swept, window.collect::<Vec<_>>(), "speed {speed}");
        assert_eq!(next, [(opens, 1)], "speed {speed}: the chain opens");
        assert_eq!(
            swing(&[last]).1,
            [(last, 1)],
            "speed {speed}: its last tick"
        );
        assert_eq!(swing(&[last + 1]).1, after_recovery(last, recovery));
        assert_eq!(swing(&[recovery]).1, [(recovery, 0)], "speed {speed}");
    }
}

/// What a press just past the chain starts: the first strike once recovered.
fn after_recovery(last: u32, recovery: u32) -> Vec<(u32, u8)> {
    assert!(
        recovery - (last + 1) <= BUFFER,
        "fixture: the press is kept"
    );
    vec![(recovery, 0)]
}

#[test]
fn attack_speed_leaves_a_guns_cadence_alone() {
    let shots = |speed: Option<WeaponSpeedDescriptor>| {
        let mut host = Host::with_speed(blade(), speed);
        host.step(Hands {
            select: Some(GUN),
            ..OPEN
        });
        let mut fired = Vec::new();
        for tick in 1..100 {
            let before = host.weapon(GUN).shells_fired;
            host.step(if tick % 2 == 0 { PRESS } else { OPEN });
            if host.weapon(GUN).shells_fired > before {
                fired.push(tick);
            }
        }
        fired
    };
    let plain = shots(None);
    assert_eq!(plain, [2, 44, 86]);
    assert_eq!(shots(attack(lit(3.0))), plain);
}

/// A session at attack speed 1 whose speed is the slot `tune.speed`.
fn tunable() -> Host {
    let mut host = Host::new(blade());
    host.ctx
        .slot_table
        .borrow_mut()
        .insert("tune.speed".to_string(), slot(1.0, false))
        .unwrap();
    host.author_speed(attack(expr(input("tune.speed"))));
    host
}

// Pinned ordering P8, on a host.
#[test]
fn a_speed_that_changes_mid_combo_times_only_the_strikes_that_start_after() {
    let mut host = tunable();
    let mut swept = host.sweeps(4, taps(&[0], &[]));
    set_global(&host.ctx, "tune.speed", 2.0);
    // The first swing still opens its chain on tick 15 and no sooner.
    let second = OPENS;
    let third = second + 7;
    swept.extend(host.sweeps(third + 25, taps(&[OPENS - 2, third], &[])));

    assert_eq!(host.started(), [(0, 0), (second, 1), (third, 2)]);
    let mut expected: Vec<u32> = WINDOW.collect();
    expected.extend(second + 3..=second + 6);
    // An overhead's 250 to 330 ms at speed 2.
    expected.extend(third + 7..=third + 9);
    assert_eq!(swept, expected);

    // Nor does it shorten the recovery a swing already owes.
    let mut host = tunable();
    host.tap(4, &[0]);
    set_global(&host.ctx, "tune.speed", 2.0);
    host.tap(RECOVERY + 5, &[LAST + 1]);
    assert_eq!(host.started(), [(0, 0), (RECOVERY, 0)]);
}

impl Host {
    /// Give the player `speed`, as a hot reload of its descriptor does.
    pub(super) fn author_speed(&mut self, speed: Option<WeaponSpeedDescriptor>) {
        let old = self.ctx.data_registry.borrow().entities.clone();
        let mut new = old.clone();
        let player = new
            .iter_mut()
            .find(|descriptor| descriptor.canonical_name.as_deref() == Some("player"))
            .unwrap();
        player.weapon_speed = speed;
        self.commit(&old, new);
    }
}
