// The weapon in hand put away over a client's quick swing.

use super::*;

/// Far outside any swing.
const AWAY: Vec3 = Vec3::new(0.0, 0.0, 50.0);
pub(super) const PUT_AWAY: u32 = 5;

/// Neither gun takes any time to change.
pub(super) fn two_guns(link: LinkConfig, knife: Value) -> Joined {
    Joined::armed(link, rifle(), Some(rifle()), knife)
}

pub(super) fn select(slot: usize) -> Hands {
    Hands {
        select: Some(slot),
        ..OPEN
    }
}

pub(super) fn knife_state(joined: &Joined) -> WieldableState {
    joined.host_weapon(joined.knife).state
}

/// Declare a body struck on the last tick before the cut, and another on its own,
/// each in reach of the stab begun on tick 0. Returns what each lost.
pub(super) fn declared_around(
    joined: &mut Joined,
    end: u32,
    hands: impl Fn(u32) -> Hands,
) -> [f32; 2] {
    let before = joined.fixture.add_body(AWAY, at(30.0, 1.5));
    let after = joined.fixture.add_body(AWAY, at(-30.0, 1.5));
    joined.play(end, hands);
    joined
        .fixture
        .declare_struck(quick(0), PUT_AWAY - 1 + START, before, at(30.0, 1.4));
    joined
        .fixture
        .declare_struck(quick(0), PUT_AWAY + START, after, at(-30.0, 1.4));
    joined.settle();
    [before, after].map(|body| joined.fixture.hurt(body))
}

// Regression: P15 for a quick swing. The switch left it live on every peer, so it
// went on striking and held the new gun's trigger.
#[test]
fn conditioned_switch_cuts_a_live_quick_swing_and_the_next_gun_fires_at_once() {
    for link in links() {
        for stalled in [false, true] {
            let mut joined = two_guns(link, knife_json());
            joined.step(STAB);
            if stalled {
                // The host finishes the stab before it hears of the switch.
                joined.fixture.stall_uplink();
                joined.play(PUT_AWAY, |_| OPEN);
                joined.step(select(1));
                joined.step(FIRE);
                joined.play(LIVE + 20, |_| OPEN);
                joined.fixture.end_stall();
            }
            let hurt = declared_around(&mut joined, 60, |tick| match tick {
                PUT_AWAY => select(1),
                _ if tick == PUT_AWAY + 1 => FIRE,
                _ => OPEN,
            });
            let label = format!("stalled {stalled}, {link:?}");
            assert_eq!(hurt, [KNIFE_DAMAGE, 0.0], "{label}");
            let starts = [(0, QUICK), (PUT_AWAY + 1, PRIMARY)];
            assert_eq!(joined.sent(), starts, "{label}");
            assert_eq!(joined.admitted(), starts, "{label}");
            assert_eq!(joined.fixture.lane_refusals, [], "{label}");
            assert_eq!(joined.fixture.cancelled(quick(0)), !stalled, "{label}");
            assert!(knife_state(&joined).is_idle(), "{label}");
        }
    }
}

// A drop has no declaration of its own: the host applies it with its command, and
// tells the client what it cut.
#[test]
fn conditioned_drop_cuts_a_live_quick_swing_with_or_without_a_weapon_to_raise() {
    use crate::host_activations::conditioned_tests::switch_order::{floor, touchable};

    for link in links() {
        for (stalled, raises) in [(false, true), (false, false), (true, true)] {
            let mut joined = Joined::carrying(link, rifle(), raises.then(rifle));
            joined.fixture.world = floor();
            joined.fixture.descriptors = vec![touchable("conditioned-weapon")];
            joined.step(STAB);
            if stalled {
                joined.fixture.stall_uplink();
            }
            joined.play(PUT_AWAY, |_| OPEN);
            let mut command = joined.command(OPEN);
            command.drop_pressed = true;
            command.movement.drop_pressed = true;
            joined.fixture.step(START + PUT_AWAY, command);
            joined.tick += 1;
            if stalled {
                joined.play(LIVE + 20, |_| OPEN);
                joined.fixture.end_stall();
            }
            let hurt = declared_around(&mut joined, 60, |_| OPEN);
            let label = format!("stalled {stalled}, raises {raises}, {link:?}");
            let registry = joined.fixture.host.borrow();
            let pawn = joined.fixture.host_actors.pawn;
            let slots = &registry
                .get_component::<Inventory>(pawn)
                .unwrap()
                .wieldables;
            assert_eq!(slots[0], None, "fixture: {label}");
            assert_eq!(slots[1].is_some(), raises, "fixture: {label}");
            drop(registry);
            assert_eq!(hurt, [KNIFE_DAMAGE, 0.0], "{label}");
            assert_eq!(joined.fixture.cancelled(quick(0)), !stalled, "{label}");
            assert!(knife_state(&joined).is_idle(), "{label}");
        }
    }
}

/// The knife's stab, whose chain is open from tick 6 to tick 120, and its other cut.
pub(super) fn chained_knife() -> Value {
    let mut knife = knife_json();
    let mut stab = knife["primary"]["steps"][0].clone();
    let end = stab.clone();
    stab["window"] = json!({ "startMs": 16, "endMs": 50 });
    stab["chain"] = json!({ "startMs": 100, "endMs": 2000 });
    knife["primary"]["steps"] = json!([stab, end]);
    knife
}

#[test]
fn conditioned_switch_ends_a_quick_combo_and_a_kept_quick_press() {
    for link in links() {
        // The chain is open; the stab after the switch is the first again.
        let mut joined = two_guns(link, chained_knife());
        joined.play(40, |tick| match tick {
            0 | 30 => STAB,
            10 => select(1),
            _ => OPEN,
        });
        joined.assert_both_ran(&[(0, QUICK), (30, QUICK)]);
        let strikes: Vec<_> = joined.fixture.declared_strikes();
        assert_eq!(strikes, [(START, 0), (START + 30, 0)]);

        // Kept for the knife's recovery, and gone with the switch.
        let mut joined = two_guns(link, knife_json());
        joined.play(60, |tick| match tick {
            0 => STAB,
            _ if tick == RECOVERY - 5 => STAB,
            _ if tick == RECOVERY - 2 => select(1),
            _ => OPEN,
        });
        joined.assert_both_ran(&[(0, QUICK)]);
    }
}

// Regression: a melee press in the hand on the tick a lower ends. The next weapon is
// up by then on the client, which kept the press for it or swung it.
#[test]
fn conditioned_hand_melee_press_on_the_tick_of_a_switch_or_the_last_of_a_lower_is_spent() {
    let timed = |lower_ms: u32, raise_ms: u32| {
        let mut blade = knife_json();
        blade["lowerMs"] = json!(lower_ms);
        blade["raiseMs"] = json!(raise_ms);
        weapon(blade)
    };
    for link in links() {
        for (lower_ms, lower_ticks) in [(0, 1), (300, 18)] {
            for raise_ms in [0, 100] {
                let next = Some(timed(0, raise_ms));
                let hand = timed(lower_ms, 0);
                for (press, swings) in [(lower_ticks - 1, false), (lower_ticks, true)] {
                    let mut joined = Joined::carrying(link, hand.clone(), next.clone());
                    joined.play(60, |tick| Hands {
                        primary: tick == press,
                        select: (tick == 0).then_some(1),
                        ..OPEN
                    });
                    joined.settle();
                    let label = format!("{press} of {lower_ms} ms down, {raise_ms} up, {link:?}");
                    assert_eq!(joined.sent().len(), usize::from(swings), "{label}");
                    assert_eq!(joined.admitted(), joined.sent(), "{label}");
                    assert_eq!(joined.fixture.lane_refusals, [], "{label}");
                }
            }
        }
    }
}

// Pinned ordering P20, on the tick a lower ends. The next gun is up by then on the
// client, which kept the press or swung.
#[test]
fn conditioned_quick_press_on_the_tick_of_a_switch_or_the_last_of_a_lower_is_spent() {
    let timed = |lower_ms: u32, raise_ms: u32| {
        rifle_with(|rifle| {
            rifle["lowerMs"] = json!(lower_ms);
            rifle["raiseMs"] = json!(raise_ms);
        })
    };
    for link in links() {
        for (lower_ms, lower_ticks) in [(0, 1), (300, 18)] {
            for raise_ms in [0, 100] {
                let next = Some(timed(0, raise_ms));
                let hand = timed(lower_ms, 0);
                for (press, swings) in [(lower_ticks - 1, false), (lower_ticks, true)] {
                    let mut joined = Joined::carrying(link, hand.clone(), next.clone());
                    joined.play(60, |tick| Hands {
                        quick: tick == press,
                        select: (tick == 0).then_some(1),
                        ..OPEN
                    });
                    joined.settle();
                    let label = format!("{press} of {lower_ms} ms down, {raise_ms} up, {link:?}");
                    assert_eq!(joined.sent().len(), usize::from(swings), "{label}");
                    assert_eq!(joined.admitted(), joined.sent(), "{label}");
                    assert_eq!(joined.fixture.lane_refusals, [], "{label}");
                }
            }
        }
    }
}
