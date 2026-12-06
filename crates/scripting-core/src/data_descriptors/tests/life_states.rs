//! Parser-twin proof for authored life-state profiles and diagnostics.

use serde_json::{Value, json};

use super::super::*;
use super::common::{JS_PLAYER_MOVEMENT, eval_js, eval_lua};

pub(super) fn lua_value(value: &Value) -> String {
    match value {
        Value::Object(fields) => format!(
            "{{ {} }}",
            fields
                .iter()
                .map(|(key, value)| {
                    format!(
                        "[{}] = {}",
                        serde_json::to_string(key).unwrap(),
                        lua_value(value)
                    )
                })
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::Null => "nil".to_owned(),
        value => serde_json::to_string(value).unwrap(),
    }
}

pub(super) fn parse(
    js_block: &str,
    lua_block: &str,
    movement: bool,
) -> (
    Result<EntityTypeDescriptor, DescriptorError>,
    Result<EntityTypeDescriptor, DescriptorError>,
) {
    let js = format!(
        "(() => {{ const entity = {JS_PLAYER_MOVEMENT}; entity.components.lifeStates = {js_block}; {} return entity; }})()",
        if movement {
            ""
        } else {
            "delete entity.components.movement;"
        }
    );
    let lua_base = JS_PLAYER_MOVEMENT
        .trim()
        .trim_start_matches('(')
        .trim_end_matches(')')
        .replace(':', "=");
    let lua = format!(
        "local entity = {lua_base}\nentity.components.lifeStates = {lua_block}\n{}\nreturn entity",
        if movement {
            ""
        } else {
            "entity.components.movement = nil"
        }
    );
    (
        eval_js(&js, entity_descriptor_from_js),
        eval_lua(&lua, entity_descriptor_from_lua),
    )
}

#[test]
fn life_state_parser_twins_lower_defaults_and_optional_rejoin() {
    for rejoin in [false, true] {
        let mut block = json!({"initial":"alive", "states":{"alive":{}, "down":{"fire":false,"movement":{"speedScale":0.3,"abilities":false}}}});
        if rejoin {
            block["rejoin"] = json!({"down":"alive"});
        }
        let (js, lua) = parse(&block.to_string(), &lua_value(&block), true);
        let js = js.unwrap().life_states.unwrap();
        assert_eq!(js, lua.unwrap().life_states.unwrap());
        assert_eq!(
            js.state("alive").unwrap().1,
            &postretro_foundation::LifeStateProfile::default()
        );
        assert!(!js.state("down").unwrap().1.fire);
        assert_eq!(js.rejoin.contains_key("down"), rejoin);
    }
}

#[test]
fn life_state_parser_twins_accept_forced_crouch_and_each_closed_capability() {
    let block = json!({"initial":"down", "states":{"down":{
        "movement":{"speedScale":0,"abilities":false,"posture":"crouch"},
        "look":false,"fire":false,"switchWeapon":false,"reload":false,
        "use":false,"touch":false,"occupancy":false,"damageable":false
    }}});
    let movement = JS_PLAYER_MOVEMENT.replace(
        "fall: { terminalVelocity: 40.0 }",
        "fall: { terminalVelocity: 40.0 }, crouch: { halfHeight: 0.4, eyeHeight: 0.3, transitionRate: 8.0 }",
    );
    let js = format!(
        "(() => {{ const entity = {movement}; entity.components.lifeStates = {block}; return entity; }})()"
    );
    let lua_base = movement
        .trim()
        .trim_start_matches('(')
        .trim_end_matches(')')
        .replace(':', "=");
    let lua = format!(
        "local entity = {lua_base}\nentity.components.lifeStates = {}\nreturn entity",
        lua_value(&block)
    );
    let js = eval_js(&js, entity_descriptor_from_js).unwrap();
    let lua = eval_lua(&lua, entity_descriptor_from_lua).unwrap();
    assert_eq!(js.life_states, lua.life_states);
    let block = js.life_states.unwrap();
    let profile = block.initial_state().1;
    assert_eq!(
        profile.movement.posture,
        postretro_foundation::LifeStatePosture::Crouch
    );
    assert!(!profile.use_enabled && !profile.switch_weapon && !profile.damageable);
    assert_eq!(profile.movement.speed_scale, 0.0);
}

#[test]
fn life_state_parser_twins_reject_each_invalid_contract_with_its_full_path() {
    for (block, path, movement) in [
        (
            json!({"initial":"missing","states":{"alive":{}}}),
            "components.lifeStates.initial",
            true,
        ),
        (
            json!({"initial":"bad name","states":{"bad name":{}}}),
            "components.lifeStates.states.bad name",
            true,
        ),
        (
            json!({"initial":"alive","states":{"alive":{"ghost":false}}}),
            "components.lifeStates.states.alive.ghost",
            true,
        ),
        (
            json!({"initial":"alive","states":{"alive":{"movement":{"speedScale":1.1}}}}),
            "components.lifeStates.states.alive.movement.speedScale",
            true,
        ),
        (
            json!({"initial":"alive","states":{"alive":{"movement":{"speedScale":-0.1}}}}),
            "components.lifeStates.states.alive.movement.speedScale",
            true,
        ),
        (
            json!({"initial":"alive","states":{"alive":{"movement":{"speedScale":"slow"}}}}),
            "components.lifeStates.states.alive.movement.speedScale",
            true,
        ),
        (
            json!({"initial":"alive","states":{"alive":{"movement":{"posture":"prone"}}}}),
            "components.lifeStates.states.alive.movement.posture",
            true,
        ),
        (
            json!({"initial":"alive","states":{"alive":{"movement":{"posture":"crouch"}}}}),
            "components.lifeStates.states.alive.movement.posture",
            true,
        ),
        (
            json!({"initial":"alive","states":{"alive":{"fire":0}}}),
            "components.lifeStates.states.alive.fire",
            true,
        ),
        (
            json!({"initial":"alive","states":{"alive":{}},"rejoin":{"gone":"alive"}}),
            "components.lifeStates.rejoin.gone",
            true,
        ),
        (
            json!({"initial":"alive","states":{"alive":{}},"rejoin":{"alive":"gone"}}),
            "components.lifeStates.rejoin.alive",
            true,
        ),
        (
            json!({"initial":"alive","states":{"alive":{}}}),
            "components.lifeStates",
            false,
        ),
    ] {
        let (js, lua) = parse(&block.to_string(), &lua_value(&block), movement);
        let js = js.unwrap_err();
        assert_eq!(js, lua.unwrap_err(), "{block}");
        assert!(js.to_string().contains(path), "{js}");
    }
}

#[test]
fn life_state_parser_twins_reject_nonfinite_numbers_before_json_conversion() {
    for (js_number, lua_number) in [
        ("NaN", "0/0"),
        ("Infinity", "math.huge"),
        ("-Infinity", "-math.huge"),
    ] {
        let js =
            format!("{{initial:'alive',states:{{alive:{{movement:{{speedScale:{js_number}}}}}}}}}");
        let lua = format!(
            "{{initial='alive',states={{alive={{movement={{speedScale={lua_number}}}}}}}}}"
        );
        let (js, lua) = parse(&js, &lua, true);
        let js = js.unwrap_err();
        assert_eq!(js, lua.unwrap_err());
        assert!(
            js.to_string()
                .contains("components.lifeStates.states.alive.movement.speedScale")
        );
    }
}

// Regression: explicit JS undefined optional fields became null and rejected
// profiles that Luau nil loaded with defaults.
#[test]
fn life_state_parser_twins_default_undefined_and_nil_optional_schema_fields() {
    for (js, lua) in [
        (
            "{initial:'alive',states:{alive:{movement:undefined}},rejoin:undefined}",
            "{initial='alive',states={alive={movement=nil}},rejoin=nil}",
        ),
        (
            "{initial:'alive',states:{alive:{movement:{speedScale:undefined,abilities:undefined,posture:undefined},look:undefined,fire:undefined,switchWeapon:undefined,reload:undefined,use:undefined,touch:undefined,occupancy:undefined,damageable:undefined}}}",
            "{initial='alive',states={alive={movement={speedScale=nil,abilities=nil,posture=nil},look=nil,fire=nil,switchWeapon=nil,reload=nil,use=nil,touch=nil,occupancy=nil,damageable=nil}}}",
        ),
    ] {
        let (js, lua) = parse(js, lua, true);
        let js = js.unwrap().life_states.unwrap();
        assert_eq!(js, lua.unwrap().life_states.unwrap());
        assert_eq!(
            js.initial_state().1,
            &postretro_foundation::LifeStateProfile::default()
        );
        assert!(js.rejoin.is_empty());
    }
}

#[test]
fn life_state_parser_twins_keep_required_fields_and_profile_shapes_invalid() {
    for (js, lua, path) in [
        (
            "{initial:undefined,states:{alive:{}}}",
            "{initial=nil,states={alive={}}}",
            "initial",
        ),
        (
            "{initial:'alive',states:undefined}",
            "{initial='alive',states=nil}",
            "states",
        ),
        (
            "{initial:'alive',states:{alive:42}}",
            "{initial='alive',states={alive=42}}",
            "states.alive",
        ),
        (
            "{initial:'alive',states:{alive:{movement:false}}}",
            "{initial='alive',states={alive={movement=false}}}",
            "states.alive.movement",
        ),
    ] {
        let (js, lua) = parse(js, lua, true);
        for error in [js.unwrap_err(), lua.unwrap_err()] {
            assert!(
                error
                    .to_string()
                    .contains(&format!("components.lifeStates.{path}")),
                "{error}"
            );
        }
    }
}

// Regression: JS kept undefined-valued unknown keys, state entries and rejoin
// entries, so the closed schema rejected blocks that Luau nil loaded.
#[test]
fn life_state_parser_twins_treat_undefined_and_nil_map_values_as_absent() {
    for (js, lua) in [
        (
            "{initial:'alive',states:{alive:{}},typo:undefined}",
            "{initial='alive',states={alive={}},typo=nil}",
        ),
        (
            "{initial:'alive',states:{alive:{},gone:undefined}}",
            "{initial='alive',states={alive={},gone=nil}}",
        ),
        (
            "{initial:'alive',states:{alive:{}},rejoin:{alive:undefined}}",
            "{initial='alive',states={alive={}},rejoin={alive=nil}}",
        ),
        (
            "{initial:'alive',states:{alive:{typo:undefined}}}",
            "{initial='alive',states={alive={typo=nil}}}",
        ),
        (
            "{initial:'alive',states:{alive:{movement:{typo:undefined}}}}",
            "{initial='alive',states={alive={movement={typo=nil}}}}",
        ),
    ] {
        let (js, lua) = parse(js, lua, true);
        let js = js.unwrap().life_states.unwrap();
        assert_eq!(js, lua.unwrap().life_states.unwrap());
        assert_eq!(js.states.len(), 1);
        assert!(js.rejoin.is_empty());
    }
    for (js, lua, path) in [
        (
            "{initial:'alive',states:{alive:{}},typo:true}",
            "{initial='alive',states={alive={}},typo=true}",
            "typo",
        ),
        (
            "{initial:'alive',states:{alive:{fyre:false}}}",
            "{initial='alive',states={alive={fyre=false}}}",
            "states.alive.fyre",
        ),
        (
            "{initial:'alive',states:{alive:{movement:{speed:1}}}}",
            "{initial='alive',states={alive={movement={speed=1}}}}",
            "states.alive.movement.speed",
        ),
    ] {
        let (js, lua) = parse(js, lua, true);
        for error in [js.unwrap_err(), lua.unwrap_err()] {
            assert!(
                error
                    .to_string()
                    .contains(&format!("components.lifeStates.{path}")),
                "{error}"
            );
        }
    }
}

#[test]
fn life_state_parser_rejects_explicit_js_null_with_its_path() {
    for (block, path) in [
        ("{initial:'alive',states:{alive:{}},rejoin:null}", "rejoin"),
        (
            "{initial:'alive',states:{alive:{movement:null}}}",
            "states.alive.movement",
        ),
        (
            "{initial:'alive',states:{alive:{fire:null}}}",
            "states.alive.fire",
        ),
        (
            "{initial:'alive',states:{alive:{movement:{speedScale:null}}}}",
            "states.alive.movement.speedScale",
        ),
        (
            "{initial:'alive',states:{alive:{movement:{abilities:null}}}}",
            "states.alive.movement.abilities",
        ),
        (
            "{initial:'alive',states:{alive:{movement:{posture:null}}}}",
            "states.alive.movement.posture",
        ),
        ("{initial:'alive',states:{alive:[]}}", "states.alive"),
    ] {
        let (js, _) = parse(block, "{initial='alive',states={alive={}}}", true);
        let error = js.unwrap_err().to_string();
        assert!(
            error.contains(&format!("components.lifeStates.{path}")),
            "{error}"
        );
    }
}

#[test]
fn npc_life_state_parser_twins_validate_body_profiles_and_initial_state() {
    let behavior = json!({
        "initial": "idle",
        "activities": { "idle": { "animation": "idle", "motion": "hold" } },
        "transitions": {},
        "moveSpeed": 1,
    });
    let parse_npc = |block: &Value| {
        let entity = json!({ "components": { "behavior": behavior, "lifeStates": block } });
        (
            eval_js(&format!("({entity})"), entity_descriptor_from_js),
            eval_lua(
                &format!("return {}", lua_value(&entity)),
                entity_descriptor_from_lua,
            ),
        )
    };
    let (js, lua) = parse_npc(&json!({
        "initial": "alive",
        "states": {
            "alive": {}, "down": { "body": "down" }, "dead": { "body": "corpse" },
            "solid": { "body": "corpse", "shots": "stop", "splash": "pass" },
        }
    }));
    let block = js.unwrap().life_states.unwrap();
    assert_eq!(block, lua.unwrap().life_states.unwrap());
    assert!(block.npc_states["dead"].shots_pass);
    assert!(!block.npc_states["dead"].splash_pass);
    assert!(!block.npc_states["solid"].shots_pass);
    assert!(block.npc_states["solid"].splash_pass);

    for (block, path) in [
        (
            json!({"initial":"down","states":{"down":{"body":"down"}}}),
            "initial",
        ),
        (
            json!({"initial":"dead","states":{"dead":{"body":"corpse"}}}),
            "initial",
        ),
        (
            json!({"initial":"alive","states":{"alive":{}},"rejoin":{}}),
            "rejoin",
        ),
        (
            json!({"initial":"alive","states":{"alive":{"fire":false}}}),
            "states.alive.fire",
        ),
        (
            json!({"initial":"alive","states":{"alive":{"shots":"pass"}}}),
            "states.alive.shots",
        ),
        (
            json!({"initial":"alive","states":{"alive":{},"down":{"body":"down","splash":"pass"}}}),
            "states.down.splash",
        ),
    ] {
        let (js, lua) = parse_npc(&block);
        let js = js.unwrap_err().to_string();
        assert_eq!(js, lua.unwrap_err().to_string());
        assert!(js.contains(path), "{js}");
    }

    let block = json!({"initial":"alive","states":{"alive":{},"dead":{"body":"corpse"}}});
    let (js, lua) = parse(&block.to_string(), &lua_value(&block), true);
    assert!(js.unwrap_err().to_string().contains("states.dead.body"));
    assert!(lua.unwrap_err().to_string().contains("states.dead.body"));
}

#[test]
fn npc_life_state_defaults_use_the_shared_name_limit_and_reject_player_keys() {
    let max_names = Value::Object((0..255).map(|i| (format!("alive{i}"), json!({}))).collect());
    let defaults = json!({"initial":"alive0","states":max_names});
    let eval_defaults = |block: &Value| {
        let manifest = json!({ "corpses": { "budget": 0 }, "defaultNpcLifeStates": block });
        (
            eval_js(&format!("({manifest})"), |ctx, value| {
                super::super::npc_manifest::drain_npc_mod_js(ctx, value.as_object().unwrap())
            }),
            eval_lua(&format!("return {}", lua_value(&manifest)), |value| {
                super::super::npc_manifest::drain_npc_mod_lua(value.as_table().unwrap())
            }),
        )
    };
    let (js, lua) = eval_defaults(&defaults);
    let js = js.unwrap();
    assert_eq!(js, lua.unwrap());
    assert_eq!(js.1, Some(0));
    let player = json!({"initial":"different","states":{"different":{}}});
    let (player, _) = parse(&player.to_string(), &lua_value(&player), true);
    let player = player.unwrap();
    assert!(super::super::validate_life_state_name_limit(&[player], js.0.as_ref()).is_err());
    for block in [
        json!({"initial":"alive","states":{"alive":{"look":true}}}),
        json!({"initial":"alive","states":{"alive":{}},"rejoin":{}}),
        json!({"initial":"down","states":{"down":{"body":"down"}}}),
    ] {
        let (js, lua) = eval_defaults(&block);
        let js = js.unwrap_err().to_string();
        assert_eq!(js, lua.unwrap_err().to_string());
        assert!(js.contains("defaultNpcLifeStates"), "{js}");
    }
}
