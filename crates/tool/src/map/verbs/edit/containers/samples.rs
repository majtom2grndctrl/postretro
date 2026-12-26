//! Map text and checks the container verbs' tests share.
//!
//! See: context/lib/testing_guide.md

use super::super::tests::{Bench, json};
use crate::map::document::Document;
use crate::map::output::Output;
use crate::map::test_maps::{entity, map, parse, plain, worldspawn};

pub(super) fn ok(output: &Output) {
    assert_eq!(output.code, 0, "{output:?}");
}

/// `verb` with `args` refuses with exit status 1, says each of `says` and
/// writes nothing.
pub(super) fn refuses(bench: &Bench, verb: &str, args: &[&str], says: &[&str]) {
    let before = bench.text();
    let output = bench.run(verb, args);
    assert_eq!(output.code, 1, "{verb} {args:?}: {output:?}");
    assert_eq!(bench.text(), before, "{verb} {args:?} wrote");
    for text in says {
        assert!(
            output.stderr.contains(text),
            "`{text}` for {verb} {args:?}: {}",
            output.stderr
        );
    }
}

/// `verb` with `args` is a bad argument, exit status 2.
pub(super) fn misused(bench: &Bench, verb: &str, args: &[&str], says: &str) {
    let before = bench.text();
    let output = bench.run(verb, args);
    assert_eq!(output.code, 2, "{verb} {args:?}: {output:?}");
    assert_eq!(bench.text(), before, "{verb} {args:?} wrote");
    assert!(output.stderr.contains(says), "`{says}`: {}", output.stderr);
}

/// The run's notes, from its JSON report.
pub(super) fn notes(output: &Output) -> Vec<String> {
    json(output)["notes"]
        .as_array()
        .expect("notes")
        .iter()
        .map(|note| note.as_str().expect("a note").to_string())
        .collect()
}

pub(super) fn assert_notes(output: &Output, says: &[&str]) {
    let notes = notes(output);
    for text in says {
        assert!(
            notes.iter().any(|note| note.contains(text)),
            "`{text}`: {notes:?}"
        );
    }
}

/// A group with the keys TrenchBroom writes, in its order; `after` follows
/// the link id.
pub(super) fn group(
    number: usize,
    [name, id, link]: [&str; 3],
    after: &[(&str, &str)],
    brushes: &[String],
) -> String {
    let mut keys = vec![
        ("classname", "func_group"),
        ("_tb_type", "_tb_group"),
        ("_tb_name", name),
        ("_tb_id", id),
        ("_tb_linked_group_id", link),
    ];
    keys.extend_from_slice(after);
    entity(number, &keys, brushes)
}

/// A layer with the keys TrenchBroom writes, in its order.
pub(super) fn layer(
    number: usize,
    [name, id, sort_index]: [&str; 3],
    brushes: &[String],
) -> String {
    let keys = [
        ("classname", "func_group"),
        ("_tb_type", "_tb_layer"),
        ("_tb_name", name),
        ("_tb_id", id),
        ("_tb_layer_sort_index", sort_index),
    ];
    entity(number, &keys, brushes)
}

pub(super) fn lamp(number: usize, label: &str, origin: &str, after: &[(&str, &str)]) -> String {
    let mut keys = vec![
        ("classname", "light"),
        ("origin", origin),
        ("_falloff_range", "256"),
        ("label", label),
    ];
    keys.extend_from_slice(after);
    entity(number, &keys, &[])
}

pub(super) fn door(number: usize, after: &[(&str, &str)]) -> String {
    let mut keys = vec![("classname", "kinematic_mover"), ("name", "door")];
    keys.extend_from_slice(after);
    let leaf = |x: f64| plain([x, 512.0, 0.0], [x + 64.0, 528.0, 128.0]);
    entity(number, &keys, &[leaf(0.0), leaf(64.0)])
}

/// A 64-unit box with its low corner at `x`, `y`, 0.
pub(super) fn crate_at(x: f64, y: f64) -> String {
    plain([x, y, 0.0], [x + 64.0, y + 64.0, 64.0])
}

/// The entity `_tb_name` names.
pub(super) fn named<'d>(document: &'d Document, name: &str) -> &'d crate::map::document::Entity {
    document
        .entities
        .iter()
        .find(|entity| entity.property("_tb_name") == Some(name))
        .unwrap_or_else(|| panic!("a group or layer `{name}`"))
}

/// The link id of the group `name` in `text`.
pub(super) fn link_of(text: &str, name: &str) -> String {
    let document = parse(text);
    let link = named(&document, name).property("_tb_linked_group_id");
    link.expect("a link id").to_string()
}

/// One of the linked rooms [`rooms`] writes, `x` along: a crate, a lamp, and
/// a shelf group of a crate and a jar lamp. `ids` are the room's and its
/// shelf's.
fn room(first: usize, [room, shelf]: [&str; 2], x: f64) -> [String; 4] {
    let place = format!("1 0 0 {x} 0 1 0 0 0 0 1 0 0 0 0 1");
    let moved: &[(&str, &str)] = if x == 0.0 {
        &[]
    } else {
        &[("_tb_transformation", &place)]
    };
    let inner = [moved, &[("_tb_group", room)]].concat();
    [
        group(
            first,
            ["room", room, "room-link"],
            moved,
            &[crate_at(x, 0.0)],
        ),
        lamp(
            first + 1,
            "ceiling",
            &format!("{} 8 96", x + 8.0),
            &[("_tb_group", room)],
        ),
        group(
            first + 2,
            ["shelf", shelf, "shelf-link"],
            &inner,
            &[crate_at(x, 128.0)],
        ),
        lamp(
            first + 3,
            "jar",
            &format!("{} 136 96", x + 8.0),
            &[("_tb_group", shelf)],
        ),
    ]
}

/// Three copies of one linked room (`group#1`, `#3`, `#5`), 512 apart along
/// x. Each holds a shelf (`group#2`, `#4`, `#6`) that follows it. Beside
/// them stand a loose crate and lamp, and the layer `props` (id 7).
pub(in crate::map::verbs::edit) fn rooms() -> String {
    let mut entities = vec![
        worldspawn(&[crate_at(0.0, 1024.0)]),
        lamp(1, "loose", "8 1032 96", &[]),
    ];
    entities.extend(room(2, ["1", "2"], 0.0));
    entities.extend(room(6, ["3", "4"], 512.0));
    entities.extend(room(10, ["5", "6"], 1024.0));
    entities.push(layer(14, ["props", "7", "0"], &[]));
    map(&entities)
}
