// Tests: weapon `viewmodelMotion` and manifest `defaultViewmodelMotion`
// parsing. Every case runs in QuickJS and Luau on both surfaces, and the four
// must agree on the profile or on the message.

use super::super::*;
use super::common::*;
use postretro_foundation::data_descriptors::ViewmodelMotionGroup::{self, Off, On};

const WEAPON: &str = "components.weapon.viewmodelMotion";
const DEFAULT: &str = "defaultViewmodelMotion";

const JS_WEAPON: &str = r#"damage: 12, range: 64, resolution: "hitscan", primary: { trigger: "press", recoveryMs: 180, steps: [{ kind: "shot" }] }"#;
const LUA_WEAPON: &str = r#"damage = 12, range = 64, resolution = "hitscan", primary = { trigger = "press", recoveryMs = 180, steps = { { kind = "shot" } } }"#;

type Parsed = Result<Option<ViewmodelMotionDescriptor>, DescriptorError>;

/// The Luau spelling of a JS literal that uses only plain keys, numbers,
/// strings, booleans and `null`.
fn to_lua(js: &str) -> String {
    js.replace(": ", " = ")
        .replace("null", "nil")
        .replace("-Infinity", "-math.huge")
        .replace("Infinity", "math.huge")
        .replace("NaN", "(0/0)")
}

fn weapon_pair(js: &str, lua: &str) -> [Parsed; 2] {
    let motion = |descriptor: EntityTypeDescriptor| descriptor.weapon.unwrap().viewmodel_motion;
    [
        eval_js(
            &format!("({{ components: {{ weapon: {js} }} }})"),
            |ctx, v| entity_descriptor_from_js(ctx, v).map(motion),
        ),
        eval_lua(
            &format!("return {{ components = {{ weapon = {lua} }} }}"),
            |v| entity_descriptor_from_lua(v).map(motion),
        ),
    ]
}

fn manifest_pair(js: &str, lua: &str) -> [Parsed; 2] {
    [
        eval_js(&format!("({js})"), |_, v| {
            drain_default_viewmodel_motion_js(v.as_object().unwrap())
        }),
        eval_lua(&format!("return {lua}"), |v| {
            let LuaValue::Table(table) = v else {
                panic!("a manifest is a table");
            };
            drain_default_viewmodel_motion_lua(&table)
        }),
    ]
}

/// `js` and `lua` as the profile of a weapon, then as the mod default.
fn all_surfaces(js: &str, lua: &str) -> [(&'static str, [Parsed; 2]); 2] {
    [
        (
            WEAPON,
            weapon_pair(
                &format!("{{ {JS_WEAPON}, viewmodelMotion: {js} }}"),
                &format!("{{ {LUA_WEAPON}, viewmodelMotion = {lua} }}"),
            ),
        ),
        (
            DEFAULT,
            manifest_pair(
                &format!("{{ {DEFAULT}: {js} }}"),
                &format!("{{ {DEFAULT} = {lua} }}"),
            ),
        ),
    ]
}

#[track_caller]
fn same_motion(js: &str) -> Option<ViewmodelMotionDescriptor> {
    let [weapon, default] = all_surfaces(js, &to_lua(js)).map(|(path, [js_out, lua_out])| {
        let js_out = js_out.unwrap_or_else(|error| panic!("JS rejected {path} {js}: {error}"));
        let lua_out = lua_out.unwrap_or_else(|error| panic!("Luau rejected {path} {js}: {error}"));
        assert_eq!(js_out, lua_out, "JS and Luau parse {path} {js} differently");
        js_out
    });
    assert_eq!(weapon, default, "the two surfaces parse {js} differently");
    weapon
}

/// Both parsers reject on both surfaces with one message, exactly `expected`
/// with `@` standing for the profile's path.
#[track_caller]
fn assert_rejects(js: &str, lua: &str, expected: &str) {
    for (path, [js_out, lua_out]) in all_surfaces(js, lua) {
        let (Err(js_error), Err(lua_error)) = (js_out, lua_out) else {
            panic!("both runtimes must reject {path} {js} / {lua}");
        };
        let expected = DescriptorError::InvalidShape {
            reason: expected.replace('@', path),
        }
        .to_string();
        assert_eq!(js_error.to_string(), expected, "JS {path} {js}");
        assert_eq!(lua_error.to_string(), expected, "Luau {path} {lua}");
    }
}

#[track_caller]
fn assert_same_rejection(js: &str, expected: &str) {
    assert_rejects(js, &to_lua(js), expected);
}

fn pose(position: [f32; 3], rotation: [f32; 3]) -> ViewmodelMotionPose {
    ViewmodelMotionPose {
        position_from_center: ViewmodelMotionOffset {
            right: position[0],
            up: position[1],
            forward: position[2],
        },
        rotation: ViewmodelMotionRotation {
            yaw: rotation[0],
            pitch: rotation[1],
            roll: rotation[2],
        },
    }
}

#[test]
fn motion_accepts_each_group_alone_in_both_runtimes() {
    let none = ViewmodelMotionDescriptor::default();
    let moved = pose([0.1, -0.2, 0.3], [4.0, -5.0, 6.0]);
    let fields = "positionFromCenter: { right: 0.1, up: -0.2, forward: 0.3 }, rotation: { yaw: 4, pitch: -5, roll: 6 }";
    for (body, expected) in [
        ("{}".to_string(), none),
        (
            format!("{{ lowered: {{ {fields} }} }}"),
            ViewmodelMotionDescriptor {
                lowered: Some(On(moved)),
                ..none
            },
        ),
        (
            "{ vault: { easeIn: 0.1, easeOut: 0.3 } }".to_string(),
            ViewmodelMotionDescriptor {
                vault: Some(On(ViewmodelVaultShares {
                    ease_in: Some(0.1),
                    ease_out: Some(0.3),
                })),
                ..none
            },
        ),
        (
            format!("{{ quickMelee: {{ {fields}, easeIn: 0.1, easeOut: 0.3 }} }}"),
            ViewmodelMotionDescriptor {
                quick_melee: Some(On(ViewmodelQuickMelee {
                    position_from_center: Some(moved.position_from_center),
                    rotation: Some(moved.rotation),
                    ease_in: Some(0.1),
                    ease_out: Some(0.3),
                })),
                ..none
            },
        ),
        (
            "{ lookLag: { yaw: 2, pitch: 1.5, settleRate: 14 } }".to_string(),
            ViewmodelMotionDescriptor {
                look_lag: Some(On(ViewmodelLookLag {
                    yaw: 2.0,
                    pitch: 1.5,
                    settle_rate: 14.0,
                })),
                ..none
            },
        ),
        (
            format!("{{ fireKick: {{ {fields}, tension: 18 }} }}"),
            ViewmodelMotionDescriptor {
                fire_kick: Some(On(ViewmodelKick {
                    pose: moved,
                    tension: 18.0,
                })),
                ..none
            },
        ),
        (
            format!("{{ landingKick: {{ {fields}, tension: 12 }} }}"),
            ViewmodelMotionDescriptor {
                landing_kick: Some(On(ViewmodelKick {
                    pose: moved,
                    tension: 12.0,
                })),
                ..none
            },
        ),
        (
            format!("{{ reloadDip: {{ {fields}, easeIn: 0.3, easeOut: 0.4 }} }}"),
            ViewmodelMotionDescriptor {
                reload_dip: Some(On(ViewmodelReloadDip {
                    pose: moved,
                    ease_in: 0.3,
                    ease_out: 0.4,
                })),
                ..none
            },
        ),
        (
            format!("{{ idleDrift: {{ {fields}, frequency: 0.25 }} }}"),
            ViewmodelMotionDescriptor {
                idle_drift: Some(On(ViewmodelIdleDrift {
                    pose: moved,
                    frequency: 0.25,
                })),
                ..none
            },
        ),
    ] {
        assert_eq!(same_motion(&body), Some(expected), "{body}");
    }
}

#[test]
fn motion_defaults_omitted_fields_and_keeps_absent_what_another_source_fills() {
    let motion = same_motion(
        "{ lowered: {}, vault: { easeOut: 0.2 }, lookLag: { settleRate: 1 }, \
         fireKick: { rotation: { pitch: 1 }, tension: 1 }, reloadDip: { positionFromCenter: {} }, \
         idleDrift: { frequency: 1 } }",
    )
    .unwrap();
    assert_eq!(motion.lowered, Some(On(ViewmodelMotionPose::default())));
    assert_eq!(
        motion.vault,
        Some(On(ViewmodelVaultShares {
            ease_in: None,
            ease_out: Some(0.2),
        }))
    );
    assert_eq!(
        motion.look_lag,
        Some(On(ViewmodelLookLag {
            yaw: 0.0,
            pitch: 0.0,
            settle_rate: 1.0,
        }))
    );
    assert_eq!(
        motion.fire_kick,
        Some(On(ViewmodelKick {
            pose: pose([0.0; 3], [0.0, 1.0, 0.0]),
            tension: 1.0,
        }))
    );
    assert_eq!(motion.landing_kick, None);
    assert_eq!(
        motion.reload_dip,
        Some(On(ViewmodelReloadDip {
            pose: ViewmodelMotionPose::default(),
            ease_in: ViewmodelReloadDip::DEFAULT_SHARE,
            ease_out: ViewmodelReloadDip::DEFAULT_SHARE,
        }))
    );
    assert_eq!(
        same_motion("{ vault: {} }").unwrap().vault,
        Some(On(ViewmodelVaultShares::default()))
    );
    // Only a pose with neither half authored is the `lowered` one, so an empty
    // half still counts as authored.
    for (body, position_from_center) in [
        ("{ quickMelee: {} }", None),
        (
            "{ quickMelee: { positionFromCenter: {} } }",
            Some(ViewmodelMotionOffset::default()),
        ),
    ] {
        assert_eq!(
            same_motion(body).unwrap().quick_melee,
            Some(On(ViewmodelQuickMelee {
                position_from_center,
                ..Default::default()
            })),
            "{body}"
        );
    }
}

#[test]
fn motion_false_turns_each_group_off_and_null_reads_as_omitted() {
    assert_eq!(
        same_motion(
            "{ lowered: false, vault: false, quickMelee: false, lookLag: false, fireKick: false, \
             landingKick: false, reloadDip: false, idleDrift: false }"
        ),
        Some(ViewmodelMotionDescriptor {
            lowered: Some(Off),
            vault: Some(Off),
            quick_melee: Some(Off),
            look_lag: Some(Off),
            fire_kick: Some(Off),
            landing_kick: Some(Off),
            reload_dip: Some(Off),
            idle_drift: Some(Off),
        })
    );
    assert_eq!(
        same_motion("{ lowered: null, vault: { easeIn: null } }"),
        Some(ViewmodelMotionDescriptor {
            vault: Some(On(ViewmodelVaultShares::default())),
            ..Default::default()
        })
    );
    assert_eq!(same_motion("null"), None);
}

#[test]
fn motion_false_in_either_runtime_stops_a_default_that_an_omitted_group_inherits() {
    let mod_default = same_motion(
        "{ lookLag: { yaw: 1.5, pitch: 1, settleRate: 14 }, fireKick: { tension: 18 } }",
    );
    let weapon = same_motion("{ lookLag: false, vault: null }");
    let resolved = postretro_foundation::resolve_viewmodel_motion(
        mod_default.as_ref(),
        None,
        weapon.as_ref(),
        None,
    );
    assert_eq!(resolved.look_lag, ViewmodelMotionGroup::Off);
    assert_eq!(
        Some(resolved.fire_kick),
        mod_default.unwrap().fire_kick,
        "a group the weapon omits is the mod default's"
    );
    assert_eq!(
        resolved.vault,
        On(ViewmodelVaultShares::default()),
        "and the engine's where no tier sets it"
    );
}

#[test]
fn motion_accepts_every_range_endpoint_in_both_runtimes() {
    let motion = same_motion(
        "{ lowered: { rotation: { yaw: -180, pitch: 180, roll: -180 } }, \
         vault: { easeIn: 0, easeOut: 0.5 }, quickMelee: { easeIn: 0.5, easeOut: 0.5 }, \
         lookLag: { yaw: 0, pitch: 90, settleRate: 0.1 }, \
         fireKick: { tension: 0.1 }, landingKick: { tension: 240 }, \
         reloadDip: { easeIn: 0, easeOut: 1 }, idleDrift: { frequency: 10 } }",
    )
    .unwrap();
    assert_eq!(
        motion.lowered,
        Some(On(pose([0.0; 3], [-180.0, 180.0, -180.0])))
    );
    assert!(matches!(motion.reload_dip, Some(On(dip)) if dip.ease_out == 1.0));
    // An authored 0.8 beside the default 0.2 fills the reload exactly.
    same_motion("{ reloadDip: { easeIn: 0.8 }, lookLag: { settleRate: 240 } }");
    // The widened f32 ceiling is the last position that stays finite.
    let far = same_motion("{ lowered: { positionFromCenter: { up: 3.4028234663852886e38 } } }");
    assert_eq!(
        far.unwrap().lowered,
        Some(On(pose([0.0, f32::MAX, 0.0], [0.0; 3])))
    );
}

#[test]
fn motion_rejects_unknown_keys_at_every_level_naming_them() {
    for (body, expected) in [
        (
            "{ lookLagg: false }",
            "`@.lookLagg` is not a motion group; expected lowered, vault, quickMelee, lookLag, fireKick, landingKick, reloadDip or idleDrift",
        ),
        (
            "{ lowered: { rotaton: {} } }",
            "`@.lowered.rotaton` is not a lowered field; expected positionFromCenter or rotation",
        ),
        (
            "{ lowered: { rotation: { pich: 1 } } }",
            "`@.lowered.rotation.pich` is not a rotation field; expected yaw, pitch or roll",
        ),
        (
            "{ lowered: { positionFromCenter: { down: 1 } } }",
            "`@.lowered.positionFromCenter.down` is not a position field; expected right, up or forward",
        ),
        (
            "{ vault: { easeInOut: 0.1 } }",
            "`@.vault.easeInOut` is not a vault field; expected easeIn or easeOut",
        ),
        (
            "{ quickMelee: { tension: 14 } }",
            "`@.quickMelee.tension` is not a quick melee field; expected positionFromCenter, rotation, easeIn or easeOut",
        ),
        (
            "{ lookLag: { roll: 1, settleRate: 14 } }",
            "`@.lookLag.roll` is not a look lag field; expected yaw, pitch or settleRate",
        ),
        (
            "{ fireKick: { settleRate: 14 } }",
            "`@.fireKick.settleRate` is not a kick field; expected positionFromCenter, rotation or tension",
        ),
        (
            "{ landingKick: { rotation: { pich: 1 }, tension: 14 } }",
            "`@.landingKick.rotation.pich` is not a rotation field; expected yaw, pitch or roll",
        ),
        (
            "{ reloadDip: { tension: 14 } }",
            "`@.reloadDip.tension` is not a reload dip field; expected positionFromCenter, rotation, easeIn or easeOut",
        ),
        (
            "{ idleDrift: { freqency: 1 } }",
            "`@.idleDrift.freqency` is not a drift field; expected positionFromCenter, rotation or frequency",
        ),
    ] {
        assert_same_rejection(body, expected);
    }
}

#[test]
fn motion_rejects_every_out_of_range_value_naming_its_path() {
    let position = "must be finite in [-3.4028234663852886e38, 3.4028234663852886e38]";
    let angle = "must be finite in [-180, 180]";
    let rate = "must be finite in [0.1, 240]";
    let mut cases = Vec::new();
    for (group, rest) in [
        ("lowered", ""),
        ("quickMelee", ""),
        ("fireKick", ", tension: 18"),
        ("landingKick", ", tension: 18"),
        ("reloadDip", ""),
        ("idleDrift", ", frequency: 1"),
    ] {
        for axis in ["right", "up", "forward"] {
            for value in ["1e39", "Infinity"] {
                cases.push((
                    format!("{group}: {{ positionFromCenter: {{ {axis}: {value} }}{rest} }}"),
                    format!("{group}.positionFromCenter.{axis}"),
                    position,
                    value,
                ));
            }
        }
        for axis in ["yaw", "pitch", "roll"] {
            for value in ["180.5", "-180.5", "NaN"] {
                cases.push((
                    format!("{group}: {{ rotation: {{ {axis}: {value} }}{rest} }}"),
                    format!("{group}.rotation.{axis}"),
                    angle,
                    value,
                ));
            }
        }
    }
    let mut scalar = |group: &str, field: &str, rest: &str, range, values: &[&'static str]| {
        for &value in values {
            cases.push((
                format!("{group}: {{ {field}: {value}{rest} }}"),
                format!("{group}.{field}"),
                range,
                value,
            ));
        }
    };
    for field in ["easeIn", "easeOut"] {
        let half = "must be finite in [0, 0.5]";
        scalar("vault", field, "", half, &["-0.1", "0.51", "NaN"]);
        scalar("quickMelee", field, "", half, &["-0.1", "0.51", "NaN"]);
        let whole = "must be finite in [0, 1]";
        scalar("reloadDip", field, "", whole, &["-0.1", "1.1", "Infinity"]);
    }
    for field in ["yaw", "pitch"] {
        let trail = "must be finite in [0, 90]";
        scalar("lookLag", field, ", settleRate: 14", trail, &["-1", "90.5"]);
    }
    scalar("lookLag", "settleRate", "", rate, &["0", "0.09", "240.5"]);
    scalar("fireKick", "tension", "", rate, &["0", "240.5", "Infinity"]);
    scalar("landingKick", "tension", "", rate, &["-1", "240.5"]);
    let frequency = "must be finite in (0, 10]";
    scalar(
        "idleDrift",
        "frequency",
        "",
        frequency,
        &["0", "-1", "10.5"],
    );

    for (body, path, range, value) in cases {
        let shown = match value {
            "Infinity" => "inf",
            "1e39" => "1e39",
            other => other,
        };
        assert_same_rejection(
            &format!("{{ {body} }}"),
            &format!("`@.{path}` {range}, got {shown}"),
        );
    }
}

#[test]
fn motion_rejects_missing_rates_and_reload_shares_past_one() {
    for (body, expected) in [
        (
            "{ lookLag: { yaw: 2 } }",
            "`@.lookLag.settleRate` is required",
        ),
        ("{ fireKick: {} }", "`@.fireKick.tension` is required"),
        (
            "{ landingKick: { tension: null } }",
            "`@.landingKick.tension` is required",
        ),
        ("{ idleDrift: {} }", "`@.idleDrift.frequency` is required"),
        (
            "{ reloadDip: { easeIn: 0.75, easeOut: 0.5 } }",
            "`@.reloadDip.easeIn` plus `@.reloadDip.easeOut` must be at most 1, got 1.25",
        ),
    ] {
        assert_same_rejection(body, expected);
    }
}

#[test]
fn motion_rejects_values_of_the_wrong_type() {
    for (js, lua, expected) in [
        ("false", "false", "`@` must be an object"),
        ("[]", "{ 1 }", "`@` must be an object"),
        ("() => ({})", "function() end", "`@` must be an object"),
        (
            "{ lowered: true }",
            "{ lowered = true }",
            "`@.lowered` cannot be `true`; author its fields to set it, `false` to turn it off, or omit it to inherit",
        ),
        (
            "{ lookLag: 3 }",
            "{ lookLag = 3 }",
            "`@.lookLag` must be an object or `false`",
        ),
        (
            "{ vault: [0.1, 0.1] }",
            "{ vault = { 0.1, 0.1 } }",
            "`@.vault` must be an object or `false`",
        ),
        (
            "{ fireKick: () => {} }",
            "{ fireKick = function() end }",
            "`@.fireKick` must be an object or `false`",
        ),
        (
            "{ lowered: { rotation: false } }",
            "{ lowered = { rotation = false } }",
            "`@.lowered.rotation` must be an object",
        ),
        (
            "{ reloadDip: { positionFromCenter: [0, 1, 0] } }",
            "{ reloadDip = { positionFromCenter = { 0, 1, 0 } } }",
            "`@.reloadDip.positionFromCenter` must be an object",
        ),
        (
            "{ lookLag: { yaw: '2', settleRate: 14 } }",
            "{ lookLag = { yaw = '2', settleRate = 14 } }",
            "`@.lookLag.yaw` must be a number",
        ),
        (
            "{ vault: { easeIn: false } }",
            "{ vault = { easeIn = false } }",
            "`@.vault.easeIn` must be a number",
        ),
    ] {
        assert_rejects(js, lua, expected);
    }
}

#[test]
fn motion_rejects_inherited_fields_at_every_level_naming_them() {
    for (js, lua, expected) in [
        (
            "Object.create({ lowered: false })",
            "setmetatable({}, { __index = { lowered = false } })",
            "`@.lowered` is inherited; author it directly on `@`",
        ),
        (
            "{ lookLag: Object.assign(Object.create({ yaw: 2 }), { settleRate: 14 }) }",
            "{ lookLag = setmetatable({ settleRate = 14 }, { __index = { yaw = 2 } }) }",
            "`@.lookLag.yaw` is inherited; author it directly on `@.lookLag`",
        ),
        (
            "{ lowered: { rotation: Object.create({ pitch: 1 }) } }",
            "{ lowered = { rotation = setmetatable({}, { __index = { pitch = 1 } }) } }",
            "`@.lowered.rotation.pitch` is inherited; author it directly on `@.lowered.rotation`",
        ),
    ] {
        assert_rejects(js, lua, expected);
    }

    let message = |reason: &str| {
        DescriptorError::InvalidShape {
            reason: reason.to_string(),
        }
        .to_string()
    };
    for out in weapon_pair(
        &format!("Object.assign(Object.create({{ viewmodelMotion: {{}} }}), {{ {JS_WEAPON} }})"),
        &format!("setmetatable({{ {LUA_WEAPON} }}, {{ __index = {{ viewmodelMotion = {{}} }} }})"),
    ) {
        assert_eq!(
            out.unwrap_err().to_string(),
            message(
                "`components.weapon.viewmodelMotion` is inherited; author it directly on `components.weapon`"
            )
        );
    }
    for out in manifest_pair(
        "Object.create({ defaultViewmodelMotion: {} })",
        "setmetatable({}, { __index = { defaultViewmodelMotion = {} } })",
    ) {
        assert_eq!(
            out.unwrap_err().to_string(),
            message("`defaultViewmodelMotion` is inherited; author it directly on the manifest")
        );
    }
}
