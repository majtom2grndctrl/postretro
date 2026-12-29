// `components.weaponSpeed` parsing: both runtimes accept the same entries and
// refuse the same shapes with the same message.
// See: context/lib/scripting.md §1 (parser twins)

use postretro_foundation::{IrNode, IrValue};

use super::super::*;
use super::common::{eval_js, eval_lua};

/// A player descriptor whose `weaponSpeed` is `speed`, one spelling per runtime.
fn parse_pair(js: &str, lua: &str) -> [Result<EntityTypeDescriptor, DescriptorError>; 2] {
    [parse_js(js), parse_lua(lua)]
}

fn parse_js(speed: &str) -> Result<EntityTypeDescriptor, DescriptorError> {
    let source = format!(
        r#"({{ canonicalName: "player", components: {{
            movement: {{
                capsule: {{ radius: 0.4, halfHeight: 0.8, eyeHeight: 0.5 }},
                ground: {{ speed: {{ walk: 7, run: 11, crouch: 3 }}, accel: 10, stepHeight: 0.3 }},
                air: {{ forwardSteer: 0, accel: 0.7, maxControlSpeed: 0.5, bunnyHop: false, jumps: 0, jumpVelocity: 5.5, jumpCeiling: 0 }},
                fall: {{ terminalVelocity: 40 }},
            }},
            weaponSpeed: {speed},
        }} }})"#
    );
    eval_js(&source, entity_descriptor_from_js)
}

fn parse_lua(speed: &str) -> Result<EntityTypeDescriptor, DescriptorError> {
    let source = format!(
        r#"return {{ canonicalName = "player", components = {{
            movement = {{
                capsule = {{ radius = 0.4, halfHeight = 0.8, eyeHeight = 0.5 }},
                ground = {{ speed = {{ walk = 7, run = 11, crouch = 3 }}, accel = 10, stepHeight = 0.3 }},
                air = {{ forwardSteer = 0, accel = 0.7, maxControlSpeed = 0.5, bunnyHop = false, jumps = 0, jumpVelocity = 5.5, jumpCeiling = 0 }},
                fall = {{ terminalVelocity = 40 }},
            }},
            weaponSpeed = {speed},
        }} }}"#
    );
    eval_lua(&source, entity_descriptor_from_lua)
}

/// `tune.speed + 1`, as authored and as parsed.
const JS_EXPRESSION: &str = "{op:'add',a:{op:'input',name:'tune.speed'},b:{op:'const',value:1}}";
const LUA_EXPRESSION: &str = "{op='add',a={op='input',name='tune.speed'},b={op='const',value=1}}";

fn expression() -> NumberOrIr {
    NumberOrIr::Ir(IrNode::Add {
        a: Box::new(IrNode::Input {
            name: "tune.speed".to_string(),
            owner: None,
        }),
        b: Box::new(IrNode::Const {
            value: IrValue::Number(1.0),
        }),
    })
}

fn deep_expression(js: bool) -> String {
    let (constant, open, middle, close) = if js {
        ("{op:'const',value:1}", "{op:'add',a:", ",b:", "}")
    } else {
        ("{op='const',value=1}", "{op='add',a=", ",b=", "}")
    };
    (0..40).fold(constant.to_string(), |node, _| {
        format!("{open}{node}{middle}{constant}{close}")
    })
}

#[test]
fn weapon_speed_parsers_accept_and_refuse_alike() {
    let number = |value: f32| Some(NumberOrIr::Literal(value));
    for (js, lua, expected) in [
        (
            format!("{{switch:1.25,reload:{JS_EXPRESSION}}}"),
            format!("{{switch=1.25,reload={LUA_EXPRESSION}}}"),
            Some((number(1.25), Some(expression()))),
        ),
        (
            format!("{{switch:{JS_EXPRESSION},reload:2}}"),
            format!("{{switch={LUA_EXPRESSION},reload=2}}"),
            Some((Some(expression()), number(2.0))),
        ),
        (
            "{switch:0.1,reload:10}".to_string(),
            "{switch=0.1,reload=10}".to_string(),
            Some((number(0.1), number(10.0))),
        ),
        (
            "{switch:null,reload:undefined}".to_string(),
            "{switch=nil,reload=nil}".to_string(),
            Some((None, None)),
        ),
        ("null".to_string(), "nil".to_string(), None),
    ] {
        let [from_js, from_lua] = parse_pair(&js, &lua).map(Result::unwrap);
        assert_eq!(from_js, from_lua, "{js}");
        assert_eq!(
            from_js.weapon_speed,
            expected.map(|(switch, reload)| WeaponSpeedDescriptor {
                switch,
                reload,
                attack: None,
            }),
            "{js}"
        );
    }

    for (js, lua, attack) in [
        ("{attack:0.1}", "{attack=0.1}", number(0.1)),
        ("{attack:10}", "{attack=10}", number(10.0)),
        (
            &format!("{{attack:{JS_EXPRESSION}}}"),
            &format!("{{attack={LUA_EXPRESSION}}}"),
            Some(expression()),
        ),
    ] {
        let expected = WeaponSpeedDescriptor {
            attack,
            ..Default::default()
        };
        for parsed in parse_pair(js, lua) {
            assert_eq!(parsed.unwrap().weapon_speed.as_ref(), Some(&expected));
        }
    }

    let block = "`components.weaponSpeed` must be an object when supplied";
    let shape = "must be a number or a runtime expression";
    let range = "must be a finite value in [0.1, 10]";
    let deep_js = format!("{{reload:{}}}", deep_expression(true));
    let deep_lua = format!("{{reload={}}}", deep_expression(false));
    for (js, lua, path, reason) in [
        ("1.25", "1.25", "components.weaponSpeed", block),
        ("'fast'", "'fast'", "components.weaponSpeed", block),
        ("()=>1", "function() end", "components.weaponSpeed", block),
        (
            "{switch:'fast'}",
            "{switch='fast'}",
            "components.weaponSpeed.switch",
            shape,
        ),
        (
            "{switch:1,reload:true}",
            "{switch=1,reload=true}",
            "components.weaponSpeed.reload",
            shape,
        ),
        (
            "{reload:()=>1}",
            "{reload=function() end}",
            "components.weaponSpeed.reload",
            shape,
        ),
        (
            "{switch:NaN}",
            "{switch=0/0}",
            "components.weaponSpeed.switch",
            range,
        ),
        (
            "{reload:Infinity}",
            "{reload=math.huge}",
            "components.weaponSpeed.reload",
            range,
        ),
        (
            "{switch:0}",
            "{switch=0}",
            "components.weaponSpeed.switch",
            range,
        ),
        (
            "{reload:10.5}",
            "{reload=10.5}",
            "components.weaponSpeed.reload",
            range,
        ),
        (
            "{attack:0.05}",
            "{attack=0.05}",
            "components.weaponSpeed.attack",
            range,
        ),
        (
            "{attack:10.5}",
            "{attack=10.5}",
            "components.weaponSpeed.attack",
            range,
        ),
        (
            "{attack:'fast'}",
            "{attack='fast'}",
            "components.weaponSpeed.attack",
            shape,
        ),
        (
            "{switch:{op:'warp'}}",
            "{switch={op='warp'}}",
            "components.weaponSpeed.switch",
            "is not a recognizable runtime expression",
        ),
        (
            deep_js.as_str(),
            deep_lua.as_str(),
            "components.weaponSpeed.reload",
            "depth 32",
        ),
        (
            "{switch:1,raise:2}",
            "{switch=1,raise=2}",
            "components.weaponSpeed.raise",
            "expected `switch`, `reload` or `attack`",
        ),
    ] {
        let [from_js, from_lua] = parse_pair(js, lua).map(|parsed| parsed.unwrap_err().to_string());
        assert_eq!(from_js, from_lua, "{js}");
        for part in ["descriptor `player`", path, reason] {
            assert!(from_js.contains(part), "{js}: {from_js}");
        }
    }

    // An array reads as a different value in each runtime; both still refuse it
    // at the block or entry it was authored on.
    for (js, lua, path) in [
        ("[1.25]", "{1.25}", "components.weaponSpeed"),
        (
            "{switch:[1.25]}",
            "{switch={1.25}}",
            "components.weaponSpeed.switch",
        ),
        (
            "{reload:{op:'const',value:NaN}}",
            "{reload={op='const',value=0/0}}",
            "components.weaponSpeed.reload",
        ),
    ] {
        for error in parse_pair(js, lua).map(|parsed| parsed.unwrap_err().to_string()) {
            assert!(error.contains("descriptor `player`"), "{js}: {error}");
            assert!(error.contains(path), "{js}: {error}");
        }
    }
}

#[test]
fn weapon_speed_is_refused_on_a_descriptor_that_wields_nothing() {
    let from_js = eval_js(
        "({canonicalName:'rifle',components:{weaponSpeed:{switch:1.25}}})",
        entity_descriptor_from_js,
    )
    .unwrap_err()
    .to_string();
    let from_lua = eval_lua(
        "return {canonicalName='rifle',components={weaponSpeed={switch=1.25}}}",
        entity_descriptor_from_lua,
    )
    .unwrap_err()
    .to_string();
    assert_eq!(from_js, from_lua);
    assert!(
        from_js.contains("descriptor `rifle`: `components.weaponSpeed` belongs on the wielder"),
        "{from_js}"
    );
}
