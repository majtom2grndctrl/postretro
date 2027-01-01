// Tests: `glow.byHeat` on the visual heat a weapon states for itself, in both
// runtimes.

use postretro_foundation::PresentationEasing;
use postretro_foundation::data_descriptors::VisualHeat;

use super::*;

const MAGAZINE_AMMO: &str = r#"ammo: { resource: defineResource("bullets"), magazine: 30, reserve: 90, reloadMs: 1000, reloadStyle: "magazine" }"#;
const LEVELS: &str = "cold: { strength: 0.1 }, hot: { strength: 1, color: [1, 0.5, 0] }";
const COOLING: &str = "heatPerShot: 12.5, hotAt: 100, coolPerSecond: 67";

/// A weapon's own fields, whose glow runs on `heat`, a visual heat's fields.
fn heated(heat: &str) -> String {
    format!("glow: glow.byHeat({{ {LEVELS}, visualHeat: {{ {heat} }} }})")
}

#[track_caller]
fn refuses(fields: &str, expected: &str) {
    let js = entity(&hitscan(fields));
    rejects(
        &js,
        &to_lua(&js),
        &expected.replace('@', "components.weapon.glow"),
    );
}

#[test]
fn visual_heat_parses_alike_on_a_weapon_without_a_heat_resource() {
    let rifle = VisualHeat {
        heat_per_shot: 12.5,
        hot_at: 100.0,
        cool_per_second: 67.0,
        cool_delay_ms: 250.0,
        easing: PresentationEasing::Linear,
    };
    let undelayed = VisualHeat {
        cool_delay_ms: 0.0,
        ..rifle
    };
    let eased = |easing| VisualHeat {
        easing,
        ..undelayed
    };
    let with_delay = heated(&format!("{COOLING}, coolDelayMs: 250"));
    for (fields, expected) in [
        (with_delay.clone(), rifle),
        (format!("{AMMO}, {with_delay}"), rifle),
        (format!("{MAGAZINE_AMMO}, {with_delay}"), rifle),
        (heated(COOLING), undelayed),
        (heated(&format!("{COOLING}, coolDelayMs: 0")), undelayed),
        (heated(&format!("{COOLING}, coolDelayMs: null")), undelayed),
        (heated(&format!("{COOLING}, easing: null")), undelayed),
        (
            heated(&format!(r#"{COOLING}, easing: "linear""#)),
            undelayed,
        ),
        (
            heated(&format!(r#"{COOLING}, easing: "easeIn""#)),
            eased(PresentationEasing::EaseIn),
        ),
        (
            heated(&format!(r#"{COOLING}, easing: "easeOut""#)),
            eased(PresentationEasing::EaseOut),
        ),
        (
            heated(&format!(r#"{COOLING}, easing: "easeInOut""#)),
            eased(PresentationEasing::EaseInOut),
        ),
        // One shot reaches full.
        (
            heated("heatPerShot: 500, hotAt: 100, coolPerSecond: 67"),
            VisualHeat {
                heat_per_shot: 500.0,
                ..undelayed
            },
        ),
    ] {
        assert_eq!(
            accepts(&hitscan(&fields)).weapon.unwrap().glow,
            Some(
                UnchargedGlow::ByVisualHeat {
                    cold: level(0.1, WHITE),
                    hot: level(1.0, [1.0, 0.5, 0.0]),
                    visual_heat: expected,
                }
                .into()
            ),
            "{fields}"
        );
    }
    // Narrowing leaves a positive number positive, so nothing divides by 0.
    let tiny = accepts(&hitscan(&heated(
        "heatPerShot: 1e-60, hotAt: 1e-60, coolPerSecond: 1e-60",
    )));
    let Some(WeaponGlowDescriptor {
        uncharged: UnchargedGlow::ByVisualHeat { visual_heat, .. },
        ..
    }) = tiny.weapon.unwrap().glow
    else {
        panic!("visual heat");
    };
    assert!(visual_heat.heat_per_shot > 0.0 && visual_heat.hot_at > 0.0);
    assert!(visual_heat.cool_per_second > 0.0);
}

#[test]
fn visual_heat_is_refused_where_the_weapon_or_the_glow_already_overheats() {
    refuses(
        &format!("{HEAT}, {}", heated(COOLING)),
        "`@` is `glow.byHeat` with `visualHeat`, which is for a weapon without `components.weapon.heat`; remove `visualHeat` to follow `components.weapon.heat`",
    );
    let both = format!(
        "glow: glow.byHeat({{ {LEVELS}, overheated: glow.steady({{ strength: 1 }}), visualHeat: {{ {COOLING} }} }})"
    );
    let clash = "`@.overheated` cannot sit beside `visualHeat`, which never overheats; remove one";
    refuses(&both, clash);
    refuses(&format!("{HEAT}, {both}"), clash);
    // An absent one of the two is not beside the other.
    for (resource, absent) in [
        (
            AMMO,
            format!("overheated: null, visualHeat: {{ {COOLING} }}"),
        ),
        (
            HEAT,
            "overheated: glow.steady({ strength: 1 }), visualHeat: null".to_string(),
        ),
    ] {
        accepts(&hitscan(&format!(
            "{resource}, glow: glow.byHeat({{ {LEVELS}, {absent} }})"
        )));
    }
}

#[test]
fn a_bad_visual_heat_is_refused_by_its_path() {
    let max = format!("{:e}", f64::from(f32::MAX));
    for field in ["heatPerShot", "hotAt", "coolPerSecond"] {
        let others: String = COOLING
            .split(", ")
            .filter(|entry| !entry.starts_with(field))
            .map(|entry| format!("{entry}, "))
            .collect();
        refuses(
            &heated(others.trim_end_matches(", ")),
            &format!("`@.visualHeat.{field}` is required"),
        );
        for (value, got) in [
            ("0", "0"),
            ("-1", "-1"),
            ("Infinity", "inf"),
            ("NaN", "NaN"),
        ] {
            refuses(
                &heated(&format!("{others}{field}: {value}")),
                &format!("`@.visualHeat.{field}` must be finite in (0, {max}], got {got}"),
            );
        }
        refuses(
            &heated(&format!(r#"{others}{field}: "hot""#)),
            &format!("`@.visualHeat.{field}` must be a number"),
        );
    }
    for (value, got) in [("-1", "-1"), ("Infinity", "inf"), ("NaN", "NaN")] {
        refuses(
            &heated(&format!("{COOLING}, coolDelayMs: {value}")),
            &format!("`@.visualHeat.coolDelayMs` must be finite in [0, {max}], got {got}"),
        );
    }
    refuses(
        &heated(&format!("{COOLING}, overheatAt: 100")),
        "`@.visualHeat.overheatAt` is not a visual heat field; expected heatPerShot, hotAt, coolPerSecond, coolDelayMs or easing",
    );
    for easing in [r#""easeout""#, r#""cubic""#, "3", "true", "{}"] {
        refuses(
            &heated(&format!("{COOLING}, easing: {easing}")),
            "`@.visualHeat.easing` must be linear, easeIn, easeOut or easeInOut",
        );
    }
    refuses(&heated(""), "`@.visualHeat.heatPerShot` is required");
    refuses(
        &format!("glow: glow.byHeat({{ {LEVELS}, visualHeat: true }})"),
        "`@.visualHeat` must be an object",
    );
}

#[test]
fn a_glow_with_visual_heat_is_refused_everywhere_but_on_a_weapon() {
    let form = format!("glow.byHeat({{ {LEVELS}, visualHeat: {{ {COOLING} }} }})");
    for (path, components, _) in SURFACES {
        let js = entity(&components(&form));
        rejects(
            &js,
            &to_lua(&js),
            &format!(
                "`{path}` is `glow.byHeat`, which follows a weapon's own state and is legal only as `components.weapon.glow`; use `glow.steady`, `glow.pulse`, `glow.flicker` or `glow.curve`"
            ),
        );
    }
}
