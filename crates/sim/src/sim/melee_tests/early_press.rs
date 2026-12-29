// Presses made before the pawn is free: kept, replaced, spent and cut.

use super::*;

// Pinned ordering P6: the buffer reaches back 150 ms from the opening tick.
#[test]
fn a_press_inside_the_buffer_starts_the_next_strike_on_the_opening_tick() {
    for (press, next) in [
        (OPENS - BUFFER - 1, None),
        (OPENS - BUFFER, Some((OPENS, 1))),
        (OPENS - 1, Some((OPENS, 1))),
    ] {
        let mut host = Host::new(blade());
        host.tap(LAST + 20, &[0, press]);
        let expected: Vec<_> = [Some((0, 0)), next].into_iter().flatten().collect();
        assert_eq!(host.started(), expected, "pressed on {press}");
    }
}

#[test]
fn an_early_press_on_a_hitscan_weapon_is_consumed() {
    let mut host = Host::new(blade());
    let draw = Hands {
        select: Some(GUN),
        ..OPEN
    };
    host.step(draw);
    host.tap(80, &[5, 5 + RECOVERY - 1]);
    assert_eq!(host.weapon(GUN).shells_fired, 1);
}

#[test]
fn only_the_newest_early_press_is_kept() {
    let twin = || {
        let mut thrust = rising();
        thrust["name"] = json!("thrust");
        two_actions(json!({ "trigger": "press", "recoveryMs": 500, "steps": [thrust] }))
    };
    let (first, second) = (RECOVERY - 6, RECOVERY - 3);
    // Out of the chain, so both actions wait for the same recovery.
    let mut to_alt = Host::new(twin());
    to_alt.play(120, taps(&[0, LAST + 1], &[LAST + 2]));
    assert_eq!(to_alt.starts[1..], [(RECOVERY, 0, "thrust".into())]);

    let mut to_main = Host::new(twin());
    to_main.play(120, taps(&[0, LAST + 2], &[LAST + 1]));
    assert_eq!(to_main.starts[1..], [(RECOVERY, 0, "slash".into())]);

    // A press on the same action moves nothing but the clock it is kept by.
    let mut twice = Host::new(blade_with(|blade| {
        blade["primary"]["steps"][0]["chain"] = json!({ "startMs": 260, "endMs": 300 });
    }));
    twice.tap(120, &[0, first, second]);
    assert_eq!(
        twice.started(),
        [(0, 0), (RECOVERY, 0)],
        "one start, not two"
    );
}

#[test]
fn a_press_in_the_raise_starts_as_the_blade_is_up() {
    let raised = 30;
    for (press, start) in [
        (raised - BUFFER, Some((raised, 0))),
        (raised - BUFFER - 1, None),
    ] {
        let mut host = Host::new(blade_with(|blade| blade["raiseMs"] = json!(500)));
        host.step(Hands {
            select: Some(GUN),
            ..OPEN
        });
        host.step(Hands {
            select: Some(BLADE),
            ..OPEN
        });
        assert_eq!(host.weapon(BLADE).state, WieldableState::Raising);
        // The raise began on tick 1 and runs its first tick on the next.
        host.tap(raised + 40, &[1 + press]);
        let expected: Vec<_> = start.map(|(tick, at)| (1 + tick, at)).into_iter().collect();
        assert_eq!(host.started(), expected, "pressed on {press}");
    }
}

/// The blade whose stance change holds starts for 24 ticks.
fn held_after_change() -> Value {
    blade_with(|blade| blade["modeSwitchMs"] = json!(400))
}
const HOLD: u32 = 24;

#[test]
fn a_press_as_the_hold_after_a_stance_change_ends_starts_the_new_stance() {
    for (press, start) in [
        (HOLD - BUFFER - 1, None),
        (HOLD - BUFFER, Some((HOLD, 0, "rising".to_string()))),
    ] {
        let mut host = Host::new(held_after_change());
        host.play(HOLD + 40, taps(&[press], &[0]));
        assert_eq!(host.starts, Vec::from_iter(start), "pressed on {press}");
    }
}

#[test]
fn a_press_kept_across_a_stance_change_starts_the_new_stance_if_free_in_time() {
    let press = RECOVERY - 2;
    let change = RECOVERY - 1;
    let mut free = Host::new(blade());
    free.play(120, taps(&[0, press], &[change]));
    assert_eq!(free.starts[1..], [(RECOVERY, 0, "rising".into())]);

    let mut held = Host::new(held_after_change());
    held.play(120, taps(&[0, press], &[change]));
    assert_eq!(held.started(), [(0, 0)], "the hold outlasts the buffer");
}

// Pinned ordering P37.
#[test]
fn a_kept_press_goes_with_the_swing_that_is_cut() {
    let (press, cut) = (OPENS - 5, OPENS - 3);
    type Cut = fn(&mut Host);
    let cuts: [(&str, Cut); 4] = [
        ("a vault", |host| host.vault_until(OPENS + 2)),
        ("a death", |host| {
            host.set_health(0.0);
            host.step(OPEN);
        }),
        ("a switch to a gun", |host| {
            host.step(Hands {
                select: Some(GUN),
                ..OPEN
            });
        }),
        ("a hot reload", |host| {
            host.hot_reload(blade_with(|blade| blade["damage"] = json!(31)));
        }),
    ];
    for (what, cut_by) in cuts {
        let mut host = Host::new(blade());
        host.tap(cut - 1, &[0, press]);
        cut_by(&mut host);
        host.tap(RECOVERY + 20, &[]);
        assert_eq!(host.started(), [(0, 0)], "{what} drops the press");
        assert_eq!(host.weapon(GUN).shells_fired, 0, "{what}: the gun is idle");
    }
}

#[test]
fn a_press_made_in_a_vault_waits_only_while_it_is_held() {
    for (held, starts) in [(true, vec![(14, 0)]), (false, vec![])] {
        let mut host = Host::new(blade());
        host.tap(9, &[]);
        host.vault_with(14, |tick| if held || tick == 10 { PRESS } else { OPEN });
        host.play(60, |_| if held { PRESS } else { OPEN });
        assert_eq!(host.started(), starts, "held {held}");
    }
}
