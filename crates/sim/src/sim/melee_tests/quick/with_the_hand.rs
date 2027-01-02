// What the weapon in hand may do beside a live quick swing.

use super::*;

// Pinned ordering P21, on a host.
#[test]
fn a_live_quick_swing_spends_the_guns_press_and_a_held_trigger_fires_after_it() {
    let mut pressed = Host::holding(rifle());
    let shots = pressed.shots(60, |tick| Hands {
        quick: tick == 0,
        primary: tick == LIVE - 1,
        ..OPEN
    });
    assert_eq!(shots, [0u32; 0], "spent on the swing's last live tick");

    let mut held = Host::holding(automatic());
    let shots = held.shots(LIVE + 1, |tick| Hands {
        quick: tick == 5,
        primary: tick >= 7,
        ..OPEN
    });
    assert_eq!(
        shots,
        [0u32; 0],
        "the swing is live to tick {}",
        5 + LIVE - 1
    );
    let mut held = Host::holding(automatic());
    let shots = held.shots(5 + LIVE, |tick| Hands {
        quick: tick == 5,
        primary: tick >= 7,
        ..OPEN
    });
    assert_eq!(shots, [5 + LIVE], "the first tick after it");
}

#[test]
fn a_blade_press_in_a_live_quick_swing_waits_for_its_end() {
    for (press, starts) in [
        (LIVE - BUFFER - 1, vec![]),
        (LIVE - BUFFER, vec![(LIVE, 0)]),
        (LIVE - 1, vec![(LIVE, 0)]),
    ] {
        let mut host = Host::holding(blade());
        host.play(60, |tick| Hands {
            quick: tick == 0,
            primary: tick == press,
            ..OPEN
        });
        assert_eq!(host.started(), starts, "pressed on {press}");
        assert_eq!(host.quick_started(), [0]);
    }
}

#[test]
fn a_reload_press_in_a_live_quick_swing_starts_no_reload() {
    let mut host = Host::holding(rifle());
    host.play(120, |tick| Hands {
        primary: tick == 0,
        quick: tick == 10,
        reload: tick == 15,
        ..OPEN
    });
    assert_eq!(host.weapon(BLADE).magazine, 9);
}

// Pinned ordering P22, on a host.
#[test]
fn a_quick_press_wins_the_tick_it_shares_with_a_shot() {
    let mut host = Host::holding(rifle());
    let both = Hands {
        primary: true,
        ..QUICK
    };
    let shots = host.shots(60, |tick| if tick == 3 { both } else { OPEN });
    assert_eq!(host.quick_started(), [3]);
    assert_eq!(shots, [0u32; 0], "the primary press is spent");
}

/// Two stances whose change holds the blade's starts for 60 ticks.
fn two_stances() -> Value {
    blade_with(|blade| blade["modeSwitchMs"] = json!(1000))
}

/// A knife that stabs in its default mode and slices in its other.
fn two_mode_knife() -> Value {
    let mut knife = knife();
    knife["modes"] = json!([
        { "name": "point" },
        { "name": "edge", "primary": {
            "trigger": "press", "recoveryMs": 390, "steps": [stab("slice")],
        } },
    ]);
    knife
}

// Pinned ordering P52, on a host.
#[test]
fn a_stance_change_and_a_quick_press_on_one_tick_both_happen() {
    let mut host = Host::armed(two_stances(), Some(two_mode_knife()), None);
    let second = KNIFE_RECOVERY + 2;
    host.step(Hands {
        quick: true,
        secondary: true,
        ..OPEN
    });
    assert_eq!(
        host.weapon(BLADE).applied_mode,
        Some(1),
        "the stance changes"
    );
    assert_eq!(host.quick_started(), [0], "on the tick the knife stabs");
    host.play(40, quick_taps(&[second]));
    assert!(host.weapon(BLADE).mode_switch_holds(second), "fixture");
    assert_eq!(
        host.quick_starts,
        [(0, "stab".to_string()), (second, "stab".to_string())],
        "the hold is the blade's alone, and no stance command reaches the knife"
    );
}

#[test]
fn a_quick_swing_costs_the_weapon_in_hand_no_recovery_and_no_heat_decay() {
    let hot = rifle_with(|rifle| {
        rifle["primary"]["recoveryMs"] = json!(700);
        rifle.as_object_mut().unwrap().remove("ammo");
        rifle["heat"] = json!({
            "perShot": 40, "overheatAt": 100, "coolPerSecond": 20,
            "coolDelayMs": 0,
        });
    });
    let mut plain = Host::holding(hot.clone());
    let mut swung = Host::holding(hot);
    for tick in 0..30 {
        let primary = tick == 0;
        plain.step(Hands { primary, ..OPEN });
        swung.step(Hands {
            primary,
            quick: tick == 5,
            ..OPEN
        });
        let (plain, swung) = (plain.weapon(BLADE), swung.weapon(BLADE));
        assert_eq!(plain.cooldown_remaining_ms, swung.cooldown_remaining_ms);
        assert_eq!(plain.heat, swung.heat, "tick {tick}");
    }
    assert_eq!(swung.quick_started(), [5]);
}

#[test]
fn a_weapon_put_away_through_a_quick_swing_keeps_its_recovery() {
    let mut host = Host::holding(blade());
    host.play(OPENS + 1, taps(&[0], &[]));
    host.step(QUICK);
    host.step(Hands {
        select: Some(GUN),
        ..OPEN
    });
    let frozen = host.weapon(BLADE).cooldown_remaining_ms;
    assert!(frozen > 0.0, "fixture: the blade still recovers");
    let knife = host.quick_weapon().cooldown_remaining_ms;
    host.play(OPENS + 13, |_| OPEN);
    assert_eq!(host.weapon(BLADE).cooldown_remaining_ms, frozen);
    assert!(
        host.quick_weapon().cooldown_remaining_ms < knife,
        "the quick weapon is never put away"
    );
}
