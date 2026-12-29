// What a client's quick press meets in the weapon in its hand.

use super::*;

/// Fire on tick 0, reload from tick 70, and press quick melee on `quick`.
fn reload_then_quick(quick: u32) -> impl Fn(u32) -> Hands {
    move |tick| match tick {
        0 => FIRE,
        70 => RELOAD,
        _ if tick == quick => STAB,
        _ => OPEN,
    }
}

// Pinned ordering P17, joined.
#[test]
fn conditioned_quick_press_abandons_the_hosts_reload_with_nothing_loaded() {
    for link in links() {
        let mut joined = Joined::holding(link, rifle());
        joined.play(105, reload_then_quick(105));
        let resolved = |joined: &Joined| resolved_on(&joined.fixture, START + 105);
        joined.step(STAB);
        while resolved(&joined).is_none() {
            assert_ne!(joined.host_hand().magazine, 10, "fixture: it still loads");
            joined.step(OPEN);
        }
        assert_eq!(joined.host_hand().state, WieldableState::Idle);
        joined.assert_both_ran(&[(0, PRIMARY), (105, QUICK)]);
        assert_eq!(joined.host_hand().state, WieldableState::Idle);
        assert_eq!(joined.host_hand().magazine, 9, "no reload resumes");
    }
}

// Pinned ordering P18, joined.
#[test]
fn conditioned_quick_press_is_spent_by_a_reload_that_blocks_a_switch() {
    let blocking = || rifle_with(|rifle| rifle["blockDuringReload"] = json!(true));
    for link in links() {
        let mut heard = Joined::holding(link, blocking());
        heard.play(125, reload_then_quick(110));
        heard.assert_both_ran(&[(0, PRIMARY)]);
        assert_eq!(heard.host_hand().magazine, 10, "the reload completes");

        // Pressed before the client can know, the host alone refuses it.
        let mut unheard = Joined::holding(link, blocking());
        unheard.play(125, reload_then_quick(75));
        assert_eq!(unheard.sent(), [(0, PRIMARY), (75, QUICK)]);
        unheard.assert_refused(quick(75));
        assert_eq!(unheard.host_hand().magazine, 10, "the reload completes");
        assert_eq!(
            crate::client_weapon::local_live_execution(&unheard.fixture.local.borrow()),
            None,
            "the client takes its swing back"
        );
        near(unheard.fixture.damage(), 0.0);
    }
}

// Pinned ordering P19, joined.
#[test]
fn conditioned_quick_press_cancels_a_charge_with_no_shot_unless_the_charge_refuses_it() {
    for link in links() {
        for (interrupts, starts, shots) in [
            (json!({}), vec![(20, QUICK)], 0),
            (json!({ "quickMelee": false }), vec![(0, PRIMARY)], 1),
        ] {
            let charged = rifle_with(|rifle| {
                rifle["primary"]["charge"] =
                    json!({ "minMs": 150, "fullMs": 1000, "interruptedBy": interrupts });
            });
            let mut joined = Joined::holding(link, charged);
            joined.play(100, |tick| Hands {
                primary: tick < 40,
                quick: tick == 20,
                ..OPEN
            });
            joined.settle();
            assert_eq!(joined.admitted(), starts, "{interrupts}");
            assert_eq!(joined.host_hand().magazine, 10 - shots, "{interrupts}");
            let charge = token(START, PRIMARY);
            assert_eq!(joined.fixture.cancelled(charge), shots == 0, "{interrupts}");
            assert_eq!(joined.fixture.lane_refusals, []);
        }
    }
}

/// The rifle put away and taken up in 18 ticks each.
fn slow_rifle() -> WeaponDescriptor {
    rifle_with(|rifle| {
        rifle["lowerMs"] = json!(300);
        rifle["raiseMs"] = json!(300);
    })
}

fn switching(link: LinkConfig) -> Joined {
    Joined::carrying(link, rifle(), Some(slow_rifle()))
}

/// The tick the second rifle, picked on tick 0, is up on.
fn raised() -> u32 {
    let mut joined = switching(links()[0]);
    joined.step(Hands {
        select: Some(1),
        ..OPEN
    });
    while joined.client_hand().state == WieldableState::Raising {
        joined.step(OPEN);
    }
    joined.tick - 1
}

// Pinned ordering P20, joined.
#[test]
fn conditioned_quick_press_is_spent_by_a_lower_and_waits_only_for_the_end_of_a_raise() {
    let raised = raised();
    assert!(raised > BUFFER + 1, "fixture: the raise runs");
    for link in links() {
        for (press, start) in [
            (raised - BUFFER - 1, None),
            (raised - BUFFER, Some(raised)),
            (raised - 1, Some(raised)),
            (raised, Some(raised)),
        ] {
            let mut joined = switching(link);
            joined.play(80, |tick| Hands {
                quick: tick == press,
                select: (tick == 0).then_some(1),
                ..OPEN
            });
            let starts: Vec<_> = start.map(|tick| (tick, QUICK)).into_iter().collect();
            joined.assert_both_ran(&starts);
        }
        // The last is inside the buffer of the first rifle being up.
        for press in [40, 45, 55] {
            // Put away again, the slow rifle spends the press in its lower.
            let mut joined = switching(link);
            joined.play(80, |tick| Hands {
                quick: tick == press,
                select: match tick {
                    0 => Some(1),
                    40 => Some(0),
                    _ => None,
                },
                ..OPEN
            });
            joined.assert_both_ran(&[]);
        }
    }
}

#[test]
fn conditioned_forged_quick_start_in_a_lower_a_raise_or_a_burst_is_refused() {
    let burst = || {
        rifle_with(|rifle| {
            rifle["primary"]["steps"] = json!([
                { "kind": "shot" }, { "kind": "wait", "durationMs": 400 }, { "kind": "shot" },
            ]);
        })
    };
    for link in links() {
        let mut raising = switching(link);
        raising.step(Hands {
            select: Some(1),
            ..OPEN
        });
        raising.play(8, |_| OPEN);
        raising.forge(quick(8));
        raising.assert_refused(quick(8));

        let mut lowering = switching(link);
        lowering.play(45, |tick| Hands {
            select: match tick {
                0 => Some(1),
                40 => Some(0),
                _ => None,
            },
            ..OPEN
        });
        lowering.forge(quick(45));
        lowering.assert_refused(quick(45));

        let mut bursting = Joined::holding(link, burst());
        bursting.step(FIRE);
        bursting.play(10, |_| OPEN);
        bursting.forge(quick(10));
        bursting.assert_refused(quick(10));
        assert_eq!(bursting.host_hand().magazine, 8, "the burst runs whole");
    }
}
