//! Selection terms: filters, scopes, regions, bounds and suggestions.
//!
//! See: context/lib/testing_guide.md

use super::advice::advice;
use super::bound::Fault;
use super::glob::Glob;
use super::term::{check, parse, terms, words};
use super::{Selection, select};
use crate::map::index::descriptor::Malformed;
use crate::map::index::{Ambiguous, Index};
use crate::map::test_maps::{
    cuboid, entity, map, parse as parse_map, plain, planes_brush, worldspawn,
};
use crate::map::view::ObjectId;

pub(super) fn run(index: &Index<'_>, typed: &[&str]) -> Selection {
    let words = words(typed);
    check(&words, std::slice::from_ref(index))
        .unwrap_or_else(|error| panic!("{typed:?}: {error:?}"));
    select(index, &terms(index, &words)).unwrap_or_else(|error| panic!("{typed:?}: {error:?}"))
}

pub(super) fn found(index: &Index<'_>, words: &[&str]) -> Vec<String> {
    run(index, words)
        .objects
        .into_iter()
        .map(|object| index.descriptor(object).to_string())
        .collect()
}

pub(super) fn light(number: usize, origin: &str, extra: &[(&str, &str)]) -> String {
    let mut keys = vec![("classname", "light"), ("origin", origin)];
    keys.extend_from_slice(extra);
    entity(number, &keys, &[])
}

pub(super) fn group(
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
fn a_scoped_class_term_selects_members_and_a_link_term_its_instances() {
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
    assert_eq!(found(&index, &["link:room"]), ["group#212", "group#300"]);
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
        group(3, "9", "lamp", &[("_tb_linked_group_id", "lamp_link")], &[]),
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
        ("group:lmap", "group", "lamp"),
        ("layer:Default Layr", "layer", "Default Layer"),
        ("members:lmap", "group or layer", "lamp"),
        ("link:lmap_link", "link", "lamp_link"),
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

/// Layer `props` holds group `fixture`, which holds a brush and group
/// `bulbs`, which holds a light.
fn props() -> String {
    map(&[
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
    ])
}

#[test]
fn container_terms_select_the_container() {
    let document = parse_map(&props());
    let index = Index::build(&document);
    assert_eq!(found(&index, &["group:fix*"]), ["group#9"]);
    assert_eq!(found(&index, &["group:*"]), ["group#9", "group#10"]);
    assert_eq!(found(&index, &["layer:props"]), ["layer#3"]);
    assert_eq!(found(&index, &["layer:Default Layer"]), ["layer#default"]);
    // `members:` selects what each holds, nested objects included.
    assert_eq!(
        found(&index, &["members:fix*"]),
        ["brush[0,0,0..8,8,8]", "group#10", "light@1,1,1"]
    );
    assert_eq!(
        found(&index, &["members:props"]),
        ["group#9", "brush[0,0,0..8,8,8]", "group#10", "light@1,1,1"]
    );
    assert_eq!(
        found(&index, &["members:Default Layer"]),
        ["brush[500,500,500..508,508,508]", "light@300,0,0"]
    );
    assert_eq!(
        found(&index, &["members:props", "class:light"]),
        ["light@1,1,1"]
    );
}

#[test]
fn a_container_term_beside_a_members_only_term_advises_members() {
    let document = parse_map(&instances());
    let index = Index::build(&document);
    let advised = |typed: &[&str]| -> Vec<String> {
        assert!(run(&index, typed).objects.is_empty(), "{typed:?}");
        advice(&index, &words(typed))
            .expect("nothing ambiguous")
            .iter()
            .map(ToString::to_string)
            .collect()
    };
    assert_eq!(
        advised(&["group:fixture", "class:light"]),
        ["`group:fixture` selects groups, not what they hold; for that, select members:fixture"]
    );
    assert_eq!(
        advised(&["layer:Default*", "class:light"]),
        [
            "`layer:Default*` selects layers, not what they hold; for that, select \
          'members:Default*'"
        ]
    );
    // A link's instances go by their groups' names.
    assert_eq!(
        advised(&["link:room", "class:light"]),
        ["`link:room` selects groups, not what they hold; for that, select members:room"]
    );
    assert_eq!(
        advised(&["group#212/group:fixture", "class:light"]),
        [
            "`group#212/group:fixture` selects groups, not what they hold; for that, select \
          'group#212/members:fixture'"
        ]
    );
    // Beside a group's descriptor, the terms go inside its scope.
    assert_eq!(
        advised(&["group#212", "class:light", "kind:entity"]),
        [
            "`group#212` selects the group, not what it holds; for that, select \
          'group#212/class:light' 'group#212/kind:entity'"
        ]
    );
    assert!(advised(&["group#212", "class:trigger_volume"]).is_empty());
    // Advice is a term that works: `members:` finds none of these either.
    assert!(advised(&["group:fixture", "class:trigger_volume"]).is_empty());
}

#[test]
fn descriptors_select_all_they_name() {
    let document = parse_map(&map(&[
        worldspawn(&[
            plain([0.0; 3], [8.0; 3]),
            cuboid([16.0; 3], [24.0; 3], ["floor"; 6]),
            plain([32.0; 3], [40.0; 3]),
        ]),
        light(1, "0 0 0", &[("label", "lamp")]),
        light(2, "8 0 0", &[("label", "lamp")]),
        group(3, "9", "hall", &[], &[]),
        light(4, "300 0 0", &[("_tb_group", "9")]),
    ]));
    let index = Index::build(&document);
    let (first, second) = ("brush[0,0,0..8,8,8]", "brush[16,16,16..24,24,24]");
    // File order, whatever order they are typed in.
    assert_eq!(found(&index, &[second, first]), [first, second]);
    assert_eq!(found(&index, &[second, first, "texture:floor"]), [second]);
    // Two descriptors of one object select it once.
    assert_eq!(
        found(&index, &["light@0,0,0", "label:lamp"]),
        ["light@0,0,0", "light@8,0,0"]
    );
    // A brush and another's face: a texture term reads each as what it is.
    let face = "brush[0,0,0..8,8,8]:+z";
    assert_eq!(found(&index, &[face, second]), [face, second]);
    assert_eq!(found(&index, &[face, second, "texture:floor"]), [second]);
    // A scoped descriptor names only what its group holds.
    let selection = run(&index, &["group#9/light@0,0,0", "group#9/light@300,0,0"]);
    let counts = |selection: &Selection| -> Vec<(usize, usize, usize)> {
        let descriptors = selection.descriptors.iter();
        descriptors
            .map(|held| (held.term, held.named, held.kept))
            .collect()
    };
    assert_eq!(counts(&selection), [(0, 0, 0), (1, 1, 1)]);
    // A filter is counted as no descriptor.
    let selection = run(&index, &["texture:floor", first, second]);
    assert_eq!(counts(&selection), [(1, 1, 0), (2, 1, 1)]);
}

#[test]
fn a_group_term_beside_a_region_matches_by_members() {
    let region = |number: usize, name: &str, at: f64| {
        entity(
            number,
            &[("classname", "map_region"), ("name", name)],
            &[plain([at, 0.0, 0.0], [at + 100.0, 100.0, 100.0])],
        )
    };
    let document = parse_map(&map(&[
        worldspawn(&[]),
        region(1, "hall", 0.0),
        region(2, "attic", 1000.0),
        // In the hall, and reaching outside it.
        group(
            3,
            "9",
            "lamp",
            &[("_tb_linked_group_id", "lamp")],
            &[plain([90.0, 0.0, 0.0], [180.0, 8.0, 8.0])],
        ),
        // Outside.
        group(
            4,
            "10",
            "lamp",
            &[("_tb_linked_group_id", "lamp")],
            &[plain([190.0, 0.0, 0.0], [280.0, 8.0, 8.0])],
        ),
        // A lamp whose own group holds the light in the hall.
        group(5, "11", "lamp", &[], &[]),
        group(6, "12", "bulb", &[("_tb_group", "11")], &[]),
        light(7, "50 50 50", &[("_tb_group", "12")]),
        entity(
            8,
            &[
                ("classname", "func_group"),
                ("_tb_type", "_tb_layer"),
                ("_tb_name", "props"),
                ("_tb_id", "13"),
            ],
            &[],
        ),
        light(9, "1050 50 50", &[("_tb_layer", "13")]),
    ]));
    let index = Index::build(&document);
    let hall_box = "bounds:0,0,0..100,100,100";
    for region in ["in:hall", hall_box] {
        assert_eq!(
            found(&index, &["group:lamp", region]),
            ["group#9", "group#11"],
            "{region}"
        );
        assert_eq!(found(&index, &[region, "link:lamp"]), ["group#9"]);
        assert_eq!(
            found(&index, &["kind:group", region]),
            ["group#9", "group#11", "group#12"]
        );
        assert_eq!(found(&index, &["kind:layer", region]), ["layer#default"]);
        // Alone the region holds members only, their containers never.
        let alone = found(&index, &[region]);
        assert!(alone.contains(&"light@50,50,50".to_string()), "{alone:?}");
        assert!(
            !alone
                .iter()
                .any(|held| held.starts_with("group#") || held.starts_with("layer#")),
            "{alone:?}"
        );
        assert!(found(&index, &["group#9", region]).is_empty());
    }
    assert_eq!(found(&index, &["layer:props", "in:attic"]), ["layer#13"]);
    assert!(found(&index, &["layer:props", "in:hall"]).is_empty());
    // Inside a scope the two terms meet the same way.
    assert_eq!(
        found(&index, &["group#11/group:bulb", "in:hall"]),
        ["group#12"]
    );
    assert_eq!(
        found(&index, &["group:bulb", "group#11/in:hall"]),
        ["group#12"]
    );
}

#[test]
fn normal_selects_faces_on_one_axis() {
    // A wedge, its slope facing between +x and +z, beside a box.
    let wedge = planes_brush(
        &[
            ([-1.0, 0.0, 0.0], [0.0; 3]),
            ([0.0, -1.0, 0.0], [0.0; 3]),
            ([0.0, 1.0, 0.0], [0.0, 64.0, 0.0]),
            ([0.0, 0.0, -1.0], [0.0; 3]),
            ([1.0, 0.0, 1.0], [64.0, 0.0, 0.0]),
        ],
        "wall",
    );
    let document = parse_map(&map(&[
        worldspawn(&[plain([100.0; 3], [164.0; 3])]),
        group(1, "9", "ramp", &[], &[wedge]),
    ]));
    let index = Index::build(&document);
    assert_eq!(
        found(&index, &["normal:+z"]),
        ["brush[100,100,100..164,164,164]:+z"]
    );
    // The slope matches no axis.
    assert_eq!(
        found(&index, &["members:ramp", "normal:-z"]),
        ["brush[0,0,0..64,64,64]:-z"]
    );
    for axis in ["normal:+x", "normal:+z"] {
        assert!(found(&index, &["members:ramp", axis]).is_empty(), "{axis}");
    }
    assert_eq!(found(&index, &["members:ramp", "kind:face"]).len(), 5);
    assert_eq!(
        found(&index, &["group#9/normal:-x", "bounds:0,0,0..8,8,8"]),
        ["brush[0,0,0..64,64,64]:-x"]
    );
    for word in ["normal:", "normal:z", "normal:+w", "normal:(0,0,1)"] {
        assert!(parse(word).is_err(), "{word}");
    }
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
        ["group#212/fixture"]
    );
    assert_eq!(
        found(&index, &["group#212/members:fixture"]),
        ["light@20,0,0", "light@21,0,0"]
    );
    // The scope itself and its ancestors are not among its groups.
    assert!(found(&index, &["group#212/group:room"]).is_empty());
    assert!(found(&index, &["group#212/members:room"]).is_empty());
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
        found(&index, &["members:Default Layer"]),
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
fn scoped_members_of_a_layer_find_the_scopes_objects_in_it() {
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
        found(&index, &["group#5/members:props"]),
        ["group#6", "light@1,1,1"]
    );
    assert!(found(&index, &["group#7/members:props"]).is_empty());
    assert_eq!(
        found(&index, &["group#7/members:Default Layer"]),
        ["light@40,0,0"]
    );
    // No group holds a layer.
    assert!(found(&index, &["group#5/layer:props"]).is_empty());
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

/// A `/` after a group's name, where only its descriptor takes one, is told
/// the terms that look inside by name.
#[test]
fn a_scope_typed_by_name_is_told_the_terms_that_work() {
    let hall = group(1, "3", "hall", &[], &[plain([0.0; 3], [16.0; 3])]);
    let document = parse_map(&map(&[worldspawn(&[]), hall]));
    let index = Index::build(&document);
    let refused = |word| match check(&words(&[word]), std::slice::from_ref(&index)) {
        Err(Fault::Malformed(Malformed(fault))) => fault,
        read => panic!("{word}: {read:?}"),
    };
    let mend = "by name select members:hall normal:+z";
    let malformed = refused("hall/normal:+z");
    assert!(malformed.ends_with(mend), "{malformed}");
    let missing = run(&index, &["group:hall/normal:+z"]).suggestions[0].to_string();
    assert!(missing.ends_with(mend), "{missing}");
    assert_eq!(found(&index, &["members:hall", "normal:+z"]).len(), 1);
    assert!(!refused("hall/wall").contains("by name"));
}
