// Tests: `health.impact` and `weapon.impact` on an entity descriptor, in both
// runtimes.

use super::super::*;
use super::common::*;

/// One entity's components, written in JS object syntax, through both parsers.
/// The Luau spelling swaps `: ` for ` = ` and `[...]` for `{...}`.
fn parse_both(components: &str) -> [Result<EntityTypeDescriptor, DescriptorError>; 2] {
    let js = format!("({{ canonicalName: \"e\", components: {{ {components} }} }})");
    let luau = components
        .replace(": ", " = ")
        .replace('[', "{")
        .replace(']', "}");
    let luau = format!("return {{ canonicalName = \"e\", components = {{ {luau} }} }}");
    [
        eval_js(&js, entity_descriptor_from_js),
        eval_lua(&luau, entity_descriptor_from_lua),
    ]
}

fn weapon(impact: &str) -> String {
    format!(
        "weapon: {{ resolution: \"hitscan\", damage: 1, range: 64, \
         primary: {{ trigger: \"press\", recoveryMs: 100, steps: [{{ kind: \"shot\" }}] }}, \
         impact: {impact} }}"
    )
}

// Layers are judged once, in the manifest's list. A handle whose layers are no
// use there still names its effect here.
#[test]
fn an_impact_reads_only_the_name_of_the_effect_it_refers_to() {
    let handle = r#"{ kind: "particles", name: "gore", layers: [{ blend: 5 }, 7] }"#;
    let health = format!("health: {{ max: 5, impact: {{ particles: {handle} }} }}");
    for parsed in parse_both(&health) {
        assert_eq!(
            parsed.unwrap().health.unwrap().impact,
            Some(ImpactBlock::throwing("gore"))
        );
    }
    let gore = || "gore".to_string();
    for (key, throw) in [
        ("add", WeaponImpactThrow::Add(gore())),
        ("replace", WeaponImpactThrow::Replace(gore())),
    ] {
        for parsed in parse_both(&weapon(&format!("{{ particles: {{ {key}: {handle} }} }}"))) {
            assert_eq!(
                parsed.unwrap().weapon.unwrap().impact,
                Some(WeaponImpactBlock {
                    particles: throw.clone()
                })
            );
        }
    }
}

#[test]
fn a_malformed_impact_fails_its_descriptor_naming_the_key_path() {
    let health = |impact: &str| format!("health: {{ max: 5, impact: {impact} }}");
    let handle = r#"{ kind: "particles", name: "gore" }"#;
    let both = format!("{{ particles: {{ add: {handle}, replace: {handle} }} }}");
    for (components, path) in [
        (health("5"), "components.health.impact"),
        (health("{ sound: 1 }"), "components.health.impact.sound"),
        (
            health("{ particles: true }"),
            "components.health.impact.particles",
        ),
        (
            health("{ particles: { kind: \"surface\", name: \"metal\" } }"),
            "components.health.impact.particles",
        ),
        (
            health("{ particles: false, byDamageType: { fire: { sparks: 1 } } }"),
            "components.health.impact.byDamageType.fire.sparks",
        ),
        (
            weapon(&format!("{{ particles: {handle} }}")),
            "components.weapon.impact.particles",
        ),
        (
            weapon("{ particles: { add: false } }"),
            "components.weapon.impact.particles.add",
        ),
        (weapon(&both), "components.weapon.impact.particles"),
    ] {
        for (runtime, parsed) in ["JS", "Luau"].into_iter().zip(parse_both(&components)) {
            let error = parsed.expect_err(&components).to_string();
            assert!(
                error.contains(&format!("`{path}")),
                "{runtime}: {components}: {error}"
            );
        }
    }
}
