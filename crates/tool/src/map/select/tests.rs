//! Selection terms: filters, scopes, regions, bounds and suggestions.
//!
//! See: context/lib/testing_guide.md

use super::glob::Glob;
use super::term::{check, parse, terms, words};
use super::{Selection, select};
use crate::map::index::{Ambiguous, Index};
use crate::map::test_maps::{cuboid, entity, map, parse as parse_map, plain, worldspawn};
use crate::map::view::ObjectId;

fn run(index: &Index<'_>, typed: &[&str]) -> Selection {
    let words = words(typed);
    check(&words, std::slice::from_ref(index))
        .unwrap_or_else(|error| panic!("{typed:?}: {error:?}"));
    select(index, &terms(index, &words)).unwrap_or_else(|error| panic!("{typed:?}: {error:?}"))
}

fn found(index: &Index<'_>, words: &[&str]) -> Vec<String> {
    run(index, words)
        .objects
        .into_iter()
        .map(|object| index.descriptor(object).to_string())
        .collect()
}

fn light(number: usize, origin: &str, extra: &[(&str, &str)]) -> String {
    let mut keys = vec![("classname", "light"), ("origin", origin)];
    keys.extend_from_slice(extra);
    entity(number, &keys, &[])
}

fn group(
    number: usize,
    id: &str,
    name: &str,
    extra: &[(&str, &str)],
    brushes: &[String],
) -> String {
    let mut keys = vec![
        ("classname", "func_group"),
        ("_tb_type", "_tb_group"),
        ("_tb_name", name),
        ("_tb_id", id),
    ];
    keys.extend_from_slice(extra);
    entity(number, &keys, brushes)
}

#[test]
fn globs_match_whole_values() {
    assert!(Glob::new("concrete_*").matches("concrete_floor"));
    assert!(!Glob::new("concrete_*").matches("old_concrete_floor"));
    assert!(Glob::new("l?ght").matches("light"));
    assert!(!Glob::new("Light").matches("light"));
    assert!(Glob::new("a*b*c").matches("aXXbYYc"));
    assert!(Glob::new("[1]").matches("[1]"));
    assert!(Glob::new("*").matches(""));
}

#[test]
fn scoped_class_and_link_terms_select_members() {
    let document = parse_map(&map(&[
        worldspawn(&[]),
        group(
            1,
            "9",
            "crates",
            &[("_tb_linked_group_id", "solo")],
            &[plain([0.0; 3], [8.0; 3])],
        ),
        light(2, "1 1 1", &[("_tb_group", "9")]),
        light(3, "100 0 0", &[]),
        group(4, "212", "room", &[("_tb_linked_group_id", "room")], &[]),
        group(
            5,
            "213",
            "fixture",
            &[("_tb_group", "212"), ("_tb_linked_group_id", "f")],
            &[],
        ),
        light(6, "201 0 0", &[("_tb_group", "213")]),
        group(7, "300", "room", &[("_tb_linked_group_id", "room")], &[]),
        light(8, "301 0 0", &[("_tb_group", "300")]),
    ]));
    let index = Index::build(&document);
    assert_eq!(found(&index, &["group#9/class:light"]), ["light@1,1,1"]);
    assert_eq!(
        found(&index, &["link:room"]),
        ["group#212/fixture", "light@201,0,0", "light@301,0,0"]
    );
}

#[test]
fn faces_appear_only_under_face_descriptor_or_kind_face() {
    let document = parse_map(&map(&[worldspawn(&[cuboid(
        [0.0; 3],
        [64.0; 3],
        ["wall", "wall", "floor", "ceiling", "wall", "wall"],
    )])]));
    let index = Index::build(&document);
    assert_eq!(
        found(&index, &[]),
        ["worldspawn", "layer#default", "brush[0,0,0..64,64,64]"]
    );
    assert_eq!(
        found(&index, &["texture:floor"]),
        ["brush[0,0,0..64,64,64]"]
    );
    assert_eq!(
        found(&index, &["texture:floor", "kind:face"]),
        ["brush[0,0,0..64,64,64]:-z"]
    );
    assert_eq!(found(&index, &["kind:face"]).len(), 6);
    assert_eq!(
        found(&index, &["brush[0,0,0..64,64,64]:+z"]),
        ["brush[0,0,0..64,64,64]:+z"]
    );
    assert_eq!(
        found(&index, &["brush[0,0,0..64,64,64]"]),
        ["brush[0,0,0..64,64,64]"]
    );
}

#[test]
fn unknown_terms_suggest_close_matches() {
    let document = parse_map(&map(&[
        worldspawn(&[plain([0.0; 3], [8.0; 3])]),
        light(
            1,
            "0 0 0",
            &[("label", "east_lamp"), ("name", "hall_light")],
        ),
        entity(
            2,
            &[("classname", "map_region"), ("name", "arrival_hall")],
            &[plain([0.0; 3], [64.0; 3])],
        ),
    ]));
    let index = Index::build(&document);
    let selection = run(&index, &["class:ligth"]);
    assert!(selection.objects.is_empty());
    assert_eq!(selection.suggestions[0].what, "class");
    assert_eq!(selection.suggestions[0].close, ["light"]);
    assert_eq!(
        selection.suggestions[0].to_string(),
        "no class `ligth` in the map; did you mean `light`?"
    );
    for (word, what, close) in [
        ("texture:wal", "texture", "wall"),
        ("in:arival_hall", "region", "arrival_hall"),
        ("label:east_lmp", "label", "east_lamp"),
        ("name:hal_light", "name", "hall_light"),
        ("region:arrival_hal", "region", "arrival_hall"),
        ("key:_colr", "key", "_color"),
    ] {
        let selection = run(&index, &[word]);
        if what == "key" {
            // The map holds no `_color`; nothing close either.
            assert_eq!(selection.suggestions[0].what, "key");
            continue;
        }
        assert!(selection.objects.is_empty(), "{word}");
        assert_eq!(selection.suggestions[0].what, what, "{word}");
        assert_eq!(selection.suggestions[0].close, [close], "{word}");
    }
}

#[test]
fn key_terms_match_presence_and_value_glob() {
    let document = parse_map(&map(&[
        worldspawn(&[]),
        light(1, "0 0 0", &[("_color", "255 200 160")]),
        light(2, "8 0 0", &[("_color", "100 100 100")]),
        light(3, "16 0 0", &[]),
    ]));
    let index = Index::build(&document);
    assert_eq!(
        found(&index, &["key:_color"]),
        ["light@0,0,0", "light@8,0,0"]
    );
    assert_eq!(found(&index, &["key:_color=255 *"]), ["light@0,0,0"]);
    assert!(run(&index, &["key:_color"]).suggestions.is_empty());
}

#[test]
fn group_and_layer_globs_select_members_not_containers() {
    let document = parse_map(&map(&[
        worldspawn(&[plain([500.0; 3], [508.0; 3])]),
        entity(
            1,
            &[
                ("classname", "func_group"),
                ("_tb_type", "_tb_layer"),
                ("_tb_name", "props"),
                ("_tb_id", "3"),
            ],
            &[],
        ),
        group(
            2,
            "9",
            "fixture",
            &[("_tb_layer", "3")],
            &[plain([0.0; 3], [8.0; 3])],
        ),
        group(3, "10", "bulbs", &[("_tb_group", "9")], &[]),
        light(4, "1 1 1", &[("_tb_group", "10")]),
        light(5, "300 0 0", &[]),
    ]));
    let index = Index::build(&document);
    assert_eq!(
        found(&index, &["group:fix*"]),
        ["brush[0,0,0..8,8,8]", "group#10", "light@1,1,1"]
    );
    assert_eq!(
        found(&index, &["layer:props"]),
        ["group#9", "brush[0,0,0..8,8,8]", "group#10", "light@1,1,1"]
    );
    assert_eq!(
        found(&index, &["layer:Default Layer"]),
        ["brush[500,500,500..508,508,508]", "light@300,0,0"]
    );
}

/// Research pin R-27 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn bounds_term_matches_objects_touching_its_faces() {
    let document = parse_map(&map(&[
        worldspawn(&[plain([64.0, 0.0, 0.0], [128.0, 64.0, 64.0])]),
        light(1, "64 32 32", &[]),
    ]));
    let index = Index::build(&document);
    assert_eq!(
        found(&index, &["bounds:0,0,0..64,64,64"]),
        ["light@64,32,32"]
    );
}

/// Research pin R-34 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn in_term_scopes_to_regions_a_name_cannot_reach() {
    let document = parse_map(&map(&[
        worldspawn(&[plain([208.0; 3], [216.0; 3])]),
        entity(
            1,
            &[("classname", "map_region"), ("locked", "1")],
            &[plain([0.0; 3], [64.0; 3])],
        ),
        light(2, "32 32 32", &[]),
        entity(
            3,
            &[("classname", "map_region"), ("name", "hall/east")],
            &[plain([200.0; 3], [264.0; 3])],
        ),
    ]));
    let index = Index::build(&document);
    let unnamed = index.descriptor(ObjectId::Entity(0)).to_string();
    let named = index.descriptor(ObjectId::Entity(2)).to_string();
    assert_eq!(
        found(&index, &[&format!("in:{unnamed}")]),
        ["light@32,32,32"]
    );
    assert_eq!(
        found(&index, &[&format!("in:{named}")]),
        ["brush[208,208,208..216,216,216]"]
    );
    assert_eq!(
        found(&index, &["in:hall/east"]),
        ["brush[208,208,208..216,216,216]"]
    );
    assert_eq!(found(&index, &["in:hall/east", "kind:face"]).len(), 6);
}

/// Linked instances 212 and 300. 212 holds a light at the origin, a brush
/// textured `neon/glow_panel`, groups named `worldspawn`, `fixture` (two
/// lights), `door:north`, `lamp*` and `lamp_a`, and groups whose names
/// a path step cannot hold.
fn instances() -> String {
    let mut entities = vec![
        worldspawn(&[]),
        group(
            1,
            "212",
            "room",
            &[("_tb_linked_group_id", "room")],
            &[cuboid([0.0; 3], [8.0; 3], ["neon/glow_panel"; 6])],
        ),
        light(2, "0 0 0", &[("_tb_group", "212")]),
        group(
            3,
            "213",
            "worldspawn",
            &[("_tb_group", "212")],
            &[plain([10.0; 3], [12.0; 3])],
        ),
        group(4, "214", "fixture", &[("_tb_group", "212")], &[]),
        light(5, "20 0 0", &[("_tb_group", "214")]),
        light(6, "21 0 0", &[("_tb_group", "214")]),
        group(
            7,
            "215",
            "door:north",
            &[("_tb_group", "212")],
            &[plain([30.0; 3], [32.0; 3])],
        ),
        group(8, "216", "lamp*", &[("_tb_group", "212")], &[]),
        light(9, "40 0 0", &[("_tb_group", "216")]),
        group(10, "217", "lamp_a", &[("_tb_group", "212")], &[]),
        light(11, "41 0 0", &[("_tb_group", "217")]),
        group(12, "300", "room", &[("_tb_linked_group_id", "room")], &[]),
        group(13, "301", "fixture", &[("_tb_group", "300")], &[]),
        light(14, "520 0 0", &[("_tb_group", "301")]),
        light(15, "521 0 0", &[("_tb_group", "301")]),
    ];
    for (offset, name) in ["x~2", "a#b", "w[1]"].iter().enumerate() {
        let id = (220 + offset).to_string();
        let at = 60.0 + offset as f64 * 4.0;
        entities.push(group(
            16 + offset,
            &id,
            name,
            &[("_tb_group", "212")],
            &[plain([at; 3], [at + 2.0; 3])],
        ));
    }
    map(&entities)
}

/// Research pin R-43 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn group_filter_inside_a_scope_is_not_a_path_step() {
    let document = parse_map(&instances());
    let index = Index::build(&document);
    assert_eq!(found(&index, &["group#212/fixture"]), ["group#212/fixture"]);
    assert_eq!(
        found(&index, &["group#212/group:fixture"]),
        ["light@20,0,0", "light@21,0,0"]
    );
    assert_eq!(found(&index, &["group#212/lamp*"]), ["group#212/lamp*"]);
    assert!(parse("group#212/door:north").is_err());
}

/// Research pin R-50 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn terms_and_path_steps_combine_in_one_scope() {
    let document = parse_map(&instances());
    let index = Index::build(&document);
    assert_eq!(found(&index, &["group#212/light@0,0,0"]), ["light@0,0,0"]);
    assert_eq!(
        found(&index, &["group#212/texture:neon/*"]),
        ["brush[0,0,0..8,8,8]"]
    );
    let worldspawn_group = index.descriptor(ObjectId::Group(1));
    assert!(worldspawn_group.starts_with("group["), "{worldspawn_group}");
    assert!(found(&index, &["group#212/worldspawn"]).is_empty());
}

/// Research pin R-55 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn path_steps_the_step_test_excludes_fail_to_parse() {
    let document = parse_map(&instances());
    let index = Index::build(&document);
    for word in ["group#212/x~2", "group#212/a#b", "group#212/w[1]"] {
        assert!(parse(word).is_err(), "{word}");
    }
    let brush = index.descriptor(ObjectId::Brush(0)).to_string();
    assert_eq!(found(&index, &[&format!("group#212/{brush}")]), [brush]);
}

#[test]
fn ambiguous_steps_and_scopes_refuse() {
    let document = parse_map(&map(&[
        worldspawn(&[]),
        group(1, "212", "room", &[], &[]),
        group(
            2,
            "213",
            "fixture",
            &[("_tb_group", "212")],
            &[plain([0.0; 3], [8.0; 3])],
        ),
        group(
            3,
            "214",
            "fixture",
            &[("_tb_group", "212")],
            &[plain([20.0; 3], [28.0; 3])],
        ),
    ]));
    let index = Index::build(&document);
    let words = words(&["group#212/fixture/class:light"]);
    assert_eq!(
        select(&index, &terms(&index, &words)),
        Err(Ambiguous::groups(vec![1, 2]))
    );
}

/// Research pin R-53 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn kind_group_finds_none_when_trenchbroom_will_not_load_the_containers() {
    let document = parse_map(&map(&[
        worldspawn(&[]),
        group(1, "3", "", &[], &[plain([0.0; 3], [8.0; 3])]),
        light(2, "4 4 4", &[("_tb_group", "3")]),
        group(3, "0", "zero", &[], &[plain([20.0; 3], [28.0; 3])]),
        entity(
            4,
            &[
                ("classname", "func_group"),
                ("_tb_type", "_tb_layer"),
                ("_tb_name", "  "),
                ("_tb_id", "4"),
            ],
            &[plain([40.0; 3], [48.0; 3])],
        ),
    ]));
    let index = Index::build(&document);
    assert!(found(&index, &["kind:group"]).is_empty());
    assert_eq!(found(&index, &["kind:layer"]), ["layer#default"]);
    assert_eq!(
        found(&index, &["layer:Default Layer"]),
        [
            "brush[0,0,0..8,8,8]",
            "light@4,4,4",
            "brush[20,20,20..28,28,28]",
            "brush[40,40,40..48,48,48]"
        ]
    );
}

#[test]
fn malformed_terms_are_refused() {
    for word in [
        "kind:wall",
        "bounds:1,2..3",
        "class:",
        "frob:x",
        "brush[0,0,0..1,1,1]~0",
        "light@1,2",
    ] {
        assert!(parse(word).is_err(), "{word}");
    }
}

#[test]
fn scoped_layer_find_matches_scope_members_in_that_layer() {
    let document = parse_map(&map(&[
        worldspawn(&[]),
        entity(
            1,
            &[
                ("classname", "func_group"),
                ("_tb_type", "_tb_layer"),
                ("_tb_name", "props"),
                ("_tb_id", "3"),
            ],
            &[],
        ),
        group(2, "5", "fixture", &[("_tb_layer", "3")], &[]),
        group(3, "6", "bulbs", &[("_tb_group", "5")], &[]),
        light(4, "1 1 1", &[("_tb_group", "6")]),
        group(5, "7", "loose", &[], &[]),
        light(6, "40 0 0", &[("_tb_group", "7")]),
    ]));
    let index = Index::build(&document);
    assert_eq!(
        found(&index, &["group#5/layer:props"]),
        ["group#6", "light@1,1,1"]
    );
    assert!(found(&index, &["group#7/layer:props"]).is_empty());
    assert_eq!(
        found(&index, &["group#7/layer:Default Layer"]),
        ["light@40,0,0"]
    );
}

#[test]
fn flat_bounds_find_matches_point_entities_only() {
    let document = parse_map(&map(&[
        worldspawn(&[plain([0.0; 3], [64.0; 3])]),
        light(1, "32 32 64", &[]),
        light(2, "32 32 0", &[]),
        light(3, "32 32 65", &[]),
    ]));
    let index = Index::build(&document);
    // The box lies on the brush's top face and holds two origins.
    assert_eq!(
        found(&index, &["bounds:0,0,64..64,64,64"]),
        ["light@32,32,64"]
    );
    assert_eq!(found(&index, &["bounds:0,0,0..64,64,0"]), ["light@32,32,0"]);
    // A flat box through the brush's middle holds no solid.
    assert!(found(&index, &["bounds:0,0,32..64,64,32"]).is_empty());
}

#[test]
fn empty_identity_terms_parse_as_malformed() {
    for word in ["label:", "name:", "region:", "group#5/label:"] {
        assert!(parse(word).is_err(), "{word}");
    }
}

#[test]
fn malformed_scoped_word_reports_the_whole_word() {
    for word in ["group#10/", "group#10/kind:wall", "group#10/fixture/frob:x"] {
        let error = parse(word).expect_err(word);
        assert!(
            error.0.contains(&format!("`{word}`")),
            "{word}: {}",
            error.0
        );
    }
}

#[test]
fn texture_suggestions_compare_the_name_after_the_collection() {
    let document = parse_map(&map(&[worldspawn(&[cuboid(
        [0.0; 3],
        [8.0; 3],
        ["concrete/wall"; 6],
    )])]));
    let index = Index::build(&document);
    let selection = run(&index, &["texture:wall"]);
    assert!(selection.objects.is_empty());
    assert_eq!(selection.suggestions.len(), 1);
    assert_eq!(selection.suggestions[0].close, ["concrete/wall"]);
}

// Regression: `group#5/w:eird@16,8,8` exited 2 though `w:eird@16,8,8`
// selected the entity; the scope's inner term went through the grammar only.
#[test]
fn scope_inner_term_selects_by_printed_text_before_the_grammar() {
    let document = parse_map(&map(&[
        worldspawn(&[]),
        group(1, "5", "room", &[], &[]),
        entity(
            2,
            &[
                ("classname", "w:eird"),
                ("origin", "16 8 8"),
                ("_tb_group", "5"),
            ],
            &[],
        ),
        // `a/b@0,0,0` would read as path step `a`, then a term.
        entity(
            3,
            &[
                ("classname", "a/b"),
                ("origin", "0 0 0"),
                ("_tb_group", "5"),
            ],
            &[],
        ),
        group(4, "6", "a", &[("_tb_group", "5")], &[]),
        entity(5, &[("classname", "w:eird"), ("origin", "16 8 8")], &[]),
    ]));
    let index = Index::build(&document);
    assert_eq!(
        found(&index, &["group#5/w:eird@16,8,8~1"]),
        ["w:eird@16,8,8~1"]
    );
    assert!(found(&index, &["group#5/w:eird@16,8,8~2"]).is_empty());
    assert_eq!(found(&index, &["group#5/a/b@0,0,0"]), ["a/b@0,0,0"]);
    // The grammar alone cannot read either inner term.
    assert!(parse("group#5/w:eird@16,8,8~1").is_err());
    // `check` reads a scope's inner text by what any map prints.
    let other = parse_map(&map(&[worldspawn(&[])]));
    let other = Index::build(&other);
    let words = words(&["group#5/w:eird@16,8,8~1"]);
    assert!(check(&words, &[other]).is_err());
    assert!(check(&words, std::slice::from_ref(&index)).is_ok());
}
