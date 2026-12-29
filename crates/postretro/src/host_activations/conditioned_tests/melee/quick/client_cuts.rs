// The cuts a client makes itself, each on its own client tick, over a host whose
// machine ran ahead of that tick.
// See: context/lib/networking.md §Combat authority

use super::put_away::{PUT_AWAY, chained_knife, declared_around, knife_state, select, two_guns};
use super::*;

const NEXT: u32 = PUT_AWAY + 1;

/// How the client ends what its hand runs on [`PUT_AWAY`].
#[derive(Debug, Clone, Copy, PartialEq)]
enum Cut {
    Reload,
    /// A menu, or the window losing focus.
    Cancel,
}

/// A blade in hand, swinging as the knife does.
fn hand_blade() -> WeaponDescriptor {
    weapon(knife_json())
}

/// Four shots, six ticks apart.
fn burst_rifle() -> WeaponDescriptor {
    rifle_with(|rifle| {
        let shot = json!({ "kind": "shot" });
        let wait = json!({ "kind": "wait", "durationMs": 100 });
        rifle["primary"]["steps"] = json!([shot, wait, shot, wait, shot, wait, shot]);
    })
}

/// A knife whose stab is live from its first tick to its 36th.
fn long_knife() -> Value {
    let mut knife = knife_json();
    let stab = &mut knife["primary"]["steps"][0];
    stab["swingMs"] = json!(800);
    stab["window"] = json!({ "startMs": 0, "endMs": 600 });
    knife["primary"]["recoveryMs"] = json!(900);
    knife
}

impl Joined {
    /// One tick with nothing pressed, whose command cancels whatever runs, as the
    /// input layer's capture sends it.
    fn cancel(&mut self) {
        let live = crate::client_weapon::local_live_execution(&self.fixture.local.borrow());
        let mut command = self.command(OPEN);
        command.activation.cancel = live.map(|(_, token)| token);
        assert!(
            command.activation.cancel.is_some(),
            "fixture: something runs"
        );
        self.fixture.step(START + self.tick, command);
        self.hear_of_reloads();
        self.tick += 1;
    }
}

// Regression: the host finished the swing or burst before it heard of the cut, went
// by that end, and refused the next start on the other weapon.
#[test]
fn conditioned_cut_in_the_hand_frees_the_knife_on_the_clients_next_tick() {
    for link in links() {
        for hand in [hand_blade(), burst_rifle()] {
            for cut in [Cut::Reload, Cut::Cancel] {
                for stalled in [false, true] {
                    let mut joined = Joined::holding(link, hand.clone());
                    joined.step(FIRE);
                    if stalled {
                        joined.fixture.stall_uplink();
                    }
                    joined.play(PUT_AWAY, |_| OPEN);
                    match cut {
                        Cut::Reload => joined.step(RELOAD),
                        Cut::Cancel => joined.cancel(),
                    }
                    joined.step(STAB);
                    if stalled {
                        joined.play(LIVE + 20, |_| OPEN);
                        joined.fixture.end_stall();
                    }
                    joined.settle();
                    let label = format!("{cut:?}, stalled {stalled}, {link:?}");
                    let starts = [(0, PRIMARY), (NEXT, QUICK)];
                    assert_eq!(joined.sent(), starts, "{label}");
                    assert_eq!(joined.fixture.lane_refusals, [], "{label}");
                    assert_eq!(joined.admitted(), starts, "{label}");
                }
            }
        }
    }
}

// Regression: the cancel closed the window on the tick the host had simulated, as far
// short of its own as the swing's clock ran ahead.
#[test]
fn conditioned_cancel_ends_a_swing_on_the_clients_tick_however_far_ahead_the_host_ran() {
    for link in links() {
        for stall in 0..12 {
            let mut joined = Joined::armed(link, rifle(), None, long_knife());
            joined.step(STAB);
            if stall > 0 {
                joined.fixture.stall_uplink();
            }
            joined.play(PUT_AWAY, |_| OPEN);
            joined.cancel();
            joined.play(PUT_AWAY + stall, |_| OPEN);
            if stall > 0 {
                joined.fixture.end_stall();
            }
            let hurt = declared_around(&mut joined, 60, |_| OPEN);
            let label = format!("stalled {stall} more, {link:?}");
            assert_eq!(hurt, [KNIFE_DAMAGE, 0.0], "{label}");
            assert!(joined.fixture.cancelled(quick(0)), "{label}");
            assert!(knife_state(&joined).is_idle(), "{label}");
        }
    }
}

#[test]
fn conditioned_cancel_ends_a_combo_the_host_had_already_opened() {
    for link in links() {
        for stalled in [false, true] {
            let mut joined = Joined::armed(link, rifle(), None, chained_knife());
            joined.step(STAB);
            if stalled {
                joined.fixture.stall_uplink();
            }
            joined.play(PUT_AWAY, |_| OPEN);
            joined.cancel();
            if stalled {
                joined.play(LIVE + 20, |_| OPEN);
                joined.fixture.end_stall();
            }
            // The stab after the cancel is the first again, on both.
            joined.play(40, |_| OPEN);
            joined.step(STAB);
            joined.assert_both_ran(&[(0, QUICK), (40, QUICK)]);
            let strikes = joined.fixture.declared_strikes();
            assert_eq!(strikes, [(START, 0), (START + 40, 0)]);
        }
    }
}

// Regression: the host had finished the quick swing by the time it heard of a reload
// press its client spent under it, so it reloaded and ended the combo in hand.
#[test]
fn conditioned_reload_press_under_a_quick_swing_is_spent_however_far_ahead_the_host_ran() {
    for link in links() {
        for stalled in [false, true] {
            let mut joined = Joined::holding(link, weapon(chained_knife()));
            joined.step(FIRE);
            let stab = PUT_AWAY + 20;
            joined.play(stab, |_| OPEN);
            joined.step(STAB);
            if stalled {
                joined.fixture.stall_uplink();
            }
            joined.step(RELOAD);
            // The button stays down past the swing's end: still the same press.
            joined.play(stab + LIVE + 4, |_| RELOAD);
            joined.step(FIRE);
            if stalled {
                joined.play(stab + LIVE + 20, |_| OPEN);
                joined.fixture.end_stall();
            }
            joined.settle();
            let next = stab + LIVE + 4;
            let label = format!("stalled {stalled}, {link:?}");
            let starts = [(0, PRIMARY), (stab, QUICK), (next, PRIMARY)];
            assert_eq!(joined.sent(), starts, "{label}");
            assert_eq!(joined.admitted(), starts, "{label}");
            let strikes = joined.fixture.declared_strikes();
            assert_eq!(strikes.last(), Some(&(START + next, 1)), "fixture: {label}");
            assert_eq!(joined.fixture.lane_refusals, [], "{label}");
        }
    }
}

/// What the host makes of the client's switch to slot 1.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Answer {
    AlreadyActive,
    /// The host lost that weapon, and the client has yet to hear.
    Refused,
}

// Regression: only a switch that changed the host's hand cut the quick swing, which
// ran on past the client's cut and refused its next start.
#[test]
fn conditioned_switch_the_host_need_not_or_will_not_make_cuts_the_quick_swing() {
    for link in links() {
        for answer in [Answer::AlreadyActive, Answer::Refused] {
            for stalled in [false, true] {
                let mut joined = two_guns(link, knife_json());
                match answer {
                    Answer::AlreadyActive => joined.fixture.diverge_host_active_slot(1),
                    Answer::Refused => {
                        let gone = joined.fixture.host_weapon(1);
                        joined.fixture.host.borrow_mut().despawn(gone).unwrap();
                    }
                }
                joined.step(STAB);
                if stalled {
                    joined.fixture.stall_uplink();
                }
                joined.play(PUT_AWAY, |_| OPEN);
                joined.step(select(1));
                let fires = answer == Answer::AlreadyActive;
                joined.step(if fires { FIRE } else { OPEN });
                if stalled {
                    joined.play(LIVE + 20, |_| OPEN);
                    joined.fixture.end_stall();
                }
                let hurt = declared_around(&mut joined, 60, |_| OPEN);
                let label = format!("{answer:?}, stalled {stalled}, {link:?}");
                let answers: Vec<_> = joined
                    .fixture
                    .switch_outcomes
                    .iter()
                    .map(|&(_, _, accepted)| accepted)
                    .collect();
                assert_eq!(answers, [fires], "fixture: {label}");
                assert_eq!(hurt, [KNIFE_DAMAGE, 0.0], "{label}");
                let starts: &[_] = if fires {
                    &[(0, QUICK), (NEXT, PRIMARY)]
                } else {
                    &[(0, QUICK)]
                };
                assert_eq!(joined.sent(), starts, "{label}");
                assert_eq!(joined.admitted(), starts, "{label}");
                assert_eq!(joined.fixture.lane_refusals, [], "{label}");
                assert_eq!(joined.fixture.cancelled(quick(0)), !stalled, "{label}");
                assert!(knife_state(&joined).is_idle(), "{label}");
            }
        }
    }
}

// The host replaced its knife, as a reload of the mod's scripts does, and the client
// has yet to hear: it goes on with a combo the host no longer has.
#[test]
fn conditioned_press_made_before_the_client_hears_of_a_reload_is_refused_and_the_next_runs() {
    const RELOADED: u32 = 10;
    for link in links() {
        let mut joined = Joined::armed(link, rifle(), None, chained_knife());
        joined.step(STAB);
        while !joined.fixture.about_to_resolve(START + RELOADED) {
            joined.step(OPEN);
        }
        let press = joined.tick;
        {
            let mut registry = joined.fixture.host.borrow_mut();
            let Ok(ComponentValue::Weapon(knife)) =
                registry.get_component_value_mut(joined.knife, ComponentKind::Weapon)
            else {
                panic!("fixture: the host has the knife")
            };
            knife.refresh_from_descriptor(&weapon(chained_knife()));
        }
        joined.step(STAB);
        let next = press + 130;
        joined.play(next, |_| OPEN);
        joined.step(STAB);
        joined.settle();
        let strikes = joined.fixture.declared_strikes();
        let sent = [(START, 0), (START + press, 1), (START + next, 0)];
        assert_eq!(strikes, sent, "{link:?}");
        assert_eq!(joined.admitted(), [(0, QUICK), (next, QUICK)], "{link:?}");
        let live = crate::client_weapon::local_live_execution(&joined.fixture.local.borrow());
        assert_eq!(live, None, "{link:?}");
    }
}
