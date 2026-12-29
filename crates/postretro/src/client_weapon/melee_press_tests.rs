// What a connected client's own death or vault leaves of a melee combo.
// See: context/lib/entity_model.md §Components (Weapon activations)

use super::*;

/// A blade whose two-strike combo swings for 400 ms and chains from 260 to
/// 650 ms: open from tick 15, over by tick 40.
fn blade_fixture() -> (EntityRegistry, EntityId, EntityId) {
    let (mut registry, pawn, weapon) = fixture(
        serde_json::json!({ "trigger": "press", "recoveryMs": 700, "steps": [{ "kind": "shot" }] }),
        false,
    );
    let slash = serde_json::json!({
        "kind": "strike", "name": "slash", "arc": 100, "swingMs": 400,
        "window": { "startMs": 120, "endMs": 200 }, "chain": { "startMs": 260, "endMs": 650 },
    });
    let blade: WeaponDescriptor = serde_json::from_value(serde_json::json!({
        "damage": 30, "range": 2.2, "resolution": "melee",
        "primary": { "trigger": "press", "recoveryMs": 700, "steps": [slash.clone(), slash] },
    }))
    .unwrap();
    registry
        .set_component(weapon, WeaponComponent::from_descriptor(&blade))
        .unwrap();
    (registry, pawn, weapon)
}

/// The ticks, of those through 60, whose command asks the host for a swing. The
/// attack is tapped on `presses`; the pawn vaults or lies dead on tick `cut`.
fn swings(presses: &[u32], cut: Option<(u32, bool)>) -> Vec<u32> {
    let (mut registry, pawn, _) = blade_fixture();
    let mut frame = ClientWeaponFrame::default();
    let mut swings = Vec::new();
    for tick in 0..60 {
        let now = cut.filter(|(at, _)| *at == tick).map(|(_, dies)| dies);
        set_vault(
            &mut registry,
            pawn,
            (now == Some(false)).then_some((16.0, false)),
        );
        let mut health = registry
            .get_component::<HealthComponent>(pawn)
            .unwrap()
            .clone();
        health.current = if now == Some(true) { 0.0 } else { 100.0 };
        registry.set_component(pawn, health).unwrap();

        let pressed = presses.contains(&tick);
        let mut command = command(pressed, pressed);
        predict(&mut frame, &mut registry, &mut command, tick);
        swings.extend(command.activation.initiation.map(|token| token.start_tick));
    }
    swings
}

// Regression: a death or vault cancelled only a live execution, so a finished
// swing's open chain outlived it here while the host ended the combo.
#[test]
fn a_cut_after_the_swing_ends_the_clients_combo() {
    assert_eq!(
        swings(&[0, 32], None),
        [0, 32],
        "fixture: the chain is open"
    );
    for dies in [false, true] {
        assert_eq!(swings(&[0, 32], Some((28, dies))), [0], "dies {dies}");
    }
}

#[test]
fn a_cut_drops_the_press_the_client_kept() {
    assert_eq!(
        swings(&[0, 10], None),
        [0, 15],
        "fixture: the press is kept"
    );
    for dies in [false, true] {
        assert_eq!(swings(&[0, 10], Some((12, dies))), [0], "dies {dies}");
    }
}
