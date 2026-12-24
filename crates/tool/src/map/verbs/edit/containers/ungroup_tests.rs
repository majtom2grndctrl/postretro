//! `ungroup`, as a caller sees it.
//!
//! See: context/lib/testing_guide.md

use super::super::linked_tests::proves;
use super::super::tests::{Bench, json};
use super::samples::{
    assert_notes, crate_at, group, lamp, layer, link_of, notes, ok, refuses, rooms,
};
use crate::map::document::Document;
use crate::map::test_maps::{map, parse, worldspawn};

/// Per group in file order, its id and its link id.
fn links(text: &str) -> Vec<(String, String)> {
    parse(text)
        .entities
        .iter()
        .filter(|entity| entity.property("_tb_type") == Some("_tb_group"))
        .map(|entity| {
            let value = |key: &str| entity.property(key).unwrap_or("-").to_string();
            (value("_tb_id"), value("_tb_linked_group_id"))
        })
        .collect()
}

/// The groups inside `group#1` take a new link id, and the copies left
/// still take edits, which they would not on the id TrenchBroom leaves.
#[test]
fn ungroup_of_a_linked_copy_cuts_its_inner_links() {
    let bench = Bench::new(&rooms());
    let output = bench.run("ungroup", &["group#1", "--json"]);
    ok(&output);
    assert_notes(
        &output,
        &["`link:shelf-link` was cut at 'group#1': 'group#1/shelf'"],
    );
    let changed = json(&output)["changed"].clone();
    let shelf = changed
        .as_array()
        .and_then(|entries| entries.iter().find(|entry| entry["new"] == "group#2"))
        .unwrap_or_else(|| panic!("the shelf: {changed}"));
    assert_eq!(shelf["link"]["from"], "shelf-link", "{changed}");
    assert_eq!(shelf["link"]["followed"], 2, "{changed}");
    assert_eq!(shelf["link"]["follows"], 0, "{changed}");
    let text = bench.text();
    let held = links(&text);
    let ids: Vec<&str> = held.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids, ["3", "4", "5", "6", "2"]);
    let cut = held[4].1.clone();
    assert_ne!(cut, "shelf-link");
    for (id, link) in &held[..4] {
        let kept = if ["3", "5"].contains(&id.as_str()) {
            "room-link"
        } else {
            "shelf-link"
        };
        assert_eq!(link, kept, "group#{id}");
    }
    assert!(proves(&text), "{text}");
    let set = ["group#4/label:jar", "light=300"];
    ok(&bench.run("set", &set));
    assert_eq!(bench.text().matches("\"light\" \"300\"").count(), 2);

    let left = Bench::new(&text.replace(&cut, "shelf-link"));
    assert_eq!(left.run("set", &set).code, 1);
}

/// Two shelves linked to each other inside each room stay so.
#[test]
fn groups_linked_inside_a_copy_stay_linked_on_one_new_id() {
    let room = |first: usize, ids: [&str; 3], x: f64| {
        let inner = [("_tb_group", ids[0])];
        [
            group(
                first,
                ["room", ids[0], "room-link"],
                &[],
                &[crate_at(x, 0.0)],
            ),
            group(
                first + 1,
                ["shelf", ids[1], "shelf-link"],
                &inner,
                &[crate_at(x, 128.0)],
            ),
            group(
                first + 2,
                ["shelf", ids[2], "shelf-link"],
                &inner,
                &[crate_at(x, 256.0)],
            ),
        ]
        .concat()
    };
    let bench = Bench::new(&map(&[
        worldspawn(&[]),
        room(1, ["1", "2", "3"], 0.0),
        room(4, ["4", "5", "6"], 512.0),
    ]));
    ok(&bench.run("ungroup", &["group#1"]));
    let held = links(&bench.text());
    let link = |id: &str, link: &str| (id.to_string(), link.to_string());
    assert_eq!(
        held[..3],
        [
            link("4", "room-link"),
            link("5", "shelf-link"),
            link("6", "shelf-link")
        ]
    );
    let new = held[3].1.as_str();
    assert_ne!(new, "shelf-link");
    assert_eq!(held[3..], [link("2", new), link("3", new)]);
}

/// `wing` in layer `props` holds a crate, a lamp, and `cell`, which holds
/// another of each.
fn wing() -> String {
    map(&[
        worldspawn(&[]),
        layer(1, ["props", "1", "0"], &[crate_at(512.0, 0.0)]),
        group(
            2,
            ["wing", "2", "wing-link"],
            &[("_tb_layer", "1")],
            &[crate_at(0.0, 0.0)],
        ),
        lamp(3, "bulb", "8 8 96", &[("_tb_group", "2")]),
        group(
            4,
            ["cell", "3", "cell-link"],
            &[("_tb_group", "2")],
            &[crate_at(128.0, 0.0)],
        ),
        lamp(5, "jar", "136 8 96", &[("_tb_group", "3")]),
        lamp(6, "last", "520 8 96", &[("_tb_layer", "1")]),
    ])
}

#[test]
fn ungroup_leaves_inner_groups_in_the_container_around() {
    let bench = Bench::new(&wing());
    let output = bench.run("ungroup", &["group:wing", "--json"]);
    ok(&output);
    assert_eq!(notes(&output), [""; 0]);
    assert_eq!(
        bench.text(),
        map(&[
            worldspawn(&[]),
            layer(
                1,
                ["props", "1", "0"],
                &[crate_at(512.0, 0.0), crate_at(0.0, 0.0)]
            ),
            lamp(2, "last", "520 8 96", &[("_tb_layer", "1")]),
            lamp(3, "bulb", "8 8 96", &[("_tb_layer", "1")]),
            group(
                4,
                ["cell", "3", "cell-link"],
                &[("_tb_layer", "1")],
                &[crate_at(128.0, 0.0)]
            ),
            lamp(5, "jar", "136 8 96", &[("_tb_group", "3")]),
        ])
    );
}

#[test]
fn ungroup_dissolves_every_selected_group_nested_ones_too() {
    let expected = map(&[
        worldspawn(&[]),
        layer(
            1,
            ["props", "1", "0"],
            &[
                crate_at(512.0, 0.0),
                crate_at(0.0, 0.0),
                crate_at(128.0, 0.0),
            ],
        ),
        lamp(2, "last", "520 8 96", &[("_tb_layer", "1")]),
        lamp(3, "bulb", "8 8 96", &[("_tb_layer", "1")]),
        lamp(4, "jar", "136 8 96", &[("_tb_layer", "1")]),
    ]);
    let bench = Bench::new(&wing());
    ok(&bench.run("ungroup", &["group:*", "--all"]));
    assert_eq!(bench.text(), expected);

    // The inner group alone: what it held goes last in `wing`.
    let bench = Bench::new(&wing());
    ok(&bench.run("ungroup", &["group:cell"]));
    ok(&bench.run("ungroup", &["group:wing"]));
    assert_eq!(bench.text(), expected);
}

/// `hub` holds `a` and `b`; `b` holds `c`. Dissolving `a` and `c` gives
/// `hub` and `b` members in one run, each after what it kept.
#[test]
fn ungroup_of_groups_at_two_depths_keeps_each_containers_order() {
    let inside = |id: &'static str| [("_tb_group", id)];
    let bench = Bench::new(&map(&[
        worldspawn(&[]),
        group(1, ["hub", "1", "hub-link"], &[], &[]),
        group(2, ["a", "2", "a-link"], &inside("1"), &[]),
        lamp(3, "in_a", "0 0 0", &inside("2")),
        group(4, ["b", "3", "b-link"], &inside("1"), &[]),
        group(5, ["c", "4", "c-link"], &inside("3"), &[]),
        lamp(6, "in_c", "0 0 64", &inside("4")),
        lamp(7, "in_b", "0 0 128", &inside("3")),
    ]));
    ok(&bench.run("ungroup", &["group#2", "group#4"]));
    assert_eq!(
        bench.text(),
        map(&[
            worldspawn(&[]),
            group(1, ["hub", "1", "hub-link"], &[], &[]),
            group(2, ["b", "3", "b-link"], &inside("1"), &[]),
            lamp(3, "in_b", "0 0 128", &inside("3")),
            lamp(4, "in_c", "0 0 64", &inside("3")),
            lamp(5, "in_a", "0 0 0", &inside("1")),
        ])
    );
}

#[test]
fn ungroup_takes_an_empty_group_away() {
    let bench = Bench::new(&rooms());
    let before = bench.text();
    ok(&bench.run("group", &["--name", "sconce"]));
    assert_ne!(link_of(&bench.text(), "sconce"), "");
    ok(&bench.run("ungroup", &["group:sconce"]));
    assert_eq!(bench.text(), before);
}

#[test]
fn ungroup_refuses_a_member_of_a_linked_copy_and_what_is_no_group() {
    let bench = Bench::new(&rooms());
    let says = [
        "'group#1/shelf' is inside 'group#1'",
        "`link:room-link`",
        "unlink",
    ];
    refuses(&bench, "ungroup", &["group#2"], &says);
    refuses(
        &bench,
        "ungroup",
        &["group#1/label:ceiling"],
        &["ungroup takes groups", "group#1", "the group that holds it"],
    );
    let says = ["ungroup takes groups"];
    refuses(&bench, "ungroup", &["layer:props"], &says);
}

/// A group inside a linked copy that goes as well parts from nothing.
#[test]
fn ungroup_of_every_group_dissolves_nested_ones_in_linked_copies() {
    let bench = Bench::new(&rooms());
    let before = parse(&bench.text());
    let count = |document: &Document| -> usize {
        document
            .entities
            .iter()
            .map(|entity| entity.brushes.len())
            .sum()
    };
    let output = bench.run("ungroup", &["kind:group", "--all"]);
    ok(&output);
    assert!(!output.stdout.contains("was cut"), "{output:?}");
    let after = parse(&bench.text());
    assert_eq!(count(&after), count(&before));
    assert!(
        after
            .entities
            .iter()
            .all(|entity| entity.property("_tb_type") != Some("_tb_group")
                && entity.property("_tb_group").is_none())
    );
}
