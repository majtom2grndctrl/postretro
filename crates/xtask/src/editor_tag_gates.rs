// Repository gate over TrenchBroom's game config and the FGD: every brush
// class that marks a volume draws see-through through exactly one `tags.brush`
// entry, and no tag matches a class whose brushwork is visible or solid. Run by
// preflight's `cargo test`, beside the other surface gates.
// See: context/lib/build_pipeline.md §Custom FGD

use crate::environment_gates::fgd_class_declarations;

const FGD_FILE: &str = "sdk/TrenchBroom/postretro.fgd";
const GAME_CONFIG: &str = "sdk/TrenchBroom/GameConfig.cfg";

/// Brush classes that mark a volume, not a surface. Each matches exactly one
/// tag, so each has one View-menu toggle.
const SEE_THROUGH_BRUSH_CLASSES: &[&str] = &[
    "map_region",
    "trigger_teleport",
    "level_seam",
    "ghost_link",
    "trigger_volume",
    "fluid_volume",
    "gravity_volume",
    "push_volume",
    "reflection_volume",
    "fog_volume",
    "emissive_volume",
    "sh_protect_volume",
    "stream_split_volume",
    "stream_resident_volume",
    "lightmap_scale_region",
    "stream_priority_region",
];

/// Brush classes whose brushwork the player sees or collides with. No tag
/// matches one: a see-through wall in the editor misleads.
const OPAQUE_BRUSH_CLASSES: &[&str] = &[
    "worldspawn",
    "kinematic_mover",
    "switch",
    "func_group",
    "light_area",
];

/// One `tags.brush` entry: its name and classname pattern.
struct BrushTag {
    name: String,
    pattern: String,
}

/// The `tags.brush` entries of a game config. Panics unless the config is
/// JSON and every entry is a transparent classname tag.
fn brush_tags(config: &str) -> Vec<BrushTag> {
    let config: serde_json::Value =
        serde_json::from_str(config).unwrap_or_else(|error| panic!("{GAME_CONFIG}: {error}"));
    let entries = config["tags"]["brush"]
        .as_array()
        .unwrap_or_else(|| panic!("{GAME_CONFIG} declares no `tags.brush` array"));
    entries
        .iter()
        .map(|entry| {
            let field = |key: &str| {
                entry[key]
                    .as_str()
                    .unwrap_or_else(|| panic!("{GAME_CONFIG}: brush tag {entry} lacks `{key}`"))
                    .to_string()
            };
            assert_eq!(
                entry["attribs"],
                serde_json::json!(["transparent"]),
                "{GAME_CONFIG}: brush tag {entry} is not a transparent tag"
            );
            assert_eq!(
                field("match"),
                "classname",
                "{GAME_CONFIG}: brush tag {entry} does not match by classname"
            );
            BrushTag {
                name: field("name"),
                pattern: field("pattern"),
            }
        })
        .collect()
}

/// Whether `name` matches `pattern`, where `*` stands for any run of
/// characters, as TrenchBroom reads a tag pattern.
fn pattern_matches(pattern: &str, name: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == name,
        Some((head, rest)) => name.strip_prefix(head).is_some_and(|tail| {
            (0..=tail.len())
                .filter(|&at| tail.is_char_boundary(at))
                .any(|at| pattern_matches(rest, &tail[at..]))
        }),
    }
}

#[test]
fn every_volume_brush_class_draws_see_through_and_no_solid_one_does() {
    let root = crate::workspace_root().expect("workspace root");
    let read = |file: &str| {
        std::fs::read_to_string(root.join(file))
            .unwrap_or_else(|_| panic!("{file} moved; point this gate at it"))
    };
    let tags = brush_tags(&read(GAME_CONFIG));
    let brush_classes: Vec<String> = fgd_class_declarations(&read(FGD_FILE))
        .into_iter()
        .filter(|(kind, _)| kind == "SolidClass")
        .map(|(_, name)| name)
        .collect();

    let mut violations = Vec::new();
    let mut names: Vec<&str> = tags.iter().map(|tag| tag.name.as_str()).collect();
    names.sort_unstable();
    if let Some(pair) = names.windows(2).find(|pair| pair[0] == pair[1]) {
        violations.push(format!("two brush tags are named `{}`", pair[0]));
    }
    for listed in SEE_THROUGH_BRUSH_CLASSES.iter().chain(OPAQUE_BRUSH_CLASSES) {
        if !brush_classes.iter().any(|class| class == listed) {
            violations.push(format!(
                "`{listed}` is no longer a brush class in {FGD_FILE}; drop it from this gate"
            ));
        }
    }
    for class in &brush_classes {
        let see_through = SEE_THROUGH_BRUSH_CLASSES.contains(&class.as_str());
        let opaque = OPAQUE_BRUSH_CLASSES.contains(&class.as_str());
        let matched: Vec<&str> = tags
            .iter()
            .filter(|tag| pattern_matches(&tag.pattern, class))
            .map(|tag| tag.name.as_str())
            .collect();
        match (see_through, opaque) {
            (true, false) if matched.len() != 1 => violations.push(format!(
                "`{class}` marks a volume and must match exactly one brush tag; it matches \
                 {matched:?}"
            )),
            (false, true) if !matched.is_empty() => violations.push(format!(
                "`{class}` has visible or solid brushwork but brush tags {matched:?} draw it \
                 see-through"
            )),
            (false, false) | (true, true) => violations.push(format!(
                "brush class `{class}` must be in exactly one of this gate's lists: \
                 see-through if it marks a volume, opaque if its brushwork is visible or solid"
            )),
            _ => {}
        }
    }
    assert!(
        violations.is_empty(),
        "{GAME_CONFIG} brush tags and {FGD_FILE} disagree:\n{}",
        violations.join("\n")
    );
}

#[test]
fn tag_patterns_match_as_globs() {
    assert!(pattern_matches("map_region", "map_region"));
    assert!(!pattern_matches("map_region", "map_regions"));
    assert!(pattern_matches("*_volume", "fog_volume"));
    assert!(pattern_matches("*_volume", "stream_split_volume"));
    assert!(!pattern_matches("*_volume", "volume"));
    assert!(!pattern_matches("*_volume", "fog_volume_x"));
    assert!(pattern_matches("stream_*_region", "stream_priority_region"));
    assert!(!pattern_matches("stream_*_region", "map_region"));
}
