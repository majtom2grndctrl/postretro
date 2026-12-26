// Tests: `movement.air.climbJumpCap` parsing and validation in both runtimes.

use super::super::*;
use super::common::*;

/// A player descriptor with `jumpVelocity` 5 and `cap` spliced into `air`, in
/// each runtime's syntax.
fn twins(cap: &str) -> [(&'static str, Result<EntityTypeDescriptor, DescriptorError>); 2] {
    let js = format!(
        r#"({{ canonicalName: "player", components: {{ movement: {{
            capsule: {{ radius: 0.4, halfHeight: 0.8, eyeHeight: 0.5 }},
            ground: {{ speed: {{ walk: 7, run: 11, crouch: 3 }}, accel: 10, stepHeight: 0.3 }},
            air: {{ forwardSteer: 0, accel: 0.7, maxControlSpeed: 0.5, bunnyHop: false, jumps: 0, jumpVelocity: 5{cap} }},
            fall: {{ terminalVelocity: 40 }}
        }} }} }})"#
    );
    let lua = format!(
        "return {}",
        js.trim_start_matches('(')
            .trim_end_matches(')')
            .replace(": ", " = ")
            .replace("NaN", "0/0")
    );
    [
        ("js", eval_js(&js, entity_descriptor_from_js)),
        ("luau", eval_lua(&lua, entity_descriptor_from_lua)),
    ]
}

#[test]
fn an_omitted_cap_takes_the_jump_velocity_and_an_authored_one_stands() {
    for (cap, expected) in [
        ("", 5.0),
        (", climbJumpCap: 0", 0.0),
        (", climbJumpCap: 7.5", 7.5),
    ] {
        for (runtime, descriptor) in twins(cap) {
            let air = descriptor.unwrap().movement.unwrap().air;
            assert_eq!(air.climb_jump_cap, expected, "{runtime}: `{cap}`");
        }
    }
}

#[test]
fn a_negative_or_non_finite_cap_is_refused_by_name() {
    for cap in [", climbJumpCap: -0.1", ", climbJumpCap: NaN"] {
        for (runtime, descriptor) in twins(cap) {
            let refused = descriptor.unwrap_err().to_string();
            assert!(
                refused.contains("movement.air.climbJumpCap"),
                "{runtime}: `{cap}`: {refused}"
            );
        }
    }
}

#[test]
fn a_cap_of_the_wrong_type_is_refused_in_the_same_words_by_both_runtimes() {
    let [js, luau] =
        twins(", climbJumpCap: \"7\"").map(|(_, descriptor)| descriptor.unwrap_err().to_string());
    assert_eq!(js, luau);
    assert!(js.contains("movement.air.climbJumpCap"), "{js}");
}
