//! `clone --resolve`: the note goes, and no copy of it stands anywhere.
//!
//! See: context/lib/testing_guide.md

use super::clone_tests::{ok, refuses, values};
use super::face_carry_tests::in_mod;
use super::link_fixture::{mirror, quarter, rooms};
use super::linked_tests::proves;
use super::tests::Bench;
use super::turn_tests::{group, light, notes, point};
use crate::map::output::Output;
use crate::map::test_maps::{entity, map, plain, worldspawn};

const NOTE: &str = "map_note@32,8,40";
/// What a run chooses together.
const PICKED: (&str, &str) = ("label", "pick");

fn note(number: usize, origin: &str, extra: &[(&str, &str)]) -> String {
    point(number, "map_note", origin, extra)
}

/// Run `clone` with `args` and `--resolve` [`NOTE`]: a dry run plans what
/// the run writes, and the run says once that the note has no copy.
fn resolves(bench: &Bench, args: &[&str]) -> Output {
    let before = bench.text();
    let args = [args, &["--resolve", NOTE]].concat();
    let dry = bench.run("clone", &[&args[..], &["--dry-run"]].concat());
    ok(&dry);
    assert_eq!(bench.text(), before, "--dry-run wrote");
    let output = bench.run("clone", &[&args[..], &["--json"]].concat());
    ok(&output);
    let after = bench.text();
    assert!(values(&after, "map_note", "origin").is_empty(), "{after}");
    let told = notes(&output);
    let not_copied = |text: &&String| text.contains("resolved by this run, so not copied");
    assert!(told.iter().any(|text| not_copied(&text)), "{told:?}");
    bench.replace(&before);
    let dry = bench.run("clone", &[&args[..], &["--dry-run", "--json"]].concat());
    assert_eq!(notes(&dry), told);
    bench.replace(&after);
    output
}

// Regression: the note was removed after the copies were made, so they stayed.
#[test]
fn a_resolved_note_is_not_copied() {
    let bench = Bench::new(&map(&[
        worldspawn(&[]),
        light(1, "0 0 40", &[PICKED]),
        note(2, "32 8 40", &[PICKED]),
    ]));
    resolves(&bench, &["--all", "label:pick", "--by", "0,64,0"]);
    let origins = values(&bench.text(), "light", "origin");
    assert_eq!(origins, ["0 0 40", "0 64 40"]);

    let alone = Bench::new(&map(&[worldspawn(&[]), note(1, "32 8 40", &[])]));
    resolves(&alone, &[NOTE, "--by", "0,64,0"]);
}

/// The note is the last child of the layer, after which the copies would go.
#[test]
fn a_resolved_note_in_a_cloned_group_is_not_copied() {
    let inside = [("_tb_group", "1")];
    let bench = Bench::new(&map(&[
        worldspawn(&[]),
        group(1, "1", &[], &[]),
        light(2, "0 0 40", &inside),
        light(3, "0 0 900", &[]),
        note(4, "32 8 40", &inside),
    ]));
    resolves(&bench, &["group#1", "--by", "0,64,0", "--count", "2"]);
    let after = bench.text();
    let origins = values(&after, "light", "origin");
    assert_eq!(origins, ["0 0 40", "0 0 900", "0 64 40", "0 128 40"]);
    assert_eq!(
        values(&after, "light", "_tb_group"),
        ["1", "-", "2", "3"],
        "{after}"
    );
}

fn noted_rooms() -> (tempfile::TempDir, Bench) {
    let block = [plain([0.0; 3], [64.0, 32.0, 16.0])];
    let points = [("light", "16 8 40"), ("map_note", "32 8 40")];
    let text = rooms(&block, &points, &[quarter(), mirror()], &[]);
    let lit = "\"classname\" \"light\"\n\"_falloff_range\" \"256\"\n";
    let text = text.replace("\"classname\" \"light\"\n", lit);
    // The first instance's own light and note.
    let origins = ["\"origin\" \"16 8 40\"\n", "\"origin\" \"32 8 40\"\n"];
    let text = origins.iter().fold(text, |text, origin| {
        text.replace(origin, &format!("{origin}\"label\" \"pick\"\n"))
    });
    assert!(proves(&text));
    in_mod(&text, &["wall"])
}

// Regression: the copies kept the note, so the run refused the instances as
// no longer copies.
#[test]
fn a_resolved_note_leaves_a_cloned_instance_linked() {
    let (_root, bench) = noted_rooms();
    resolves(&bench, &["group#1", "--by", "0,256,0"]);
    let after = bench.text();
    assert_eq!(values(&after, "light", "origin").len(), 4, "{after}");
    assert!(proves(&after), "{after}");
}

#[test]
fn a_resolved_member_is_not_copied_in_any_instance() {
    let (_root, bench) = noted_rooms();
    resolves(&bench, &["--all", "label:pick", "--by", "0,8,0"]);
    let after = bench.text();
    assert_eq!(values(&after, "light", "origin").len(), 6, "{after}");
    let holders = values(&after, "light", "_tb_group");
    assert_eq!(holders, ["1", "1", "2", "2", "3", "3"]);
    assert!(proves(&after), "{after}");
}

/// Resolving early still tests the note against the locks.
#[test]
fn a_locked_note_refuses_once() {
    let region = entity(
        1,
        &[
            ("classname", "map_region"),
            ("name", "vault"),
            ("locked", "1"),
        ],
        &[plain([0.0; 3], [64.0; 3])],
    );
    let bench = Bench::new(&map(&[
        worldspawn(&[]),
        region,
        note(2, "32 8 40", &[]),
        light(3, "0 0 900", &[]),
    ]));
    let args = ["class:light", "--by", "0,64,0", "--resolve", NOTE];
    refuses(&bench, &args, &["`vault`"]);
    let output = bench.run("clone", &args);
    assert_eq!(output.stderr.matches("vault").count(), 1, "{output:?}");
}
