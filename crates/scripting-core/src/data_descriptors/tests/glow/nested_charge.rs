// Tests: `glow.byCharge` whose `idle` is itself a glow, in both runtimes.

use postretro_foundation::PresentationEasing;
use postretro_foundation::data_descriptors::VisualHeat;

use super::*;

const IDLE: &str = "components.weapon.glow.idle";
const LEVELS: &str = "cold: { strength: 0 }, hot: { strength: 0.7 }";
const BY_CELL: &str = "glow.byCell({ empty: { strength: 0 }, full: { strength: 1 } })";
const PLAIN: &str = "`glow.steady`, `glow.pulse`, `glow.flicker`";

/// A charging weapon with `resource` whose glow builds from `idle`.
fn charging(resource: &str, idle: &str) -> String {
    weapon(&format!(
        r#"resolution: "hitscan", {CHARGED}, {resource} glow: glow.byCharge({{ idle: {idle}, full: {{ strength: 3 }} }})"#
    ))
}

#[track_caller]
fn refuses(resource: &str, idle: &str, expected: &str) {
    let js = entity(&charging(resource, idle));
    rejects(&js, &to_lua(&js), &expected.replace('@', IDLE));
}

#[test]
fn a_charge_builds_on_every_other_weapon_glow_alike() {
    let white = |strength| level(strength, WHITE);
    let heat = format!("{HEAT},");
    let mut forms: Vec<(&str, String, UnchargedGlow)> = plain_forms()
        .into_iter()
        .map(|(form, glow)| ("", form.to_string(), UnchargedGlow::Plain(glow)))
        .collect();
    forms.extend([
        (
            heat.as_str(),
            format!("glow.byHeat({{ {LEVELS} }})"),
            UnchargedGlow::ByHeat {
                cold: white(0.0),
                hot: white(0.7),
                overheated: None,
            },
        ),
        // The deepest a weapon's glow nests: a list, in a glow, in a glow, in a
        // glow.
        (
            heat.as_str(),
            format!(
                "glow.byHeat({{ {LEVELS}, overheated: glow.curve({{ periodMs: 800, strength: [0, 2] }}) }})"
            ),
            UnchargedGlow::ByHeat {
                cold: white(0.0),
                hot: white(0.7),
                overheated: Some(curve(800.0, &[0.0, 2.0], None, WHITE)),
            },
        ),
        (
            "",
            format!(
                "glow.byHeat({{ {LEVELS}, visualHeat: {{ heatPerShot: 12.5, hotAt: 100, coolPerSecond: 67, coolDelayMs: 250 }} }})"
            ),
            UnchargedGlow::ByVisualHeat {
                cold: white(0.0),
                hot: white(0.7),
                visual_heat: VisualHeat {
                    heat_per_shot: 12.5,
                    hot_at: 100.0,
                    cool_per_second: 67.0,
                    cool_delay_ms: 250.0,
                    easing: PresentationEasing::Linear,
                },
            },
        ),
    ]);
    let cell = format!("{CELL},");
    forms.push((
        &cell,
        BY_CELL.to_string(),
        UnchargedGlow::ByCell {
            empty: white(0.0),
            full: white(1.0),
        },
    ));
    for (resource, idle, uncharged) in forms {
        let parsed = accepts(&charging(resource, &idle)).weapon.unwrap().glow;
        let expected = WeaponGlowDescriptor {
            uncharged,
            full: Some(white(3.0)),
        };
        assert_eq!(parsed, Some(expected), "{idle}");
    }
}

#[test]
fn a_charge_cannot_build_on_a_charge() {
    let builders = format!("{PLAIN}, `glow.curve`, `glow.byHeat` or `glow.byCell`");
    let expected = format!(
        "`@` is `glow.byCharge`, but the glow it sits in already follows the charge; use a level, or a glow built with {builders}"
    );
    let mut idle = "{ strength: 0 }".to_string();
    // Past the depth the reader keeps, too.
    for _ in 0..6 {
        idle = format!("glow.byCharge({{ idle: {idle}, full: {{ strength: 1 }} }})");
        refuses("", &idle, &expected);
    }
    refuses(
        "",
        r#"{ kind: "glow" }"#,
        &format!("`@.kind` names no glow, got \"glow\"; build it with {builders}"),
    );
}

// The path is the inner glow's own, whichever half refuses it: the parse or
// the check against the weapon's state.
#[test]
fn a_nested_glow_is_refused_by_its_own_rules_at_its_own_path() {
    let heat = format!("{HEAT},");
    let cooling = "visualHeat: { heatPerShot: 1, hotAt: 1, coolPerSecond: 1 }";
    for (resource, idle, expected) in [
        (
            "",
            "glow.steady({ strength: 1, rate: 2 })".to_string(),
            "`@.rate` is not a `glow.steady` field; expected strength or color",
        ),
        (
            "",
            "glow.curve({ periodMs: 1, strength: [] })".to_string(),
            "`@.strength` must hold at least one number",
        ),
        (
            "",
            r#"{ kind: "pulse", min: 0, max: 1, periodMs: 10 }"#.to_string(),
            "`@` must be built with `glow.pulse`, which samples its shape",
        ),
        (
            "",
            "glow.flicker({ min: 0, max: 1 })".to_string(),
            "`@.rate` is required",
        ),
        (
            &heat,
            "glow.byHeat({ cold: { strength: 0 } })".to_string(),
            "`@.hot` is required",
        ),
        (
            &heat,
            format!(
                "glow.byHeat({{ {LEVELS}, overheated: glow.byCharge({{ idle: {{ strength: 0 }}, full: {{ strength: 1 }} }}) }})"
            ),
            "`@.overheated` is `glow.byCharge`, which follows a weapon's own state and is legal only as `components.weapon.glow`; use `glow.steady`, `glow.pulse`, `glow.flicker` or `glow.curve`",
        ),
        (
            "",
            format!(
                "glow.byHeat({{ {LEVELS}, visualHeat: {{ heatPerShot: 1, coolPerSecond: 1 }} }})"
            ),
            "`@.visualHeat.hotAt` is required",
        ),
        (
            "",
            format!(
                "glow.byHeat({{ {LEVELS}, overheated: glow.steady({{ strength: 1 }}), {cooling} }})"
            ),
            "`@.overheated` cannot sit beside `visualHeat`, which never overheats; remove one",
        ),
        (
            "",
            "glow.byCell({ empty: { strength: 0 } })".to_string(),
            "`@.full` is required",
        ),
        (
            "",
            format!("glow.byHeat({{ {LEVELS} }})"),
            "`@` is `glow.byHeat`, which needs a `heat` resource in `components.weapon.resource`, or `visualHeat` in the glow for a weapon without one",
        ),
        (
            &heat,
            format!("glow.byHeat({{ {LEVELS}, {cooling} }})"),
            "`@` is `glow.byHeat` with `visualHeat`, which is for a weapon without a `heat` resource; remove `visualHeat` to follow the one in `components.weapon.resource`",
        ),
        (
            &heat,
            BY_CELL.to_string(),
            "`@` is `glow.byCell`, which needs a `cell` resource in `components.weapon.resource`",
        ),
    ] {
        refuses(resource, &idle, expected);
    }
    // The charge itself is still missed at the outer path.
    let js = entity(&hitscan(&format!(
        "{HEAT}, glow: glow.byCharge({{ idle: glow.byHeat({{ {LEVELS} }}), full: {{ strength: 1 }} }})"
    )));
    rejects(
        &js,
        &to_lua(&js),
        "`components.weapon.glow` is `glow.byCharge`, which needs `charge` on a `primary` or `secondary` of the weapon or of one of its `modes`",
    );
}

#[test]
fn a_bare_idle_level_is_judged_as_a_level() {
    for (idle, expected) in [
        ("{ color: [1, 1, 1] }", "`@.strength` is required"),
        ("{}", "`@.strength` is required"),
        ("null", "`@` is required"),
        ("1", "`@` must be an object"),
        (
            "{ strength: 1, rate: 1 }",
            "`@.rate` is not a glow level field; expected strength or color",
        ),
        (
            "{ strength: 1, kind: 1 }",
            "`@.kind` is not a glow level field; expected strength or color",
        ),
    ] {
        refuses("", idle, expected);
    }
}
