// The speed a joined client's swing runs at: the one its start declared.

use super::super::switch_timing::speed_fixture::{HANDS, SpeedJoin, equip, skill};
use super::*;
use postretro_entities::components::weapon_speed::{NEUTRAL_WEAPON_SPEED, WeaponSpeedComponent};
use postretro_foundation::{LiveStrike, StrikeTiming, UNIT_SPEED_THOUSANDTHS};

const START: u32 = 1000;
const TIMING: StrikeTiming = StrikeTiming {
    swing_ms: 400,
    window_ms: (120, 200),
    chain_ms: Some((260, 650)),
};
const RECOVERY_MS: u32 = 700;

/// Two strikes of `TIMING`, the first of which chains.
fn two_strikes(timing: StrikeTiming) -> serde_json::Value {
    let (opens, last) = timing.chain_ms.unwrap();
    let strike = |name: &str| {
        json!({
            "kind": "strike", "name": name, "arc": 100, "swingMs": timing.swing_ms,
            "window": { "startMs": timing.window_ms.0, "endMs": timing.window_ms.1 },
            "chain": { "startMs": opens, "endMs": last },
        })
    };
    json!({
        "trigger": "press", "recoveryMs": RECOVERY_MS, "steps": [strike("one"), strike("two")],
    })
}

/// The window a swing from `base` runs at `thousandths`.
fn window(timing: StrikeTiming, base: u32, thousandths: u16) -> (u32, u32) {
    let ticks = timing.ticks(thousandths, 60, true);
    (base + ticks.window_first, base + ticks.window_last)
}

fn set_host_speed(fixture: &Fixture, attack: f32) {
    let speeds = WeaponSpeedComponent {
        descriptor: None,
        switch: NEUTRAL_WEAPON_SPEED,
        reload: NEUTRAL_WEAPON_SPEED,
        attack,
    };
    let pawn = fixture.host_actors.pawn;
    fixture
        .host
        .borrow_mut()
        .set_component(pawn, speeds)
        .unwrap();
}

/// Tap on `tick`; the strike the client's weapon then runs.
fn swing(fixture: &mut Fixture, tick: u32) -> LiveStrike {
    fixture.step(tick, press());
    fixture.client_strike()
}

/// Both strikes from `at`, the second as the chain's last tick; then the combo
/// again as soon as its recovery ends. Returns the tick after it settles.
fn swing_twice_at(fixture: &mut Fixture, at: u32, thousandths: u16) -> u32 {
    let before = fixture.authorized.len();
    let ticks = TIMING.ticks(thousandths, 60, true);
    let first = swing(fixture, at);
    let second_at = at + ticks.chain.unwrap().last;
    fixture.idle(at + 1, second_at - at - 1);
    let second = swing(fixture, second_at);
    let recovery = postretro_foundation::composed_recovery_ms(RECOVERY_MS as f32, thousandths);
    let again_at = second_at + (recovery * 60.0 / 1000.0).ceil() as u32;
    fixture.idle(second_at + 1, again_at - second_at - 1);
    let again = swing(fixture, again_at);
    fixture.idle(again_at + 1, 200);

    let swings = [(at, first, 0), (second_at, second, 1), (again_at, again, 0)];
    for (start, strike, index) in swings {
        assert_eq!(
            (strike.index, strike.speed_thousandths),
            (index, thousandths)
        );
        assert_eq!(fixture.accepted(primary(start)), 1, "started on {start}");
        let expected = window(TIMING, start, thousandths);
        assert_eq!(strike.window(), expected);
        assert_eq!(fixture.host_window(primary(start)), expected);
    }
    assert_eq!(fixture.authorized.len(), before + 3);
    again_at + 201
}

// Regression: P9.
#[test]
fn conditioned_melee_swing_runs_and_recovers_at_the_speed_its_start_declared() {
    for link in links() {
        for (client, host) in [(1.0, 2.0), (2.0, 1.0)] {
            let mut fixture = Fixture::new(link, blade(two_strikes(TIMING)));
            fixture.melee.speed = Some(client);
            set_host_speed(&fixture, client);
            fixture.idle(START - 60, 60);
            set_host_speed(&fixture, host);
            let thousandths = postretro_foundation::attack_speed_thousandths(client);
            let next = swing_twice_at(&mut fixture, START, thousandths);
            fixture.idle(next, 120);
            swing_twice_at(&mut fixture, next + 120, thousandths);
        }
    }
}

// Regression: P10.
#[test]
fn conditioned_melee_speed_outside_the_range_is_timed_at_its_nearest_end() {
    for link in links() {
        for (declared, held) in [(30_000, 10_000), (10, 100)] {
            let mut fixture = Fixture::new(link, blade(two_strikes(TIMING)));
            fixture.melee.forged_speed = Some(declared);
            fixture.idle(START - 60, 60);
            fixture.step(START, press());
            fixture.idle(START + 1, 120);
            assert_eq!(fixture.accepted(primary(START)), 1);
            assert_eq!(
                fixture.host_window(primary(START)),
                window(TIMING, START, held)
            );
        }
    }
}

// Regression: P45. Read from the speed itself, not its thousandths, this chain
// would last one tick longer.
#[test]
fn conditioned_melee_speed_between_thousandths_times_both_peers_alike() {
    let speed = 1.1828_f32;
    let thousandths = postretro_foundation::attack_speed_thousandths(speed);
    assert_eq!(thousandths, 1183);
    for link in links() {
        let mut fixture = Fixture::new(link, blade(two_strikes(TIMING)));
        fixture.melee.speed = Some(speed);
        set_host_speed(&fixture, speed);
        fixture.idle(START - 60, 60);
        swing_twice_at(&mut fixture, START, thousandths);
    }
}

// Regression: P46, and what a charge scales.
#[test]
fn conditioned_melee_charge_swings_from_its_release_at_the_speed_its_press_declared() {
    let by_charge = json!({ "op": "input", "name": "charge" });
    let mut action = two_strikes(TIMING);
    action["charge"] = json!({ "minMs": 200, "fullMs": 1000 });
    for step in 0..2 {
        action["steps"][step]["scale"] =
            json!({ "damage": by_charge.clone(), "reach": by_charge.clone() });
    }
    const RELEASE: u32 = START + 30;
    for link in links() {
        let mut fixture = Fixture::new(link, blade(action.clone()));
        // Inside the full reach of 2 m, and past what half a charge reaches.
        fixture.stand_target(at(0.0, 1.6), Vec3::splat(0.1));
        let close = at(0.0, 0.8);
        let close = fixture.add_body(close, close);
        fixture.melee.speed = Some(1.0);
        fixture.idle(START - 60, 60);
        for tick in START..RELEASE {
            if tick == START + 10 {
                fixture.melee.speed = Some(2.0);
            }
            fixture.step(tick, held(ActivationLane::Primary, tick == START));
        }
        let release = |start: u32, tick: u32| {
            let mut command = neutral();
            command.activation.release = Some(ActivationRelease {
                token: primary(start),
                release_tick: tick,
            });
            command
        };
        fixture.step(RELEASE, release(START, RELEASE));
        let first = fixture.client_strike();
        assert_eq!(first.speed_thousandths, UNIT_SPEED_THOUSANDTHS);
        let expected = window(TIMING, RELEASE, UNIT_SPEED_THOUSANDTHS);
        assert_eq!(first.window(), expected);

        // The next strike charges to full at the speed in force at its press.
        let chain = first.ticks.chain.unwrap();
        let second = RELEASE + chain.last;
        fixture.idle(RELEASE + 1, chain.last - 1);
        for tick in second..second + 60 {
            fixture.step(tick, held(ActivationLane::Primary, tick == second));
        }
        let let_go = second + 60;
        fixture.step(let_go, release(second, let_go));
        let next = fixture.client_strike();
        assert_eq!((next.index, next.speed_thousandths), (1, 2000));
        fixture.idle(let_go + 1, 200);

        assert_eq!(fixture.host_window(primary(START)), expected);
        assert_eq!(
            fixture.host_window(primary(second)),
            window(TIMING, let_go, 2000)
        );
        assert_eq!(fixture.authorized_damages(), [2.5, 5.0]);
        near(fixture.hurt(close), 7.5);
        // Only the full charge reaches it.
        near(fixture.damage(), 5.0);
        let swept_before_release = fixture
            .melee
            .declared
            .iter()
            .any(|made| made.client_tick < RELEASE);
        assert!(!swept_before_release);
    }
}

// A tap kept through recovery finds its trigger already up: its start carries
// the release too, and the host ends the charge as short as the client did.
#[test]
fn conditioned_melee_kept_tap_on_a_charged_action_sends_its_release_with_its_start() {
    let mut action = two_strikes(TIMING);
    action["charge"] = json!({ "minMs": 200, "fullMs": 1000 });
    for link in links() {
        let mut fixture = Fixture::new(link, blade(action.clone()));
        fixture.idle(START - 60, 60);
        for tick in START..START + 60 {
            fixture.step(tick, held(ActivationLane::Primary, tick == START));
        }
        let released = START + 60;
        let mut release = neutral();
        release.activation.release = Some(ActivationRelease {
            token: primary(START),
            release_tick: released,
        });
        fixture.step(released, release);
        let recovered = released + 42;
        fixture.idle(released + 1, 39);
        fixture.step(released + 40, press());
        fixture.idle(released + 41, 200);
        assert_eq!(fixture.declared_strikes(), [(START, 0), (recovered, 0)]);
        assert_eq!(fixture.accepted(primary(recovered)), 1);
        assert_eq!(fixture.authorized.len(), 1, "the tap swings nothing");
        for (registry, weapon) in [
            (&fixture.host, fixture.host_actors.weapon),
            (&fixture.local, fixture.local_actors.weapon),
        ] {
            let registry = registry.borrow();
            let weapon = registry.get_component::<WeaponComponent>(weapon).unwrap();
            assert!(weapon.state.activation_cursor().is_none());
        }
    }
}

// Regression: P8, on a joined client. The resend that carries the new speed
// arrives while the first strike is live.
#[test]
fn conditioned_melee_speed_resent_mid_swing_moves_only_the_next_strike() {
    /// Longer than the slowest resend takes to arrive.
    const LONG: StrikeTiming = StrikeTiming {
        swing_ms: 3000,
        window_ms: (2000, 2500),
        chain_ms: Some((2600, 6000)),
    };
    for link in links() {
        let join = SpeedJoin {
            attack: skill(HANDS),
            edit: Some(|kinds| arm(kinds, "switch-origin", blade(two_strikes(LONG)))),
            ..Default::default()
        };
        let mut fixture = Fixture::with_switch_stat_join([equip(0, 0); 4], link, join);
        assert_eq!(fixture.client_attack_speed(), 1.0);
        let start = 120;
        fixture.idle(90, start - 90);
        let first = swing(&mut fixture, start);
        fixture.set_switch_stat(1.0);
        let opens = start + first.ticks.chain.unwrap().opens;
        let mut heard = None;
        for tick in start + 1..opens {
            if fixture.client_attack_speed() == 2.0 {
                heard.get_or_insert(tick);
            }
            // Read before the step: the weapon closes the strike on its last tick.
            assert_eq!(fixture.client_strike(), first);
            fixture.step(tick, neutral());
        }
        assert!(heard.is_some(), "the resend arrives mid-swing");
        let second = swing(&mut fixture, opens);
        assert_eq!((second.index, second.speed_thousandths), (1, 2000));
        fixture.idle(opens + 1, 120);
        for (from, thousandths) in [(start, 1000), (opens, 2000)] {
            assert_eq!(fixture.accepted(primary(from)), 1);
            let expected = window(LONG, from, thousandths);
            assert_eq!(fixture.host_window(primary(from)), expected);
        }
        assert_eq!(second.window(), window(LONG, opens, 2000));
    }
}
