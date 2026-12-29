// The weapon in hand put away over the host's own quick swing.

use super::super::shown_swing::chained_knife;
use super::*;

const AWAY: Hands = Hands {
    select: Some(GUN),
    ..OPEN
};
const DROP: Hands = Hands { drop: true, ..OPEN };

fn gun_shots(host: &Host) -> u32 {
    host.weapon(GUN).shells_fired
}

// Pinned ordering P15, for a quick swing on a host.
#[test]
fn putting_the_hand_away_cuts_a_live_quick_swing() {
    let emptied = |host: &mut Host| {
        // The other weapon goes first, so the drop leaves nothing to raise.
        host.step(AWAY);
        host.step(DROP);
        host.play(5, |_| OPEN);
    };
    type Ready = Option<fn(&mut Host)>;
    let ways: [(&str, Ready, Hands); 3] = [
        ("a switch", None, AWAY),
        ("a drop", None, DROP),
        ("a drop with nothing to raise", Some(emptied), DROP),
    ];
    for (what, ready, put_away) in ways {
        // Before the window opens, and inside it.
        for into in [2, 4] {
            let mut host = Host::holding(rifle());
            if let Some(ready) = ready {
                ready(&mut host);
            }
            let start = host.tick;
            host.step(QUICK);
            host.play(start + into - 1, |_| OPEN);
            assert!(!host.quick_weapon().state.is_idle(), "fixture: {what}");
            host.step(put_away);
            assert_eq!(host.quick_weapon().state, WieldableState::Idle, "{what}");
            let body = host.body(1.0);
            host.play(start + 40, |_| OPEN);
            assert_eq!(host.damage(body), 0.0, "{what}, {into} ticks in");
        }
    }
}

#[test]
fn the_gun_an_instant_switch_brings_fires_on_the_next_tick() {
    let mut host = Host::holding(rifle());
    host.step(QUICK);
    host.play(3, |_| OPEN);
    host.step(AWAY);
    assert_eq!(gun_shots(&host), 0);
    host.step(PRESS);
    assert_eq!(gun_shots(&host), 1);
}

#[test]
fn a_switch_ends_a_quick_combo_and_a_kept_quick_press() {
    let run = |switch: Option<u32>| {
        let mut host = Host::armed(rifle(), Some(chained_knife()), None);
        host.play(60, |tick| match tick {
            0 | 18 => QUICK,
            _ if Some(tick) == switch => AWAY,
            _ => OPEN,
        });
        host.quick_starts
    };
    let named = |tick: u32, name: &str| (tick, name.to_string());
    assert_eq!(run(None), [named(0, "stab"), named(18, "end")]);
    // The stab's chain goes, so the press waits for its recovery.
    let again = [named(0, "stab"), named(KNIFE_RECOVERY, "stab")];
    assert_eq!(run(Some(10)), again);
    // Made while the press waits, the switch takes that too.
    let mut host = Host::holding(rifle());
    host.play(60, |tick| match tick {
        0 | 18 => QUICK,
        20 => AWAY,
        _ => OPEN,
    });
    assert_eq!(host.quick_started(), [0]);
}

// Pinned ordering P20, on the tick a lower ends or a switch that takes no time is
// made. The next weapon is not up before the tick after.
#[test]
fn a_quick_press_on_the_last_tick_of_a_lower_is_spent() {
    for (lower_ms, last) in [(0, 0), (300, 17)] {
        for (press, starts) in [(last, vec![]), (last + 1, vec![last + 1])] {
            let mut host = Host::holding(rifle_with(|rifle| rifle["lowerMs"] = json!(lower_ms)));
            host.play(60, |tick| Hands {
                quick: tick == press,
                select: (tick == 0).then_some(GUN),
                ..OPEN
            });
            assert_eq!(host.quick_started(), starts, "{press} of {lower_ms} ms");
        }
    }
}

// The capture sends the release of a quick tap on the tick after its start.
#[test]
fn a_quick_tap_over_a_charge_swings_a_charged_knife() {
    let mut charged_knife = knife();
    charged_knife["primary"]["charge"] = json!({ "minMs": 0, "fullMs": 1000 });
    let mut host = Host::armed(charged(json!({})), Some(charged_knife), None);
    let body = host.body(1.0);
    host.play(60, |tick| Hands {
        primary: tick < 40,
        quick: tick == 20,
        ..OPEN
    });
    assert_eq!(host.quick_started(), [20]);
    assert_eq!(host.quick_weapon().state, WieldableState::Idle);
    assert!((host.damage(body) - 20.0).abs() < 1e-3);
    assert_eq!(host.weapon(BLADE).magazine, 10, "the charge fired nothing");
}
