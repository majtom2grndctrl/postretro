//! Strike values only a script VM can hold: both parsers refuse each with the
//! same message, where the JSON bridge would have dropped it.
//! See: context/lib/scripting.md §1 (parser twins)
use super::super::*;
use super::common::*;

fn strike_pair(js: &str, lua: &str) -> [Result<EntityTypeDescriptor, DescriptorError>; 2] {
    [
        eval_js(
            &format!(
                "({{ canonicalName: 'blade', components: {{ weapon: {{ resolution: 'melee', damage: 30, range: 2.5, primary: {{ trigger: 'press', recoveryMs: 0, steps: [{{ kind: 'strike', name: 'slash', arc: 90, {js} }}] }} }} }} }})"
            ),
            entity_descriptor_from_js,
        ),
        eval_lua(
            &format!(
                "return {{ canonicalName = 'blade', components = {{ weapon = {{ resolution = 'melee', damage = 30, range = 2.5, primary = {{ trigger = 'press', recoveryMs = 0, steps = {{ {{ kind = 'strike', name = 'slash', arc = 90, {lua} }} }} }} }} }} }}"
            ),
            entity_descriptor_from_lua,
        ),
    ]
}

#[test]
fn strike_parsers_refuse_what_the_json_bridge_would_drop() {
    for (js, lua, field, reason) in [
        ("arc: NaN", "arc = 0/0", "arc", "must be finite"),
        (
            "reach: Infinity",
            "reach = math.huge",
            "reach",
            "must be finite",
        ),
        (
            "damage: () => 1",
            "damage = function() end",
            "damage",
            "must be a number",
        ),
        (
            "damageType: () => 1",
            "damageType = function() end",
            "damageType",
            "must be a damage type handle",
        ),
        ("swingMs: NaN", "swingMs = 0/0", "swingMs", "must be finite"),
        (
            "window: { startMs: 0, endMs: Infinity }",
            "window = { startMs = 0, endMs = math.huge }",
            "window.endMs",
            "must be finite",
        ),
        (
            "chain: () => 1",
            "chain = function() end",
            "chain",
            "must be an object",
        ),
        (
            "scale: { damage: () => 1 }",
            "scale = { damage = function() end }",
            "scale.damage",
            "must be a number or a runtime expression",
        ),
        (
            "knockback: { speed: NaN }",
            "knockback = { speed = 0/0 }",
            "knockback.speed",
            "must be finite",
        ),
        (
            "knockback: { speed: 1, direction: { up: NaN } }",
            "knockback = { speed = 1, direction = { up = 0/0 } }",
            "knockback.direction.up",
            "must be finite",
        ),
        (
            "view: () => 1",
            "view = function() end",
            "view",
            "is not a strike field",
        ),
    ] {
        let [from_js, from_lua] =
            strike_pair(js, lua).map(|parsed| parsed.expect_err(js).to_string());
        assert_eq!(from_js, from_lua, "{js}");
        let path = format!("descriptor `blade`: `components.weapon.primary.steps[0].{field}`");
        for part in [path.as_str(), reason] {
            assert!(from_js.contains(part), "{js}: {from_js}");
        }
    }
}

#[test]
fn an_absent_strike_field_reads_as_omitted() {
    let [plain, _] = strike_pair("", "");
    let plain = plain.unwrap();
    for parsed in strike_pair(
        "reach: undefined, damage: null, swingMs: null, window: undefined, chain: null, knockback: null, scale: undefined",
        "reach = nil, damage = nil, swingMs = nil, window = nil, chain = nil, knockback = nil, scale = nil",
    ) {
        assert_eq!(parsed.unwrap(), plain);
    }
}
