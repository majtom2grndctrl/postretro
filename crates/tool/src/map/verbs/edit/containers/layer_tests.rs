//! `layer`, as a caller sees it.
//!
//! See: context/lib/testing_guide.md

use super::super::tests::{Bench, json};
use super::samples::{crate_at, lamp, layer, misused, named, ok};
use crate::map::test_maps::{entity, map, parse, worldspawn};

fn room() -> String {
    worldspawn(&[crate_at(0.0, 0.0)])
}

fn sort_index(text: &str, name: &str) -> Option<String> {
    let document = parse(text);
    let index = named(&document, name).property("_tb_layer_sort_index");
    index.map(str::to_string)
}

#[test]
fn a_layer_goes_last_with_the_next_id_and_sort_index() {
    let first = map(&[room(), lamp(1, "bulb", "8 8 96", &[])]);
    let bench = Bench::new(&first);
    let output = bench.run("layer", &["--name", "props", "--json"]);
    ok(&output);
    assert_eq!(json(&output)["added"][0]["new"], "layer#1");
    assert_eq!(
        bench.text(),
        format!("{first}{}", layer(2, ["props", "1", "0"], &[]))
    );

    // The list's last layer decides, wherever it stands in the file.
    let three = map(&[
        room(),
        layer(1, ["props", "4", "7"], &[]),
        layer(2, ["lights", "9", "2"], &[]),
    ]);
    let bench = Bench::new(&three);
    ok(&bench.run("layer", &["--name", "lighting"]));
    assert_eq!(
        bench.text(),
        format!("{three}{}", layer(3, ["lighting", "10", "8"], &[]))
    );
}

/// TrenchBroom numbers a layer without a usable index after every layer that
/// has one, so an index here would put the new layer before it.
#[test]
fn a_layer_beside_one_without_a_sort_index_has_none_either() {
    let keys = [
        ("classname", "func_group"),
        ("_tb_type", "_tb_layer"),
        ("_tb_name", "old"),
        ("_tb_id", "1"),
    ];
    let unsorted = entity(1, &keys, &[]);
    let twins = [
        layer(1, ["a", "1", "3"], &[]),
        layer(2, ["b", "2", "3"], &[]),
    ];
    let below = layer(1, ["c", "1", "-1"], &[]);
    for layers in [unsorted, twins.concat(), below] {
        let bench = Bench::new(&map(&[room(), layers]));
        ok(&bench.run("layer", &["--name", "new"]));
        assert_eq!(sort_index(&bench.text(), "new"), None);
    }
}

#[test]
fn a_layer_takes_a_name_and_no_selection() {
    let bench = Bench::new(&map(&[room()]));
    misused(&bench, "layer", &[], "layer needs --name <name>");
    misused(&bench, "layer", &["--name", " "], "--name is blank");
    misused(&bench, "layer", &["--name", "a\"b"], "double quote");
    misused(
        &bench,
        "layer",
        &["class:light", "--name", "props"],
        "takes no selection",
    );
    misused(&bench, "layer", &["--name", "props", "--all"], "--all");
    let before = bench.text();
    ok(&bench.run("layer", &["--name", "props", "--dry-run"]));
    assert_eq!(bench.text(), before);
}
