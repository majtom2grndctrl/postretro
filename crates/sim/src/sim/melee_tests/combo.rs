// Which strike a press begins once the pawn is free: chains and where they end.

use super::*;

// Pinned ordering P6: both ends of the chain count.
#[test]
fn a_press_on_either_end_of_a_chain_runs_the_next_strike() {
    for press in [OPENS, LAST] {
        let mut host = Host::new(blade());
        host.tap(LAST + 20, &[0, press]);
        assert_eq!(host.started(), [(0, 0), (press, 1)], "pressed on {press}");
    }
}

#[test]
fn a_press_one_tick_past_the_chain_runs_the_first_strike_once_recovered() {
    let mut host = Host::new(blade());
    host.tap(80, &[0, LAST + 1]);
    assert_eq!(host.started(), [(0, 0), (RECOVERY, 0)]);

    // Recovery that outlasts the buffer spends the press.
    let mut slow = Host::new(blade_with(|blade| {
        blade["primary"]["recoveryMs"] = json!(900)
    }));
    slow.tap(80, &[0, LAST + 1]);
    assert_eq!(slow.started(), [(0, 0)]);
}

// Pinned ordering P7: the last strike leaves no chain.
#[test]
fn a_press_after_the_last_strike_waits_for_recovery_from_its_start() {
    let third = 2 * OPENS;
    let recovered = third + RECOVERY;
    for (press, restart) in [
        (recovered - BUFFER - 1, None),
        (recovered - BUFFER, Some(recovered)),
        (recovered, Some(recovered)),
    ] {
        let mut host = Host::new(blade());
        host.tap(recovered + 20, &[0, OPENS, third, press]);
        let mut expected = vec![(0, 0), (OPENS, 1), (third, 2)];
        expected.extend(restart.map(|tick| (tick, 0)));
        assert_eq!(host.started(), expected, "pressed on {press}");
    }
}

#[test]
fn a_held_trigger_runs_the_combo_through_and_restarts_it_after_recovery() {
    let mut host = Host::new(blade_with(|blade| {
        blade["primary"]["trigger"] = json!("hold")
    }));
    host.play(90, |_| PRESS);
    let third = 2 * OPENS;
    let again = third + RECOVERY;
    assert_eq!(
        host.started(),
        [
            (0, 0),
            (OPENS, 1),
            (third, 2),
            (again, 0),
            (again + OPENS, 1)
        ]
    );
}

#[test]
fn a_press_on_the_other_action_inside_a_chain_waits_and_runs_its_own_first_strike() {
    let thrust = || {
        let mut steps = json!([rising(), rising()]);
        steps[0]["name"] = json!("thrust");
        steps[0]["chain"] = json!({ "startMs": 200, "endMs": 400 });
        two_actions(json!({ "trigger": "press", "recoveryMs": 500, "steps": steps }))
    };
    let inside = OPENS + 5;
    let mut early = Host::new(thrust());
    early.play(80, taps(&[0], &[inside]));
    assert_eq!(early.started(), [(0, 0)], "recovery is a while off");

    let mut host = Host::new(thrust());
    host.play(80, taps(&[0], &[RECOVERY - BUFFER]));
    assert_eq!(
        host.starts,
        [(0, 0, "slash".into()), (RECOVERY, 0, "thrust".into())]
    );
}

// Pinned ordering P53, on a host.
#[test]
fn a_stance_change_ends_the_chain_even_when_it_is_changed_back() {
    for (stance, alts, first) in [
        ("changed", &[5][..], "rising"),
        ("changed and changed back", &[5, 8], "slash"),
    ] {
        let mut inside = Host::new(blade());
        inside.play(80, taps(&[0, OPENS + 5], alts));
        assert_eq!(inside.started(), [(0, 0)], "{stance}: no next strike");

        let mut host = Host::new(blade());
        host.play(80, taps(&[0, RECOVERY - 1], alts));
        assert_eq!(
            host.starts,
            [(0, 0, "slash".into()), (RECOVERY, 0, first.into())],
            "{stance}"
        );
    }
}

#[test]
fn two_selections_on_one_tick_that_end_in_the_same_stance_leave_the_chain() {
    let mut host = Host::new(blade());
    host.play(OPENS + 5, |tick| Hands {
        primary: [0, OPENS].contains(&tick),
        next_mode: if tick == 5 { 2 } else { 0 },
        ..OPEN
    });
    assert_eq!(host.started(), [(0, 0), (OPENS, 1)]);
}

#[test]
fn a_press_on_the_one_tick_of_a_chain_shorter_than_a_tick_runs_the_next_strike() {
    for (rate, only) in [(30, 7), (60, 15), (240, 62)] {
        let runs = |offset: u32| {
            let mut host = Host::new(blade_with(|blade| {
                blade["primary"]["recoveryMs"] = json!(5000);
                blade["primary"]["steps"][0]["chain"] = json!({ "startMs": 261, "endMs": 262 });
            }));
            host.step(PRESS);
            host.retime(rate);
            host.tap(only + 10, &[only + offset]);
            host.started()[1..].to_vec()
        };
        assert_eq!(runs(0), [(only, 1)], "{rate} Hz");
        assert_eq!(runs(1), [], "{rate} Hz, a tick late");
    }
}

impl Host {
    /// Time the running strike as a fixed tick of `rate` would: the machine
    /// itself counts ticks of one rate.
    fn retime(&mut self, rate: u32) {
        let mut weapon = self.weapon(BLADE);
        let ticks = weapon
            .activation_programs
            .lane(None, ActivationLane::Primary)
            .unwrap()
            .strikes[0]
            .timing
            .ticks(1000, rate, true);
        let WieldableState::Executing(cursor) = &mut weapon.state else {
            panic!("the swing is live: {:?}", weapon.state);
        };
        cursor.strike.as_mut().unwrap().ticks = ticks;
        cursor.due_tick = cursor.token.start_tick + ticks.live_last;
        let mut registry = self.ctx.registry.borrow_mut();
        registry.set_component(self.weapons[BLADE], weapon).unwrap();
    }
}
