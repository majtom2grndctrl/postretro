// Tests: `movement.slopes`, the entries players and NPCs share, an NPC's
// `movement` block, and the names it replaced, in both runtimes.

use super::super::*;
use super::common::*;
use postretro_foundation::VaultParams;

/// The default slopes, written out.
const DEFAULT_SLOPES: &str = "slopes: { climbAngle: 50, falloff: [ \
     { degreesPast: 0, speedScale: 1 }, \
     { degreesPast: 19, speedScale: 0 }, \
     { degreesPast: 20, speedScale: -0.1 } ] }";

const BEHAVIOR: &str = r#"initial: "idle", activities: { idle: { animation: "idle", motion: "hold" } }, transitions: {}, moveSpeed: 3"#;

/// The player blocks every descriptor here needs, with fields spliced into
/// `capsule`, `ground` and `air`.
fn player_blocks(capsule: &str, ground: &str, air: &str) -> String {
    format!(
        "capsule: {{ radius: 0.4, halfHeight: 0.8, eyeHeight: 0.5{capsule} }}, \
         ground: {{ speed: {{ walk: 7, run: 11, crouch: 3 }}, accel: 10, stepHeight: 0.5{ground} }}, \
         air: {{ forwardSteer: 0.5, accel: 10, maxControlSpeed: 2, bunnyHop: true, jumps: 0, jumpVelocity: 6.86{air} }}, \
         fall: {{ terminalVelocity: 40 }}"
    )
}

/// `components`, written in JavaScript, as a JavaScript and a Luau source.
fn sources(components: &str) -> (String, String) {
    let descriptor = format!("{{ canonicalName: \"it\", components: {{ {components} }} }}");
    let lua = descriptor
        .replace(": ", " = ")
        .replace('[', "{")
        .replace(']', "}")
        .replace("Infinity", "math.huge")
        .replace("NaN", "0/0")
        .replace("null", "nil");
    (format!("({descriptor})"), format!("return {lua}"))
}

/// Read `components` in both runtimes, which must agree on the descriptor and
/// on the words of a rejection.
fn read(components: &str) -> Result<EntityTypeDescriptor, String> {
    let (js, lua) = sources(components);
    let from_js = eval_js(&js, entity_descriptor_from_js).map_err(|e| e.to_string());
    let from_lua = eval_lua(&lua, entity_descriptor_from_lua).map_err(|e| e.to_string());
    assert_eq!(from_js, from_lua, "the runtimes disagree on `{components}`");
    from_js
}

fn refusal(components: &str) -> String {
    match read(components) {
        Ok(_) => panic!("accepted `{components}`"),
        Err(refused) => refused,
    }
}

fn player(extra: &str) -> String {
    format!("movement: {{ {}, {extra} }}", player_blocks("", "", ""))
}

fn npc(movement: &str) -> String {
    format!("behavior: {{ {BEHAVIOR} }}, movement: {movement}")
}

fn read_player(components: &str) -> PlayerMovementDescriptor {
    read(components).unwrap().movement.expect("a player")
}

fn read_npc(components: &str) -> SharedMovementParams {
    let descriptor = read(components).unwrap();
    assert!(
        descriptor.movement.is_none(),
        "an NPC has no player movement"
    );
    descriptor.npc_movement.expect("an NPC's movement").shared
}

fn point(degrees_past: f32, speed_scale: f32) -> SlopeFalloffPoint {
    SlopeFalloffPoint {
        degrees_past,
        speed_scale,
    }
}

#[test]
fn a_player_with_the_default_slopes_written_out_equals_one_that_omits_them() {
    let written = read_player(&format!(
        "movement: {{ {}, {DEFAULT_SLOPES}, spacingRadius: 0.6 }}",
        player_blocks("", "", ", climbJumpCap: 6.86")
    ));
    let omitted = read_player(&player("spacingRadius: 0.6"));

    assert_eq!(written, omitted);
    assert_eq!(omitted.shared.slopes, SlopeParams::default());
    assert_eq!(omitted.shared.spacing_radius, Some(0.6));
}

#[test]
fn an_npc_reads_every_shared_entry_and_defaults_the_rest() {
    let authored = read_npc(&npc(
        "{ slopes: { climbAngle: 35 }, knockback: { scale: 0.5 }, spacingRadius: 0.8 }",
    ));
    assert_eq!(
        authored,
        SharedMovementParams {
            slopes: SlopeParams {
                climb_angle: 35.0,
                ..SlopeParams::default()
            },
            knockback: KnockbackResponse {
                scale: 0.5,
                ..KnockbackResponse::default()
            },
            spacing_radius: Some(0.8),
        }
    );

    assert_eq!(read_npc(&npc("{ }")), SharedMovementParams::default());
    assert!(read(&npc("null")).unwrap().npc_movement.is_none());
}

#[test]
fn a_falloff_reads_its_points_in_order() {
    let falloff = "slopes: { climbAngle: 0, falloff: [ \
         { degreesPast: 0, speedScale: 1 }, { degreesPast: 45, speedScale: 0.6 }, \
         { degreesPast: 69, speedScale: 0 }, { degreesPast: 70, speedScale: -0.1 } ] }";
    let expected = SlopeParams {
        climb_angle: 0.0,
        falloff: vec![
            point(0.0, 1.0),
            point(45.0, 0.6),
            point(69.0, 0.0),
            point(70.0, -0.1),
        ],
    };
    assert_eq!(read_player(&player(falloff)).shared.slopes, expected);
    assert_eq!(read_npc(&npc(&format!("{{ {falloff} }}"))).slopes, expected);

    let one_point = "slopes: { falloff: [ { degreesPast: 0, speedScale: 1 } ] }";
    assert_eq!(
        read_player(&player(one_point)).shared.slopes,
        SlopeParams::footing_only(50.0)
    );
}

#[test]
fn an_invalid_slopes_block_is_refused_naming_the_entry_and_the_point() {
    const START: &str = "{ degreesPast: 0, speedScale: 1 }";
    let falloff = |points: &str| format!("slopes: {{ falloff: [ {points} ] }}");
    for (slopes, named) in [
        (falloff(""), "`movement.slopes.falloff`"),
        (
            "slopes: { falloff: 20 }".into(),
            "`movement.slopes.falloff`",
        ),
        (
            "slopes: { falloff: { degreesPast: 0, speedScale: 1 } }".into(),
            "`movement.slopes.falloff`",
        ),
        (
            falloff("{ degreesPast: 1, speedScale: 1 }"),
            "`movement.slopes.falloff[0].degreesPast`",
        ),
        (
            falloff("{ degreesPast: 0, speedScale: 0.9 }"),
            "`movement.slopes.falloff[0].speedScale`",
        ),
        (
            falloff(&format!("{START}, {{ degreesPast: 0, speedScale: 0 }}")),
            "`movement.slopes.falloff[1].degreesPast`",
        ),
        (
            falloff(&format!(
                "{START}, {{ degreesPast: 9, speedScale: 0.5 }}, {{ degreesPast: 8, speedScale: 0 }}"
            )),
            "`movement.slopes.falloff[2].degreesPast`",
        ),
        (
            falloff(&format!("{START}, {{ degreesPast: 9, speedScale: -1.1 }}")),
            "`movement.slopes.falloff[1].speedScale`",
        ),
        (
            falloff(&format!("{START}, {{ degreesPast: 9, speedScale: 1.1 }}")),
            "`movement.slopes.falloff[1].speedScale`",
        ),
        (
            falloff(&format!("{START}, {{ degreesPast: 9, speedScale: NaN }}")),
            "`movement.slopes.falloff[1].speedScale`",
        ),
        (
            falloff(&format!(
                "{START}, {{ degreesPast: Infinity, speedScale: 0 }}"
            )),
            "`movement.slopes.falloff[1].degreesPast`",
        ),
        (
            falloff(&format!("{START}, {{ degreesPast: 9 }}")),
            "`movement.slopes.falloff[1].speedScale`",
        ),
        (
            falloff(&format!("{START}, {{ speedScale: 0 }}")),
            "`movement.slopes.falloff[1].degreesPast`",
        ),
        (
            falloff(&format!("{START}, {{ degreesPast: \"9\", speedScale: 0 }}")),
            "`movement.slopes.falloff[1].degreesPast`",
        ),
        (
            falloff(&format!("{START}, {{ degreesPast: 9, scale: 0 }}")),
            "`movement.slopes.falloff[1].scale`",
        ),
        (
            falloff(&format!("{START}, 9")),
            "`movement.slopes.falloff[1]`",
        ),
        // Ends footing at 81.
        (
            falloff(&format!("{START}, {{ degreesPast: 31, speedScale: 0 }}")),
            "`movement.slopes.falloff[1].degreesPast`",
        ),
        (
            "slopes: { climbAngle: -1 }".into(),
            "`movement.slopes.climbAngle`",
        ),
        (
            "slopes: { climbAngle: Infinity }".into(),
            "`movement.slopes.climbAngle`",
        ),
        (
            "slopes: { climbAngle: NaN }".into(),
            "`movement.slopes.climbAngle`",
        ),
        (
            "slopes: { climbAngle: \"50\" }".into(),
            "`movement.slopes.climbAngle`",
        ),
        (
            "slopes: { maxAngle: 50 }".into(),
            "`movement.slopes.maxAngle`",
        ),
        ("slopes: 50".into(), "`movement.slopes`"),
    ] {
        let from_player = refusal(&player(&slopes));
        assert!(from_player.contains(named), "`{slopes}`: {from_player}");
        assert_eq!(refusal(&npc(&format!("{{ {slopes} }}"))), from_player);
    }
}

#[test]
fn a_climb_angle_that_pushes_the_default_falloff_past_the_limit_says_so() {
    let refused = refusal(&player("slopes: { climbAngle: 65 }"));
    assert!(
        refused.contains("`movement.slopes.climbAngle`"),
        "{refused}"
    );
    assert!(
        refused.contains("the default `falloff` ends 20° past"),
        "{refused}"
    );

    // The steepest angle the default falloff allows.
    let steepest = read_player(&player("slopes: { climbAngle: 60 }"));
    assert_eq!(
        steepest.shared.slopes.footing_deg(),
        SlopeParams::MAX_FOOTING_DEG
    );
}

#[test]
fn a_spacing_radius_is_optional_and_positive_for_players_and_npcs() {
    let absent = read_player(&player(""));
    assert_eq!(absent.shared.spacing_radius, None);
    assert!(
        serde_json::to_value(&absent)
            .unwrap()
            .get("spacing_radius")
            .is_none(),
        "an unauthored reach adds no bytes to the tuning payload"
    );
    for reach in ["0", "-1", "Infinity", "\"0.6\""] {
        let entry = format!("spacingRadius: {reach}");
        for components in [player(&entry), npc(&format!("{{ {entry} }}"))] {
            let refused = refusal(&components);
            assert!(refused.contains("`movement.spacingRadius`"), "{refused}");
        }
    }
}

#[test]
fn a_leftover_name_is_refused_naming_its_replacement() {
    let behavior = |extra: &str| format!("behavior: {{ {BEHAVIOR}, {extra} }}");
    for (components, old, new) in [
        (
            format!(
                "movement: {{ {} }}",
                player_blocks("", ", maxSlope: 45", "")
            ),
            "`movement.ground.maxSlope`",
            "`movement.slopes`",
        ),
        (
            format!(
                "movement: {{ {} }}",
                player_blocks(", spacingRadius: 0.6", "", "")
            ),
            "`movement.capsule.spacingRadius`",
            "`movement.spacingRadius`",
        ),
        (
            behavior("knockback: { scale: 0.5 }"),
            "`components.behavior.knockback`",
            "`components.movement.knockback`",
        ),
        (
            behavior("spacingRadius: 0.8"),
            "`components.behavior.spacingRadius`",
            "`components.movement.spacingRadius`",
        ),
    ] {
        let refused = refusal(&components);
        assert!(refused.contains(old), "{refused}");
        assert!(refused.contains(new), "{refused}");
    }
}

#[test]
fn a_null_under_a_moved_behavior_name_is_absent() {
    let components = format!("behavior: {{ {BEHAVIOR}, knockback: null, spacingRadius: null }}");
    assert!(read(&components).is_ok(), "{:?}", read(&components));
}

/// Lists every player entry from the descriptor itself, so a new one cannot
/// miss the check.
#[test]
fn a_player_only_entry_in_an_npcs_movement_is_refused_by_name() {
    let mut full = read_player(&player(""));
    // Left out of the encoding while absent.
    full.vault = Some(VaultParams {
        max_height: 1.6,
        swim_max_height: 0.9,
        duration_ms: 320.0,
        from: Default::default(),
        allow_fire: false,
    });
    full.sounds = Some(Default::default());
    let shared = serde_json::to_value(SharedMovementParams {
        spacing_radius: Some(0.6),
        ..SharedMovementParams::default()
    })
    .unwrap();
    let encoded = serde_json::to_value(&full).unwrap();

    let mut checked = 0;
    for name in encoded.as_object().unwrap().keys() {
        if shared.get(name).is_some() {
            continue;
        }
        let key = camel_case(name);
        let refused = refusal(&npc(&format!("{{ {key}: {{ }} }}")));
        assert!(
            refused.contains(&format!("`movement.{key}` is a player's")),
            "{refused}"
        );
        checked += 1;
    }
    assert!(checked >= 14, "only {checked} player entries were checked");

    let unknown = refusal(&npc("{ slope: { } }"));
    assert!(
        unknown.contains("`movement.slope` is not a movement field"),
        "{unknown}"
    );
}

fn camel_case(name: &str) -> String {
    let mut words = name.split('_');
    let mut key = words.next().unwrap_or_default().to_string();
    for word in words {
        let (first, rest) = word.split_at(1);
        key.push_str(&first.to_uppercase());
        key.push_str(rest);
    }
    key
}

#[test]
fn an_npc_with_a_movement_block_takes_a_faction_and_npc_life_states() {
    let npc = format!(
        "faction: \"wardens\", lifeStates: {{ initial: \"alive\", states: {{ alive: {{ }}, dead: {{ body: \"corpse\" }} }} }}, {}",
        npc("{ spacingRadius: 0.8 }")
    );
    let descriptor = read(&npc).unwrap();
    assert!(descriptor.life_states.is_some());

    let (js, lua) = sources(&npc);
    assert_eq!(
        eval_js(&js, |_, v| entity_faction_name_from_js(v)).unwrap(),
        Some("wardens".to_string())
    );
    assert_eq!(
        eval_lua(&lua, entity_faction_name_from_lua).unwrap(),
        Some("wardens".to_string())
    );

    let refused = refusal(&format!("faction: \"wardens\", {}", player("")));
    assert!(
        refused.contains("`components.faction` is refused"),
        "{refused}"
    );
}
