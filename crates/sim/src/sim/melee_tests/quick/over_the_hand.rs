// What a quick press meets in the weapon in hand: a reload, a charge, a switch
// or a swing.

use super::*;

const RELOAD: Hands = Hands {
    reload: true,
    ..OPEN
};

/// Fire on tick 0 and reload from tick 10, with the quick press on `quick`.
fn reload_then_quick(quick: u32) -> impl Fn(u32) -> Hands {
    move |tick| match tick {
        0 => PRESS,
        10 => RELOAD,
        _ if tick == quick => QUICK,
        _ => OPEN,
    }
}

// Pinned ordering P17, on a host.
#[test]
fn a_quick_press_abandons_a_magazine_reload_with_nothing_loaded() {
    let mut host = Host::holding(rifle());
    host.play(24, reload_then_quick(25));
    assert_eq!(host.weapon(BLADE).state, WieldableState::Reloading);
    host.step(QUICK);
    assert_eq!(host.quick_started(), [25]);
    assert_eq!(host.weapon(BLADE).state, WieldableState::Idle, "same tick");
    host.play(120, |_| OPEN);
    let rifle = host.weapon(BLADE);
    assert_eq!(rifle.state, WieldableState::Idle, "no reload resumes");
    assert_eq!(rifle.magazine, 9, "the abandoned reload loaded nothing");
}

#[test]
fn a_reload_key_held_through_the_swing_starts_no_second_reload() {
    let mut host = Host::holding(rifle());
    host.play(120, |tick| Hands {
        primary: tick == 0,
        reload: tick >= 10,
        quick: tick == 25,
        ..OPEN
    });
    assert_eq!(host.quick_started(), [25]);
    assert_eq!(host.weapon(BLADE).magazine, 9);
}

// Pinned ordering P18, on a host: the weapon's own rule, and the mod's.
#[test]
fn a_reload_that_blocks_a_switch_spends_the_quick_press_and_completes() {
    let own = rifle_with(|rifle| rifle["blockDuringReload"] = json!(true));
    let excepted = rifle_with(|rifle| rifle["blockDuringReload"] = json!(false));
    for (rifle, mod_blocks, starts, magazine) in [
        (own, false, vec![], 10),
        (self::rifle(), true, vec![], 10),
        (excepted, true, vec![25], 9),
    ] {
        let mut host = Host::holding(rifle);
        host.block_during_reload = mod_blocks;
        host.play(120, reload_then_quick(25));
        assert_eq!(host.quick_started(), starts);
        assert_eq!(host.weapon(BLADE).magazine, magazine);
    }
}

#[test]
fn a_quick_press_ends_a_shell_reload_and_keeps_its_shells() {
    let mut host = Host::holding(rifle_with(|rifle| {
        rifle["resource"]["reloadStyle"] = json!("perShell");
        rifle["resource"]["reloadMs"] = json!(200);
    }));
    // Five shots leave room for five shells of 12 ticks each.
    host.play(35, taps(&[0, 7, 14, 21, 28], &[]));
    assert_eq!(host.weapon(BLADE).magazine, 5, "fixture");
    host.step(RELOAD);
    host.play(36 + 30, |_| OPEN);
    assert_eq!(host.weapon(BLADE).magazine, 7, "two shells in");
    host.step(QUICK);
    assert_eq!(host.quick_started(), [67]);
    assert_eq!(host.weapon(BLADE).state, WieldableState::Idle);
    host.play(200, |_| OPEN);
    assert_eq!(host.weapon(BLADE).magazine, 7, "kept, and no more");
}

// Pinned ordering P19, on a host.
#[test]
fn a_quick_press_cancels_a_charge_with_no_shot_unless_the_charge_refuses_it() {
    for (interrupts, starts, shots) in [
        (json!({}), vec![20], vec![]),
        (json!({ "quickMelee": true }), vec![20], vec![]),
        (json!({ "quickMelee": false }), vec![], vec![40]),
    ] {
        let mut host = Host::holding(charged(interrupts.clone()));
        let fired = host.shots(80, |tick| Hands {
            primary: tick < 40,
            quick: tick == 20,
            ..OPEN
        });
        assert_eq!(host.quick_started(), starts, "{interrupts}");
        assert_eq!(fired, shots, "{interrupts}");
        assert_eq!(
            host.weapon(BLADE).magazine,
            10 - shots.len() as u32,
            "{interrupts}: a cancelled charge debits nothing"
        );
    }
}

/// The blade's own way down and up: 18 ticks each.
fn slow_blade() -> Value {
    blade_with(|blade| {
        blade["lowerMs"] = json!(300);
        blade["raiseMs"] = json!(300);
    })
}

// Pinned ordering P20, on a host. The gun comes up in no time; the blade, put
// away on tick 0, is back in hand from its lower's end on a raise of 18 ticks.
#[test]
fn a_quick_press_is_spent_by_a_lower_and_waits_only_for_the_end_of_a_raise() {
    let raised = {
        let mut host = Host::holding(slow_blade());
        host.step(Hands {
            select: Some(GUN),
            ..OPEN
        });
        assert_eq!(host.weapon(BLADE).state, WieldableState::Lowering);
        host.play(20, |_| OPEN);
        host.step(Hands {
            select: Some(BLADE),
            ..OPEN
        });
        while host.weapon(BLADE).state == WieldableState::Raising {
            host.step(OPEN);
        }
        // The raise ran out on the last tick stepped.
        host.tick - 1
    };
    assert!(raised > 30, "fixture: the raise runs");
    for (press, start) in [
        (0, None),
        // Inside the buffer of the gun being up, but the lower spends it.
        (15, None),
        (raised - BUFFER - 1, None),
        (raised - BUFFER, Some(raised)),
        (raised - 1, Some(raised)),
        (raised, Some(raised)),
    ] {
        let mut host = Host::holding(slow_blade());
        host.play(80, |tick| Hands {
            quick: tick == press,
            select: match tick {
                0 => Some(GUN),
                21 => Some(BLADE),
                _ => None,
            },
            ..OPEN
        });
        assert_eq!(
            host.quick_started(),
            Vec::from_iter(start),
            "pressed on {press}, up on {raised}"
        );
    }
}

#[test]
fn a_quick_press_in_the_blades_swing_or_the_rifles_burst_waits_inside_the_buffer() {
    let burst = rifle_with(|rifle| {
        rifle["primary"]["steps"] = json!([
            { "kind": "shot" }, { "kind": "wait", "durationMs": 400 }, { "kind": "shot" },
        ]);
    });
    // The slash is live until its chain opens; the burst until its last shot.
    for (hand, free) in [(blade(), OPENS), (burst, 25)] {
        for (press, start) in [
            (free - BUFFER - 1, None),
            (free - BUFFER, Some(free)),
            (free - 1, Some(free)),
            (free, Some(free)),
        ] {
            let mut host = Host::holding(hand.clone());
            host.play(100, |tick| Hands {
                primary: tick == 0,
                quick: tick == press,
                ..OPEN
            });
            let expected = Vec::from_iter(start);
            assert_eq!(host.quick_started(), expected, "{press} of {free}");
        }
    }
}

#[test]
fn a_quick_press_inside_the_knifes_own_recovery_waits_for_it() {
    for (press, second) in [
        (KNIFE_RECOVERY - BUFFER - 1, None),
        (KNIFE_RECOVERY - BUFFER, Some(KNIFE_RECOVERY)),
        (KNIFE_RECOVERY, Some(KNIFE_RECOVERY)),
    ] {
        let mut host = Host::holding(rifle());
        host.play(80, quick_taps(&[0, press]));
        let expected: Vec<_> = [Some(0), second].into_iter().flatten().collect();
        assert_eq!(host.quick_started(), expected, "pressed on {press}");
    }
}
