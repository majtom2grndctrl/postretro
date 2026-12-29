// A client's quick swings beside what its hand does on the same ticks.

use super::*;

// Two starts on one tick would be two shots of one pawn and one tick, told
// apart by their lanes alone.
// Pinned ordering P22, joined.
#[test]
fn conditioned_quick_press_wins_the_tick_it_shares_with_a_shot() {
    for link in links() {
        let mut joined = Joined::holding(link, rifle());
        let both = |tick| Hands {
            primary: tick == 3,
            quick: tick == 3,
            ..OPEN
        };
        joined.play(4, both);
        near(joined.client_hand().cooldown_remaining_ms, 0.0);
        joined.play(60, both);
        joined.assert_both_ran(&[(3, QUICK)]);
        assert_eq!(joined.host_hand().magazine, 10, "the shot is spent");
        near(joined.fixture.damage(), KNIFE_DAMAGE);
        let [quick, primary] =
            [QUICK, PRIMARY].map(|lane| joined.fixture.shot_id(token(START + 3, lane), 0));
        assert_ne!(quick, primary);
        assert_eq!(joined.fixture.authorized[0].shot_id, quick);
    }
}

// Pinned ordering P21, joined.
#[test]
fn conditioned_live_quick_swing_spends_the_guns_press_and_a_held_trigger_fires_after_it() {
    for link in links() {
        let mut pressed = Joined::holding(link, rifle());
        pressed.play(60, |tick| Hands {
            quick: tick == 0,
            primary: tick == LIVE - 1,
            ..OPEN
        });
        near(pressed.client_hand().cooldown_remaining_ms, 0.0);
        pressed.assert_both_ran(&[(0, QUICK)]);

        let automatic = rifle_with(|rifle| rifle["primary"]["trigger"] = json!("hold"));
        let mut held = Joined::holding(link, automatic);
        held.play(40, |tick| Hands {
            quick: tick == 5,
            primary: (7..30).contains(&tick),
            ..OPEN
        });
        held.assert_both_ran(&[(5, QUICK), (5 + LIVE, PRIMARY)]);
    }
}

// The rifle's second shot is on the first tick its recovery allows, so a tick
// lost to either swing would refuse it.
#[test]
fn conditioned_quick_swings_one_recovery_apart_cost_the_rifle_no_tick_of_its_own() {
    for link in links() {
        let mut joined = Joined::holding(link, rifle());
        joined.play(80, |tick| Hands {
            primary: tick == 0 || tick == 60,
            quick: tick == 5 || tick == 5 + RECOVERY,
            ..OPEN
        });
        joined.assert_both_ran(&[
            (0, PRIMARY),
            (5, QUICK),
            (5 + RECOVERY, QUICK),
            (60, PRIMARY),
        ]);
        near(joined.fixture.damage(), 2.0 * KNIFE_DAMAGE);

        let mut early = Joined::holding(link, rifle());
        early.play(80, |tick| Hands {
            primary: tick == 0 || tick == 59,
            quick: tick == 5 || tick == 5 + RECOVERY,
            ..OPEN
        });
        early.settle();
        assert_eq!(early.host_hand().magazine, 9, "fixture: it recovers to 60");
    }
}

// Pinned ordering P52, joined.
#[test]
fn conditioned_stance_change_and_quick_press_on_one_tick_both_happen() {
    let slash = json!({
        "trigger": "press", "recoveryMs": 700,
        "steps": [{ "kind": "strike", "name": "slash", "arc": 100, "swingMs": 400 }],
    });
    let stances = || {
        weapon(json!({
            "damage": 5, "range": 2.0, "resolution": "melee",
            "primary": slash,
            "secondaryRoute": { "route": "cycle" },
            "modes": [{ "name": "high" }, { "name": "low" }],
            "modeSwitchMs": 1000, "lowerMs": 0, "raiseMs": 0,
        }))
    };
    for link in links() {
        let mut joined = Joined::holding(link, stances());
        let second = RECOVERY + 2;
        joined.play(second + 1, |tick| Hands {
            alt: tick == 0,
            quick: tick == 0 || tick == second,
            ..OPEN
        });
        assert_eq!(joined.client_hand().applied_mode, Some(1));
        assert!(
            joined.client_hand().mode_switch_holds(START + second),
            "fixture: the blade still changes stance"
        );
        joined.assert_both_ran(&[(0, QUICK), (second, QUICK)]);
        assert_eq!(joined.host_hand().applied_mode, Some(1));
        let knife = joined.host_weapon(joined.knife);
        assert_eq!(knife.applied_mode, Some(0), "no stance command reaches it");
        near(joined.fixture.damage(), 2.0 * KNIFE_DAMAGE);
    }
}
