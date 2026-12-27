// `defineParticles`, `defineSurface`, `defaultParticles` and the two throws
// that name an effect through the real preludes, and declared effects through
// the manifest drain, in both runtimes.
// See: context/lib/entity_model.md §8

use super::super::*;
use super::common::{sdk_js, sdk_lua};
use postretro_foundation::data_descriptors::{
    ENGINE_NAME_PREFIX, ParticleEffectRegistry, ParticleLayer, engine_particles,
};
use serde_json::json;

const SCOPE: &str = "mod manifest";

/// The effects of the manifest a function body returns.
fn drain_js(body: &str) -> ParticleEffectRegistry {
    let runtime = rquickjs::Runtime::new().unwrap();
    let context = rquickjs::Context::full(&runtime).unwrap();
    context.with(|ctx| {
        crate::quickjs::evaluate_prelude(&ctx).unwrap();
        let manifest: rquickjs::Object = ctx.eval(format!("(() => {{ {body} }})()")).unwrap();
        drain_particles_js(&ctx, &manifest, SCOPE).unwrap()
    })
}

/// The Luau twin of [`drain_js`].
fn drain_lua(chunk: &str) -> ParticleEffectRegistry {
    let lua = mlua::Lua::new();
    crate::luau_prelude::evaluate_prelude(&lua, None).unwrap();
    let manifest: mlua::Table = lua.load(chunk).eval().unwrap();
    drain_particles_lua(&manifest, SCOPE).unwrap()
}

// The engine's layers are written three times: in Rust, TypeScript and Luau.
#[test]
fn default_particles_hold_the_engines_own_layers_in_both_runtimes() {
    // The drain refuses the engine's prefix, so each rightly named handle goes
    // in under its key.
    let js = drain_js(
        r#"return { particles: Object.entries(defaultParticles).map(([key, effect]) =>
             ({ ...effect, name: effect.name === `@postretro.${key}` ? key : effect.name })) };"#,
    );
    let lua = drain_lua(
        r#"local particles = {}
           for key, effect in pairs(defaultParticles) do
             local copy = table.clone(effect)
             if copy.name == "@postretro." .. key then copy.name = key end
             table.insert(particles, copy)
           end
           return { particles = particles }"#,
    );
    for (runtime, declared) in [("TypeScript", js), ("Luau", lua)] {
        for engine in engine_particles() {
            let key = engine.name.strip_prefix(ENGINE_NAME_PREFIX).unwrap();
            let effect = declared
                .get(key)
                .unwrap_or_else(|| panic!("{runtime}: `defaultParticles.{key}` was dropped"));
            assert_eq!(effect.layers, engine.layers, "{runtime}: {key}");
        }
        // `iter` follows the declared effects with the engine's.
        assert_eq!(declared.iter().count(), 2 * engine_particles().len());
    }
}

#[test]
fn a_copied_layer_changes_alone_and_no_write_reaches_a_default() {
    let js = drain_js(
        r#"try { defaultParticles.blood.layers[0].speed[0] = 0; } catch {}
           return { particles: [defineParticles("alienBlood", defaultParticles.blood.layers.map(
             (layer) => ({ ...layer, color: [0.3, 1, 0.2], scatterBias: 70, pixelLook: false })))] };"#,
    );
    let lua = drain_lua(
        r#"pcall(function() defaultParticles.blood.layers[1].speed[1] = 0 end)
           local layers = {}
           for index, layer in ipairs(defaultParticles.blood.layers) do
             local copy = table.clone(layer)
             copy.color, copy.scatterBias, copy.pixelLook = { 0.3, 1, 0.2 }, 70, false
             layers[index] = copy
           end
           return { particles = { defineParticles("alienBlood", layers) } }"#,
    );
    let blood = engine_particles()
        .iter()
        .find(|effect| effect.name == "@postretro.blood")
        .unwrap();
    let recoloured: Vec<ParticleLayer> = blood
        .layers
        .iter()
        .map(|layer| ParticleLayer {
            color: [[0.3, 1.0, 0.2]; 2],
            scatter_bias: 70.0,
            pixel_look: false,
            ..layer.clone()
        })
        .collect();
    for (runtime, declared) in [("TypeScript", js), ("Luau", lua)] {
        let effect = declared
            .get("alienBlood")
            .unwrap_or_else(|| panic!("{runtime}: the copy was dropped"));
        assert_eq!(*effect.layers, *recoloured, "{runtime}");
    }
}

#[test]
fn define_surface_hands_back_its_declaration_named() {
    let expected = json!({
        "kind": "surface",
        "name": "metal",
        "textures": ["metal", "grate"],
        "impact": { "particles": false },
    });
    let js = sdk_js(
        r#"return defineSurface("metal", { textures: ["metal", "grate"], impact: { particles: false } });"#,
    );
    let lua = sdk_lua(
        r#"return defineSurface("metal", { textures = { "metal", "grate" }, impact = { particles = false } })"#,
    );
    assert_eq!(js.unwrap(), expected);
    assert_eq!(lua.unwrap(), expected);
}

#[test]
fn a_declaration_without_a_name_or_a_body_says_how_to_write_one() {
    for (builder, js_calls) in [
        ("defineParticles", ["([])", "(\"sparks\")"]),
        ("defineSurface", ["({})", "(\"metal\")"]),
    ] {
        for call in js_calls {
            let lua_call = call.replace("[]", "{}");
            let wanted = format!("{builder} takes a name and");
            let js = sdk_js(&format!("return {builder}{call};")).unwrap_err();
            assert!(js.contains(&wanted), "TypeScript {builder}{call}: {js}");
            let lua = sdk_lua(&format!("return {builder}{lua_call}")).unwrap_err();
            assert!(lua.contains(&wanted), "Luau {builder}{lua_call}: {lua}");
        }
    }
}

#[test]
fn a_reaction_and_a_policy_throw_an_effect_by_one_wire_in_both_runtimes() {
    let js = sdk_js(
        r#"const robotHit = defineParticles("robotHit", []);
           const throws = (audience) => defineReaction("throws", (on) =>
             spawnParticles(robotHit, { at: on.emitter, ...(audience ? { audience: audience(on) } : {}) }));
           return {
             reactions: [
               throws(), throws(() => "everyone"), throws((on) => on.activators),
               throws((on) => on.trigger), throws((on) => on.player), throws(() => "activator"),
               defineReaction("throws", spawnParticles(robotHit, { at: robotHit })),
               defineReaction("throws", spawnParticles(robotHit)),
             ],
             policy: defineImpactEvent("robot", { tag: "robot" }, ({ target }) =>
               [target.spawnParticles(robotHit), target.despawn()]).policy,
           };"#,
    );
    let lua = sdk_lua(
        r#"local robotHit = defineParticles("robotHit", {})
           local function throws(audience)
             return defineReaction("throws", function(on)
               return spawnParticles(robotHit, {
                 at = on.emitter,
                 audience = if audience then audience(on) else nil,
               })
             end)
           end
           return {
             reactions = {
               throws(), throws(function() return "everyone" end),
               throws(function(on) return on.activators end),
               throws(function(on) return on.trigger end),
               throws(function(on) return on.player end),
               throws(function() return "activator" end),
               defineReaction("throws", spawnParticles(robotHit, { at = robotHit })),
               defineReaction("throws", spawnParticles(robotHit)),
             },
             policy = defineImpactEvent("robot", { tag = "robot" }, function(impact)
               return { impact.target:spawnParticles(robotHit), impact.target:despawn() }
             end).policy,
           }"#,
    );
    for (runtime, sdk) in [("TypeScript", js.unwrap()), ("Luau", lua.unwrap())] {
        let args = |reaction: usize| &sdk["reactions"][reaction]["args"];
        for (reaction, audience) in [
            (0, None),
            (1, Some("everyone")),
            (2, Some("@activators")),
            (3, Some("@trigger")),
            (4, Some("@player")),
            (5, Some("@invalid")),
        ] {
            assert_eq!(
                sdk["reactions"][reaction]["primitive"], "spawnParticles",
                "{runtime}"
            );
            let args = args(reaction);
            assert_eq!(args["at"], "@emitter", "{runtime}");
            assert_eq!(
                args.get("audience").and_then(|token| token.as_str()),
                audience,
                "{runtime}"
            );
        }
        // Neither of these has a place, and the engine refuses both.
        assert_eq!(args(6)["at"], "@invalid", "{runtime}");
        assert!(args(7).get("at").is_none(), "{runtime}");

        let thrown = &sdk["policy"][0];
        assert_eq!(thrown["primitive"], "spawnParticles", "{runtime}");
        assert_eq!(thrown["target"], "@impact.target", "{runtime}");
        for effect in [&args(0)["effect"], &thrown["args"]["effect"]] {
            assert_eq!(
                postretro_foundation::effect_handle_name(effect),
                Some("robotHit"),
                "{runtime}: {effect}"
            );
        }
    }
}

#[test]
fn a_throw_whose_options_are_no_table_says_how_to_write_one() {
    let wanted = "spawnParticles takes an effect and options";
    let js = sdk_js(r#"return spawnParticles(defaultParticles.dust, "everyone");"#).unwrap_err();
    assert!(js.contains(wanted), "{js}");
    let lua = sdk_lua(r#"return spawnParticles(defaultParticles.dust, "everyone")"#).unwrap_err();
    assert!(lua.contains(wanted), "{lua}");
}
