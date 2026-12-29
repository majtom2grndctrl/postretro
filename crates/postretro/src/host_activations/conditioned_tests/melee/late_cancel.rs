// The host's word that it cut a swing, reaching a client that has begun its next.

use super::*;

const START: u32 = 1000;
const CUT: u32 = START + 6;

fn cancelled_after(link: LinkConfig, blade: WeaponDescriptor, second: u32) -> Fixture {
    let mut fixture = Fixture::new(link, blade.clone());
    fixture.mirror_rejection_despawn = true;
    fixture.stand_target(at(0.0, 1.5), Vec3::splat(0.1));
    fixture.idle(START - 60, 60);
    for offset in 0..260 {
        let tick = START + offset;
        if fixture.about_to_resolve(CUT) {
            let fresh =
                WeaponComponent::from_descriptor_with_canonical(&blade, Some("conditioned-weapon"));
            let mut registry = fixture.host.borrow_mut();
            let weapon = fixture.host_actors.weapon;
            registry.set_component(weapon, fresh).unwrap();
        }
        if tick == START + second {
            assert!(!fixture.cancelled(primary(START)), "fixture: still unheard");
        }
        let pressed = [0, second, 140].contains(&offset);
        fixture.step(tick, if pressed { press() } else { neutral() });
    }
    assert!(fixture.cancelled(primary(START)), "fixture");
    fixture
}

#[test]
fn conditioned_melee_late_cancel_ends_only_the_combo_it_cut() {
    let link = links()[1];
    let strike = |name: &str| {
        json!({
            "kind": "strike", "name": name, "arc": 90, "swingMs": 250,
            "window": { "startMs": 0, "endMs": 150 }, "chain": { "startMs": 200, "endMs": 5000 },
        })
    };
    let action =
        |steps: &[Value]| blade(json!({ "trigger": "press", "recoveryMs": 250, "steps": steps }));
    // A swing of its own is no part of the one cut.
    let fixture = cancelled_after(link, action(&[strike("one")]), 16);
    let starts = [(START, 0), (START + 16, 0), (START + 140, 0)];
    assert_eq!(fixture.declared_strikes(), starts);
    for (start, _) in starts {
        assert_eq!(fixture.accepted(primary(start)), 1, "{start}");
    }
    near(fixture.damage(), 15.0);

    // The combo's next strike is, and the press after it begins a new combo.
    let fixture = cancelled_after(link, action(&[strike("one"), strike("two")]), 16);
    let starts = [(START, 0), (START + 16, 1), (START + 140, 0)];
    assert_eq!(fixture.declared_strikes(), starts);
    assert!(rejected(&fixture, primary(START + 16)));
    assert_eq!(fixture.accepted(primary(START + 140)), 1);
    near(fixture.damage(), 10.0);
}
