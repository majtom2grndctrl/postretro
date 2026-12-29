// A start the host refuses mid-combo ends the combo on both peers.

use super::*;

const START: u32 = 1000;
/// Ticks from one strike's start to the next press; the chain opens on the 4th.
const NEXT: u32 = 5;

fn combo_blade() -> WeaponDescriptor {
    let strike = |name: &str, damage: f32| {
        json!({
            "kind": "strike", "name": name, "arc": 120, "damage": damage,
            "swingMs": 200, "window": { "startMs": 0, "endMs": 40 },
            "chain": { "startMs": 67, "endMs": 5000 },
        })
    };
    blade(json!({
        "trigger": "press", "recoveryMs": 200,
        "steps": [strike("one", 10.0), strike("two", 20.0), strike("three", 30.0)],
    }))
}

fn start(tick: u32) -> ActivationToken {
    token(tick, ActivationLane::Primary)
}

/// Swing a combo whose second start only the host refuses, then press once more
/// after its refusal has arrived. Returns that press's tick.
fn run(fixture: &mut Fixture, third_in_flight: bool) -> u32 {
    let second = START + NEXT;
    let third = second + NEXT;
    fixture.mirror_rejection_despawn = true;
    fixture.stand_target(Vec3::new(0.0, 0.0, -1.5), Vec3::splat(0.3));
    // The host's pawn alone cannot attack on the second start's tick.
    fixture.vault_ticks = Some(second..second + 1);
    fixture.idle(START - 60, 60);
    let mut settled = None;
    for tick in START..START + 280 {
        let settled_for = settled.map(|since: u32| tick - since);
        let pressed = tick == START
            || tick == second
            || (third_in_flight && tick == third)
            || settled_for == Some(30);
        if third_in_flight && tick == third {
            assert!(
                !rejected(fixture, start(second)),
                "the third start must leave before the refusal arrives"
            );
        }
        fixture.step(tick, if pressed { press() } else { neutral() });
        let last = if third_in_flight { third } else { second };
        if settled.is_none() && rejected(fixture, start(last)) {
            settled = Some(tick);
        }
    }
    settled.expect("the host refuses the combo's later start") + 30
}

// Regression: P39. The third start is already on its way when the second is
// refused, so the client's third strike names a chain the host has ended.
#[test]
fn conditioned_melee_start_sent_before_its_predecessors_refusal_is_retracted() {
    for link in links() {
        let mut fixture = Fixture::new(link, combo_blade());
        let next = run(&mut fixture, true);
        assert_eq!(
            fixture.declared_strikes(),
            [
                (START, 0),
                (START + NEXT, 1),
                (START + 2 * NEXT, 2),
                (next, 0),
            ],
            "the client's next press begins the combo"
        );
        assert!(rejected(&fixture, start(START + NEXT)));
        assert!(rejected(&fixture, start(START + 2 * NEXT)));
        assert_eq!(fixture.accepted(start(next)), 1);
        assert_eq!(fixture.authorized_damages(), [10.0, 10.0]);
        assert!(
            fixture
                .melee
                .declared
                .iter()
                .any(|declaration| declaration.shot_id.start_tick == START + 2 * NEXT),
            "the refused third strike did declare"
        );
        near(fixture.damage(), 20.0);
    }
}

#[test]
fn conditioned_melee_refused_start_with_none_in_flight_ends_the_combo_on_both() {
    for link in links() {
        let mut fixture = Fixture::new(link, combo_blade());
        let next = run(&mut fixture, false);
        assert_eq!(
            fixture.declared_strikes(),
            [(START, 0), (START + NEXT, 1), (next, 0)]
        );
        assert_eq!(fixture.accepted(start(next)), 1);
        assert_eq!(fixture.authorized_damages(), [10.0, 10.0]);
        near(fixture.damage(), 20.0);
    }
}

#[test]
fn conditioned_melee_start_naming_a_strike_its_action_lacks_is_refused() {
    for link in links() {
        for index in [1, 3, u8::MAX] {
            let mut fixture = Fixture::new(link, combo_blade());
            fixture.stand_target(Vec3::new(0.0, 0.0, -1.5), Vec3::splat(0.3));
            fixture.idle(START - 60, 60);
            fixture.melee.forged_index = Some(index);
            fixture.step(START, press());
            fixture.idle(START + 1, 120);
            assert!(rejected(&fixture, start(START)), "{index}");
            assert!(fixture.authorized_damages().is_empty());
            near(fixture.damage(), 0.0);
        }
    }
}
