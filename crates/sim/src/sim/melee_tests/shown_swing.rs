// The swing a host's pawn shows, tick by tick: which strike, how long, what cuts it,
// and which of its two weapons has it.

use super::quick::{QUICK, rifle};
use super::speed::attack;
use super::*;
use crate::sim::defense_parameter_tests::lit;
use crate::weapon::shown_swing::quick_swing;

/// A slash shows for 400 ms.
const SLASH: u32 = 24;

/// `(mode, place in the action, ticks since it began)`.
type Shown = Option<(Option<u8>, u8, u32)>;

fn shown(weapon: &WeaponComponent) -> Shown {
    let (swing, age) = weapon.swing_shown()?;
    Some((swing.mode, swing.index, age))
}

impl Host {
    /// Run through tick `last` and list what the blade showed at the end of each tick.
    fn swings(&mut self, last: u32, hands: impl Fn(u32) -> Hands) -> Vec<Shown> {
        let mut swings = Vec::new();
        while self.tick <= last {
            self.step(hands(self.tick));
            swings.push(shown(&self.weapon(BLADE)));
        }
        swings
    }

    /// Whether the quick weapon's swing is what the pawn shows.
    fn shows_quick(&self) -> bool {
        quick_swing(&self.ctx.registry.borrow(), self.pawn).is_some()
    }
}

#[test]
fn a_swing_shows_to_its_end_past_the_opening_of_its_chain_and_a_change_of_stance() {
    let mut host = Host::new(blade());
    // The stance changes before the window opens on tick 7.
    let swings = host.swings(SLASH + 2, taps(&[0], &[4]));
    assert_eq!(host.weapon(BLADE).applied_mode, Some(1), "fixture: low");
    let expected: Vec<Shown> = (0..=SLASH + 2)
        .map(|tick| (tick < SLASH).then_some((Some(0), 0, tick)))
        .collect();
    assert_eq!(swings, expected);
}

#[test]
fn the_next_strike_of_a_combo_takes_the_swing_over_on_its_own_first_tick() {
    let mut host = Host::new(blade());
    let swings = host.swings(OPENS, taps(&[0, OPENS], &[]));
    assert_eq!(host.started(), [(0, 0), (OPENS, 1)], "fixture");
    let last = swings.len() - 1;
    assert_eq!(swings[last - 1], Some((Some(0), 0, OPENS - 1)));
    assert_eq!(swings[last], Some((Some(0), 1, 0)));
}

#[test]
fn a_swing_shows_as_long_as_the_speed_it_began_at_makes_it() {
    for (scale, ticks) in [(1.0, SLASH), (2.0, SLASH / 2), (0.5, SLASH * 2)] {
        let mut host = Host::with_speed(blade(), attack(lit(scale)));
        let swings = host.swings(60, taps(&[0], &[]));
        assert_eq!(swings.iter().flatten().count(), ticks as usize, "{scale}");
    }
}

#[test]
fn whatever_cuts_a_swing_stops_showing_it_even_after_its_strike_is_over() {
    type Cut = fn(&mut Host);
    let cuts: [(&str, Cut); 4] = [
        // Both halves take no time.
        ("a switch", |host| {
            host.step(Hands {
                select: Some(GUN),
                ..OPEN
            });
        }),
        ("a death", |host| {
            host.set_health(0.0);
            host.step(OPEN);
        }),
        ("a vault", |host| host.vault_until(host.tick + 1)),
        ("a hot reload", |host| {
            host.hot_reload(blade_with(|blade| blade["damage"] = json!(31)));
        }),
    ];
    // During the strike, and after its chain opened.
    for cut_at in [8, OPENS + 2] {
        for (what, cut) in cuts {
            let mut host = Host::new(blade());
            host.tap(cut_at, &[0]);
            assert!(shown(&host.weapon(BLADE)).is_some(), "fixture");
            cut(&mut host);
            assert_eq!(shown(&host.weapon(BLADE)), None, "{what} on tick {cut_at}");
        }
    }
}

/// The knife's stab, whose chain opens half way through its 12 ticks.
pub(super) fn chained_knife() -> Value {
    let stab = json!({
        "kind": "strike", "name": "stab", "arc": 100, "swingMs": 200,
        "window": { "startMs": 16, "endMs": 50 }, "chain": { "startMs": 100, "endMs": 400 },
    });
    json!({
        "damage": 20, "range": 2, "resolution": "melee",
        "primary": { "trigger": "press", "recoveryMs": 390, "steps": [stab, stab_end()] },
    })
}

fn stab_end() -> Value {
    json!({
        "kind": "strike", "name": "end", "arc": 100, "swingMs": 200,
        "window": { "startMs": 50, "endMs": 100 },
    })
}

#[test]
fn a_quick_swing_shows_to_its_end_unless_the_hand_starts_something_first() {
    let shoot = PRESS;
    let reload = Hands {
        reload: true,
        ..OPEN
    };
    let away = Hands {
        select: Some(GUN),
        ..OPEN
    };
    for (what, act, shows) in [
        ("nothing", OPEN, 12),
        ("a shot", shoot, 9),
        ("a reload", reload, 9),
        ("an instant switch", away, 9),
    ] {
        let mut host = Host::armed(rifle(), Some(chained_knife()), None);
        // A round short, and long recovered.
        host.tap(29, &[0]);
        let from = host.tick;
        host.step(QUICK);
        let mut ticks = u32::from(host.shows_quick());
        for age in 1..30 {
            host.step(if age == 9 { act } else { OPEN });
            ticks += u32::from(host.shows_quick());
        }
        assert_eq!(host.quick_started(), [from], "fixture");
        assert_eq!(ticks, shows, "{what}");
    }
}

#[test]
fn a_quick_swing_over_a_blades_own_leaves_the_later_one_alone() {
    let mut host = Host::armed(blade(), Some(chained_knife()), None);
    host.tap(OPENS + 1, &[0]);
    assert!(shown(&host.weapon(BLADE)).is_some(), "fixture");
    host.step(QUICK);
    assert!(host.shows_quick());
    assert_eq!(shown(&host.weapon(BLADE)), None, "the older swing gave way");
}
