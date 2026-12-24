// Tests: every bad value inside a glow is refused by its full path, in both
// runtimes, beside the nearest value that is legal.

use super::*;

// Each case's `@` is the glow's own path, so every surface names it, and `%` is
// the builders legal there.
#[test]
fn a_bad_glow_value_is_refused_by_its_full_path_on_every_surface() {
    const BUILD: &str = "`glow.steady`, `glow.pulse`, `glow.flicker` or `glow.curve`";
    const BUILD_WEAPON: &str = "`glow.steady`, `glow.pulse`, `glow.flicker`, `glow.curve`, `glow.byHeat`, `glow.byCharge` or `glow.byCell`";
    let max = format!("{:e}", f64::from(f32::MAX));
    let least =
        |field: &str, got: &str| format!("`@.{field}` must be finite in [0, {max}], got {got}");
    let above =
        |field: &str, got: &str| format!("`@.{field}` must be finite in (0, {max}], got {got}");
    let color_shape = "`@.color` must be three linear channels: red, green, blue".to_string();
    let cases = [
        ("glow.steady({ strength: -0.1 })", least("strength", "-0.1")),
        (
            "glow.steady({ strength: Infinity })",
            least("strength", "inf"),
        ),
        ("glow.steady({ strength: NaN })", least("strength", "NaN")),
        (
            "glow.steady({ strength: true })",
            "`@.strength` must be a number".into(),
        ),
        ("glow.steady({})", "`@.strength` is required".into()),
        ("glow.steady()", "`@.strength` is required".into()),
        (
            "glow.steady({ strength: 1, colour: [1, 1, 1] })",
            "`@.colour` is not a `glow.steady` field; expected strength or color".into(),
        ),
        (
            "glow.steady({ strength: 1, color: [1, 1.5, 1] })",
            "`@.color[1]` must be finite in [0, 1], got 1.5".into(),
        ),
        (
            "glow.steady({ strength: 1, color: [1, 1, -0.5] })",
            "`@.color[2]` must be finite in [0, 1], got -0.5".into(),
        ),
        (
            r#"glow.steady({ strength: 1, color: [1, "x", 1] })"#,
            "`@.color[1]` must be a number".into(),
        ),
        (
            "glow.steady({ strength: 1, color: [1, 1] })",
            color_shape.clone(),
        ),
        (
            "glow.steady({ strength: 1, color: [1, 1, 1, 1] })",
            color_shape.clone(),
        ),
        (
            "glow.steady({ strength: 1, color: [] })",
            color_shape.clone(),
        ),
        (
            "glow.steady({ strength: 1, color: { x: 1, y: 1, z: 1 } })",
            color_shape,
        ),
        (
            "glow.pulse({ min: -1, max: 1, periodMs: 10 })",
            least("min", "-1"),
        ),
        (
            "glow.pulse({ min: 0, max: -1, periodMs: 10 })",
            least("max", "-1"),
        ),
        (
            "glow.pulse({ min: 0, periodMs: 10 })",
            "`@.max` is required".into(),
        ),
        (
            r#"glow.pulse({ min: "a", max: 1, periodMs: 10 })"#,
            "`@.min` must be a number".into(),
        ),
        (
            "glow.pulse({ min: 0, max: 1, periodMs: 0 })",
            above("periodMs", "0"),
        ),
        (
            "glow.pulse({ min: 0, max: 1, periodMs: -5 })",
            above("periodMs", "-5"),
        ),
        (
            "glow.pulse({ min: 0, max: 1 })",
            "`@.periodMs` is required".into(),
        ),
        (
            "glow.pulse({ min: 0, max: 1, periodMs: 10, playCount: 1 })",
            "`@.playCount` is not a `glow.pulse` field; expected min, max, periodMs or color"
                .into(),
        ),
        (
            "glow.flicker({ min: NaN, max: 1, rate: 1 })",
            least("min", "NaN"),
        ),
        (
            "glow.flicker({ min: 0, max: 1, rate: 0 })",
            above("rate", "0"),
        ),
        (
            "glow.flicker({ min: 0, max: 1, rate: Infinity })",
            above("rate", "inf"),
        ),
        (
            "glow.flicker({ min: 0, max: 1, periodMs: 10 })",
            "`@.periodMs` is not a `glow.flicker` field; expected min, max, rate or color".into(),
        ),
        (
            "glow.curve({ periodMs: 0, strength: [1] })",
            above("periodMs", "0"),
        ),
        (
            "glow.curve({ periodMs: 10 })",
            "`@.strength` is required".into(),
        ),
        (
            "glow.curve({ periodMs: 10, strength: [] })",
            "`@.strength` must hold at least one number".into(),
        ),
        (
            "glow.curve({ periodMs: 10, strength: 1 })",
            "`@.strength` must be a list of numbers".into(),
        ),
        (
            "glow.curve({ periodMs: 10, strength: [1, -2] })",
            least("strength[1]", "-2"),
        ),
        (
            "glow.curve({ periodMs: 10, strength: [Infinity] })",
            least("strength[0]", "inf"),
        ),
        (
            "glow.curve({ periodMs: 10, strength: [1, true] })",
            "`@.strength[1]` must be a number".into(),
        ),
        (
            "glow.curve({ periodMs: 10, strength: [1], playCount: 0 })",
            "`@.playCount` must be a whole number from 1 to 4294967295, got 0; omit it to loop"
                .into(),
        ),
        (
            "glow.curve({ periodMs: 10, strength: [1], playCount: 1.5 })",
            "`@.playCount` must be a whole number from 1 to 4294967295, got 1.5; omit it to loop"
                .into(),
        ),
        // Hand-written values the builders never return.
        (
            "{ strength: 1 }",
            "`@` must be a glow built with %; it has no `kind`".into(),
        ),
        (
            "{}",
            "`@` must be a glow built with %; it has no `kind`".into(),
        ),
        (
            "[]",
            "`@` must be a glow built with %; it has no `kind`".into(),
        ),
        ("true", "`@` must be a glow built with %".into()),
        ("[1]", "`@` must be a glow built with %".into()),
        (r#""steady""#, "`@` must be a glow built with %".into()),
        (
            r#"{ kind: "strobe" }"#,
            "`@.kind` names no glow, got \"strobe\"; build it with %".into(),
        ),
        (
            r#"{ kind: "pulse", min: 0, max: 1, periodMs: 10 }"#,
            "`@` must be built with `glow.pulse`, which samples its shape".into(),
        ),
        (
            r#"{ kind: "pulse", min: 0, max: 1, periodMs: 10, samples: [0, -1] }"#,
            least("samples[1]", "-1"),
        ),
    ];
    for (form, expected) in &cases {
        for (path, components, _) in SURFACES {
            let js = entity(&components(form));
            let expected = expected.replace('@', path).replace('%', BUILD);
            rejects(&js, &to_lua(&js), &expected);
        }
        let js = entity(&hitscan(&format!("glow: {form}")));
        let expected = expected
            .replace('@', "components.weapon.glow")
            .replace('%', BUILD_WEAPON);
        rejects(&js, &to_lua(&js), &expected);
    }
}

#[test]
fn a_bad_weapon_state_level_is_refused_by_its_path() {
    for (form, expected) in [
        (
            "glow.byHeat({ hot: { strength: 1 } })",
            "`@.cold` is required",
        ),
        (
            "glow.byHeat({ cold: 1, hot: { strength: 1 } })",
            "`@.cold` must be an object",
        ),
        (
            "glow.byHeat({ cold: { strength: 1 }, hot: {} })",
            "`@.hot.strength` is required",
        ),
        (
            "glow.byHeat({ cold: { strength: 1 }, hot: { strength: 1, rate: 2 } })",
            "`@.hot.rate` is not a glow level field; expected strength or color",
        ),
        (
            "glow.byHeat({ cold: { strength: 1 }, hot: { strength: 1, color: [2, 0, 0] } })",
            "`@.hot.color[0]` must be finite in [0, 1], got 2",
        ),
        (
            "glow.byHeat({ cold: { strength: 1 }, hot: { strength: 1 }, warm: { strength: 1 } })",
            "`@.warm` is not a `glow.byHeat` field; expected cold, hot, overheated or visualHeat",
        ),
        (
            "glow.byHeat({ cold: { strength: 1 }, hot: { strength: 1 }, overheated: { strength: 1 } })",
            "`@.overheated` must be a glow built with `glow.steady`, `glow.pulse`, `glow.flicker` or `glow.curve`; it has no `kind`",
        ),
        (
            "glow.byHeat({ cold: { strength: 1 }, hot: { strength: 1 }, overheated: glow.curve({ periodMs: 1, strength: [1, true] }) })",
            "`@.overheated.strength[1]` must be a number",
        ),
    ] {
        let js = entity(&hitscan(&format!("{HEAT}, glow: {form}")));
        rejects(
            &js,
            &to_lua(&js),
            &expected.replace('@', "components.weapon.glow"),
        );
    }
}
