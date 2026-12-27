// Repository gates over what authors are told of see-through brushes: the level
// design reference, the map tool's guide, the scripting reference, the weapon
// mount guide and the SDK's doc comments each state the facts a map or a
// behaviour graph depends on. Run by preflight's `cargo test`, beside the
// other doc gates.
// See: context/lib/build_pipeline.md §SDK bundle · context/lib/entity_model.md §7c

use crate::surface_gates::workspace_root;

const LEVEL_DESIGN: &str = "docs/level_design.md";

/// Each file, and the phrases that state its facts.
const DOC_FACTS: &[(&str, &[&str])] = &[
    (
        LEVEL_DESIGN,
        &[
            // The classes, each key and its default, and the naming rule.
            "### Fences, Grates and Glass",
            "| Opaque | The default | Solid | Stop | Stops |",
            "| Cutout: fences, grates | Its diffuse has holes: at least one texel with alpha 127 or less, of 255 |",
            "| Translucent: glass | `surface = \"translucent\"` in `materials.toml` |",
            "absent: opaque, or cutout if the alpha has holes",
            "default: cutout pass, translucent stop",
            "default: pass for both see-through classes",
            "name cracked glass `glass_…`",
            // The whole brush.
            "One see-through side makes the whole brush see-through.",
            "An opaque-textured side of the brush still draws solid and stops shots",
            "A see-through brush seals nothing.",
            "Casts no shadow,",
            "Shows in no baked reflection.",
            // Movers, and the door lines that hold for opaque ones alone.
            "Every texture on a world brush or a [mover's](#see-through-movers) is one of three classes:",
            "`light_area` and `kinematic_mover` brushes",
            "Passes shots and sight by its class.",
            "Seals no doorway, hides no room and blocks no light,",
            "Movement stops at every class",
            "an opaque frame around a glass or cutout panel works",
            "A projectile passes a gate only where it meets faces that pass shots.",
            "A closed opaque door stops an enemy's movement, its line of sight and its shots.",
            "Close an opaque door and the light that spilled through the doorway fades out",
            "light no longer leaks through a closed opaque door",
            "Across every doorway a closed opaque door seals.",
            "- an opaque door seals it;",
        ],
    ),
    (
        "docs/map-agent-guide.md",
        &["A retexture can open a leak", "`see_through`"],
    ),
    (
        "docs/scripting-reference.md",
        &[
            "it can read `true` through glass while every attack is held",
            "at any distance and for a contact strike too, the sightline crosses a surface that passes sight and stops shots",
            "A launched shot or a landed contact strike ends that attack's hold.",
            "a closed opaque door hides the target, and a shut gate or glass door does not",
        ],
    ),
    (
        "docs/weapon-mounts.md",
        &[
            "Glass holds an attack at any distance.",
            "a surface that passes sight and stops shots",
            "These holds count in `brain.attacksHeldInActivity`",
            "An attack's hold ends when a shot of it launches or a contact strike of it lands",
        ],
    ),
];

/// What was true while every mover was opaque, in a doc or a comment.
const RETIRED_PHRASES: &[&str] = &[
    "cannot be see-through",
    "a closed door hides the target",
    "A closed door stops an enemy",
    "through a closed door",
    "Across every doorway a closed door seals",
];

/// Every place a script author reads the brain facts' doc comments.
const BRAIN_COMMENT_FILES: &[&str] = &[
    "sdk/lib/brain.ts",
    "sdk/lib/brain.luau",
    "sdk/types/postretro.d.ts",
    "sdk/types/postretro.d.luau",
    "crates/scripting-core/src/typedef/templates/sdk_lib.d.ts",
    "crates/scripting-core/src/typedef/templates/sdk_lib.luau",
];
const BRAIN_COMMENT_FACTS: &[&str] = &[
    "true through glass while every attack is held",
    "on static geometry and on movers at their current pose",
    "at any distance by a surface on the sightline that passes sight and stops shots",
    "a landed contact strike ends that attack's hold",
];

/// The compiler test holding the authoring example it proves.
const EXAMPLE_TEST: &str = "crates/level-compiler/src/surface_classes_tests.rs";

fn read(file: &str) -> String {
    std::fs::read_to_string(workspace_root().join(file))
        .unwrap_or_else(|error| panic!("{file}: {error}"))
        .replace("\r\n", "\n")
}

/// `text` on one line: line breaks, and the marks that open a comment's
/// lines, read as spaces.
fn flat(text: &str) -> String {
    text.lines()
        .map(|line| {
            let line = line.trim_start();
            line.strip_prefix("--- ")
                .or_else(|| line.strip_prefix("* "))
                .unwrap_or(line)
        })
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The `facts` that `text` does not state.
fn unstated<'a>(text: &str, facts: &[&'a str]) -> Vec<&'a str> {
    let text = flat(text);
    facts
        .iter()
        .copied()
        .filter(|fact| !text.contains(fact))
        .collect()
}

#[test]
fn docs_state_what_a_see_through_brush_does() {
    for (file, facts) in DOC_FACTS {
        let missing = unstated(&read(file), facts);
        assert!(missing.is_empty(), "{file} no longer states: {missing:#?}");
    }
}

#[test]
fn docs_and_comments_no_longer_call_every_mover_opaque() {
    let docs = DOC_FACTS.iter().map(|(file, _)| file);
    for file in docs.chain(BRAIN_COMMENT_FILES) {
        let text = flat(&read(file));
        let kept: Vec<_> = RETIRED_PHRASES
            .iter()
            .filter(|phrase| text.contains(*phrase))
            .collect();
        assert!(kept.is_empty(), "{file} still says: {kept:#?}");
    }
}

#[test]
fn brain_comments_say_glass_holds_an_attack_at_any_distance() {
    for file in BRAIN_COMMENT_FILES {
        let missing = unstated(&read(file), BRAIN_COMMENT_FACTS);
        assert!(missing.is_empty(), "{file} no longer states: {missing:#?}");
    }
}

#[test]
fn level_design_shows_the_authoring_example_the_compiler_proves() {
    let test = read(EXAMPLE_TEST);
    let example = test
        .split_once("const EXAMPLE: &str = r#\"\n")
        .and_then(|(_, rest)| rest.split_once("\"#;"))
        .map(|(example, _)| example)
        .expect("the compiler's authoring example");
    assert!(
        read(LEVEL_DESIGN).contains(&format!("```toml\n{example}```")),
        "{LEVEL_DESIGN} shows another example than {EXAMPLE_TEST} proves"
    );
}

#[test]
fn unstated_reads_across_comment_lines_and_reports_a_missing_fact() {
    let comment = "  /** Held by a landed\n   * contact strike. */\n--- and\n--- glass";
    assert_eq!(
        unstated(
            comment,
            &["a landed contact strike", "and glass", "and grates"]
        ),
        ["and grates"]
    );
}
