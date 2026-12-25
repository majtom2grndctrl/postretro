// Light, fog, emissive, trap and attack pool member builders in both runtimes: every verb emits the
// same step wire, unset fields omitted rather than null.
// See: context/lib/scripting.md §7 (Animation capabilities)
use super::*;

use crate::conv::{js_to_json, lua_to_json};
use crate::error::ScriptError;
use crate::primitive_adapters::{JsonValue, WorldQueryFilterInput};
use crate::primitives_registry::ContextScope;

const LIGHT_ID: u32 = 7;
const FOG_ID: u32 = 11;
const TRAP_ID: u32 = 13;
const POOL_ID: u32 = 17;
const EMISSIVE_ID: u32 = 19;

/// A registry whose only primitive is a `worldQuery` answering one light, one
/// fog volume, one emissive volume, one projectile trap and one attack pool,
/// so `getMapEntities` wraps real member handles.
fn member_registry() -> PrimitiveRegistry {
    let mut registry = PrimitiveRegistry::new();
    registry
        .register(
            "worldQuery",
            |filter: WorldQueryFilterInput| -> Result<JsonValue, ScriptError> {
                let position = serde_json::json!({ "x": 1, "y": 2, "z": 3 });
                Ok(JsonValue(match filter.component.as_str() {
                    "light" => serde_json::json!([{
                        "id": LIGHT_ID,
                        "position": position,
                        "tags": ["lamp"],
                        "isDynamic": true,
                    }]),
                    "fog_volume" => serde_json::json!([{
                        "id": FOG_ID,
                        "position": position,
                        "tags": ["mist"],
                    }]),
                    "emissive_volume" => serde_json::json!([{
                        "id": EMISSIVE_ID,
                        "position": position,
                        "tags": ["bar_sign"],
                    }]),
                    "projectile_trap" => serde_json::json!([{
                        "id": TRAP_ID,
                        "position": position,
                        "tags": ["wave"],
                    }]),
                    "attack_pool" => serde_json::json!([{
                        "id": POOL_ID,
                        "position": position,
                        "tags": ["arena"],
                    }]),
                    _ => serde_json::json!([]),
                }))
            },
        )
        .scope(ContextScope::Both)
        .param("filter", "WorldQueryFilter")
        .finish();
    registry
}

/// Run a TypeScript fixture that stores its result in
/// `globalThis.__memberSteps`, converting it with the same value converter
/// (`js_to_json`) the step drains use.
fn quickjs_member_steps(source: &str) -> serde_json::Value {
    let fixture = TypeScriptFixture::new(source);
    let bundled = postretro_script_compiler::bundle_entry(fixture.entry())
        .expect("member builder fixture bundles through scripts-build");
    let subsys = QuickJsSubsystem::new(&member_registry(), &QuickJsConfig::default()).unwrap();
    subsys.definition_ctx().with(|ctx| {
        run_script::<()>(&ctx, &bundled, "member-builders.js").expect("quickjs fixture eval");
        let steps: rquickjs::Value = ctx.globals().get("__memberSteps").unwrap();
        js_to_json(&ctx, steps).expect("quickjs steps -> json")
    })
}

/// Run a Luau fixture returning its result, converting it with the same value
/// converter (`lua_to_json`) the step drains use.
fn luau_member_steps(source: &str) -> serde_json::Value {
    let primitives: Vec<_> = member_registry().iter().cloned().collect();
    let lua = build_lua_state(
        &primitives,
        None,
        Some(Path::new(env!("CARGO_MANIFEST_DIR"))),
    )
    .expect("build luau member fixture state");
    let value: mlua::Value = lua
        .load(source)
        .set_name("member-builders.luau")
        .eval()
        .expect("luau fixture eval");
    lua_to_json(value).expect("luau steps -> json")
}

// Every light, fog and emissive verb, with the inputs that change which
// animation fields are present (`fade`'s finite `playCount`, `colorShift`'s
// color, `sweep`'s direction including a zero-length and a non-unit sample,
// `flicker`'s fractional period, a reversed `min`/`max`). The twins must emit
// byte-identical steps through the value converters the step drains use.
#[test]
fn light_fog_and_emissive_member_builders_emit_byte_identical_steps_in_both_runtimes() {
    let ts = quickjs_member_steps(
        r#"
        import { getMapEntities } from "postretro";
        const light = getMapEntities("light")[0];
        const fog = getMapEntities("fog")[0];
        const sign = getMapEntities("emissive")[0];
        (globalThis as any).__memberSteps = {
          lightPulse: light.pulse({ min: 0.9, max: 0.1, periodMs: 1200 }),
          lightFade: light.fade({ from: 1, to: 0.25, periodMs: 500 }),
          lightFlicker: light.flicker({ min: 0.2, max: 1, rate: 3 }),
          lightColorShift: light.colorShift({
            values: [{ x: 1, y: 0, z: 0 }, { x: 0.5, y: 0.25, z: 1 }],
            periodMs: 2000,
          }),
          lightSweep: light.sweep({
            values: [{ x: 0, y: 0, z: 2 }, { x: 0, y: 0, z: 0 }, { x: 1, y: 1, z: 0 }],
            periodMs: 900,
          }),
          fogPulse: fog.pulse({ min: 0.1, max: 0.6, periodMs: 3000 }),
          fogFade: fog.fade({ from: 0.6, to: 0, periodMs: 750 }),
          fogFlicker: fog.flicker({ min: 0.3, max: 0.05, rate: 7 }),
          fogPulseSaturation: fog.pulseSaturation({ min: 0, max: 2, periodMs: 1600 }),
          fogFadeSaturation: fog.fadeSaturation({ from: 1, to: 0.5, periodMs: 400 }),
          emissivePulse: sign.pulse({ min: 0.2, max: 0.9, periodMs: 1500 }),
          emissiveFade: sign.fade({ from: 1, to: 0, periodMs: 600 }),
          emissiveSignFlicker: sign.flicker({ min: 1, max: 0.3, rate: 6 }),
        };
        "#,
    );
    let luau = luau_member_steps(
        r#"
        local light = getMapEntities("light")[1]
        local fog = getMapEntities("fog")[1]
        local sign = getMapEntities("emissive")[1]
        return {
          lightPulse = light:pulse({ min = 0.9, max = 0.1, periodMs = 1200 }),
          lightFade = light:fade({ from = 1, to = 0.25, periodMs = 500 }),
          lightFlicker = light:flicker({ min = 0.2, max = 1, rate = 3 }),
          lightColorShift = light:colorShift({
            values = { { x = 1, y = 0, z = 0 }, { x = 0.5, y = 0.25, z = 1 } },
            periodMs = 2000,
          }),
          lightSweep = light:sweep({
            values = { { x = 0, y = 0, z = 2 }, { x = 0, y = 0, z = 0 }, { x = 1, y = 1, z = 0 } },
            periodMs = 900,
          }),
          fogPulse = fog:pulse({ min = 0.1, max = 0.6, periodMs = 3000 }),
          fogFade = fog:fade({ from = 0.6, to = 0, periodMs = 750 }),
          fogFlicker = fog:flicker({ min = 0.3, max = 0.05, rate = 7 }),
          fogPulseSaturation = fog:pulseSaturation({ min = 0, max = 2, periodMs = 1600 }),
          fogFadeSaturation = fog:fadeSaturation({ from = 1, to = 0.5, periodMs = 400 }),
          emissivePulse = sign:pulse({ min = 0.2, max = 0.9, periodMs = 1500 }),
          emissiveFade = sign:fade({ from = 1, to = 0, periodMs = 600 }),
          emissiveSignFlicker = sign:flicker({ min = 1, max = 0.3, rate = 6 }),
        }
        "#,
    );

    assert_eq!(
        serde_json::to_vec(&ts).unwrap(),
        serde_json::to_vec(&luau).unwrap(),
        "TS and Luau member builder steps diverged:\n  ts:   {ts}\n  luau: {luau}"
    );

    // Each step carries exactly the fields its verb sets; nothing unset
    // appears, not even as null.
    for (verb, fields) in [
        ("lightPulse", &["brightness", "periodMs"][..]),
        ("lightFade", &["brightness", "periodMs", "playCount"][..]),
        ("lightFlicker", &["brightness", "periodMs"][..]),
        ("lightColorShift", &["color", "periodMs"][..]),
        ("lightSweep", &["direction", "periodMs"][..]),
        ("fogPulse", &["density", "periodMs"][..]),
        ("fogFade", &["density", "periodMs", "playCount"][..]),
        ("fogFlicker", &["density", "periodMs"][..]),
        ("fogPulseSaturation", &["periodMs", "saturation"][..]),
        (
            "fogFadeSaturation",
            &["periodMs", "playCount", "saturation"][..],
        ),
        ("emissivePulse", &["brightness", "periodMs"][..]),
        ("emissiveFade", &["brightness", "periodMs", "playCount"][..]),
        ("emissiveSignFlicker", &["brightness", "periodMs"][..]),
    ] {
        let (id, primitive) = if verb.starts_with("light") {
            (LIGHT_ID, "setLightAnimation")
        } else if verb.starts_with("emissive") {
            (EMISSIVE_ID, "setEmissiveAnimation")
        } else {
            (FOG_ID, "setFogAnimation")
        };
        let steps = ts[verb]
            .as_array()
            .unwrap_or_else(|| panic!("{verb} returns steps"));
        assert_eq!(steps.len(), 1, "{verb} returns one step");
        assert_eq!(steps[0]["id"], id, "{verb} bakes the member id");
        assert_eq!(steps[0]["primitive"], primitive, "{verb} primitive");
        let keys: Vec<&str> = steps[0]["args"]
            .as_object()
            .unwrap_or_else(|| panic!("{verb} args are an object"))
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(keys, fields, "{verb} args carry exactly the fields it sets");
    }
}

// Every trap verb, and `start` with no options, empty options, either one and
// both: only the options the author named reach the wire, so an omitted one
// takes the trap's authored value in both runtimes.
#[test]
fn trap_member_builders_emit_identical_steps_in_both_runtimes() {
    let ts = quickjs_member_steps(
        r#"
        import { getMapEntities } from "postretro";
        const trap = getMapEntities("trap")[0];
        (globalThis as any).__memberSteps = {
          fire: trap.fire(),
          stop: trap.stop(),
          startBare: trap.start(),
          startEmpty: trap.start({}),
          startInterval: trap.start({ intervalMs: 250 }),
          startPhase: trap.start({ phaseMs: 40 }),
          startBoth: trap.start({ intervalMs: 250, phaseMs: 40 }),
        };
        "#,
    );
    let luau = luau_member_steps(
        r#"
        local trap = getMapEntities("trap")[1]
        return {
          fire = trap:fire(),
          stop = trap:stop(),
          startBare = trap:start(),
          startEmpty = trap:start({}),
          startInterval = trap:start({ intervalMs = 250 }),
          startPhase = trap:start({ phaseMs = 40 }),
          startBoth = trap:start({ intervalMs = 250, phaseMs = 40 }),
        }
        "#,
    );
    assert_eq!(
        serde_json::to_vec(&ts).unwrap(),
        serde_json::to_vec(&luau).unwrap(),
        "TS and Luau trap steps diverged:\n  ts:   {ts}\n  luau: {luau}"
    );
    let step = |verb: &str| {
        let steps = ts[verb]
            .as_array()
            .unwrap_or_else(|| panic!("{verb} returns steps"));
        assert_eq!(steps.len(), 1, "{verb} returns one step");
        assert_eq!(steps[0]["id"], TRAP_ID, "{verb} bakes the member id");
        steps[0].clone()
    };
    assert_eq!(step("fire")["primitive"], "fireTrap");
    assert_eq!(step("stop")["primitive"], "stopTrap");
    for (verb, args) in [
        ("startBare", serde_json::json!({})),
        ("startEmpty", serde_json::json!({})),
        ("startInterval", serde_json::json!({ "intervalMs": 250 })),
        ("startPhase", serde_json::json!({ "phaseMs": 40 })),
        (
            "startBoth",
            serde_json::json!({ "intervalMs": 250, "phaseMs": 40 }),
        ),
    ] {
        let step = step(verb);
        assert_eq!(step["primitive"], "startTrap", "{verb} primitive");
        assert_eq!(step["args"], args, "{verb} args carry only named options");
    }
}

// `getMapEntities("attackPool")` in both runtimes: `start` and `stop` bake the
// member id into one argless step each, and the snapshot carries its tags.
#[test]
fn attack_pool_member_builders_emit_identical_steps_in_both_runtimes() {
    let ts = quickjs_member_steps(
        r#"
        import { getMapEntities } from "postretro";
        const pool = getMapEntities("attackPool", { tag: "arena" })[0];
        (globalThis as any).__memberSteps = {
          tags: pool.tags,
          start: pool.start(),
          stop: pool.stop(),
        };
        "#,
    );
    let luau = luau_member_steps(
        r#"
        local pool = getMapEntities("attackPool", { tag = "arena" })[1]
        return {
          tags = pool.tags,
          start = pool:start(),
          stop = pool:stop(),
        }
        "#,
    );
    assert_eq!(
        serde_json::to_vec(&ts).unwrap(),
        serde_json::to_vec(&luau).unwrap(),
        "TS and Luau attack pool steps diverged:\n  ts:   {ts}\n  luau: {luau}"
    );
    assert_eq!(ts["tags"], serde_json::json!(["arena"]));
    for (verb, primitive) in [("start", "startAttackPool"), ("stop", "stopAttackPool")] {
        assert_eq!(
            ts[verb],
            serde_json::json!([{ "id": POOL_ID, "primitive": primitive }]),
            "{verb} emits one argless member step"
        );
    }
}
