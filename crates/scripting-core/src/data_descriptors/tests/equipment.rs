// Equipment and wield actions through both descriptor readers. Raw handles
// exercise the shared converters directly; `equipment_sdk.rs` covers the SDK.
// See: context/lib/scripting.md §2 (Equipment set and gear declarations)
use super::super::*;
use super::common::*;
use postretro_test_log_capture::LogCapture;

const RIFLE: &str = r#"{canonicalName: "rifle", components: {weapon: {}}}"#;
const PISTOL: &str = r#"{canonicalName: "pistol", components: {weapon: {}}}"#;
const GEAR: &str = r#"{kind: "gear", name: "visor"}"#;
const LAYER: &str = r#"{kind: "defenseLayer", name: "armor"}"#;

fn luau(source: &str) -> String {
    source
        .replace(": ", " = ")
        .replace('[', "{")
        .replace(']', "}")
}

fn source(equipment: &str) -> String {
    format!(
        r#"{{ canonicalName: "grunt", components: {{
        health: {{ max: 100, layers: [{{ layer: {LAYER}, capacity: 0 }}] }},
        behavior: {{ initial: "idle", moveSpeed: 3,
            activities: {{ idle: {{ animation: "idle", motion: "hold" }} }},
            transitions: {{}} }},
        equipment: {equipment}
    }} }}"#
    )
}

fn parse_js(source: &str) -> Result<EntityTypeDescriptor, DescriptorError> {
    eval_js(&format!("({source})"), |ctx, value| {
        entity_descriptor_from_js(ctx, value)
    })
}

fn parse_lua(source: &str) -> Result<EntityTypeDescriptor, DescriptorError> {
    eval_lua(&format!("return {source}"), entity_descriptor_from_lua)
}

fn both(equipment: &str) -> (EntityTypeDescriptor, EntityTypeDescriptor) {
    let source = source(equipment);
    (
        parse_js(&source).unwrap(),
        parse_lua(&luau(&source)).unwrap(),
    )
}

fn same_error(equipment: &str, needle: &str) {
    let source = source(equipment);
    let js = parse_js(&source).unwrap_err().to_string();
    let lua = parse_lua(&luau(&source)).unwrap_err().to_string();
    assert_eq!(js, lua, "equipment: {equipment}");
    assert!(js.contains("grunt") && js.contains(needle), "{js}");
}

#[test]
fn npc_equipment_readers_lower_equal_identity_order_weights_and_capacities() {
    let capture = LogCapture::start();
    let (js, lua) = both(&format!(
        r#"[
        {{ set: {{ kind: "equipment", name: "kit", weapons: [{RIFLE}, {PISTOL}],
            wield: {PISTOL}, gear: [{GEAR}], layers: [{{layer: {LAYER}, capacity: 1000000000000}}] }}, weight: 3 }},
        {{ set: {{ kind: "equipment", name: "empty", weapons: [], gear: [], layers: [] }} }},
        {{ set: {{ kind: "equipment", name: "keyed" }}, weight: 0 }}
    ]"#
    ));
    assert_eq!(js.equipment, lua.equipment);
    let entries = js.equipment.unwrap();
    assert_eq!(entries[0].set.weapons, ["rifle", "pistol"]);
    assert_eq!(entries[0].set.wield.as_deref(), Some("pistol"));
    assert_eq!(entries[0].set.gear, ["visor"]);
    // Above the base layer's literal ceiling: an override has none.
    assert_close(entries[0].set.layers[0].capacity, 1e12);
    for (entry, weight) in entries.iter().zip([3.0, 1.0, 0.0]) {
        assert_close(entry.weight, weight);
    }
    assert!(entries[1].set.weapons.is_empty());
    assert!(
        !capture
            .records()
            .iter()
            .any(|record| record.level == log::Level::Warn)
    );
}

#[test]
fn npc_equipment_readers_reject_closed_entry_set_gear_and_layer_keys() {
    for equipment in [
        r#"[{set: {kind: "equipment", name: "kit"}, typo: true}]"#.to_string(),
        r#"[{set: {kind: "equipment", name: "kit", typo: true}}]"#.to_string(),
        r#"[{set: {kind: "equipment", name: "kit", gear: [{kind: "gear", name: "visor", typo: true}]}}]"#.to_string(),
        format!(r#"[{{set: {{kind: "equipment", name: "kit", layers: [{{layer: {LAYER}, capacity: 1, typo: true}}]}}}}]"#),
    ] {
        same_error(&equipment, "typo");
    }
}

#[test]
fn npc_equipment_readers_known_undefined_fields_keep_optional_defaults() {
    let js = parse_js(&source(r#"[{set: {kind: "equipment", name: "kit", weapons: undefined, wield: undefined, gear: undefined, layers: undefined}, weight: undefined}]"#)).unwrap();
    let lua = parse_lua(&luau(&source(
        r#"[{set: {kind: "equipment", name: "kit"}}]"#,
    )))
    .unwrap();
    assert_eq!(js.equipment, lua.equipment);
    assert_close(js.equipment.unwrap()[0].weight, 1.0);
    for equipment in [
        r#"[{set: undefined}]"#,
        r#"[{set: {kind: undefined, name: "kit"}}]"#,
        r#"[{set: {kind: "equipment", name: undefined}}]"#,
        r#"[{set: {kind: "equipment", name: "kit", layers: [{layer: undefined, capacity: 1}]}}]"#,
        r#"[{set: {kind: "equipment", name: "kit", layers: [{layer: {kind: "defenseLayer", name: "armor"}, capacity: undefined}]}}]"#,
    ] {
        assert!(parse_js(&source(equipment)).is_err(), "{equipment}");
    }
}

#[test]
fn npc_equipment_readers_reject_strings_wrong_kinds_and_unlisted_wield() {
    for (equipment, needle) in [
        (r#"[{set: "kit"}]"#.to_string(), "defineEquipment"),
        (
            r#"[{set: {kind: "gear", name: "kit"}}]"#.to_string(),
            "defineEquipment",
        ),
        (
            r#"[{set: {kind: "equipment", name: "kit", weapons: ["rifle"]}}]"#.to_string(),
            "defineEntity",
        ),
        (
            format!(r#"[{{set: {{kind: "equipment", name: "kit", weapons: [{GEAR}]}}}}]"#),
            "defineEntity",
        ),
        (
            r#"[{set: {kind: "equipment", name: "kit", gear: ["visor"]}}]"#.to_string(),
            "defineGear",
        ),
        (
            format!(
                r#"[{{set: {{kind: "equipment", name: "kit", weapons: [{RIFLE}], wield: {PISTOL}}}}}]"#
            ),
            "unlisted",
        ),
        (
            r#"[{set: {kind: "equipment", name: "kit", layers: [{layer: "armor", capacity: 1}]}}]"#
                .to_string(),
            "layer",
        ),
        (
            r#"[{kind: "equipment", name: "kit"}]"#.to_string(),
            "set `kit` is a bare defineEquipment handle; wrap it as `{ set: handle, weight? }`",
        ),
    ] {
        same_error(&equipment, needle);
    }
}

#[test]
fn npc_equipment_readers_reject_non_numeric_override_capacity_naming_set_and_layer() {
    for capacity in [
        r#", capacity: "40""#,
        r#", capacity: { op: "input", name: "armorCapacity" }"#,
        "",
    ] {
        let equipment = format!(
            r#"[{{set: {{kind: "equipment", name: "kit", layers: [{{layer: {LAYER}{capacity}}}]}}}}]"#
        );
        same_error(
            &equipment,
            "archetype `grunt` equipment[0] set `kit` layer `armor`: capacity must be a finite literal >= 0",
        );
    }
}

#[test]
fn npc_equipment_readers_report_the_first_sorted_bad_key_in_both_runtimes() {
    let source = source(
        r#"[{set: {kind: "equipment", name: "kit", wield: WIELD, typo: TYPO}}]"#,
    );
    let js_source = source.replace("WIELD", "NaN").replace("TYPO", "() => 1");
    let lua_source = luau(&source)
        .replace("WIELD", "0/0")
        .replace("TYPO", "function() return 1 end");
    let js = parse_js(&js_source).unwrap_err().to_string();
    let lua = parse_lua(&lua_source).unwrap_err().to_string();
    assert_eq!(js, lua);
    assert!(
        js.contains("set `kit`.set.typo: must contain only finite JSON data"),
        "{js}"
    );
}

#[test]
fn npc_equipment_readers_reject_duplicates_empty_weights_and_invalid_capacities() {
    let entry = r#"{set: {kind: "equipment", name: "kit"}}"#;
    same_error("[]", "must not be empty");
    same_error(&format!("[{entry}, {entry}]"), "listed twice");
    same_error(
        r#"[{set: {kind: "equipment", name: "kit"}, weight: 0}]"#,
        "all be zero",
    );
    same_error(
        r#"[{set: {kind: "equipment", name: "kit"}, weight: -1}]"#,
        "weight",
    );
    same_error(
        &format!(r#"[{{set: {{kind: "equipment", name: "kit", weapons: [{RIFLE}, {RIFLE}]}}}}]"#),
        "listed twice",
    );
    same_error(
        &format!(r#"[{{set: {{kind: "equipment", name: "kit", gear: [{GEAR}, {GEAR}]}}}}]"#),
        "listed twice",
    );
    for (layers, needle) in [
        (
            format!(r#"[{{layer: {LAYER}, capacity: 1}}, {{layer: {LAYER}, capacity: 2}}]"#),
            "overridden twice",
        ),
        (format!(r#"[{{layer: {LAYER}, capacity: -1}}]"#), "capacity"),
        (
            r#"[{layer: {kind: "defenseLayer", name: "missing"}, capacity: 1}]"#.into(),
            "does not declare",
        ),
    ] {
        same_error(
            &format!(r#"[{{set: {{kind: "equipment", name: "kit", layers: {layers}}}}}]"#),
            needle,
        );
    }
}

#[test]
fn npc_equipment_readers_reject_expression_base_capacity() {
    let source = source(&format!(r#"[{{set: {{kind: "equipment", name: "kit", layers: [{{layer: {LAYER}, capacity: 2}}]}}}}]"#))
        .replace("capacity: 0", r#"capacity: { op: "input", name: "armorCapacity" }"#);
    let js = parse_js(&source).unwrap_err().to_string();
    let lua = parse_lua(&luau(&source)).unwrap_err().to_string();
    assert_eq!(js, lua);
    assert!(
        js.contains("kit") && js.contains("armor") && js.contains("expression"),
        "{js}"
    );
}

#[test]
fn npc_equipment_readers_preserve_unsupported_values_before_optional_defaults() {
    for (js_value, lua_value) in [
        ("() => 1", "function() return 1 end"),
        ("NaN", "0/0"),
        ("Infinity", "math.huge"),
    ] {
        for field in ["weight", "wield", "typo"] {
            let equipment = if field == "weight" {
                r#"[{set: {kind: "equipment", name: "kit"}, weight: VALUE}]"#.to_string()
            } else {
                format!(r#"[{{set: {{kind: "equipment", name: "kit", {field}: VALUE}}}}]"#)
            };
            let source = source(&equipment);
            let js = parse_js(&source.replace("VALUE", js_value))
                .unwrap_err()
                .to_string();
            let lua = parse_lua(&luau(&source).replace("VALUE", lua_value))
                .unwrap_err()
                .to_string();
            assert_eq!(js, lua);
            assert!(
                js.contains("kit") && js.contains(field) && js.contains("finite JSON data"),
                "{js}"
            );
        }
        let source = source(&format!(
            r#"[{{set: {{kind: "equipment", name: "kit", layers: [{{layer: {LAYER}, capacity: VALUE}}]}}}}]"#
        ));
        let js = parse_js(&source.replace("VALUE", js_value))
            .unwrap_err()
            .to_string();
        let lua = parse_lua(&luau(&source).replace("VALUE", lua_value))
            .unwrap_err()
            .to_string();
        assert_eq!(js, lua);
        for identity in ["grunt", "kit", "armor", "capacity"] {
            assert!(js.contains(identity), "{js}");
        }
    }
    for unsupported in ["coroutine.create(function() end)", "newproxy(true)"] {
        let source = luau(&source(
            r#"[{set: {kind: "equipment", name: "kit", wield: VALUE}}]"#,
        ))
        .replace("VALUE", unsupported);
        let error = parse_lua(&source).unwrap_err().to_string();
        assert!(
            error.contains("wield") && error.contains("finite JSON data"),
            "{error}"
        );
    }
}

#[test]
fn npc_equipment_readers_keep_unknown_undefined_non_enumerable_and_container_keys() {
    let unknown = source(r#"[{set: {kind: "equipment", name: "kit", typo: undefined}}]"#);
    assert!(parse_js(&unknown).unwrap_err().to_string().contains("typo"));
    let equipment =
        r#"[Object.defineProperty({kind: "equipment", name: "kit"}, "typo", {value: undefined})]"#;
    let hidden = source(&format!("[{{set: {equipment}[0]}}]"));
    assert!(parse_js(&hidden).unwrap_err().to_string().contains("typo"));
    let error = parse_lua(&luau(&source("BADKEY")).replace("BADKEY", "{[false] = 1}"))
        .unwrap_err()
        .to_string();
    assert!(error.contains("contiguous array indices"), "{error}");
    let error = parse_js(&source("Object.assign([], {typo: 1})"))
        .unwrap_err()
        .to_string();
    assert!(error.contains("contiguous array indices"), "{error}");
}

#[test]
fn npc_equipment_readers_bound_cycles_and_reject_keys_the_json_bridge_would_erase() {
    let js = parse_js(&source("(() => { const a = {}; a.self = a; return a; })()"))
        .unwrap_err()
        .to_string();
    let lua = parse_lua(&luau(&source("VALUE")).replace(
        "VALUE",
        "(function() local a = {} a.self = a return a end)()",
    ))
    .unwrap_err()
    .to_string();
    assert_eq!(js, lua);
    assert!(js.contains("maximum equipment conversion depth"), "{js}");
    let js = parse_js(&source("({[Symbol('hidden')]: 1})"))
        .unwrap_err()
        .to_string();
    let lua = parse_lua(&luau(&source("VALUE")).replace("VALUE", "{[{}] = 1}"))
        .unwrap_err()
        .to_string();
    assert_eq!(js, lua);
    assert!(js.contains("contiguous array indices"), "{js}");
    let lua = parse_lua(&luau(&source("VALUE")).replace("VALUE", "{[2] = {}}"))
        .unwrap_err()
        .to_string();
    assert!(lua.contains("contiguous array indices"), "{lua}");
}

#[test]
fn npc_equipment_readers_warn_drop_once_without_behavior_including_invalid_blocks() {
    for equipment in [r#"[{set: "invalid"}]"#, "42", "[]"] {
        let source =
            format!(r#"{{ canonicalName: "prop", components: {{ equipment: {equipment} }} }}"#);
        let capture = LogCapture::start();
        assert!(parse_js(&source).unwrap().equipment.is_none());
        assert!(parse_lua(&luau(&source)).unwrap().equipment.is_none());
        let warnings: Vec<_> = capture
            .records()
            .into_iter()
            .filter(|record| record.level == log::Level::Warn)
            .collect();
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert_eq!(warnings[0].message, warnings[1].message);
        assert!(
            warnings[0].message.contains("prop")
                && warnings[0].message.contains("without behavior")
        );
    }
    let capture = LogCapture::start();
    assert!(parse_js("{components: {}}").unwrap().equipment.is_none());
    assert!(parse_lua("{components = {}}").unwrap().equipment.is_none());
    assert!(
        !capture
            .records()
            .iter()
            .any(|record| record.level == log::Level::Warn)
    );
}

#[test]
fn npc_equipment_wield_readers_lower_equal_actions_events_and_guard_prefixes() {
    let base = source(&format!(
        r#"[{{set: {{kind: "equipment", name: "kit", weapons: [{RIFLE}]}}}}]"#
    ));
    for (action, lowered) in [
        (
            format!("{{wield: {RIFLE}}}"),
            postretro_foundation::ActionVerb::wield("rifle"),
        ),
        (
            format!(r#"{{wield: {RIFLE}, at: "drawn"}}"#),
            postretro_foundation::ActionVerb::wield_at("rifle", "drawn"),
        ),
    ] {
        let source = base.replace(
            r#"motion: "hold""#,
            &format!(r#"motion: "hold", action: {action}"#),
        );
        let js = parse_js(&source).unwrap();
        let lua = parse_lua(&luau(&source)).unwrap();
        assert_eq!(js.behavior, lua.behavior);
        let activity = &js.behavior.unwrap().envelope.activities["idle"];
        assert_eq!(activity.action, Some(lowered));
        assert_eq!(activity.attack_turn, None);
    }
    for prefix in ["@carries.rifle", "@wields.rifle"] {
        let source = base
            .replace("activities: { idle:", r#"activities: { other: { animation: "idle", motion: "hold" }, idle:"#)
            .replace("transitions: {}", &format!(r#"transitions: {{idle: [{{to: "other", when: {{op: "input", name: "{prefix}"}}}}]}}"#));
        let js = parse_js(&source).unwrap();
        let lua = parse_lua(&luau(&source)).unwrap();
        assert_eq!(js.behavior, lua.behavior);
    }
}

#[test]
fn npc_equipment_wield_readers_reject_a_string_weapon_without_define_entity() {
    let base = source(&format!(
        r#"[{{set: {{kind: "equipment", name: "kit", weapons: [{RIFLE}]}}}}]"#
    ));
    // A bare `defineMod` entity reaches the readers with no SDK check.
    let source = base.replace(
        r#"motion: "hold""#,
        r#"motion: "hold", action: {wield: "rifle"}"#,
    );
    let js = parse_js(&source).unwrap_err().to_string();
    let lua = parse_lua(&luau(&source)).unwrap_err().to_string();
    assert_eq!(js, lua);
    assert!(
        js.contains(
            "`components.behavior.activities.idle.action.wield`: `\"rifle\"` is a bare string; pass the weapon's `defineEntity` value"
        ),
        "{js}"
    );
}

#[test]
fn npc_equipment_wield_readers_reject_closed_shapes_selectors_and_bad_events() {
    let base = source(&format!(
        r#"[{{set: {{kind: "equipment", name: "kit", weapons: [{RIFLE}]}}}}]"#
    ));
    for action in [
        format!(r#"{{wield: {RIFLE}, at: "bad.event"}}"#),
        format!("{{wield: {RIFLE}, typo: true}}"),
        format!("{{wield: {RIFLE}, atDefault: false}}"),
        format!("{{wield: {GEAR}}}"),
    ] {
        let source = base.replace(
            r#"motion: "hold""#,
            &format!(r#"motion: "hold", action: {action}"#),
        );
        let js = parse_js(&source).unwrap_err().to_string();
        let lua = parse_lua(&luau(&source)).unwrap_err().to_string();
        assert_eq!(js, lua);
    }
    for layer in ["offense", "presentation", "custom"] {
        let source = base.replace(
            r#"animation: "idle", motion: "hold""#,
            &format!(r#"layers: {{{layer}: [{{action: {{wield: {RIFLE}}}}}]}}"#),
        );
        let js = parse_js(&source).unwrap_err().to_string();
        let lua = parse_lua(&luau(&source)).unwrap_err().to_string();
        assert_eq!(js, lua);
        assert!(js.contains("selector row"), "{js}");
    }
    let source = base.replace(
        r#"motion: "hold""#,
        &format!(r#"motion: "moveToAnchor", action: {{wield: {RIFLE}}}"#),
    );
    assert_eq!(
        parse_js(&source).unwrap_err().to_string(),
        parse_lua(&luau(&source)).unwrap_err().to_string()
    );
    for (js_value, lua_value) in [("() => 1", "function() return 1 end"), ("NaN", "0/0")] {
        let source = base.replace(
            r#"motion: "hold""#,
            &format!(r#"motion: "hold", action: {{wield: {RIFLE}, at: VALUE}}"#),
        );
        let js = parse_js(&source.replace("VALUE", js_value))
            .unwrap_err()
            .to_string();
        let lua = parse_lua(&luau(&source).replace("VALUE", lua_value))
            .unwrap_err()
            .to_string();
        assert!(
            js.contains("at") && lua.contains("at"),
            "JS {js}, Lua {lua}"
        );
    }
}
