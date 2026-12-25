// Repository gate over TrenchBroom's game config and the FGD: every brush
// class that is a region of effect draws see-through through exactly one
// `tags.brush` entry, no tag matches a class that is ordinary solid world
// brushwork, and every tag matches some class. Run by preflight's `cargo test`,
// beside the other surface gates.
// See: context/lib/build_pipeline.md §Custom FGD

use crate::environment_gates::fgd_class_declarations;

const FGD_FILE: &str = "sdk/TrenchBroom/postretro.fgd";
const GAME_CONFIG: &str = "sdk/TrenchBroom/GameConfig.cfg";

/// Brush classes that are regions of effect, not ordinary solid world
/// brushwork: the author must see into them. `fluid_volume` is one, though its
/// surface draws. Each matches exactly one tag, so each has one View-menu
/// toggle.
const SEE_THROUGH_BRUSH_CLASSES: &[&str] = &[
    "map_region",
    "trigger_teleport",
    "level_seam",
    "level_seam_prefetch",
    "ghost_link",
    "trigger_volume",
    "fluid_volume",
    "gravity_volume",
    "push_volume",
    "blocking_volume",
    "reflection_volume",
    "fog_volume",
    "emissive_volume",
    "sh_protect_volume",
    "stream_split_volume",
    "stream_resident_volume",
    "lightmap_scale_region",
    "stream_priority_region",
];

/// Brush classes that are ordinary solid world brushwork: the world, groups,
/// movers, switches and area-light brushwork. No tag matches one: a see-through
/// wall in the editor misleads.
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

/// Whether `name` matches `pattern`. Implements `*` (any run of characters)
/// only, case-sensitive; TrenchBroom's matcher accepts more. Every gap fails
/// closed: a pattern that leans on anything else matches no class here, which
/// the gate reports.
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

/// Every disagreement between the brush tags and an FGD's brush classes.
fn tag_violations(tags: &[BrushTag], brush_classes: &[String]) -> Vec<String> {
    let mut violations = Vec::new();
    let mut names: Vec<&str> = tags.iter().map(|tag| tag.name.as_str()).collect();
    names.sort_unstable();
    if let Some(pair) = names.windows(2).find(|pair| pair[0] == pair[1]) {
        violations.push(format!("two brush tags are named `{}`", pair[0]));
    }
    for tag in tags {
        if !brush_classes
            .iter()
            .any(|class| pattern_matches(&tag.pattern, class))
        {
            violations.push(format!(
                "brush tag `{}` pattern `{}` matches no brush class in {FGD_FILE}",
                tag.name, tag.pattern
            ));
        }
    }
    for listed in SEE_THROUGH_BRUSH_CLASSES.iter().chain(OPAQUE_BRUSH_CLASSES) {
        if !brush_classes.iter().any(|class| class == listed) {
            violations.push(format!(
                "`{listed}` is no longer a brush class in {FGD_FILE}; drop it from this gate"
            ));
        }
    }
    for class in brush_classes {
        let see_through = SEE_THROUGH_BRUSH_CLASSES.contains(&class.as_str());
        let opaque = OPAQUE_BRUSH_CLASSES.contains(&class.as_str());
        let matched: Vec<&str> = tags
            .iter()
            .filter(|tag| pattern_matches(&tag.pattern, class))
            .map(|tag| tag.name.as_str())
            .collect();
        match (see_through, opaque) {
            (true, false) if matched.len() != 1 => violations.push(format!(
                "`{class}` is a region of effect and must match exactly one brush tag; it \
                 matches {matched:?}"
            )),
            (false, true) if !matched.is_empty() => violations.push(format!(
                "`{class}` is solid world brushwork but brush tags {matched:?} draw it \
                 see-through"
            )),
            (false, false) | (true, true) => violations.push(format!(
                "brush class `{class}` must be in exactly one of this gate's lists: \
                 see-through if it is a region of effect, opaque if it is solid world \
                 brushwork"
            )),
            _ => {}
        }
    }
    violations
}

#[test]
fn every_region_brush_class_draws_see_through_and_no_solid_one_does() {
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
    let violations = tag_violations(&tags, &brush_classes);
    assert!(
        violations.is_empty(),
        "{GAME_CONFIG} brush tags and {FGD_FILE} disagree:\n{}",
        violations.join("\n")
    );
}

fn tag(name: &str, pattern: &str) -> BrushTag {
    BrushTag {
        name: name.to_string(),
        pattern: pattern.to_string(),
    }
}

/// Every class this gate lists, as an FGD would declare them.
fn listed_classes() -> Vec<String> {
    SEE_THROUGH_BRUSH_CLASSES
        .iter()
        .chain(OPAQUE_BRUSH_CLASSES)
        .map(|class| class.to_string())
        .collect()
}

/// One exact-name tag per see-through class: a set the gate accepts.
fn one_tag_per_see_through_class() -> Vec<BrushTag> {
    SEE_THROUGH_BRUSH_CLASSES
        .iter()
        .map(|class| tag(class, class))
        .collect()
}

fn assert_one_violation_mentioning(violations: &[String], needles: &[&str]) {
    assert_eq!(violations.len(), 1, "{violations:?}");
    for needle in needles {
        assert!(violations[0].contains(needle), "{needle:?}: {violations:?}");
    }
}

#[test]
fn one_tag_per_see_through_class_passes() {
    let violations = tag_violations(&one_tag_per_see_through_class(), &listed_classes());
    assert!(violations.is_empty(), "{violations:?}");
}

#[test]
fn a_brush_class_in_neither_list_is_a_violation() {
    let mut classes = listed_classes();
    classes.push("new_brush_class".to_string());
    let violations = tag_violations(&one_tag_per_see_through_class(), &classes);
    assert_one_violation_mentioning(&violations, &["`new_brush_class`", "exactly one of"]);
}

#[test]
fn a_see_through_class_matching_no_tag_is_a_violation() {
    let mut tags = one_tag_per_see_through_class();
    tags.retain(|tag| tag.pattern != "fog_volume");
    let violations = tag_violations(&tags, &listed_classes());
    assert_one_violation_mentioning(&violations, &["`fog_volume`", "exactly one brush tag"]);
}

#[test]
fn a_see_through_class_matching_two_tags_is_a_violation() {
    let mut tags = one_tag_per_see_through_class();
    tags.push(tag("Volumes", "*_volume"));
    let violations = tag_violations(&tags, &listed_classes());
    assert!(
        violations
            .iter()
            .any(|violation| violation.contains("`fog_volume`") && violation.contains("Volumes")),
        "{violations:?}"
    );
    assert!(
        violations
            .iter()
            .all(|violation| violation.contains("exactly one brush tag")),
        "{violations:?}"
    );
}

#[test]
fn a_tag_matching_an_opaque_class_is_a_violation() {
    let mut tags = one_tag_per_see_through_class();
    tags.push(tag("Switches", "switch"));
    let violations = tag_violations(&tags, &listed_classes());
    assert_one_violation_mentioning(&violations, &["`switch`", "solid world brushwork"]);
}

#[test]
fn two_tags_with_one_name_are_a_violation() {
    let mut tags = one_tag_per_see_through_class();
    tags.iter_mut()
        .find(|tag| tag.pattern == "fog_volume")
        .expect("fog_volume tag")
        .name = "map_region".to_string();
    let violations = tag_violations(&tags, &listed_classes());
    assert_one_violation_mentioning(&violations, &["two brush tags are named `map_region`"]);
}

// A renamed class must not leave a tag that matches nothing.
#[test]
fn a_tag_matching_no_brush_class_is_a_violation() {
    let classes = listed_classes();
    let dead = tag_violations(&[tag("Dead", "retired_class")], &classes);
    assert!(
        dead.iter()
            .any(|violation| violation.contains("`Dead`") && violation.contains("matches no")),
        "{dead:?}"
    );
    let live = tag_violations(&[tag("Region", "map_region")], &classes);
    assert!(
        !live
            .iter()
            .any(|violation| violation.contains("matches no")),
        "{live:?}"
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
