//! Each field of a strike through both commit gates in both runtimes: what
//! loads alone, and what is refused at the step that holds it.
//! See: context/lib/scripting.md §2 (Data context lifecycle) · context/lib/entity_model.md §Components

use postretro_foundation::{
    ActivationStepDescriptor, KnockbackDescriptor, ResolutionMode, StrikeDescriptor,
    WeaponDescriptor,
};
use serde_json::{Value, json};

use super::melee_load_tests::{
    action, assert_refused, blade, every_load, mode, steps, strike, swinging, weapon_entity,
};

fn only_strike(weapon: &WeaponDescriptor) -> &StrikeDescriptor {
    match steps(weapon) {
        [ActivationStepDescriptor::Strike(strike)] => strike,
        other => panic!("one strike: {other:?}"),
    }
}

#[test]
fn a_strike_that_omits_every_optional_field_loads_unset() {
    every_load(
        &[weapon_entity("blade", blade(json!({})))],
        "plain",
        |context, outcome| {
            let weapons = outcome.unwrap_or_else(|error| panic!("{context}: {error}"));
            let [weapon] = weapons.as_slice() else {
                panic!("{context}: one weapon: {weapons:?}")
            };
            assert_eq!(weapon.resolution, ResolutionMode::Melee, "{context}");
            assert_eq!(weapon.pellet_count, 1, "{context}");
            assert_eq!(weapon.knockback, None, "{context}");
            assert_eq!(
                *only_strike(weapon),
                StrikeDescriptor {
                    name: "slash".to_string(),
                    arc: 100.0,
                    reach: None,
                    damage: None,
                    damage_type: None,
                    swing_ms: None,
                    window: None,
                    chain: None,
                    knockback: None,
                    scale: Default::default(),
                    view: None,
                    body: None,
                },
                "{context}"
            );
        },
    );
}

#[test]
fn each_strike_field_loads_alone() {
    let charge = json!({ "op": "input", "name": "charge" });
    for fields in [
        json!({ "arc": 0.5 }),
        json!({ "arc": 360 }),
        json!({ "reach": 0.25 }),
        json!({ "damage": 0 }),
        json!({ "damage": 55.5 }),
        json!({ "damageType": { "kind": "damageType", "name": "steel" } }),
        json!({ "swingMs": 0 }),
        json!({ "swingMs": 60000 }),
        json!({ "window": { "startMs": 0, "endMs": 0 } }),
        json!({ "window": { "startMs": 120, "endMs": 200 } }),
        json!({ "window": { "startMs": 200, "endMs": 200 }, "swingMs": 200 }),
        json!({ "chain": { "startMs": 0, "endMs": 60000 } }),
        json!({ "window": { "startMs": 0, "endMs": 200 }, "chain": { "startMs": 200, "endMs": 200 } }),
        json!({ "knockback": { "speed": 9 } }),
        json!({ "knockback": { "speed": 9, "upwardBias": 0.5 } }),
        json!({ "scale": { "damage": 0 } }),
        json!({ "scale": { "damage": 64 } }),
        json!({ "scale": { "range": 1.5 } }),
        json!({ "scale": { "knockbackSpeed": 0 } }),
        json!({ "scale": { "resourceCost": 2 } }),
        json!({ "scale": { "damage": charge } }),
    ] {
        let authored = strike(fields.clone());
        let expected: ActivationStepDescriptor =
            serde_json::from_value(authored.clone()).expect("a strike");
        every_load(
            &[weapon_entity("blade", swinging(authored))],
            &fields.to_string(),
            |context, outcome| {
                let weapons = outcome.unwrap_or_else(|error| panic!("{context}: {error}"));
                assert_eq!(
                    steps(&weapons[0]),
                    std::slice::from_ref(&expected),
                    "{context}"
                );
            },
        );
    }
}

#[test]
fn each_refused_strike_field_names_its_step() {
    let step = "components.weapon.primary.steps[0]";
    let at = |field: &str| format!("`{step}.{field}`");
    let deep = (0..40).fold(
        json!({ "op": "const", "value": 1 }),
        |node, _| json!({ "op": "add", "a": node, "b": { "op": "const", "value": 1 } }),
    );
    let rows = [
        (json!({ "arc": 0 }), at("arc"), "must be finite in (0, 360]"),
        (
            json!({ "arc": 360.5 }),
            at("arc"),
            "must be finite in (0, 360]",
        ),
        (json!({ "arc": "wide" }), at("arc"), "must be a number"),
        (json!({ "name": " " }), at("name"), "must not be empty"),
        (json!({ "reach": 0 }), at("reach"), "must be finite in (0"),
        (
            json!({ "damage": -1 }),
            at("damage"),
            "must be finite in [0",
        ),
        (
            json!({ "swingMs": -1 }),
            at("swingMs"),
            "must be finite in [0, 60000]",
        ),
        (
            json!({ "swingMs": 60001 }),
            at("swingMs"),
            "must be finite in [0, 60000]",
        ),
        (
            json!({ "swingMs": 16.5 }),
            at("swingMs"),
            "must be whole milliseconds",
        ),
        (json!({ "window": 120 }), at("window"), "must be an object"),
        (
            json!({ "window": { "startMs": 1 } }),
            at("window.endMs"),
            "is required",
        ),
        (
            json!({ "window": { "endMs": 1 } }),
            at("window.startMs"),
            "is required",
        ),
        (
            json!({ "window": { "startMs": -1, "endMs": 1 } }),
            at("window.startMs"),
            "must be finite in [0, 60000]",
        ),
        (
            json!({ "window": { "startMs": 200, "endMs": 120 } }),
            at("window"),
            "must not end before it starts",
        ),
        (
            json!({ "swingMs": 400, "window": { "startMs": 120, "endMs": 401 } }),
            at("window.endMs"),
            "must not pass `swingMs`",
        ),
        (
            json!({ "window": { "startMs": 1, "endMs": 2, "at": 3 } }),
            at("window.at"),
            "is not a strike window field",
        ),
        (
            json!({ "chain": { "startMs": 1 } }),
            at("chain.endMs"),
            "is required",
        ),
        (
            json!({ "chain": { "startMs": 0, "endMs": 60001 } }),
            at("chain.endMs"),
            "must be finite in [0, 60000]",
        ),
        (
            json!({ "chain": { "startMs": 300, "endMs": 200 } }),
            at("chain"),
            "must not end before it starts",
        ),
        (
            json!({ "window": { "startMs": 0, "endMs": 200 }, "chain": { "startMs": 199, "endMs": 300 } }),
            at("chain.startMs"),
            "must not precede `window.endMs`",
        ),
        (
            json!({ "knockback": {} }),
            at("knockback.speed"),
            "is required",
        ),
        (
            json!({ "knockback": { "speed": 1001 } }),
            at("knockback.speed"),
            "must be finite in [0, 1000]",
        ),
        (
            json!({ "knockback": { "speed": 1, "lift": 1 } }),
            at("knockback.lift"),
            "is not a knockback field",
        ),
        (
            json!({ "scale": { "projectileSpeed": 2 } }),
            at("scale.projectileSpeed"),
            "is not a strike scale",
        ),
        (
            json!({ "scale": { "damage": 65 } }),
            at("scale.damage"),
            "must be finite in [0, 64]",
        ),
        (
            json!({ "scale": { "range": 0 } }),
            at("scale.range"),
            "must be finite in (0, 64]",
        ),
        (
            json!({ "scale": { "resourceCost": 0 } }),
            at("scale.resourceCost"),
            "must be finite in (0, 64]",
        ),
        (
            json!({ "scale": { "damage": "double" } }),
            at("scale.damage"),
            "must be a number or a runtime expression",
        ),
        (
            json!({ "scale": { "damage": { "op": "input", "name": "player.health" } } }),
            at("scale.damage"),
            "player.health",
        ),
        (
            json!({ "scale": { "damage": deep } }),
            at("scale.damage"),
            "depth 32",
        ),
        (json!({ "view": {} }), at("view.clip"), "is required"),
        (json!({ "body": {} }), at("body.state"), "is required"),
        (
            json!({ "pelletCount": 2 }),
            at("pelletCount"),
            "is not a strike field",
        ),
    ];
    assert_refused(
        rows.iter()
            .map(|(fields, path, reason)| {
                (swinging(strike(fields.clone())), path.as_str(), *reason)
            })
            .collect(),
    );

    // Without its arc, which every other row has.
    let bare = json!({ "kind": "strike", "name": "slash" });
    assert_refused(vec![(swinging(bare), at("arc").as_str(), "is required")]);
}

// Load alone holds this rule, so it holds it for every list of strikes.
#[test]
fn a_chain_that_opens_inside_its_window_is_refused_in_every_action() {
    let late = || {
        action(vec![strike(json!({
            "window": { "startMs": 0, "endMs": 200 }, "chain": { "startMs": 199, "endMs": 300 },
        }))])
    };
    let of_mode = |lane: &str| blade(json!({ "modes": [mode(json!({ lane: late() }))] }));
    let reason = "must not precede `window.endMs` (strike `slash`)";
    let at = |action: &str| format!("`components.weapon.{action}.steps[0].chain.startMs`");
    assert_refused(vec![
        (blade(json!({ "primary": late() })), &at("primary"), reason),
        (
            blade(json!({ "secondary": late() })),
            &at("secondary"),
            reason,
        ),
        (of_mode("primary"), &at("modes[0].primary"), reason),
        (of_mode("secondary"), &at("modes[0].secondary"), reason),
    ]);
}

#[test]
fn a_strike_damage_type_no_mod_registers_is_refused() {
    let rust = strike(json!({ "damageType": { "kind": "damageType", "name": "rust" } }));
    let text = strike(json!({ "damageType": "steel" }));
    let action = |step: &Value| action(vec![step.clone()]);
    for (weapon, path, reason) in [
        (
            blade(json!({ "primary": action(&rust) })),
            "entities[0].components.weapon.primary.steps[0].damageType",
            "`rust` is not registered",
        ),
        (
            blade(json!({ "secondary": action(&rust) })),
            "entities[0].components.weapon.secondary.steps[0].damageType",
            "`rust` is not registered",
        ),
        (
            blade(json!({ "modes": [mode(json!({ "primary": action(&rust) }))] })),
            "entities[0].components.weapon.modes[0].primary.steps[0].damageType",
            "`rust` is not registered",
        ),
        (
            blade(json!({ "modes": [mode(json!({ "secondary": action(&rust) }))] })),
            "entities[0].components.weapon.modes[0].secondary.steps[0].damageType",
            "`rust` is not registered",
        ),
        (
            blade(json!({ "primary": action(&text) })),
            "components.weapon.primary.steps[0].damageType",
            "handle",
        ),
    ] {
        every_load(
            &[weapon_entity("blade", weapon)],
            path,
            |context, outcome| {
                let error = outcome.expect_err(context);
                for part in ["descriptor `blade`", path, reason] {
                    assert!(error.contains(part), "{context}: lacks `{part}`: {error}");
                }
            },
        );
    }
}

#[test]
fn a_knockback_direction_loads_on_a_weapon_and_a_strike() {
    for direction in [
        json!({ "forward": 1, "up": 0.5 }),
        json!({ "right": -2 }),
        json!({ "up": 1 }),
        json!({ "right": 0, "forward": -0.5 }),
    ] {
        let knockback = json!({ "speed": 9, "direction": direction });
        let expected: KnockbackDescriptor =
            serde_json::from_value(knockback.clone()).expect("a knockback block");
        let weapon = blade(json!({
            "knockback": knockback,
            "primary": action(vec![strike(json!({ "knockback": knockback }))]),
        }));
        every_load(
            &[weapon_entity("blade", weapon)],
            &direction.to_string(),
            |context, outcome| {
                let weapons = outcome.unwrap_or_else(|error| panic!("{context}: {error}"));
                assert_eq!(weapons[0].knockback, Some(expected), "{context}");
                assert_eq!(
                    only_strike(&weapons[0]).knockback,
                    Some(expected),
                    "{context}"
                );
            },
        );
    }
}

#[test]
fn a_knockback_direction_that_names_no_way_is_refused() {
    for (path, authored) in [
        ("components.weapon.knockback", false),
        ("components.weapon.primary.steps[0].knockback", true),
    ] {
        let place = |knockback: Value| {
            if authored {
                swinging(strike(json!({ "knockback": knockback })))
            } else {
                blade(json!({ "knockback": knockback }))
            }
        };
        let direction = format!("`{path}.direction`");
        let back = format!("`{path}.direction.back`");
        let right = format!("`{path}.direction.right`");
        assert_refused(vec![
            (
                place(json!({ "speed": 1, "direction": 1 })),
                direction.as_str(),
                "must be an object",
            ),
            (
                place(json!({ "speed": 1, "direction": { "back": 1 } })),
                back.as_str(),
                "is not a knockback direction",
            ),
            (
                place(json!({ "speed": 1, "direction": { "right": "left" } })),
                right.as_str(),
                "must be a number",
            ),
        ]);
        // What the block's own check refuses: no way at all.
        assert_refused(vec![(
            place(json!({ "speed": 1, "direction": { "up": 0 } })),
            path,
            "direction",
        )]);
        assert_refused(vec![(
            place(json!({ "speed": 1, "upwardBias": 0, "direction": { "up": 1 } })),
            direction.as_str(),
            "`upwardBias`",
        )]);
    }
}
