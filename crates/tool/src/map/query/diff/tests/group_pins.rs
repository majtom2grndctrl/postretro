//! `diff` pins on pairing groups and layers, linked instances above all.
//!
//! See: context/lib/testing_guide.md

use super::super::tests::diff;
use super::fixtures::*;

/// A group with a link id, inside `parent` when given, holding `brushes`.
fn linked(id: &str, name: &str, link: &str, parent: Option<&str>, brushes: &[String]) -> String {
    let mut extra = vec![("_tb_linked_group_id", link)];
    if let Some(parent) = parent {
        extra.push(("_tb_group", parent));
    }
    group(id, name, &extra, brushes)
}

fn lamp(at: [f64; 3], parent: &str, label: Option<&str>) -> String {
    let mut keys = vec![("_tb_group", parent)];
    if let Some(label) = label {
        keys.push(("label", label));
    }
    light(at, &keys)
}

fn mirrored(a: &str, b: &str) -> (Vec<String>, Vec<String>) {
    (diff(a, b), diff(b, a))
}

/// Research pin R-40 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn diff_ignores_nested_group_ids_renumbered_by_a_sibling_sync() {
    let build = |fixture_a: &str, fixture_b: &str| {
        map(&[
            ws(&[]),
            linked("212", "room", "room", None, &[]),
            linked(
                fixture_a,
                "fixture",
                "f",
                Some("212"),
                &[cube([10.0; 3], 4.0)],
            ),
            lamp([12.0; 3], fixture_a, Some("lamp")),
            linked("300", "room", "room", None, &[]),
            linked(
                fixture_b,
                "fixture",
                "f",
                Some("300"),
                &[cube([110.0; 3], 4.0)],
            ),
            lamp([112.0; 3], fixture_b, Some("lamp")),
        ])
    };
    assert!(diff(&build("213", "301"), &build("913", "801")).is_empty());
}

/// Research pin R-42 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn diff_reports_a_reused_group_id_as_a_rename_with_content_removed_and_added() {
    let a = map(&[ws(&[]), group("9", "crate", &[], &[cube([0.0; 3], 16.0)])]);
    let b = map(&[
        ws(&[]),
        group("9", "lamp", &[], &[]),
        light([300.0, 0.0, 0.0], &[("_tb_group", "9")]),
    ]);
    assert_eq!(
        diff(&a, &b),
        [
            "~ group#9 -> group#9: renamed[crate->lamp]",
            "- brush[0,0,0..16,16,16]",
            "+ light@300,0,0"
        ]
    );
}

/// Research pin R-44 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn diff_readdresses_a_linked_instance_fixture_and_removes_a_deleted_twin() {
    let build = |with_300: bool| {
        let mut entities = vec![
            ws(&[]),
            linked("7", "shelf", "solo", None, &[]),
            linked("8", "crate", "crate", Some("7"), &[cube([0.0; 3], 8.0)]),
            linked("212", "room", "room", None, &[]),
            linked("213", "fixture", "f", Some("212"), &[cube([100.0; 3], 8.0)]),
        ];
        if with_300 {
            entities.push(linked("300", "room", "room", None, &[]));
            entities.push(linked(
                "301",
                "fixture",
                "f",
                Some("300"),
                &[cube([200.0; 3], 8.0)],
            ));
        }
        map(&entities)
    };
    assert_eq!(
        diff(&build(true), &build(false)),
        [
            "~ group#212/fixture -> group#213: readdressed",
            "- group#300",
            "- group#300/fixture",
            "- brush[200,200,200..208,208,208]",
        ]
    );
}

/// Research pin R-47 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn diff_reports_a_renamed_group_and_its_moved_members_separately() {
    let build = |name: &str, shift: f64| {
        map(&[
            ws(&[]),
            group("9", name, &[], &[cube([shift, 0.0, 0.0], 16.0)]),
            light([shift + 4.0, 4.0, 4.0], &[("_tb_group", "9")]),
        ])
    };
    assert_eq!(
        diff(&build("crate", 0.0), &build("lamp", 0.0)),
        ["~ group#9 -> group#9: renamed[crate->lamp]"]
    );
    assert_eq!(
        diff(&build("crate", 0.0), &build("lamp", 100.0)),
        [
            "~ group#9 -> group#9: renamed[crate->lamp]",
            "~ brush[0,0,0..16,16,16] -> brush[100,0,0..116,16,16]: moved",
            "~ light@4,4,4 -> light@104,4,4: moved",
        ]
    );
}

/// Research pin R-48 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn diff_follows_a_renamed_outer_group_whose_nested_id_changed() {
    let a = map(&[
        ws(&[]),
        linked("212", "room", "room", None, &[]),
        linked("213", "fixture", "f", Some("212"), &[]),
        lamp([10.0; 3], "213", Some("lamp")),
        linked("300", "room", "room", None, &[]),
        linked("301", "fixture", "f", Some("300"), &[]),
        lamp([110.0; 3], "301", Some("lamp")),
    ]);
    let b = map(&[
        ws(&[]),
        linked("212", "room", "room", None, &[]),
        linked("213", "fixture", "f", Some("212"), &[]),
        lamp([10.0; 3], "213", Some("lamp")),
        linked("300", "annex", "room", None, &[]),
        linked("401", "fixture", "f", Some("300"), &[]),
        lamp([510.0; 3], "401", Some("lamp")),
    ]);
    assert_eq!(
        diff(&a, &b),
        [
            "~ group#300 -> group#300: renamed[room->annex]",
            "~ group#300/fixture/label:lamp -> group#300/fixture/label:lamp: moved",
        ]
    );
}

/// Research pin R-51 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn diff_reports_a_rename_on_one_linked_instance_alone() {
    let build = |name: &str| {
        map(&[
            ws(&[]),
            linked("212", "room", "room", None, &[]),
            linked("213", "fixture", "f", Some("212"), &[]),
            lamp([10.0; 3], "213", Some("lamp")),
            linked("300", name, "room", None, &[]),
            linked("301", "fixture", "f", Some("300"), &[]),
            lamp([110.0; 3], "301", Some("lamp")),
        ])
    };
    assert_eq!(
        diff(&build("room"), &build("room_b")),
        ["~ group#300 -> group#300: renamed[room->room_b]"]
    );
}

/// Research pin R-52 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn diff_reports_renamed_layers_and_reused_layer_ids_by_content() {
    let a = map(&[
        ws(&[]),
        layer(
            "3",
            "walls",
            &[cube([0.0; 3], 16.0), cube([32.0, 0.0, 0.0], 16.0)],
        ),
        layer("4", "lights", &[]),
        light([5.0; 3], &[("_tb_layer", "4")]),
    ]);
    let b = map(&[
        ws(&[]),
        layer(
            "3",
            "structure",
            &[cube([0.0; 3], 16.0), cube([32.0, 0.0, 0.0], 16.0)],
        ),
        layer("4", "props", &[cube([300.0, 0.0, 0.0], 16.0)]),
    ]);
    assert_eq!(
        diff(&a, &b),
        [
            "~ layer#3 -> layer#3: renamed[walls->structure]",
            "~ layer#4 -> layer#4: renamed[lights->props]",
            "- light@5,5,5",
            "+ brush[300,0,0..316,16,16]",
        ]
    );
}

/// Research pin R-53 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn diff_ignores_containers_trenchbroom_saves_but_will_not_load() {
    let a = map(&[
        ws(&[]),
        group("3", "", &[], &[cube([0.0; 3], 8.0)]),
        light([4.0; 3], &[("_tb_group", "3")]),
        group("0", "zero", &[], &[cube([20.0; 3], 8.0)]),
        layer("4", "  ", &[cube([40.0; 3], 8.0)]),
    ]);
    let b = map(&[
        ws(&[
            cube([0.0; 3], 8.0),
            cube([20.0; 3], 8.0),
            cube([40.0; 3], 8.0),
        ]),
        light([4.0; 3], &[]),
    ]);
    assert!(diff(&a, &b).is_empty());
}

/// Research pin R-57 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn diff_reports_a_linked_copy_made_then_edited_as_an_added_instance() {
    let a = map(&[
        ws(&[]),
        linked("212", "booth", "booth", None, &[]),
        lamp([1.0; 3], "212", None),
        linked("8", "fixture", "f", Some("212"), &[]),
        lamp([10.0; 3], "8", Some("lamp")),
    ]);
    let b = map(&[
        ws(&[]),
        linked("212", "booth", "booth", None, &[]),
        lamp([1.0; 3], "212", None),
        linked("20", "fixture", "f", Some("212"), &[]),
        lamp([10.0; 3], "20", Some("lamp")),
        linked("300", "booth", "booth", None, &[]),
        light(
            [101.0, 1.0, 1.0],
            &[("_tb_group", "300"), ("_color", "0 255 0")],
        ),
        linked("21", "fixture", "f", Some("300"), &[]),
        lamp([110.0, 10.0, 10.0], "21", Some("lamp")),
    ]);
    assert_eq!(
        diff(&a, &b),
        [
            "~ group#8 -> group#212/fixture: readdressed",
            "~ label:lamp -> group#212/fixture/label:lamp: readdressed",
            "+ group#300",
            "+ light@101,1,1",
            "+ group#300/fixture",
            "+ group#300/fixture/label:lamp",
        ]
    );
}

/// Research pin R-58 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn diff_lands_a_freed_group_id_on_a_nested_group_without_mispairing() {
    let a = map(&[
        ws(&[]),
        linked("212", "room", "room", None, &[]),
        linked("8", "fixture", "f", Some("212"), &[cube([10.0; 3], 4.0)]),
        linked("214", "room", "room", None, &[]),
        linked("215", "fixture", "f", Some("214"), &[cube([110.0; 3], 4.0)]),
        linked("213", "crate", "crate", None, &[cube([500.0; 3], 4.0)]),
    ]);
    let b = map(&[
        ws(&[]),
        linked("212", "room", "room", None, &[]),
        linked("8", "fixture", "f", Some("212"), &[cube([10.0; 3], 4.0)]),
        linked("214", "room copy", "room", None, &[]),
        linked("213", "fixture", "f", Some("214"), &[cube([210.0; 3], 4.0)]),
    ]);
    assert_eq!(
        diff(&a, &b),
        [
            "~ group#214 -> group#214: renamed[room->room copy]",
            "~ brush[110,110,110..114,114,114] -> brush[210,210,210..214,214,214]: moved",
            "- group#213",
            "- brush[500,500,500..504,504,504]",
        ]
    );
}

/// Research pin R-61 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn diff_reports_container_edits_as_trenchbroom_writes_them() {
    let a = map(&[
        ws(&[]),
        layer("3", "rooms", &[]),
        group(
            "9",
            "Unnamed",
            &[("_tb_layer", "3"), ("_tb_linked_group_id", "g9")],
            &[
                cube([0.0; 3], 8.0),
                cube([20.0; 3], 8.0),
                cube([40.0; 3], 8.0),
            ],
        ),
        group(
            "10",
            "lamps",
            &[("_tb_layer", "3"), ("_tb_linked_group_id", "g10")],
            &[],
        ),
        light([100.0; 3], &[("_tb_group", "10")]),
        layer("4", "empty", &[]),
        layer("5", "props", &[cube([300.0; 3], 8.0)]),
    ]);
    let b = map(&[
        ws(&[cube([300.0; 3], 8.0)]),
        layer("3", "rooms", &[]),
        group(
            "15",
            "Unnamed",
            &[("_tb_layer", "3"), ("_tb_linked_group_id", "g15")],
            &[
                cube([0.0; 3], 8.0),
                cube([20.0; 3], 8.0),
                cube([40.0; 3], 8.0),
            ],
        ),
        group(
            "10",
            "lamps",
            &[("_tb_layer", "4"), ("_tb_linked_group_id", "g10")],
            &[],
        ),
        light([100.0; 3], &[("_tb_group", "10")]),
        layer("4", "empty", &[]),
    ]);
    assert_eq!(
        diff(&a, &b),
        [
            "~ brush[0,0,0..8,8,8] -> brush[0,0,0..8,8,8]: container[group#9->group#15]",
            "~ brush[20,20,20..28,28,28] -> brush[20,20,20..28,28,28]: container[group#9->group#15]",
            "~ brush[40,40,40..48,48,48] -> brush[40,40,40..48,48,48]: container[group#9->group#15]",
            "~ group#10 -> group#10: container[layer#3->layer#4]",
            "~ brush[300,300,300..308,308,308] -> brush[300,300,300..308,308,308]: container[layer#5->layer#default]",
            "- group#9",
            "- layer#5",
            "+ group#15",
        ]
    );
}

/// Linked instances with sibling `fixture` groups of distinct link ids and
/// linked twins sharing one link id, nested ids from `base`.
///
/// Research pin R-45 (context/plans/done/E26--map-cli-read-surface/research.md).
fn printed_by_bounds(base: u32, reversed: bool) -> String {
    let mut entities = vec![ws(&[])];
    for (outer, offset) in [("212", 0.0), ("300", 1000.0)] {
        let mut members = vec![linked(outer, "room", "room", None, &[])];
        let names = ["fixture", "fixture", "twin", "twin"];
        let links = ["fa", "fb", "t", "t"];
        for slot in 0..4 {
            let id = (base + slot as u32 + if outer == "300" { 100 } else { 0 }).to_string();
            let at = offset + 20.0 * (slot as f64 + 1.0);
            members.push(linked(
                &id,
                names[slot],
                links[slot],
                Some(outer),
                &[cube([at; 3], 4.0)],
            ));
            members.push(lamp([at + 1.0; 3], &id, Some("lamp")));
        }
        if reversed {
            members[1..].reverse();
        }
        entities.extend(members);
    }
    map(&entities)
}

/// Research pin R-62 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn diff_ignores_reordering_and_id_shifts_of_instances_printed_by_bounds() {
    let a = printed_by_bounds(400, false);
    assert!(diff(&a, &a).is_empty());
    assert!(diff(&a, &printed_by_bounds(400, true)).is_empty());
    assert!(diff(&a, &printed_by_bounds(700, false)).is_empty());
}

/// Research pin R-63 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn diff_reports_an_edited_linked_prefab_as_moves_and_readdresses_only() {
    let build = |moved: f64, ids_212: [&str; 2]| {
        let mut entities = vec![ws(&[])];
        for (outer, offset, ids) in [("212", 0.0, ids_212), ("300", 1000.0, ["301", "302"])] {
            entities.push(linked(outer, "prefab", "prefab", None, &[]));
            entities.push(light(
                [offset + 1.0 + moved, 1.0, 1.0],
                &[("_tb_group", outer)],
            ));
            for (slot, id) in ids.iter().enumerate() {
                let at = offset + 20.0 * (slot as f64 + 1.0);
                let shift = if slot == 0 { moved } else { 0.0 };
                entities.push(linked(
                    id,
                    "Unnamed",
                    if slot == 0 { "u1" } else { "u2" },
                    Some(outer),
                    &[cube([at, 50.0, 0.0], 4.0)],
                ));
                entities.push(light([at + shift, 0.0, 0.0], &[("_tb_group", id)]));
            }
        }
        map(&entities)
    };
    let changed = diff(&build(0.0, ["213", "214"]), &build(7.0, ["813", "814"]));
    assert_eq!(
        changed
            .iter()
            .filter(|line| line.contains("light@") && line.ends_with(": moved"))
            .count(),
        4,
        "{changed:?}"
    );
    assert!(
        !changed
            .iter()
            .any(|line| line.starts_with("- ") || line.starts_with("+ ")),
        "{changed:?}"
    );
    for line in changed
        .iter()
        .filter(|line| line.ends_with(": readdressed"))
    {
        assert!(line.starts_with("~ group["), "{line}");
    }
}

/// Research pin R-69 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn diff_reports_a_renamed_nested_group_and_readdresses_its_members() {
    let build = |name: &str| {
        map(&[
            ws(&[]),
            linked("212", "room", "room", None, &[]),
            linked("213", name, "f", Some("212"), &[]),
            lamp([10.0; 3], "213", Some("lamp")),
            linked("300", "room", "room", None, &[]),
            linked("301", "fixture", "f", Some("300"), &[]),
            lamp([110.0; 3], "301", Some("lamp")),
        ])
    };
    assert_eq!(
        diff(&build("fixture"), &build("lamp_post")),
        [
            "~ group#212/fixture -> group#212/lamp_post: renamed[fixture->lamp_post]",
            "~ group#212/fixture/label:lamp -> group#212/lamp_post/label:lamp: readdressed",
        ]
    );
}

/// Research pin R-73 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn diff_readdresses_nested_groups_when_an_outer_instance_is_separated() {
    let build = |outer_link_300: &str| {
        map(&[
            ws(&[]),
            linked("212", "room", "room", None, &[]),
            linked("213", "fixture", "f", Some("212"), &[]),
            lamp([10.0; 3], "213", Some("lamp")),
            linked("300", "room", outer_link_300, None, &[]),
            linked("301", "fixture", "f", Some("300"), &[]),
            lamp([110.0; 3], "301", Some("lamp")),
        ])
    };
    assert_eq!(
        diff(&build("room"), &build("separated")),
        [
            "~ group#212/fixture -> group#213: readdressed",
            "~ group#212/fixture/label:lamp -> group#213/label:lamp: readdressed",
            "~ group#300 -> group#300: link[room:1->separated:0]",
            "~ group#300/fixture -> group#301: readdressed",
            "~ group#300/fixture/label:lamp -> group#301/label:lamp: readdressed",
        ]
    );
}

/// Research pin R-76 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn diff_treats_nested_groups_with_and_without_link_ids_as_equal() {
    let build = |links: bool| {
        let nested = |id: &str, parent: &str, at: f64| {
            if links {
                linked(id, "fixture", "f", Some(parent), &[cube([at; 3], 4.0)])
            } else {
                group(
                    id,
                    "fixture",
                    &[("_tb_group", parent)],
                    &[cube([at; 3], 4.0)],
                )
            }
        };
        map(&[
            ws(&[]),
            linked("212", "room", "room", None, &[]),
            nested("213", "212", 10.0),
            linked("300", "room", "room", None, &[]),
            nested("301", "300", 110.0),
        ])
    };
    assert!(diff(&build(false), &build(false)).is_empty());
    assert!(diff(&build(false), &build(true)).is_empty());
}

/// Research pin R-77 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn diff_reports_a_group_dragged_out_of_a_linked_instance_in_both_directions() {
    let a = map(&[
        ws(&[]),
        linked("212", "room", "room", None, &[]),
        linked("8", "fixture", "f", Some("212"), &[cube([10.0; 3], 4.0)]),
        linked("300", "room", "room", None, &[]),
        linked("301", "fixture", "f", Some("300"), &[cube([110.0; 3], 4.0)]),
    ]);
    let b = map(&[
        ws(&[]),
        linked("212", "room", "room", None, &[]),
        linked("8", "fixture", "f", None, &[cube([10.0; 3], 4.0)]),
        linked("300", "room", "room", None, &[]),
    ]);
    let (forward, backward) = mirrored(&a, &b);
    assert_eq!(
        forward,
        [
            "~ group#212/fixture -> group#8: container[group#212->layer#default]",
            "- group#300/fixture",
            "- brush[110,110,110..114,114,114]",
        ]
    );
    assert_eq!(
        backward,
        [
            "~ group#8 -> group#212/fixture: container[layer#default->group#212]",
            "+ group#300/fixture",
            "+ brush[110,110,110..114,114,114]",
        ]
    );
}

/// Research pin R-79 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn diff_reports_linked_twins_trading_places_as_light_moves() {
    let build = |flipped: bool| {
        let (left, right) = if flipped { (60.0, 0.0) } else { (0.0, 60.0) };
        let mut entities = vec![ws(&[])];
        for (outer, offset, ids, flip) in [
            ("212", 0.0, ["213", "214"], flipped),
            ("300", 1000.0, ["301", "302"], false),
        ] {
            let (l, r) = if flip { (left, right) } else { (0.0, 60.0) };
            entities.push(linked(outer, "room", "room", None, &[]));
            entities.push(linked(ids[0], "lamp_left", "t", Some(outer), &[]));
            entities.push(light(
                [offset + l, 0.0, 0.0],
                &[("_tb_group", ids[0]), ("_color", "255 0 0")],
            ));
            entities.push(linked(ids[1], "lamp_right", "t", Some(outer), &[]));
            entities.push(light(
                [offset + r, 0.0, 0.0],
                &[("_tb_group", ids[1]), ("_color", "0 0 255")],
            ));
        }
        map(&entities)
    };
    let (forward, backward) = mirrored(&build(false), &build(true));
    assert_eq!(
        forward,
        [
            "~ light@0,0,0 -> light@60,0,0: moved",
            "~ light@60,0,0 -> light@0,0,0: moved"
        ]
    );
    assert_eq!(backward.len(), 2);
}

/// Research pin R-87 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn diff_ignores_group_ids_respelled_by_a_save() {
    let build = |ids: [&str; 3]| {
        map(&[
            ws(&[]),
            group(ids[0], "a", &[], &[cube([0.0; 3], 4.0)]),
            group(ids[1], "b", &[], &[cube([10.0; 3], 4.0)]),
            group(ids[2], "c", &[], &[cube([20.0; 3], 4.0)]),
        ])
    };
    assert!(diff(&build(["05", "+7", "8x"]), &build(["5", "7", "8"])).is_empty());
}

/// Research pin R-88 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn diff_treats_groups_without_link_ids_as_unlinked() {
    let build = |links: bool| {
        let extra = |link: &'static str,
                     parent: Option<&'static str>|
         -> Vec<(&'static str, &'static str)> {
            let mut keys = Vec::new();
            if links {
                keys.push(("_tb_linked_group_id", link));
            }
            if let Some(parent) = parent {
                keys.push(("_tb_group", parent));
            }
            keys
        };
        map(&[
            ws(&[]),
            group("7", "a", &extra("l7", None), &[cube([0.0; 3], 4.0)]),
            group("8", "b", &extra("l8", Some("7")), &[cube([10.0; 3], 4.0)]),
            group("9", "c", &extra("l9", None), &[cube([20.0; 3], 4.0)]),
        ])
    };
    let index_text = build(false);
    let document = crate::map::document::Document::parse(index_text.clone()).expect("parses");
    let index = crate::map::index::Index::build(&document);
    assert!(index.view.groups.iter().all(|group| !group.linked));
    assert_eq!(
        index.descriptor(crate::map::view::ObjectId::Group(1)),
        "group#8"
    );
    assert!(diff(&index_text, &index_text).is_empty());
    assert!(diff(&index_text, &build(true)).is_empty());
}

/// Research pin R-89 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn diff_reports_a_group_renamed_and_relayered_on_one_line() {
    let build = |name: &str, layer_id: &str| {
        map(&[
            ws(&[]),
            layer("3", "one", &[]),
            layer("4", "two", &[]),
            group(
                "9",
                name,
                &[("_tb_layer", layer_id)],
                &[cube([0.0; 3], 8.0)],
            ),
        ])
    };
    assert_eq!(
        diff(&build("crate", "3"), &build("lamp", "4")),
        ["~ group#9 -> group#9: renamed[crate->lamp], container[layer#3->layer#4]"]
    );
}

/// Research pin R-93 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn diff_reports_layers_rebuilt_under_a_new_id_and_emptied() {
    let a = map(&[
        ws(&[]),
        layer("3", "walls", &[cube([0.0; 3], 8.0), cube([20.0; 3], 8.0)]),
        layer("4", "props", &[]),
        group("9", "lamps", &[("_tb_layer", "4")], &[]),
        light([100.0; 3], &[("_tb_group", "9")]),
        ent(
            &[("classname", "trigger_volume"), ("_tb_layer", "4")],
            &[cube([200.0; 3], 8.0)],
        ),
    ]);
    let b = map(&[
        ws(&[]),
        layer("7", "walls", &[cube([0.0; 3], 8.0), cube([20.0; 3], 8.0)]),
        group("9", "lamps", &[], &[]),
        light([100.0; 3], &[("_tb_group", "9")]),
        ent(&[("classname", "trigger_volume")], &[cube([200.0; 3], 8.0)]),
    ]);
    assert_eq!(
        diff(&a, &b),
        [
            "~ brush[0,0,0..8,8,8] -> brush[0,0,0..8,8,8]: container[layer#3->layer#7]",
            "~ brush[20,20,20..28,28,28] -> brush[20,20,20..28,28,28]: container[layer#3->layer#7]",
            "~ group#9 -> group#9: container[layer#4->layer#default]",
            "~ trigger_volume[200,200,200..208,208,208] -> trigger_volume[200,200,200..208,208,208]: container[layer#4->layer#default]",
            "- layer#3",
            "- layer#4",
            "+ layer#7",
        ]
    );
}

/// Research pin R-94 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn diff_pairs_a_regrouped_group_inside_a_linked_instance_by_link_and_bounds() {
    let a = map(&[
        ws(&[]),
        linked("212", "room", "room", None, &[]),
        linked("213", "fixture", "f", Some("212"), &[cube([10.0; 3], 4.0)]),
        linked("214", "cap", "c", Some("212"), &[]),
        lamp([20.0; 3], "214", None),
        linked("300", "room", "room", None, &[]),
        linked("301", "fixture", "f", Some("300"), &[cube([110.0; 3], 4.0)]),
        linked("302", "cap", "c", Some("300"), &[]),
        lamp([120.0; 3], "302", None),
    ]);
    let b = map(&[
        ws(&[]),
        linked("212", "room", "room", None, &[]),
        linked("213", "fixture", "f", Some("212"), &[cube([10.0; 3], 4.0)]),
        linked("214", "cap", "c", Some("213"), &[]),
        lamp([20.0; 3], "214", None),
        linked("300", "room", "room", None, &[]),
        linked("401", "fixture", "f", Some("300"), &[cube([110.0; 3], 4.0)]),
        linked("402", "cap", "c", Some("401"), &[]),
        lamp([120.0; 3], "402", None),
    ]);
    assert_eq!(
        diff(&a, &b),
        [
            "~ group#212/cap -> group#212/fixture/cap: container[group#212->group#212/fixture]",
            "~ light@120,120,120 -> light@120,120,120: container[group#300/cap->group#300/fixture/cap]",
            "- group#300/cap",
            "+ group#300/fixture/cap",
        ]
    );
}

/// Research pin R-95 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn diff_reports_edited_linked_twins_as_moves_in_both_directions() {
    let build = |moved: f64| {
        let mut entities = vec![ws(&[])];
        for (outer, offset, ids) in [
            ("212", 0.0, ["213", "214"]),
            ("300", 1000.0, ["301", "302"]),
        ] {
            entities.push(linked(outer, "room", "room", None, &[]));
            for (slot, id) in ids.iter().enumerate() {
                let at = offset + slot as f64 * 100.0;
                entities.push(linked(
                    id,
                    if slot == 0 { "t1" } else { "t2" },
                    "twin",
                    Some(outer),
                    &[],
                ));
                entities.push(light([at + moved, 0.0, 0.0], &[("_tb_group", id)]));
            }
        }
        map(&entities)
    };
    let (forward, backward) = mirrored(&build(0.0), &build(9.0));
    assert_eq!(forward.len(), 4, "{forward:?}");
    assert!(forward.iter().all(|line| line.ends_with(": moved")));
    assert_eq!(backward.len(), 4);
}

/// Research pin R-96 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn diff_reports_a_separated_group_in_one_linked_instance_as_removed_and_added() {
    let a = map(&[
        ws(&[]),
        linked("212", "room", "room", None, &[]),
        linked("213", "fixture", "f", Some("212"), &[]),
        lamp([10.0; 3], "213", None),
        linked("300", "room", "room", None, &[]),
        linked("301", "fixture", "f", Some("300"), &[]),
        lamp([110.0; 3], "301", None),
    ]);
    let b = map(&[
        ws(&[]),
        linked("212", "room", "room", None, &[]),
        linked("213", "fixture", "g", Some("212"), &[]),
        lamp([10.0; 3], "213", None),
        linked("300", "room", "room", None, &[]),
        linked("401", "fixture", "g", Some("300"), &[]),
        lamp([110.0; 3], "401", None),
    ]);
    assert_eq!(
        diff(&a, &b),
        [
            "~ light@110,110,110 -> light@110,110,110: container[group#300/fixture->group#300/fixture]",
            "- group#300/fixture",
            "+ group#300/fixture",
        ]
    );
}

/// Research pin R-97 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn diff_reports_linked_twins_moved_in_one_instance_as_moves_with_readdress() {
    let build = |moved: f64, ids_212: [&str; 2]| {
        let mut entities = vec![ws(&[])];
        for (outer, offset, ids) in [("212", 0.0, ids_212), ("300", 1000.0, ["301", "302"])] {
            entities.push(linked(outer, "room", "room", None, &[]));
            for (slot, id) in ids.iter().enumerate() {
                let at = offset + slot as f64 * 100.0 + moved;
                entities.push(linked(id, "twin", "twin", Some(outer), &[]));
                entities.push(light([at, 0.0, 0.0], &[("_tb_group", id)]));
            }
        }
        map(&entities)
    };
    let (forward, backward) = mirrored(&build(0.0, ["213", "214"]), &build(30.0, ["813", "814"]));
    let count = |lines: &[String], prefix: &str| {
        lines.iter().filter(|line| line.starts_with(prefix)).count()
    };
    assert_eq!(count(&forward, "- group["), 2, "{forward:?}");
    assert_eq!(count(&forward, "+ group["), 2);
    let moved: Vec<&String> = forward
        .iter()
        .filter(|line| line.contains(": moved"))
        .collect();
    assert_eq!(moved.len(), 4, "{forward:?}");
    assert_eq!(
        forward
            .iter()
            .filter(|line| line.contains("moved, container["))
            .count(),
        2
    );
    assert_eq!(count(&backward, "- group["), 2);
    assert_eq!(count(&backward, "+ group["), 2);
}
