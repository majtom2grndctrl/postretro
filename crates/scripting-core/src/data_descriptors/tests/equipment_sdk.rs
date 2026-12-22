// Equipment SDK constructors through the real preludes and descriptor readers.
// Raw hostile fields must survive authoring sugar to the closed native schema.
// See: context/lib/scripting.md §2 (Equipment set and gear declarations)
use super::super::*;
use super::common::assert_close;
use serde_json::{Value, json};

const JS_PREFIX: &str = r#"
const rifle = defineEntity({ canonicalName: "rifle", components: { weapon: {
  damage: 1, range: 20, resolution: "projectile", primary: { trigger: "press", recoveryMs: 100, steps: [{ kind: "shot" }] },
  projectile: { speed: 20, radius: 0.1, lifetimeMs: 1000, visual: { body: { kind: "sprite", sprite: "bolt.png" } } }
} } });
const armor = defineDefenseLayer("armor");
const visor = defineGear("visor");
"#;

fn lua_spelling(source: &str) -> String {
    source
        .replace("const ", "local ")
        .replace(": ", " = ")
        .replace('[', "{")
        .replace(']', "}")
}

fn sdk_js<R>(
    body: &str,
    convert: impl for<'js> FnOnce(&Ctx<'js>, JsValue<'js>) -> Result<R, String>,
) -> Result<R, String> {
    let runtime = rquickjs::Runtime::new().unwrap();
    let context = rquickjs::Context::full(&runtime).unwrap();
    context.with(|ctx| {
        crate::quickjs::evaluate_prelude(&ctx).unwrap();
        let source = format!("(() => {{ {JS_PREFIX} {body} }})()");
        let value = ctx.eval::<JsValue, _>(source.as_str()).map_err(|error| {
            if error.is_exception() {
                let exception = ctx.catch();
                exception
                    .as_object()
                    .and_then(|object| object.get::<_, String>("message").ok())
                    .unwrap_or_else(|| error.to_string())
            } else {
                error.to_string()
            }
        })?;
        convert(&ctx, value)
    })
}
fn sdk_lua<R>(
    body: &str,
    convert: impl FnOnce(LuaValue) -> Result<R, String>,
) -> Result<R, String> {
    let lua = mlua::Lua::new();
    crate::luau_prelude::evaluate_prelude(&lua, None).unwrap();
    let value = lua
        .load(format!("{}\n{body}", lua_spelling(JS_PREFIX)))
        .eval()
        .map_err(|error| error.to_string())?;
    convert(value)
}
fn js_entity(body: &str) -> Result<EntityTypeDescriptor, String> {
    sdk_js(body, |ctx, value| {
        entity_descriptor_from_js(ctx, value).map_err(|error| error.to_string())
    })
}
fn lua_entity(body: &str) -> Result<EntityTypeDescriptor, String> {
    sdk_lua(body, |value| {
        entity_descriptor_from_lua(value).map_err(|error| error.to_string())
    })
}
fn js_json(body: &str) -> Result<Value, String> {
    sdk_js(body, |ctx, value| {
        conv::js_to_json(ctx, value).map_err(|error| error.to_string())
    })
}
fn lua_json(body: &str) -> Result<Value, String> {
    sdk_lua(body, |value| {
        conv::lua_to_json(value).map_err(|error| error.to_string())
    })
}

fn actor(extra: &str) -> String {
    format!(
        r#"return defineEntity({{ canonicalName: "grunt", components: {{
      health: {{ max: 100, layers: [{{ layer: armor, capacity: 0 }}] }},
      behavior: {{ initial: "idle", moveSpeed: 3, activities: {{ idle: {{ animation: "idle", motion: "hold" }} }}, transitions: {{}} }},
      {extra}
    }} }});"#
    )
}

#[test]
fn npc_equipment_sdk_twins_lower_named_bundles_gear_mounts_events_weights_and_layers() {
    let source = format!(
        r#"
      const kit = defineEquipment("kit", {{ weapons: [rifle], wield: rifle, gear: [visor], layers: [{{ layer: armor, capacity: 40 }}] }});
      const entity = defineEntity({{ canonicalName: "grunt", components: {{
        health: {{ max: 100, layers: [{{ layer: armor, capacity: 0 }}] }},
        equipment: [{{ set: kit, weight: 3 }}, {{ set: defineEquipment("disarmed"), weight: 0 }}],
        mesh: {{ model: "guard.gltf", mounts: [{{ item: rifle, attachments: {{ hand: "gun.gltf" }}, holstered: {{ back: "sling.gltf" }} }}, {{ item: visor, attachments: {{ head: "visor.gltf" }} }}] }},
        behavior: {{ initial: "idle", moveSpeed: 3, activities: {{
          idle: {{ animation: "idle", motion: "hold" }}, draw: {{ animation: "draw", action: {{ wield: rifle, at: "drawn" }} }}
        }}, transitions: {{ idle: [{{ to: "draw", when: carries(rifle) }}] }} }}
      }} }});
      return entity;
    "#
    );
    let js = js_entity(&source).unwrap();
    let lua = lua_entity(&lua_spelling(&source)).unwrap();
    assert_eq!(js, lua);
    let entries = js.equipment.unwrap();
    assert_eq!(entries[0].set.name, "kit");
    assert_eq!(entries[0].set.weapons, ["rifle"]);
    assert_eq!(entries[0].set.wield.as_deref(), Some("rifle"));
    assert_eq!(entries[0].set.gear, ["visor"]);
    assert_close(entries[0].set.layers[0].capacity, 40.0);
    for (entry, weight) in entries.iter().zip([3.0, 0.0]) {
        assert_close(entry.weight, weight);
    }
    let mesh = js.mesh.unwrap();
    assert_eq!(
        mesh.mount("rifle").unwrap().holstered.as_ref().unwrap()["back"],
        "sling.gltf"
    );
    assert_eq!(
        mesh.mount("visor").unwrap().attachments.as_ref().unwrap()["head"],
        "visor.gltf"
    );
    assert_eq!(
        js.behavior.unwrap().envelope.activities["draw"].action,
        Some(postretro_foundation::ActionVerb::wield_at("rifle", "drawn"))
    );
}

#[test]
fn npc_equipment_sdk_group_and_guard_builders_emit_equal_closed_identity_payloads() {
    let js = js_json(r#"const kit = defineEquipment("kit", {weapons: [rifle]});
      return {equip: npcs({tag: "squad"}).equip(kit), wield: npcs().wield(rifle), carries: carries(rifle), wields: wields(rifle)};"#).unwrap();
    let lua = lua_json(r#"local kit = defineEquipment("kit", {weapons = {rifle}})
      return {equip = npcs({tag = "squad"}):equip(kit), wield = npcs():wield(rifle), carries = carries(rifle), wields = wields(rifle)}"#).unwrap();
    assert_eq!(js, lua);
    assert_eq!(
        js["equip"],
        json!({"primitive":"equipNpc","kind":"npc","tag":"squad","args":{"set":"kit"}})
    );
    assert_eq!(
        js["wield"],
        json!({"primitive":"wieldNpc","kind":"npc","args":{"weapon":"rifle"}})
    );
    assert_eq!(js["carries"]["name"], "@carries.rifle");
    assert_eq!(js["wields"]["name"], "@wields.rifle");
}

#[test]
fn npc_equipment_sdk_rejects_bare_strings_and_wrong_kinds_on_every_new_reference() {
    for value in [r#""rifle""#, "visor", r#"{kind: "attack", name: "rifle"}"#] {
        for expression in [
            format!("carries({value})"),
            format!("wields({value})"),
            format!("npcs().wield({value})"),
            format!(r#"defineEquipment("kit", {{weapons: [{value}]}})"#),
            format!(r#"defineEquipment("kit", {{wield: {value}}})"#),
        ] {
            let js = js_json(&format!("return {expression};")).unwrap_err();
            let lua = lua_json(
                &lua_spelling(&format!("return {expression};"))
                    .replace("npcs().wield", "npcs():wield"),
            )
            .unwrap_err();
            assert!(
                js.contains("defineEntity") && lua.contains("defineEntity"),
                "{expression}: JS {js}; Lua {lua}"
            );
        }
        let source = actor(&format!(
            r#"equipment: [{{set: defineEquipment("kit", {{weapons: [rifle]}})}}],"#
        ))
        .replace(
            r#"motion: "hold""#,
            &format!(r#"motion: "hold", action: {{wield: {value}}}"#),
        );
        for error in [
            js_entity(&source).unwrap_err(),
            lua_entity(&lua_spelling(&source)).unwrap_err(),
        ] {
            assert!(error.contains("defineEntity"), "{error}");
        }
    }
    for value in [r#""kit""#, "visor", "rifle"] {
        let js = js_json(&format!("return npcs().equip({value});")).unwrap_err();
        let lua = lua_json(&format!("return npcs():equip({value})")).unwrap_err();
        assert!(
            js.contains("equipment handle") && lua.contains("equipment handle"),
            "JS {js}; Lua {lua}"
        );
    }
}

#[test]
fn npc_equipment_sdk_preserves_closed_raw_option_fields_and_nonfinite_vm_values() {
    for field in ["typo", "name", "kind"] {
        let expected = format!("equipment kit: unknown key {field}");
        let body = format!(r#"return defineEquipment("kit", {{{field}: undefined}});"#);
        let js = js_json(&body).unwrap_err();
        assert!(js.contains(&expected), "{js}");
        let body = format!(r#"return defineEquipment("kit", {{{field} = function() end}})"#);
        let lua = lua_json(&body).unwrap_err();
        assert!(lua.contains(&expected), "{lua}");
    }
    for options in [
        r#"Object.defineProperty({}, "typo", {value: undefined})"#,
        r#"Object.defineProperty({}, Symbol("typo"), {value: 1})"#,
    ] {
        assert!(
            js_json(&format!(r#"return defineEquipment("kit", {options});"#))
                .unwrap_err()
                .contains("unknown key")
        );
    }
    for (layer, reason) in [
        (r#""armor""#, "pass a defenseLayer handle"),
        ("visor", "pass a defenseLayer handle"),
        (
            r#"{kind: "defenseLayer", name: "armor", typo: undefined}"#,
            "unknown key typo",
        ),
    ] {
        let expected = format!("equipment kit.layers[0].layer: {reason}");
        let body = format!(
            r#"return defineEquipment("kit", {{layers: [{{layer: {layer}, capacity: 1}}]}});"#
        );
        let js = js_json(&body).unwrap_err();
        assert!(js.contains(&expected), "{js}");
        let lua = lua_spelling(&body).replace("undefined", "function() end");
        let lua = lua_json(&lua).unwrap_err();
        assert!(lua.contains(&expected), "{lua}");
    }
    let unknown_override = actor(
        r#"equipment: [{set: defineEquipment("kit", {layers: [{layer: armor, capacity: 1, typo: VALUE}]})}],"#,
    );
    assert!(
        js_entity(&unknown_override.replace("VALUE", "undefined"))
            .unwrap_err()
            .contains("typo")
    );
    assert!(
        lua_entity(&lua_spelling(&unknown_override).replace("VALUE", "function() end"))
            .unwrap_err()
            .contains("typo")
    );
    for (js_value, lua_value) in [
        ("() => 1", "function() end"),
        ("NaN", "0/0"),
        ("Infinity", "math.huge"),
    ] {
        let source = actor(&format!(
            r#"equipment: [{{set: defineEquipment("kit", {{layers: [{{layer: armor, capacity: VALUE}}]}})}}],"#
        ));
        for error in [
            js_entity(&source.replace("VALUE", js_value)).unwrap_err(),
            lua_entity(&lua_spelling(&source).replace("VALUE", lua_value)).unwrap_err(),
        ] {
            assert!(error.contains("capacity"), "{error}");
        }
    }
    let capacity = lua_spelling(&actor(
        r#"equipment: [{set: defineEquipment("kit", {layers: [{layer: armor, capacity: VALUE}]})}],"#,
    ));
    for value in ["coroutine.create(function() end)", "newproxy(true)"] {
        let source = capacity.replace("VALUE", value);
        assert!(lua_entity(&source).unwrap_err().contains("capacity"));
    }
}

#[test]
fn npc_equipment_sdk_hand_written_set_accepts_the_real_defense_layer_handle_in_both_runtimes() {
    // TS hides the handle's `current` and `capacity` accessors as own
    // non-enumerable keys; Luau keeps them on a metatable.
    let source = actor(
        r#"equipment: [{set: {kind: "equipment", name: "kit", layers: [{layer: armor, capacity: 40}]}}],"#,
    );
    let js = js_entity(&source).unwrap();
    let lua = lua_entity(&lua_spelling(&source)).unwrap();
    assert_eq!(js.equipment, lua.equipment);
    let entries = js.equipment.unwrap();
    assert_eq!(entries[0].set.layers[0].layer, "armor");
    assert_close(entries[0].set.layers[0].capacity, 40.0);
}

#[test]
fn npc_equipment_sdk_shared_and_defined_graphs_keep_wield_events_and_authored_mounts() {
    let source = r#"
      const action = Object.defineProperty({wield: rifle}, "at", {value: "drawn"});
      const behavior = {initial: "idle", moveSpeed: 3, activities: {idle: {animation: "draw", action}}, transitions: {}};
      const mounts = [Object.freeze({item: visor, attachments: {head: "visor.gltf"}})];
      const components = Object.freeze({behavior, equipment: [{set: defineEquipment("kit", {weapons: [rifle], gear: [visor]})}], mesh: Object.freeze({model: "m", mounts})});
      const first = defineEntity({canonicalName: "grunt", components});
      const second = defineEntity({canonicalName: "grunt", components: first.components});
      if (action.wield !== rifle || mounts[0].item !== visor || behavior.activities.idle.action !== action) throw new Error("authored shared graph mutated");
      return second;
    "#;
    let descriptor = js_entity(source).unwrap();
    let behavior = descriptor.behavior.as_ref().unwrap();
    assert_eq!(
        behavior.envelope.activities["idle"].action,
        Some(postretro_foundation::ActionVerb::wield_at("rifle", "drawn"))
    );
    let lua = r#"
      local action = table.freeze({wield = rifle, at = "drawn"})
      local behavior = {initial = "idle", moveSpeed = 3, activities = {idle = {animation = "draw", action = action}}, transitions = {}}
      local mounts = {table.freeze({item = visor, attachments = {head = "visor.gltf"}})}
      local components = table.freeze({behavior = behavior, equipment = {{set = defineEquipment("kit", {weapons = {rifle}, gear = {visor}})}}, mesh = table.freeze({model = "m", mounts = mounts})})
      local first = defineEntity({canonicalName = "grunt", components = components})
      local second = defineEntity({canonicalName = "grunt", components = first.components})
      assert(action.wield == rifle and mounts[1].item == visor)
      return second
    "#;
    assert_eq!(lua_entity(lua).unwrap(), descriptor);
    for at in ["() => 1", "NaN"] {
        let body = source.replace("{value: \"drawn\"}", &format!("{{value: {at}}}"));
        let error = js_entity(&body).unwrap_err();
        assert!(
            error.contains(
                "components.behavior.activities.idle.action.at must be a clip event name string"
            ),
            "{error}"
        );
    }
}

#[test]
fn npc_equipment_sdk_mount_copies_preserve_unknown_own_keys_and_constructor_options() {
    for invalid in [
        r#"Object.defineProperty({item: visor, attachments: {head: "v.gltf"}}, "typo", {value: undefined})"#,
        r#"{item: visor, attachments: {head: "v.gltf"}, typo: () => 1}"#,
    ] {
        let body = actor(&format!(r#"mesh: {{model: "m", mounts: [{invalid}]}},"#));
        assert!(js_entity(&body).unwrap_err().contains("typo"));
    }
    let options = r#"Object.defineProperty({}, "weapons", {value: [rifle]})"#;
    let body = actor(&format!(
        r#"equipment: [{{set: defineEquipment("kit", {options})}}],"#
    ));
    assert_eq!(
        js_entity(&body).unwrap().equipment.unwrap()[0].set.weapons,
        ["rifle"]
    );
    let body = lua_spelling(&actor(
        r#"mesh: {model: "m", mounts: [{item: visor, attachments: {head: "v.gltf"}, typo: VALUE}]},"#,
    ));
    let body = body.replace("VALUE", "function() end");
    assert!(lua_entity(&body).unwrap_err().contains("typo"));
    assert!(js_json("return defineEquipment('kit', false);").is_err());
    assert!(lua_json("return defineEquipment('kit', false)").is_err());
}
