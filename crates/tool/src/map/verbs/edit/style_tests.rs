//! The Style rows: each edit's text, byte for byte, against the file
//! TrenchBroom 2026.2 saved after the same edit. The saves are the owner's
//! (`crates/tool/tests/fixtures/map/style/README.md`); until they are
//! committed these tests are ignored, and run with `--ignored` they fail
//! naming the missing file.
//!
//! See: context/lib/testing_guide.md

use std::path::PathBuf;

use super::tests::Bench;
use crate::map::test_maps::parse;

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
