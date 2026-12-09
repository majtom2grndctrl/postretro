//! The Style rows: each edit's text, byte for byte, against the file
//! TrenchBroom 2026.2 saved after the same edit. The saves are the owner's
//! (`crates/tool/tests/fixtures/map/style/README.md`); until they are
//! committed these tests are ignored, and run with `--ignored` they fail
//! naming the missing file. After them, the text rules that need no save:
//! line endings, where a new entity's lines start, and values the format
//! cannot hold.
//!
//! See: context/lib/testing_guide.md

use std::path::PathBuf;

use super::tests::Bench;
use crate::map::test_maps::{entity, map, parse, worldspawn};

const NEEDS_SAVES: &str =
    "needs the owner's TrenchBroom 2026.2 saves: tests/fixtures/map/style/README.md";

fn fixture(name: &str) -> String {
    let folder =
        PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/map/style");
    let path = folder.join(name);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{} ({error}); {NEEDS_SAVES}", path.display()))
}

/// The `_tb_id` of the group or layer the baseline names `name`.
fn container_id(baseline: &str, name: &str) -> String {
    parse(baseline)
        .entities
        .iter()
        .find(|entity| entity.property("_tb_name") == Some(name))
        .and_then(|entity| entity.property("_tb_id"))
        .unwrap_or_else(|| panic!("the baseline has no group or layer `{name}`"))
        .to_string()
}

/// Run `verb` on the baseline and compare with the saved file.
fn matches_save(saved: &str, verb: &str, args: &[String]) {
    let baseline = fixture("style-baseline.map");
    let expected = fixture(saved);
    let bench = Bench::new(&baseline);
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = bench.run(verb, &words);
    assert_eq!(output.code, 0, "{output:?}");
    let written = bench.text();
    if written != expected {
        let first = written
            .lines()
            .zip(expected.lines())
            .position(|(ours, theirs)| ours != theirs);
        panic!(
            "{saved}: the tool's text differs from TrenchBroom's at line {:?}\n--- tool\n{written}\n--- TrenchBroom\n{expected}",
            first.map(|line| line + 1)
        );
    }
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|word| word.to_string()).collect()
}

#[test]
#[ignore = "needs the owner's TrenchBroom 2026.2 saves: tests/fixtures/map/style/README.md"]
fn style_matches_trenchbroom_fixture_add_into_group() {
    let lamps = container_id(&fixture("style-baseline.map"), "lamps");
    matches_save(
        "style-add-into-group.map",
        "add",
        &words(&[
            "light",
            "--origin",
            "128,0,64",
            "--into",
            &format!("group#{lamps}"),
            "light=200",
            "_falloff_range=256",
            "label=fixture_added",
        ]),
    );
}

#[test]
#[ignore = "needs the owner's TrenchBroom 2026.2 saves: tests/fixtures/map/style/README.md"]
fn style_matches_trenchbroom_fixture_add_into_layer() {
    let props = container_id(&fixture("style-baseline.map"), "props");
    matches_save(
        "style-add-into-layer.map",
        "add",
        &words(&[
            "light",
            "--origin",
            "0,0,64",
            "--into",
            &format!("layer#{props}"),
            "light=200",
            "_falloff_range=256",
        ]),
    );
}

#[test]
#[ignore = "needs the owner's TrenchBroom 2026.2 saves: tests/fixtures/map/style/README.md"]
fn style_matches_trenchbroom_fixture_move_light() {
    matches_save(
        "style-move-light.map",
        "move",
        &words(&["label:fixture_lamp", "0,128,0"]),
    );
}

#[test]
#[ignore = "needs the owner's TrenchBroom 2026.2 saves: tests/fixtures/map/style/README.md"]
fn style_matches_trenchbroom_fixture_move_brush() {
    matches_save(
        "style-move-brush.map",
        "move",
        &words(&["brush[0,0,0..64,64,64]", "16,8,0"]),
    );
}

#[test]
#[ignore = "needs the owner's TrenchBroom 2026.2 saves: tests/fixtures/map/style/README.md"]
fn style_matches_trenchbroom_fixture_move_nested_linked_group() {
    let wing = container_id(&fixture("style-baseline.map"), "wing");
    matches_save(
        "style-move-nested-linked.map",
        "move",
        &words(&[&format!("group#{wing}"), "0,0,64"]),
    );
}

/// Worldspawn and one light, numbered as TrenchBroom numbers them.
fn one_light() -> String {
    map(&[
        worldspawn(&[]),
        entity(
            1,
            &[
                ("classname", "light"),
                ("origin", "0 0 64"),
                ("_falloff_range", "256"),
            ],
            &[],
        ),
    ])
}

const ADD_LIGHT: &[&str] = &["light", "--origin", "64,0,64", "_falloff_range=256"];

#[test]
fn an_entity_added_after_an_unterminated_last_line_starts_its_own() {
    let before = one_light();
    let before = before.strip_suffix('\n').expect("a final newline");
    let bench = Bench::new(before);
    let output = bench.run("add", ADD_LIGHT);
    assert_eq!(output.code, 0, "{output:?}");
    let after = bench.text();
    assert!(after.starts_with(before), "{after}");
    assert!(
        after[before.len()..].starts_with("\n// entity 2\n{\n\"classname\" \"light\"\n"),
        "{after}"
    );
}

#[test]
fn new_text_takes_the_line_ending_most_lines_take() {
    // Every line CRLF: the new entity's lines are CRLF too.
    let crlf = one_light().replace('\n', "\r\n");
    let bench = Bench::new(&crlf);
    let output = bench.run("add", ADD_LIGHT);
    assert_eq!(output.code, 0, "{output:?}");
    let after = bench.text();
    assert!(after.contains("\"origin\" \"64 0 64\"\r\n"), "{after:?}");
    assert!(!after.replace("\r\n", "").contains('\n'), "{after:?}");

    // One stray CRLF line in a LF map: the new lines stay LF.
    let mixed = one_light().replacen('\n', "\r\n", 1);
    let bench = Bench::new(&mixed);
    let output = bench.run("add", ADD_LIGHT);
    assert_eq!(output.code, 0, "{output:?}");
    let after = bench.text();
    assert!(after.contains("\"origin\" \"64 0 64\"\n"), "{after:?}");
    assert_eq!(after.matches("\r\n").count(), 1, "{after:?}");
}

#[test]
fn a_value_ending_in_a_backslash_is_refused() {
    // `"label" "lamp\"` would read as an escaped quote that never closes.
    let before = one_light();
    let bench = Bench::new(&before);
    for (verb, args) in [
        ("set", &["light@0,0,64", "label=lamp\\"][..]),
        ("add", &["light", "--origin", "64,0,64", "label=lamp\\"][..]),
    ] {
        let output = bench.run(verb, args);
        assert_eq!(output.code, 2, "{verb}: {output:?}");
        assert!(
            output.stderr.contains("backslash"),
            "{verb}: {}",
            output.stderr
        );
        assert_eq!(bench.text(), before, "{verb} wrote");
    }
    // The class name is a value too, and so is refused as one; a quote or
    // a line break in it would break the line it is written on.
    for classname in ["light\\", "li\"ght", "light\n", "light\r"] {
        let output = bench.run("add", &[classname, "--origin", "64,0,64"]);
        assert_eq!(output.code, 2, "{classname:?}: {output:?}");
        assert!(
            output.stderr.contains("is not a class name"),
            "{classname:?}: {}",
            output.stderr
        );
        assert_eq!(bench.text(), before, "{classname:?} wrote");
    }
    let output = bench.run("add", &["light\\", "--origin", "64,0,64"]);
    assert!(output.stderr.contains("backslash"), "{}", output.stderr);
    // A backslash inside a value is fine.
    let output = bench.run("set", &["light@0,0,64", "label=lamp\\one"]);
    assert_eq!(output.code, 0, "{output:?}");
    assert!(bench.text().contains("\"label\" \"lamp\\one\""));
}

#[test]
fn an_unknown_class_or_key_suggests_the_closest_names() {
    let bench = Bench::new(&one_light());
    let output = bench.run("add", &["ligth", "--origin", "64,0,64"]);
    assert_eq!(output.code, 0, "{output:?}");
    for says in ["not in the engine FGD", "did you mean `light`"] {
        assert!(output.stderr.contains(says), "{says}: {}", output.stderr);
    }

    let before = bench.text();
    let output = bench.run("set", &["light@0,0,64", "ligth=200"]);
    assert_eq!(output.code, 1, "{output:?}");
    assert!(
        output.stderr.contains("did you mean `light`"),
        "{}",
        output.stderr
    );
    assert_eq!(bench.text(), before);
}
