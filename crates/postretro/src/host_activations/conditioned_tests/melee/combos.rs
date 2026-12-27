// Which strike each press of a joined client begins, and on which tick, on
// both peers.

use super::super::switch_timing::speed_fixture::{SpeedJoin, equip};
use super::*;

const START: u32 = 1000;
/// A slash is live to tick 14 of its swing; a press on ticks 15 to 39 continues
/// it. The high stance recovers 42 ticks after each start.
const OPENS: u32 = 15;
const RECOVERY: u32 = 42;
/// The press buffer: 150 ms.
const BUFFER: u32 = 9;
/// What each strike hurts, which tells them apart on the host.
const SLASH: f32 = 10.0;
const OVERHEAD: f32 = 30.0;
const RISING: f32 = 20.0;

fn slash() -> Value {
    json!({
        "kind": "strike", "name": "slash", "arc": 100, "damage": SLASH, "swingMs": 400,
        "window": { "startMs": 120, "endMs": 200 }, "chain": { "startMs": 260, "endMs": 650 },
    })
}

fn rising() -> Value {
    json!({
        "kind": "strike", "name": "rising", "arc": 60, "damage": RISING, "swingMs": 350,
        "window": { "startMs": 90, "endMs": 170 }, "chain": { "startMs": 200, "endMs": 400 },
    })
}

fn high() -> Value {
    json!({
        "trigger": "press", "recoveryMs": 700,
        "steps": [slash(), slash(), {
            "kind": "strike", "name": "overhead", "arc": 50, "damage": OVERHEAD,
            "swingMs": 600, "window": { "startMs": 250, "endMs": 330 },
        }],
    })
}

/// Two stances, alt-fire cycling them.
fn stances(mode_switch_ms: u32) -> WeaponDescriptor {
    let mut blade: WeaponDescriptor = serde_json::from_value(json!({
        "damage": 5, "range": 2.0, "resolution": "melee",
        "primary": high(),
        "secondaryRoute": { "route": "cycle" },
        "modes": [
            { "name": "high" },
            { "name": "low", "primary": {
                "trigger": "press", "recoveryMs": 500, "steps": [rising()],
            } },
        ],
        "modeSwitchMs": mode_switch_ms,
        "lowerMs": 0, "raiseMs": 0,
    }))
    .expect("blade parses");
    postretro_foundation::AttackModeNumbers::default().stamp(&mut blade);
    blade.validate().expect("blade validates")
}

/// What a player presses on each tick after `START`, and what came of it.
#[derive(Default)]
struct Play {
    primary: Vec<u32>,
    alt: Vec<u32>,
    /// Ticks on which the next stance is selected twice.
    around: Vec<u32>,
}

impl Play {
    /// Every start as `(ticks after START, its strike's index, its damage)`.
    /// The host accepts each, begins it on that very client tick, and refuses
    /// nothing.
    fn run(&self, link: LinkConfig, weapon: WeaponDescriptor) -> Vec<(u32, u8, f32)> {
        let mut fixture = Fixture::new(link, weapon);
        fixture.idle(START - 60, 60);
        for offset in 0..200 {
            let mut command = neutral();
            let button = weapon::FireButtonState {
                pressed: true,
                active: true,
            };
            if self.primary.contains(&offset) {
                command.fire_button = button;
            }
            if self.alt.contains(&offset) {
                command.secondary_button = button;
            }
            if self.around.contains(&offset) {
                command.attack_mode_selector.next = 2;
            }
            fixture.step(START + offset, command);
        }
        let starts = fixture.declared_strikes();
        assert_eq!(fixture.authorized.len(), starts.len(), "{starts:?}");
        assert!(fixture.lane_refusals.is_empty(), "{starts:?}");
        let ran = starts.iter().zip(&fixture.authorized);
        ran.map(|(&(tick, index), shot)| {
            assert_eq!(shot.shot_id.start_tick, tick);
            if let Some(resolved) = resolved_on(&fixture, tick) {
                assert_eq!(shot.fire_tick, resolved, "it starts as its tick resolves");
            }
            (tick - START, index, shot.damage)
        })
        .collect()
    }
}

#[test]
fn conditioned_melee_combo_pressed_as_each_chain_opens_starts_every_strike_on_the_host() {
    for delay in [45, 250] {
        let link = LinkConfig {
            delay,
            ..LinkConfig::perfect()
        };
        let play = Play {
            primary: vec![0, OPENS, 2 * OPENS],
            ..Default::default()
        };
        assert_eq!(
            play.run(link, stances(0)),
            [(0, 0, SLASH), (OPENS, 1, SLASH), (2 * OPENS, 2, OVERHEAD)]
        );
    }
}

#[test]
fn conditioned_melee_press_inside_the_buffer_starts_on_the_first_open_tick() {
    for link in links() {
        for (press, next) in [
            (OPENS - BUFFER - 1, None),
            (OPENS - BUFFER, Some((OPENS, 1, SLASH))),
            (OPENS - 1, Some((OPENS, 1, SLASH))),
        ] {
            let play = Play {
                primary: vec![0, press],
                ..Default::default()
            };
            let expected: Vec<_> = [Some((0, 0, SLASH)), next].into_iter().flatten().collect();
            assert_eq!(play.run(link, stances(0)), expected, "pressed on {press}");
        }
    }
}

// Regression: P53, on a joined client.
#[test]
fn conditioned_melee_stance_changed_and_changed_back_ends_the_chain_on_both_peers() {
    for link in links() {
        for (alt, first) in [(vec![5], RISING), (vec![5, 8], SLASH)] {
            let inside = Play {
                primary: vec![0, OPENS + 5],
                alt: alt.clone(),
                ..Default::default()
            };
            assert_eq!(inside.run(link, stances(0)), [(0, 0, SLASH)]);
            let late = Play {
                primary: vec![0, RECOVERY - 1],
                alt,
                ..Default::default()
            };
            assert_eq!(
                late.run(link, stances(0)),
                [(0, 0, SLASH), (RECOVERY, 0, first)]
            );
        }
        let around = Play {
            primary: vec![0, OPENS],
            around: vec![5],
            ..Default::default()
        };
        assert_eq!(
            around.run(link, stances(0)),
            [(0, 0, SLASH), (OPENS, 1, SLASH)],
            "a selection that ends where it began leaves the chain"
        );
    }
}

#[test]
fn conditioned_melee_press_on_the_other_action_waits_and_runs_its_own_first_strike() {
    let two_actions = || {
        serde_json::from_value::<WeaponDescriptor>(json!({
            "damage": 5, "range": 2.0, "resolution": "melee",
            "primary": high(),
            "secondary": {
                "trigger": "press", "recoveryMs": 500, "steps": [rising(), rising()],
            },
            "lowerMs": 0, "raiseMs": 0,
        }))
        .unwrap()
        .validate()
        .unwrap()
    };
    for link in links() {
        for (press, next) in [
            (OPENS + 5, None),
            (RECOVERY - BUFFER, Some((RECOVERY, 0, RISING))),
        ] {
            let play = Play {
                primary: vec![0],
                alt: vec![press],
                ..Default::default()
            };
            let expected: Vec<_> = [Some((0, 0, SLASH)), next].into_iter().flatten().collect();
            assert_eq!(play.run(link, two_actions()), expected);
        }
    }
}

#[test]
fn conditioned_melee_press_kept_over_a_stance_change_starts_the_new_stance() {
    /// The hold after a change, at 400 ms.
    const HOLD: u32 = 24;
    for link in links() {
        for (press, start) in [
            (HOLD - BUFFER - 1, None),
            (HOLD - BUFFER, Some((HOLD, 0, RISING))),
        ] {
            let play = Play {
                primary: vec![press],
                alt: vec![0],
                ..Default::default()
            };
            assert_eq!(play.run(link, stances(400)), Vec::from_iter(start));
        }
        for (mode_switch_ms, next) in [(0, Some((RECOVERY, 0, RISING))), (400, None)] {
            let play = Play {
                primary: vec![0, RECOVERY - 2],
                alt: vec![RECOVERY - 1],
                ..Default::default()
            };
            let expected: Vec<_> = [Some((0, 0, SLASH)), next].into_iter().flatten().collect();
            assert_eq!(play.run(link, stances(mode_switch_ms)), expected);
        }
    }
}

#[test]
fn conditioned_melee_press_kept_in_the_raise_starts_as_the_blade_is_up() {
    const SELECT: u32 = 120;
    /// The raise's ticks, at 500 ms.
    const RAISED: u32 = 30;
    for link in links() {
        let join = SpeedJoin {
            edit: Some(|kinds| {
                let mut blade = stances(0);
                blade.raise_ms = 500;
                arm(kinds, "switch-target", blade);
            }),
            ..Default::default()
        };
        let mut fixture = Fixture::with_switch_stat_join([equip(0, 500); 4], link, join);
        fixture.idle(90, SELECT - 90);
        let mut select = neutral();
        select.select_slot = Some(1);
        fixture.step(SELECT, select);
        fixture.idle(SELECT + 1, RAISED - 6);
        fixture.step(SELECT + RAISED - 5, press());
        fixture.idle(SELECT + RAISED - 4, 160);
        let starts = fixture.declared_strikes();
        assert_eq!(starts, [(SELECT + RAISED, 0)]);
        assert_eq!(fixture.accepted(primary(SELECT + RAISED)), 1);
        assert_eq!(fixture.authorized_damages(), [SLASH]);
    }
}
