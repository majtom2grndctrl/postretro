// Tests: declared material glow and a projectile light's `followGlow`, authored
// with the real SDK builders. Every case runs in QuickJS and Luau, which must
// agree on the descriptor or on the message.
// See: context/lib/scripting.md §1 (parser twins) · §7

use super::super::*;

mod nested_charge;
mod values;
mod visual_heat;

const SHOT: &str = r#"primary: { trigger: "press", recoveryMs: 180, steps: [{ kind: "shot" }] }"#;
const CHARGED: &str = r#"primary: { trigger: "press", recoveryMs: 180, steps: [{ kind: "shot" }], charge: { minMs: 0, fullMs: 500 } }"#;
const HEAT: &str =
    r#"resource: { kind: "heat", heatPerShot: 10, overheatAt: 100, coolPerSecond: 20 }"#;
const CELL: &str =
    r#"resource: { kind: "cell", capacity: 100, costPerShot: 10, regenPerSecond: 20 }"#;

/// The Luau spelling of a JS body that uses only plain keys, numbers, strings,
/// booleans, `null`, arrays and local constants.
fn to_lua(js: &str) -> String {
    js.replace("const ", "local ")
        .replace(": ", " = ")
        .replace('[', "{")
        .replace(']', "}")
        .replace("null", "nil")
        .replace("Infinity", "math.huge")
        .replace("NaN", "(0/0)")
}

/// `js` and `lua` are whole script bodies returning an entity. A weapon error
/// also names the entity; that much is dropped, so every surface compares alike.
fn parse_pair(js: &str, lua: &str) -> [Result<EntityTypeDescriptor, String>; 2] {
    let runtime = rquickjs::Runtime::new().unwrap();
    let context = rquickjs::Context::full(&runtime).unwrap();
    let bare = |error: DescriptorError| error.to_string().replace("descriptor `glower`: ", "");
    let from_js = context.with(|ctx| {
        crate::quickjs::evaluate_prelude(&ctx).unwrap();
        let value: JsValue = ctx
            .eval(format!("(() => {{ {js} }})()"))
            .unwrap_or_else(|error| panic!("JS threw {error}: {:?}\n{js}", ctx.catch()));
        entity_descriptor_from_js(&ctx, value).map_err(bare)
    });
    let vm = mlua::Lua::new();
    crate::luau_prelude::evaluate_prelude(&vm, None).unwrap();
    let value = vm
        .load(lua)
        .eval()
        .unwrap_or_else(|error| panic!("Luau threw {error}\n{lua}"));
    let from_lua = entity_descriptor_from_lua(value).map_err(bare);
    [from_js, from_lua]
}

fn entity(components: &str) -> String {
    format!(r#"return defineEntity({{ canonicalName: "glower", components: {{ {components} }} }})"#)
}

#[track_caller]
fn accepts(components: &str) -> EntityTypeDescriptor {
    let js = entity(components);
    let [from_js, from_lua] = parse_pair(&js, &to_lua(&js));
    let from_js = from_js.unwrap_or_else(|error| panic!("JS rejected {components}: {error}"));
    let from_lua = from_lua.unwrap_or_else(|error| panic!("Luau rejected {components}: {error}"));
    assert_eq!(
        from_js, from_lua,
        "JS and Luau parse {components} differently"
    );
    from_js
}

#[track_caller]
fn rejects(js: &str, lua: &str, expected: &str) {
    let expected = DescriptorError::InvalidShape {
        reason: expected.to_string(),
    }
    .to_string();
    let [from_js, from_lua] = parse_pair(js, lua);
    assert_eq!(from_js.expect_err(js), expected, "JS {js}");
    assert_eq!(from_lua.expect_err(lua), expected, "Luau {lua}");
}

fn weapon(fields: &str) -> String {
    format!("weapon: {{ damage: 12, range: 64, {fields} }}")
}

fn hitscan(fields: &str) -> String {
    weapon(&format!(r#"resolution: "hitscan", {SHOT}, {fields}"#))
}

fn projectile(visual: &str) -> String {
    format!("projectile: {{ speed: 20, radius: 0.1, lifetimeMs: 1000, visual: {{ {visual} }} }}")
}

fn launcher(visual: &str) -> String {
    weapon(&format!(
        r#"resolution: "projectile", {SHOT}, {}"#,
        projectile(visual)
    ))
}

fn mesh(glow: &str) -> String {
    format!(r#"mesh: {{ model: "drone.gltf", glow: {glow} }}"#)
}

/// A place a plain glow is legal: its path, the components holding `glow`
/// there, and how to read it back.
type Surface = (
    &'static str,
    fn(&str) -> String,
    fn(EntityTypeDescriptor) -> Option<GlowDescriptor>,
);

const SURFACES: [Surface; 4] = [
    ("components.mesh.glow", mesh, |entity| {
        entity.mesh.unwrap().glow
    }),
    (
        "components.mesh.animations.idle.glow",
        |glow| {
            format!(
                r#"mesh: {{ model: "drone.gltf", defaultState: "idle", animations: {{ idle: {{ clip: "idle", glow: {glow} }} }} }}"#
            )
        },
        |entity| entity.mesh.unwrap().animations["idle"].glow.clone(),
    ),
    (
        "components.weapon.projectile.visual.body.glow",
        |glow| {
            launcher(&format!(
                r#"body: {{ kind: "model", model: "rocket.gltf", glow: {glow} }}"#
            ))
        },
        |entity| {
            let projectile = entity.weapon.unwrap().projectile.unwrap();
            projectile.visual.body.glow().cloned()
        },
    ),
    (
        "components.weapon.modes[1].projectile.visual.body.glow",
        |glow| {
            let shell = projectile(&format!(
                r#"body: {{ kind: "model", model: "shell.gltf", glow: {glow} }}"#
            ));
            hitscan(&format!(
                r#"modes: [defineAttackMode("beam", {{ rangeScale: 0.5 }}), defineAttackMode("shell", {{ {shell} }})]"#
            ))
        },
        |entity| {
            let mode = entity.weapon.unwrap().modes.remove(1);
            mode.projectile.unwrap().visual.body.glow().cloned()
        },
    ),
];

fn level(strength: f32, color: [f32; 3]) -> GlowLevel {
    GlowLevel { strength, color }
}

fn curve(
    period_ms: f32,
    strength: &[f32],
    play_count: Option<u32>,
    color: [f32; 3],
) -> GlowDescriptor {
    GlowDescriptor::Curve(GlowCurve {
        period_ms,
        strength: strength.into(),
        play_count,
        color,
    })
}

const WHITE: [f32; 3] = [1.0; 3];

/// Every plain form, with what it parses to.
fn plain_forms() -> Vec<(&'static str, GlowDescriptor)> {
    let pattern = [0.95, 0.40, 1.00, 0.72, 0.15, 0.88, 0.30, 0.65];
    vec![
        (
            "glow.steady({ strength: 0.5 })",
            GlowDescriptor::Steady(level(0.5, WHITE)),
        ),
        (
            "glow.steady({ strength: 0, color: [1, 0.5, 0] })",
            GlowDescriptor::Steady(level(0.0, [1.0, 0.5, 0.0])),
        ),
        (
            "glow.flicker({ min: 0, max: 1, rate: 4 })",
            curve(250.0, &pattern, None, WHITE),
        ),
        (
            "glow.flicker({ min: 1, max: 0, rate: 0.5, color: [0, 0, 1] })",
            curve(2000.0, &pattern, None, [0.0, 0.0, 1.0]),
        ),
        (
            "glow.curve({ periodMs: 800, strength: [0, 2, 0.5] })",
            curve(800.0, &[0.0, 2.0, 0.5], None, WHITE),
        ),
        (
            "glow.curve({ periodMs: 800, strength: [3], playCount: 2, color: [0, 1, 0] })",
            curve(800.0, &[3.0], Some(2), [0.0, 1.0, 0.0]),
        ),
    ]
}

#[test]
fn every_plain_glow_parses_alike_everywhere_it_is_legal() {
    for (form, expected) in plain_forms() {
        for (path, components, read) in SURFACES {
            let parsed = read(accepts(&components(form)));
            assert_eq!(parsed.as_ref(), Some(&expected), "{path} {form}");
        }
        let weapon = accepts(&hitscan(&format!("glow: {form}"))).weapon.unwrap();
        assert_eq!(weapon.glow, Some(UnchargedGlow::Plain(expected).into()));
    }
}

// The pulse is a sampled sine: 17 samples, the last closing the loop.
#[test]
fn a_pulse_swings_between_its_bounds_and_closes_its_loop() {
    let parsed = accepts(&mesh(
        "glow.pulse({ min: 0.2, max: 1.2, periodMs: 1500, color: [1, 0, 0] })",
    ));
    let Some(GlowDescriptor::Curve(pulse)) = parsed.mesh.unwrap().glow else {
        panic!("a pulse lowers to a curve");
    };
    assert_eq!(
        (pulse.period_ms, pulse.play_count, pulse.color),
        (1500.0, None, [1.0, 0.0, 0.0])
    );
    assert_eq!(pulse.strength.len(), 17);
    for (index, expected) in [(0, 0.7), (4, 1.2), (8, 0.7), (12, 0.2), (16, 0.7)] {
        assert!(
            (pulse.strength[index] - expected).abs() < 1.0e-6,
            "sample {index} is {}, not {expected}",
            pulse.strength[index]
        );
    }
}

#[test]
fn an_omitted_or_null_glow_declares_none_unlike_strength_0() {
    for (path, components, read) in SURFACES {
        assert_eq!(read(accepts(&components("null"))), None, "{path}");
    }
    let bare = accepts(&hitscan("glow: null")).weapon.unwrap();
    assert_eq!(bare.glow, None);
    // An absent optional field reads as its default.
    let absent = "glow.curve({ periodMs: 5, strength: [1], playCount: null, color: null })";
    assert_eq!(
        accepts(&mesh(absent)).mesh.unwrap().glow,
        Some(curve(5.0, &[1.0], None, WHITE))
    );
}

#[test]
fn weapon_state_glows_parse_alike_on_a_weapon_with_the_state_they_follow() {
    let white = |strength| level(strength, WHITE);
    let heat = accepts(&hitscan(&format!(
        "{HEAT}, glow: glow.byHeat({{ cold: {{ strength: 0.1 }}, hot: {{ strength: 2, color: [1, 0.2, 0] }}, \
         overheated: glow.flicker({{ min: 0, max: 1, rate: 2 }}) }})"
    )));
    let Some(WeaponGlowDescriptor {
        uncharged:
            UnchargedGlow::ByHeat {
                cold,
                hot,
                overheated: Some(GlowDescriptor::Curve(overheated)),
            },
        full: None,
    }) = heat.weapon.unwrap().glow
    else {
        panic!("byHeat keeps its three parts");
    };
    assert_eq!((cold, hot), (white(0.1), level(2.0, [1.0, 0.2, 0.0])));
    assert_eq!(
        (overheated.period_ms, overheated.strength.len()),
        (500.0, 8)
    );

    let plain_heat = accepts(&hitscan(&format!(
        "{HEAT}, glow: glow.byHeat({{ cold: {{ strength: 0 }}, hot: {{ strength: 1 }} }})"
    )));
    assert_eq!(
        plain_heat.weapon.unwrap().glow,
        Some(
            UnchargedGlow::ByHeat {
                cold: white(0.0),
                hot: white(1.0),
                overheated: None,
            }
            .into()
        )
    );
    let cell = accepts(&hitscan(&format!(
        "{CELL}, glow: glow.byCell({{ empty: {{ strength: 0 }}, full: {{ strength: 1 }} }})"
    )));
    assert_eq!(
        cell.weapon.unwrap().glow,
        Some(
            UnchargedGlow::ByCell {
                empty: white(0.0),
                full: white(1.0),
            }
            .into()
        )
    );

    // Charge on the weapon's own lane, or on a lane of any mode it lists.
    let by_charge = "glow: glow.byCharge({ idle: { strength: 0.5 }, full: { strength: 3 } })";
    let expected = Some(WeaponGlowDescriptor {
        uncharged: UnchargedGlow::Plain(GlowDescriptor::Steady(white(0.5))),
        full: Some(white(3.0)),
    });
    for fields in [
        format!("{CHARGED}, {by_charge}"),
        format!(
            "{SHOT}, {}, {by_charge}",
            CHARGED.replace("primary", "secondary")
        ),
        format!(r#"{SHOT}, modes: [defineAttackMode("lance", {{ {CHARGED} }})], {by_charge}"#),
    ] {
        let parsed = accepts(&weapon(&format!(r#"resolution: "hitscan", {fields}"#)));
        assert_eq!(parsed.weapon.unwrap().glow, expected, "{fields}");
    }
}

#[test]
fn a_weapon_state_glow_is_refused_without_the_state_it_follows() {
    let by_heat = "glow: glow.byHeat({ cold: { strength: 0 }, hot: { strength: 1 } })";
    let by_cell = "glow: glow.byCell({ empty: { strength: 0 }, full: { strength: 1 } })";
    let by_charge = "glow: glow.byCharge({ idle: { strength: 0 }, full: { strength: 1 } })";
    for (fields, expected) in [
        (
            by_heat.to_string(),
            "`components.weapon.glow` is `glow.byHeat`, which needs a `heat` resource in `components.weapon.resource`, or `visualHeat` in the glow for a weapon without one",
        ),
        (
            format!("{CELL}, {by_heat}"),
            "`components.weapon.glow` is `glow.byHeat`, which needs a `heat` resource in `components.weapon.resource`, or `visualHeat` in the glow for a weapon without one",
        ),
        (
            by_cell.to_string(),
            "`components.weapon.glow` is `glow.byCell`, which needs a `cell` resource in `components.weapon.resource`",
        ),
        (
            format!("{HEAT}, {by_cell}"),
            "`components.weapon.glow` is `glow.byCell`, which needs a `cell` resource in `components.weapon.resource`",
        ),
        (
            format!(r#"modes: [defineAttackMode("beam", {{ rangeScale: 0.5 }})], {by_charge}"#),
            "`components.weapon.glow` is `glow.byCharge`, which needs `charge` on a `primary` or `secondary` of the weapon or of one of its `modes`",
        ),
    ] {
        let js = entity(&hitscan(&fields));
        rejects(&js, &to_lua(&js), expected);
    }
}

#[test]
fn a_weapon_state_glow_is_refused_everywhere_but_on_a_weapon() {
    for (kind, form) in [
        (
            "byHeat",
            "glow.byHeat({ cold: { strength: 0 }, hot: { strength: 1 } })",
        ),
        (
            "byCharge",
            "glow.byCharge({ idle: { strength: 0 }, full: { strength: 1 } })",
        ),
        (
            "byCell",
            "glow.byCell({ empty: { strength: 0 }, full: { strength: 1 } })",
        ),
    ] {
        let expected = |path: &str| {
            format!(
                "`{path}` is `glow.{kind}`, which follows a weapon's own state and is legal only as `components.weapon.glow`; use `glow.steady`, `glow.pulse`, `glow.flicker` or `glow.curve`"
            )
        };
        for (path, components, _) in SURFACES {
            let js = entity(&components(form));
            rejects(&js, &to_lua(&js), &expected(path));
        }
        let nested = entity(&hitscan(&format!(
            "{HEAT}, glow: glow.byHeat({{ cold: {{ strength: 0 }}, hot: {{ strength: 1 }}, overheated: {form} }})"
        )));
        rejects(
            &nested,
            &to_lua(&nested),
            &expected("components.weapon.glow.overheated"),
        );
    }
}

#[test]
fn an_inherited_glow_is_refused_rather_than_read() {
    let expected = "`components.mesh.glow` is inherited; author it directly on `components.mesh`";
    rejects(
        r#"const mesh = Object.create({ glow: glow.steady({ strength: 1 }) }); mesh.model = "a.gltf";
           return { components: { mesh } };"#,
        r#"local mesh = setmetatable({ model = "a.gltf" }, { __index = { glow = glow.steady({ strength = 1 }) } })
           return { components = { mesh = mesh } }"#,
        expected,
    );
    rejects(
        r#"const base = Object.create({ strength: 1 }); base.kind = "steady";
           return { components: { mesh: { model: "a.gltf", glow: base } } };"#,
        r#"local base = setmetatable({ kind = "steady" }, { __index = { strength = 1 } })
           return { components = { mesh = { model = "a.gltf", glow = base } } }"#,
        "`components.mesh.glow.strength` is inherited; author it directly on `components.mesh.glow`",
    );
}

const LIGHT: &str = "color: [1, 0.5, 0.2], intensity: 2, falloffRange: 6";
const GLOWING_BODY: &str =
    r#"body: { kind: "model", model: "rocket.gltf", glow: glow.steady({ strength: 1 }) }"#;
const DULL_BODY: &str = r#"body: { kind: "model", model: "rocket.gltf" }"#;
const SPRITE_BODY: &str = r#"body: { kind: "sprite", sprite: "bolt.png" }"#;

#[test]
fn a_projectile_light_follows_only_a_body_that_glows() {
    for (visual, follows) in [
        (
            format!("{GLOWING_BODY}, light: {{ {LIGHT}, followGlow: true }}"),
            true,
        ),
        (
            format!("{GLOWING_BODY}, light: {{ {LIGHT}, followGlow: false }}"),
            false,
        ),
        (
            format!("{GLOWING_BODY}, light: {{ {LIGHT}, followGlow: null }}"),
            false,
        ),
        (format!("{GLOWING_BODY}, light: {{ {LIGHT} }}"), false),
        (
            format!("{DULL_BODY}, light: {{ {LIGHT}, followGlow: false }}"),
            false,
        ),
        (
            format!("{SPRITE_BODY}, light: {{ {LIGHT}, followGlow: false }}"),
            false,
        ),
    ] {
        let parsed = accepts(&launcher(&visual)).weapon.unwrap().projectile;
        assert_eq!(
            parsed.unwrap().visual.light.unwrap().follow_glow,
            follows,
            "{visual}"
        );
    }
    for body in [DULL_BODY, SPRITE_BODY] {
        let visual = format!("{body}, light: {{ {LIGHT}, followGlow: true }}");
        let mode = hitscan(&format!(
            r#"modes: [defineAttackMode("shell", {{ {} }})]"#,
            projectile(&visual)
        ));
        for (owner, components) in [
            ("components.weapon.projectile", launcher(&visual)),
            ("components.weapon.modes[0].projectile", mode),
        ] {
            let js = entity(&components);
            rejects(
                &js,
                &to_lua(&js),
                &format!(
                    "`{owner}.visual.light.followGlow` needs a glow to follow: give the projectile a `model` body with `{owner}.visual.body.glow`"
                ),
            );
        }
    }
    let js = entity(&launcher(&format!(
        "{GLOWING_BODY}, light: {{ {LIGHT}, followGlow: 1 }}"
    )));
    rejects(
        &js,
        &to_lua(&js),
        "`components.weapon.projectile.visual.light.followGlow` must be a boolean",
    );
}

#[test]
fn a_sprite_body_takes_no_glow() {
    let js = entity(&launcher(
        r#"body: { kind: "sprite", sprite: "bolt.png", glow: glow.steady({ strength: 1 }) }"#,
    ));
    rejects(
        &js,
        &to_lua(&js),
        "`components.weapon.projectile.visual.body.glow` needs a `model` body; a sprite body has no glowing material",
    );
}

// A steering variant is the same activity turned, so it keeps its base's glow.
#[test]
fn a_travel_variant_inherits_its_base_states_glow_unless_it_has_its_own() {
    let parsed = accepts(
        r#"mesh: { model: "drone.gltf", defaultState: "run", animations: {
            run: { clip: "run", glow: glow.steady({ strength: 2 }) },
            run_left: { clip: "run_left" },
            run_right: { clip: "run_right", glow: glow.steady({ strength: 0 }) },
            idle: { clip: "idle" } } }"#,
    );
    let states = parsed.mesh.unwrap().animations;
    let steady = |strength| Some(GlowDescriptor::Steady(level(strength, WHITE)));
    assert_eq!(states["run_left"].glow, steady(2.0));
    assert_eq!(states["run_right"].glow, steady(0.0));
    assert_eq!(states["idle"].glow, None);
}

/// The message a builder call throws in QuickJS and in Luau. Panics if either
/// runtime lets the call return.
#[track_caller]
fn builder_errors(call: &str) -> [String; 2] {
    let runtime = rquickjs::Runtime::new().unwrap();
    let context = rquickjs::Context::full(&runtime).unwrap();
    let from_js = context.with(|ctx| {
        crate::quickjs::evaluate_prelude(&ctx).unwrap();
        ctx.eval::<Option<String>, _>(format!(
            "(() => {{ try {{ {call}; return null; }} catch (error) {{ return error.message; }} }})()"
        ))
        .unwrap()
        .unwrap_or_else(|| panic!("JS accepted {call}"))
    });
    let vm = mlua::Lua::new();
    crate::luau_prelude::evaluate_prelude(&vm, None).unwrap();
    let from_lua = vm
        .load(to_lua(call))
        .exec()
        .expect_err("Luau accepted the call")
        .to_string();
    [from_js, from_lua]
}

#[test]
fn a_builder_refuses_the_fields_it_writes_itself() {
    for (call, builder, field) in [
        (
            r#"glow.steady({ strength: 1, kind: "curve" })"#,
            "steady",
            "kind",
        ),
        (
            r#"glow.curve({ periodMs: 1, strength: [1], kind: "steady" })"#,
            "curve",
            "kind",
        ),
        (
            r#"glow.byCell({ empty: { strength: 0 }, full: { strength: 1 }, kind: "byHeat" })"#,
            "byCell",
            "kind",
        ),
        (
            "glow.pulse({ min: 0, max: 1, periodMs: 10, samples: [9] })",
            "pulse",
            "samples",
        ),
        (
            "glow.flicker({ min: 0, max: 1, rate: 1, samples: [9] })",
            "flicker",
            "samples",
        ),
        // A built glow holds both; each runtime names the same one.
        (
            r#"glow.pulse({ min: 0, max: 1, periodMs: 10, samples: [9], kind: "pulse" })"#,
            "pulse",
            "kind",
        ),
    ] {
        let expected = format!("glow.{builder}: `{field}` is not a field; the builder writes it");
        for message in builder_errors(call) {
            assert!(message.contains(&expected), "{call}: {message}");
        }
    }
}

// The two runtimes spell the stray element differently, so each names it its
// own way; neither may drop it.
#[test]
fn a_stray_array_element_is_refused_rather_than_dropped() {
    let script = entity(&mesh("glow.steady({ strength: 1, STRAY })"));
    let [from_js, from_lua] = parse_pair(
        &script.replace("STRAY", "0: 2"),
        &to_lua(&script).replace("STRAY", "2"),
    );
    let refused = |reason: &str| {
        DescriptorError::InvalidShape {
            reason: reason.to_string(),
        }
        .to_string()
    };
    assert_eq!(
        from_js.expect_err("JS"),
        refused(
            "`components.mesh.glow.0` is not a `glow.steady` field; expected strength or color"
        )
    );
    assert_eq!(
        from_lua.expect_err("Luau"),
        refused(
            "`components.mesh.glow` must be a glow built with `glow.steady`, `glow.pulse`, `glow.flicker` or `glow.curve`"
        )
    );
}
