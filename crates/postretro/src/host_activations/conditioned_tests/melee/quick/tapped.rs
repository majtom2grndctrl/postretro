// A quick tap that goes down and up between two ticks, over a charge in hand, by the
// input layer's own capture.

use super::*;
use crate::input::{Action, ActionSnapshot, ActivationInputCapture, ButtonState};

const TAP: u32 = 20;

fn charged_rifle(interrupts: &Value) -> WeaponDescriptor {
    rifle_with(|rifle| {
        rifle["primary"]["charge"] =
            json!({ "minMs": 150, "fullMs": 1000, "interruptedBy": interrupts });
    })
}

fn charged_knife() -> Value {
    let mut knife = knife_json();
    knife["primary"]["charge"] = json!({ "minMs": 0, "fullMs": 1000 });
    knife
}

/// Hold the rifle's trigger from tick 0 to `let_go`, and tap quick melee on [`TAP`].
fn tap_over_a_charge(link: LinkConfig, interrupts: &Value, let_go: u32) -> Joined {
    let hand = charged_rifle(interrupts);
    let mut joined = Joined::armed(link, hand, None, charged_knife());
    let mut capture = ActivationInputCapture::default();
    let edge = |action, state| ActionSnapshot::with_button_state(action, state);
    while joined.tick < 140 {
        let tick = joined.tick;
        if tick == 0 {
            capture.observe(&edge(Action::Shoot, ButtonState::Pressed));
        }
        if tick == TAP {
            capture.observe(&edge(Action::QuickMelee, ButtonState::Pressed));
            capture.observe(&edge(Action::QuickMelee, ButtonState::Released));
        }
        if tick == let_go {
            capture.observe(&edge(Action::Shoot, ButtonState::Released));
        }
        let mut command = joined.command(Hands {
            primary: tick < let_go,
            // The latch shows a tap as down for the tick that takes it.
            quick: tick == TAP,
            ..OPEN
        });
        let live = crate::client_weapon::local_live_execution(&joined.fixture.local.borrow());
        capture.set_active(live.map(|(_, token)| token));
        command.activation = capture.command(START + tick);
        joined.fixture.step(START + tick, command);
        joined.hear_of_reloads();
        joined.tick += 1;
    }
    joined.settle();
    joined
}

// Regression: the tap's release went nowhere, so the knife charged on for good.
#[test]
fn conditioned_quick_tap_over_a_charge_lets_go_of_the_weapon_it_started() {
    for link in links() {
        let joined = tap_over_a_charge(link, &json!({}), 60);
        assert_eq!(joined.admitted(), [(TAP, QUICK)], "{link:?}");
        assert!(joined.fixture.cancelled(token(START, PRIMARY)));
        near(joined.fixture.damage(), KNIFE_DAMAGE);
        assert_eq!(joined.host_hand().magazine, 10);
        assert!(joined.host_weapon(joined.knife).state.is_idle(), "{link:?}");
        let live = crate::client_weapon::local_live_execution(&joined.fixture.local.borrow());
        assert_eq!(live, None, "{link:?}");
    }
}

// Regression: a command names one start, so the other trigger's release was lost with
// it, and the charge that began in its place held on for good.
#[test]
fn conditioned_shoot_tapped_beside_a_refused_quick_tap_is_let_go_of() {
    /// The stab is over, and the knife recovers for longer than a press is kept.
    const BOTH: u32 = RECOVERY - BUFFER - 1;
    for link in links() {
        for (knife, starts) in [
            (true, &[(0, QUICK), (BOTH, PRIMARY)][..]),
            (false, &[(BOTH, PRIMARY)]),
        ] {
            let rifle = rifle_with(|rifle| {
                rifle["primary"]["charge"] = json!({ "minMs": 0, "fullMs": 1000 });
            });
            let mut joined = Joined::armed(link, rifle, None, knife_json());
            if !knife {
                joined.take_knife();
            }
            let mut capture = ActivationInputCapture::default();
            while joined.tick < 60 {
                let tick = joined.tick;
                let mut tapped = Vec::new();
                if tick == 0 || tick == BOTH {
                    tapped.push(Action::QuickMelee);
                }
                if tick == BOTH {
                    tapped.push(Action::Shoot);
                }
                for state in [ButtonState::Pressed, ButtonState::Released] {
                    for &action in &tapped {
                        capture.observe(&ActionSnapshot::with_button_state(action, state));
                    }
                }
                let mut command = joined.command(Hands {
                    primary: tapped.contains(&Action::Shoot),
                    quick: tapped.contains(&Action::QuickMelee),
                    ..OPEN
                });
                let live =
                    crate::client_weapon::local_live_execution(&joined.fixture.local.borrow());
                capture.set_active(live.map(|(_, token)| token));
                command.activation = capture.command(START + tick);
                joined.fixture.step(START + tick, command);
                joined.hear_of_reloads();
                joined.tick += 1;
            }
            joined.settle();
            assert_eq!(joined.admitted(), starts, "knife {knife}, {link:?}");
            assert_eq!(joined.host_hand().magazine, 9, "knife {knife}, {link:?}");
            let live = crate::client_weapon::local_live_execution(&joined.fixture.local.borrow());
            assert_eq!(live, None, "knife {knife}, {link:?}");
        }
    }
}

#[test]
fn conditioned_quick_tap_a_charge_refuses_leaves_the_charge_its_own_release() {
    for link in links() {
        // Let go well after the tap, on its tick and on the tick after.
        for let_go in [40, TAP, TAP + 1] {
            let joined = tap_over_a_charge(link, &json!({ "quickMelee": false }), let_go);
            let charge = token(START, PRIMARY);
            assert_eq!(joined.admitted(), [(0, PRIMARY)], "let go on {let_go}");
            assert!(!joined.fixture.cancelled(charge), "let go on {let_go}");
            assert_eq!(joined.host_hand().magazine, 9, "let go on {let_go}");
            let released = joined.fixture.sent.iter().find_map(|command| {
                let release = command.activation.release?;
                Some((release.token.start_tick, release.release_tick))
            });
            assert_eq!(released, Some((START, START + let_go)));
        }
    }
}
