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

/// An enemy whose attack `smash` names the strike, with `attack` fields beside.
fn attack_pair(
    [js, lua]: [&str; 2],
    [js_attack, lua_attack]: [&str; 2],
) -> [Result<EntityTypeDescriptor, DescriptorError>; 2] {
    [
        eval_js(
            &format!(
                "({{ canonicalName: 'brute', components: {{ behavior: {{ initial: 'chase', moveSpeed: 3, activities: {{ chase: {{ animation: 'walk', motion: 'chaseTarget' }}, swing: {{ animation: 'attack', action: {{ attack: {{ kind: 'attack', name: 'smash', cooldownMs: 800, strike: {{ kind: 'strike', name: 'slash', arc: 90, reach: 3, damage: 10, {js} }}, {js_attack} }} }} }} }}, transitions: {{ chase: [{{ to: 'swing', when: {{ op: 'const', value: false }} }}], swing: [{{ to: 'chase' }}] }} }} }} }})"
            ),
            entity_descriptor_from_js,
        ),
        eval_lua(
            &format!(
                "return {{ canonicalName = 'brute', components = {{ behavior = {{ initial = 'chase', moveSpeed = 3, activities = {{ chase = {{ animation = 'walk', motion = 'chaseTarget' }}, swing = {{ animation = 'attack', action = {{ attack = {{ kind = 'attack', name = 'smash', cooldownMs = 800, strike = {{ kind = 'strike', name = 'slash', arc = 90, reach = 3, damage = 10, {lua} }}, {lua_attack} }} }} }} }}, transitions = {{ chase = {{ {{ to = 'swing', when = {{ op = 'const', value = false }} }} }}, swing = {{ {{ to = 'chase' }} }} }} }} }} }}"
            ),
            entity_descriptor_from_lua,
        ),
    ]
}

/// A blade with a second mode holding `mode` fields.
fn mode_pair(js: &str, lua: &str) -> [Result<EntityTypeDescriptor, DescriptorError>; 2] {
    let (js_step, lua_step) = (
        "{ kind: 'strike', name: 'slash', arc: 90 }",
        "{ kind = 'strike', name = 'slash', arc = 90 }",
    );
    [
        eval_js(
            &format!(
                "({{ canonicalName: 'blade', components: {{ weapon: {{ resolution: 'melee', damage: 30, range: 2.5, primary: {{ trigger: 'press', recoveryMs: 0, steps: [{js_step}] }}, modes: [{{ kind: 'attackMode', name: 'low', {js} }}] }} }} }})"
            ),
            entity_descriptor_from_js,
        ),
        eval_lua(
            &format!(
                "return {{ canonicalName = 'blade', components = {{ weapon = {{ resolution = 'melee', damage = 30, range = 2.5, primary = {{ trigger = 'press', recoveryMs = 0, steps = {{ {lua_step} }} }}, modes = {{ {{ kind = 'attackMode', name = 'low', {lua} }} }} }} }} }}"
            ),
            entity_descriptor_from_lua,
        ),
    ]
}

/// TypeScript, Luau, the field to blame, and why.
const UNREADABLE: [[&str; 4]; 23] = [
    ["arc: NaN", "arc = 0/0", "arc", "must be finite"],
    [
        "arc: () => 1",
        "arc = function() end",
        "arc",
        "must be a number",
    ],
    [
        "reach: Infinity",
        "reach = math.huge",
        "reach",
        "must be finite",
    ],
    [
        "reach: () => 1",
        "reach = function() end",
        "reach",
        "must be a number",
    ],
    [
        "damage: () => 1",
        "damage = function() end",
        "damage",
        "must be a number",
    ],
    [
        "damageType: () => 1",
        "damageType = function() end",
        "damageType",
        "must be a damage type handle",
    ],
    ["swingMs: NaN", "swingMs = 0/0", "swingMs", "must be finite"],
    [
        "swingMs: () => 1",
        "swingMs = function() end",
        "swingMs",
        "must be a number",
    ],
    [
        "window: () => 1",
        "window = function() end",
        "window",
        "must be an object",
    ],
    [
        "window: { startMs: () => 1, endMs: 1 }",
        "window = { startMs = function() end, endMs = 1 }",
        "window.startMs",
        "must be a number",
    ],
    [
        "window: { startMs: 0, endMs: Infinity }",
        "window = { startMs = 0, endMs = math.huge }",
        "window.endMs",
        "must be finite",
    ],
    [
        "chain: () => 1",
        "chain = function() end",
        "chain",
        "must be an object",
    ],
    [
        "chain: { startMs: 0, endMs: () => 1 }",
        "chain = { startMs = 0, endMs = function() end }",
        "chain.endMs",
        "must be a number",
    ],
    [
        "scale: () => 1",
        "scale = function() end",
        "scale",
        "must be an object",
    ],
    [
        "scale: { damage: () => 1 }",
        "scale = { damage = function() end }",
        "scale.damage",
        "must be a number or a runtime expression",
    ],
    [
        "knockback: () => 1",
        "knockback = function() end",
        "knockback",
        "must be an object",
    ],
    [
        "knockback: { speed: NaN }",
        "knockback = { speed = 0/0 }",
        "knockback.speed",
        "must be finite",
    ],
    [
        "knockback: { speed: 1, direction: () => 1 }",
        "knockback = { speed = 1, direction = function() end }",
        "knockback.direction",
        "must be an object",
    ],
    [
        "knockback: { speed: 1, direction: { up: () => 1 } }",
        "knockback = { speed = 1, direction = { up = function() end } }",
        "knockback.direction.up",
        "must be a number",
    ],
    [
        "view: () => 1",
        "view = function() end",
        "view",
        "must be an object",
    ],
    [
        "view: { clip: () => 1 }",
        "view = { clip = function() end }",
        "view.clip",
        "must be a string",
    ],
    [
        "body: () => 1",
        "body = function() end",
        "body",
        "must be an object",
    ],
    [
        "body: { state: () => 1 }",
        "body = { state = function() end }",
        "body.state",
        "must be a string",
    ],
];

fn assert_twins(
    [js, lua]: [Result<EntityTypeDescriptor, DescriptorError>; 2],
    label: &str,
    parts: &[&str],
) {
    let from_js = js.expect_err(label).to_string();
    let from_lua = lua.expect_err(label).to_string();
    assert_eq!(from_js, from_lua, "{label}");
    for part in parts {
        assert!(from_js.contains(part), "{label}: lacks `{part}`: {from_js}");
    }
}

#[test]
fn strike_parsers_refuse_what_the_json_bridge_would_drop() {
    for [js, lua, field, reason] in UNREADABLE {
        let path = format!("descriptor `blade`: `components.weapon.primary.steps[0].{field}`");
        assert_twins(strike_pair(js, lua), js, &[&path, reason]);
    }
}

// Regression: Luau dropped a function in an attack's strike, and TypeScript read
// one in place of a nested block as that block left empty.
#[test]
fn an_attacks_strike_refuses_what_a_weapons_does() {
    for [js, lua, field, reason] in UNREADABLE {
        let path = format!("`components.behavior.activities.swing.action.attack.strike.{field}`");
        let parts = ["attack `smash`, strike `slash`", &path, reason];
        let parsed = attack_pair([js, lua], ["", ""]);
        if reason != "must be finite" {
            assert_twins(parsed, js, &parts);
            continue;
        }
        // The JS bridge refuses the number first, naming the same field.
        let at = format!("activities.swing.action.attack.strike.{field}`");
        for parsed in parsed {
            let error = parsed.expect_err(js).to_string();
            for part in [at.as_str(), reason] {
                assert!(error.contains(part), "{js}: lacks `{part}`: {error}");
            }
        }
    }
}

// Regression: TypeScript read a function among an attack's own fields as an
// empty block.
#[test]
fn a_function_on_an_attack_is_refused_in_both_runtimes() {
    for (js, lua, field) in [
        ("recover: () => 1", "recover = function() end", "recover"),
        ("release: () => 1", "release = function() end", "release"),
        (
            "release: { at: () => 1 }",
            "release = { at = function() end }",
            "release.at",
        ),
        ("draws: () => 1", "draws = function() end", "draws"),
    ] {
        let at = format!("`components.behavior.activities.swing.action.attack.{field}`");
        for parsed in attack_pair(["", ""], [js, lua]) {
            let error = parsed.expect_err(js).to_string();
            for part in [at.as_str(), "got function"] {
                assert!(error.contains(part), "{js}: lacks `{part}`: {error}");
            }
        }
    }
}

// A handle a row holds, past an array, is judged as one an action holds.
#[test]
fn a_function_on_an_attack_or_stance_in_a_row_is_refused_in_typescript() {
    let brute = |stance: &str, attack: &str, strike: &str| {
        let source = format!(
            "(() => {{ const low = {{ kind: 'stance', name: 'low', animation: 'low', {stance} }}; \
             const smash = {{ kind: 'attack', name: 'smash', cooldownMs: 800, beginningStance: low, strike: {{ kind: 'strike', name: 'slash', arc: 90, reach: 3, damage: 10, {strike} }}, release: {{ animation: 'smash', {attack} }} }}; \
             return {{ canonicalName: 'brute', components: {{ behavior: {{ initial: 'chase', moveSpeed: 3, activities: {{ chase: {{ animation: 'walk', motion: 'chaseTarget' }} }}, transitions: {{ chase: [{{ to: low }}], low: [{{ to: smash }}, {{ to: 'chase' }}] }} }} }} }}; }})()"
        );
        eval_js(&source, entity_descriptor_from_js)
    };
    brute("", "", "").expect("the brute itself loads");
    for (parsed, field) in [
        (brute("sound: () => 1", "", ""), "chase[0].to.sound"),
        (brute("breakOn: () => 1", "", ""), "chase[0].to.breakOn"),
        (brute("", "at: () => 1", ""), "low[0].to.release.at"),
        (brute("", "", "scale: () => 1"), "low[0].to.strike.scale"),
    ] {
        let error = parsed.expect_err(field).to_string();
        let at = format!("`components.behavior.transitions.{field}` must be");
        assert!(error.contains(&at), "{field}: {error}");
    }
}

// Regression: Luau dropped a function among a mode's own fields, so the mode
// loaded without that override.
#[test]
fn a_function_on_an_attack_mode_is_refused_in_both_runtimes() {
    for field in ["label", "rangeScale", "damageType", "projectile", "splash"] {
        let [js, lua] = mode_pair(
            &format!("{field}: () => 1"),
            &format!("{field} = function() end"),
        );
        // TypeScript keeps a damage type as authored, for the mod commit to refuse.
        if field != "damageType" {
            js.expect_err(field);
        }
        let error = lua.expect_err(field).to_string();
        let at = format!("`components.weapon.modes[0].{field}` must be");
        assert!(error.contains(&at), "{field}: {error}");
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

// Regression: a null inside a weapon strike's block failed load without a path.
#[test]
fn a_null_inside_a_strikes_block_reads_as_omitted() {
    let nulls = "damageType: null, view: { clip: 'Slash', crossfadeMs: null }, scale: { damage: null, range: 2 }, knockback: { speed: 4, direction: { up: null, forward: 1 } }";
    let omitted = "view: { clip: 'Slash' }, scale: { range: 2 }, knockback: { speed: 4, direction: { forward: 1 } }";
    let [with_nulls, _] = strike_pair(nulls, "");
    let [without, _] = strike_pair(omitted, "");
    assert_eq!(with_nulls.unwrap(), without.unwrap());

    let [with_nulls, _] = attack_pair([nulls, ""], ["", ""]);
    let [without, _] = attack_pair([omitted, ""], ["", ""]);
    assert_eq!(with_nulls.unwrap(), without.unwrap());

    let lane = |strike: &str| {
        format!(
            "secondary: {{ trigger: 'press', recoveryMs: 0, steps: [{{ kind: 'strike', name: 'low', arc: 90, {strike} }}] }}"
        )
    };
    let [with_nulls, _] = mode_pair(&lane(nulls), "");
    let [without, _] = mode_pair(&lane(omitted), "");
    assert_eq!(with_nulls.unwrap(), without.unwrap());
}

// Regression: the null left one copy of the mode before the copies were compared, so
// one handle named in two places failed load as two different modes.
#[test]
fn a_mode_named_twice_may_leave_a_strike_field_null() {
    let blade = |strike: &str, names: &str| {
        let source = format!(
            "(() => {{ const low = {{ kind: 'attackMode', name: 'low', primary: {{ trigger: 'press', recoveryMs: 0, steps: [{{ kind: 'strike', name: 'low', arc: 90, {strike} }}] }} }}; \
             return {{ canonicalName: 'blade', components: {{ weapon: {{ resolution: 'melee', damage: 30, range: 2.5, primary: {{ trigger: 'press', recoveryMs: 0, steps: [{{ kind: 'strike', name: 'slash', arc: 90 }}] }}, modes: [{{ kind: 'attackMode', name: 'high' }}, low], {names} }} }} }}; }})()"
        );
        eval_js(&source, entity_descriptor_from_js)
    };
    for names in [
        "defaultMode: low",
        "secondary: { kind: 'attackModeRoute', route: 'select', mode: low }",
    ] {
        let with_null = blade(
            "damage: null, knockback: { speed: 4, direction: null }",
            names,
        );
        let without = blade("knockback: { speed: 4 }", names);
        assert_eq!(with_null.unwrap(), without.unwrap(), "{names}");
    }
}
