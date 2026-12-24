//! `put`, as a caller sees it, and the linked copies `group` and `put` may
//! not reach into.
//!
//! See: context/lib/testing_guide.md

use super::super::linked_tests::proves;
use super::super::tests::{Bench, json};
use super::samples::{
    assert_notes, crate_at, door, group, lamp, layer, misused, named, notes, ok, refuses, rooms,
};
use crate::map::test_maps::{entity, map, parse, worldspawn};

/// `outer` holds a crate and `inner`; `inner` holds a lamp alone.
fn nested() -> String {
    map(&[
        worldspawn(&[crate_at(256.0, 0.0)]),
        lamp(1, "bulb", "264 8 96", &[]),
        group(2, ["outer", "1", "outer-link"], &[], &[crate_at(0.0, 0.0)]),
        group(3, ["inner", "2", "inner-link"], &[("_tb_group", "1")], &[]),
        lamp(4, "jar", "8 8 96", &[("_tb_group", "2")]),
        layer(5, ["props", "3", "0"], &[]),
    ])
}

/// Out of every group and layer: no key names the default layer, and a
/// brush goes after worldspawn's last. The emptied groups go too.
#[test]
fn put_into_the_default_layer_drops_the_key_and_the_emptied_groups() {
    let bench = Bench::new(&nested());
    let output = bench.run(
        "put",
        &[
            "brush[0,0,0..64,64,64]",
            "label:jar",
            "--into",
            "layer#default",
            "--json",
        ],
    );
    ok(&output);
    assert_notes(
        &output,
        &[
            "'group#2' held nothing else and was removed",
            "'group#1' held nothing else and was removed",
        ],
    );
    assert_eq!(
        json(&output)["removed"].as_array().expect("a list").len(),
        2
    );
    assert_eq!(
        bench.text(),
        map(&[
            worldspawn(&[crate_at(256.0, 0.0), crate_at(0.0, 0.0)]),
            lamp(1, "bulb", "264 8 96", &[]),
            lamp(2, "jar", "8 8 96", &[]),
            layer(3, ["props", "3", "0"], &[]),
        ])
    );
}

/// A group that gains as it loses is not empty, nor is one still holding
/// another.
#[test]
fn put_keeps_a_group_that_still_holds_something() {
    let bench = Bench::new(&nested());
    let args = ["brush[0,0,0..64,64,64]", "--into", "group:inner", "--json"];
    let output = bench.run("put", &args);
    ok(&output);
    assert_eq!(notes(&output), [""; 0]);
    let document = parse(&bench.text());
    assert_eq!(named(&document, "outer").brushes.len(), 0);
    assert_eq!(named(&document, "inner").brushes.len(), 1);
}

/// `outer` holds a crate and `inner`; `inner` holds one of the two entities
/// of region `vault`, and `far` a crate.
fn split_region() -> String {
    let piece = |number, x: f64, after: &[(&str, &str)]| {
        let mut keys = vec![("classname", "map_region"), ("name", "vault")];
        keys.extend_from_slice(after);
        entity(number, &keys, &[crate_at(x, 256.0)])
    };
    map(&[
        worldspawn(&[]),
        group(1, ["outer", "1", "outer-link"], &[], &[crate_at(0.0, 0.0)]),
        group(2, ["inner", "2", "inner-link"], &[("_tb_group", "1")], &[]),
        piece(3, 0.0, &[("_tb_group", "2")]),
        piece(4, 256.0, &[]),
        group(5, ["far", "3", "far-link"], &[], &[crate_at(512.0, 0.0)]),
    ])
}

/// A region's piece inside a selected group goes with the group, and the
/// group that lost it keeps what else it holds.
#[test]
fn a_region_with_a_piece_inside_a_selected_group_empties_nothing() {
    for (verb, end) in [
        ("put", ["--into", "group:far"]),
        ("group", ["--name", "far"]),
    ] {
        for selection in [["region:vault", "group#2"], ["group#2", "region:vault"]] {
            let bench = Bench::new(&split_region());
            if verb == "group" {
                ok(&bench.run("ungroup", &["group:far"]));
            }
            let args = [&selection[..], &end, &["--json"]].concat();
            let output = bench.run(verb, &args);
            ok(&output);
            assert_eq!(notes(&output), [""; 0], "{verb} {selection:?}");
            assert!(
                json(&output)["removed"]
                    .as_array()
                    .expect("a list")
                    .is_empty()
            );
            let document = parse(&bench.text());
            assert_eq!(named(&document, "outer").brushes.len(), 1);
            let far = named(&document, "far").property("_tb_id");
            let inner = named(&document, "inner");
            assert_eq!(inner.property("_tb_group"), far);
            let homes: Vec<Option<&str>> = document
                .entities
                .iter()
                .filter(|entity| entity.classname() == "map_region")
                .map(|entity| entity.property("_tb_group"))
                .collect();
            let mut expected = [inner.property("_tb_id"), far];
            expected.sort_unstable();
            let mut homes = homes;
            homes.sort_unstable();
            assert_eq!(homes, expected, "{verb} {selection:?}");
        }
    }
}

#[test]
fn put_leaves_what_is_there_already() {
    let before = nested();
    let bench = Bench::new(&before);
    let args = ["label:jar", "--into", "group:inner", "--json"];
    let output = bench.run("put", &args);
    ok(&output);
    assert_notes(&output, &["already and was left as it is"]);
    assert_eq!(bench.text(), before);
    // Beside one that moves, too.
    let args = ["label:jar", "label:bulb", "--into", "group:inner"];
    ok(&bench.run("put", &args));
    let document = parse(&bench.text());
    let held = |label: &str| {
        let mut entities = document.entities.iter();
        let found = entities.find(|entity| entity.property("label") == Some(label));
        found.expect("a lamp").property("_tb_group")
    };
    assert_eq!((held("jar"), held("bulb")), (Some("2"), Some("2")));
}

/// A region two entities form goes with both, each to the end in turn.
#[test]
fn a_region_of_several_entities_moves_whole() {
    let half = |number, x: f64, after: &[(&str, &str)]| {
        let keys = [&[("classname", "map_region"), ("name", "hall")], after].concat();
        entity(number, &keys, &[crate_at(x, 0.0)])
    };
    let bench = Bench::new(&map(&[
        worldspawn(&[]),
        half(1, 0.0, &[]),
        half(2, 256.0, &[]),
        layer(3, ["props", "3", "0"], &[]),
    ]));
    ok(&bench.run("put", &["region:hall", "--into", "layer:props"]));
    let inside = [("_tb_layer", "3")];
    assert_eq!(
        bench.text(),
        map(&[
            worldspawn(&[]),
            layer(1, ["props", "3", "0"], &[]),
            half(2, 0.0, &inside),
            half(3, 256.0, &inside),
        ])
    );
}

/// A map without a final line ending, with a comment before what moves: the
/// comment stays, and every entity still starts its own line.
#[test]
fn put_keeps_comments_and_a_missing_last_line_ending() {
    let text = map(&[
        worldspawn(&[]),
        group(1, ["kit", "1", "kit-link"], &[], &[crate_at(0.0, 0.0)]),
        door(2, &[]),
        lamp(3, "bulb", "8 8 96", &[]),
    ]);
    let text = text
        .replace("// entity 3", "// by the door\n// entity 3")
        .trim_end()
        .to_string();
    let bench = Bench::new(&text);
    ok(&bench.run("put", &["label:bulb", "--into", "group:kit"]));
    let expected = map(&[
        worldspawn(&[]),
        group(1, ["kit", "1", "kit-link"], &[], &[crate_at(0.0, 0.0)]),
        lamp(2, "bulb", "8 8 96", &[("_tb_group", "1")]),
        door(3, &[]),
    ]);
    assert_eq!(bench.text(), format!("{expected}// by the door\n"));
}

#[test]
fn container_verbs_refuse_inside_a_linked_copy() {
    let bench = Bench::new(&rooms());
    // A member at any depth names the outermost copy, which can go whole.
    for member in [
        "group#1/label:ceiling",
        "brush[0,0,0..64,64,64]",
        "group#2",
        "group#2/label:jar",
    ] {
        let says = ["is inside", "group#1", "`link:room-link`", "unlink"];
        let into = ["--into", "layer:props"];
        refuses(&bench, "group", &[member, "--name", "g"], &says);
        refuses(&bench, "put", &[&[member], &into[..]].concat(), &says);
    }
    for target in ["group#3", "group#4"] {
        let says = ["adds to", "group#3", "`link:room-link`", "unlink"];
        refuses(&bench, "put", &["label:loose", "--into", target], &says);
        let named = ["--name", "g", "--into", target];
        refuses(&bench, "group", &named, &says);
        let grouped = [&["label:loose"], &named[..]].concat();
        refuses(&bench, "group", &grouped, &says);
    }

    // A whole copy goes through and stays linked: an edit in it still lands
    // in the others.
    let args = ["group#1", "label:loose", "--name", "wing"];
    ok(&bench.run("group", &args));
    ok(&bench.run("put", &["group#3", "--into", "layer:props"]));
    let text = bench.text();
    assert!(proves(&text), "{text}");
    assert_eq!(
        text.matches("\"_tb_linked_group_id\" \"room-link\"")
            .count(),
        3
    );
    assert_eq!(
        text.matches("\"_tb_linked_group_id\" \"shelf-link\"")
            .count(),
        3
    );
    ok(&bench.run("set", &["group#1/label:ceiling", "light=300"]));
    assert_eq!(bench.text().matches("\"light\" \"300\"").count(), 3);

    let bench = Bench::new(&nested());
    let itself = ["group:outer", "--into", "group:outer"];
    refuses(&bench, "put", &itself, &["cannot go into itself"]);
    let member = ["group:outer", "--into", "group:inner"];
    refuses(&bench, "put", &member, &["cannot go into it"]);
}

#[test]
fn put_needs_a_selection_and_into() {
    let bench = Bench::new(&nested());
    misused(
        &bench,
        "put",
        &["--into", "group:inner"],
        "put needs a selection",
    );
    misused(&bench, "put", &["label:bulb"], "put needs --into");
}
