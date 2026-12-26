//! Options as typed: a value apart or joined, and what stays a word.
//!
//! See: context/lib/testing_guide.md

use std::ffi::OsString;

use super::args::{Args, Spec, parse};
use super::edit::tests::Bench;
use crate::map::test_maps::{map, worldspawn};

const SPEC: Spec = Spec {
    all: true,
    second: false,
    valued: &["--origin", "-o"],
    switches: &["--dry-run"],
};

fn read(words: &[&str]) -> Result<Args, String> {
    parse("add", words.iter().map(OsString::from).collect(), &SPEC)
}

#[test]
fn a_joined_value_reads_as_the_next_word_does() {
    for (joined, apart) in [
        (
            &["--origin=-320,320,24"][..],
            &["--origin", "-320,320,24"][..],
        ),
        (&["-o=hall.png"], &["-o", "hall.png"]),
        // Only the first `=` ends the name.
        (&["--origin=key:light=3"], &["--origin", "key:light=3"]),
        (&["--origin="], &["--origin", ""]),
    ] {
        let [joined, apart] = [joined, apart].map(|words| read(words).expect("it reads").valued);
        assert_eq!(joined, apart);
        assert_eq!(joined.len(), 1);
    }
    // A joined value never takes the next word.
    let empty = read(&["--origin=", "light"]).expect("it reads");
    assert_eq!(empty.positionals, ["light"]);
}

/// `--origin --dry-run` read as a value would drop the dry run and write.
#[test]
fn an_option_is_no_other_options_value() {
    for words in [
        &["--origin", "--dry-run"][..],
        &["--origin", "--json"],
        &["--origin", "-h"],
        &["--origin", "--", "x"],
        &["--origin"],
    ] {
        let refused = read(words).expect_err("no value");
        assert!(
            refused.starts_with("add: --origin needs a value"),
            "{refused}"
        );
    }
    let joined = read(&["--origin=--dry-run"]).expect("it reads");
    assert_eq!(joined.value("--origin"), Some("--dry-run"));
    assert!(!joined.switch("--dry-run"));
}

#[test]
fn a_switch_takes_no_joined_value_and_a_texture_word_is_no_option() {
    for switch in ["--dry-run", "--all", "--json", "--help"] {
        let refused = read(&[&format!("{switch}=yes")]).expect_err(switch);
        assert_eq!(refused, format!("add: {switch} takes no value"));
    }
    let unknown = read(&["--orign=0,0,0"]).expect_err("a mistyped option");
    assert_eq!(unknown, "unknown add option \"--orign=0,0,0\"");
    let words = read(&["-x=trim", "-z=floor", "-64,0,0"]).expect("words");
    assert_eq!(words.positionals, ["-x=trim", "-z=floor", "-64,0,0"]);
}

#[test]
fn options_read_joined_or_apart() {
    let text = map(&[worldspawn(&[])]);
    let [joined, apart] = [
        &["player_spawn", "--origin=-320,320,24"][..],
        &["player_spawn", "--origin", "-320,320,24"],
    ]
    .map(|words| {
        let bench = Bench::new(&text);
        let output = bench.run("add", words);
        assert_eq!(output.code, 0, "{output:?}");
        bench.text()
    });
    assert_eq!(joined, apart);
    assert!(joined.contains("\"origin\" \"-320 320 24\""), "{joined}");
}

#[test]
fn merge_brushes_names_a_switch_given_a_value() {
    let bench = Bench::new(&map(&[worldspawn(&[])]));
    let output = bench.merge_brushes(&["--check=1"]);
    assert_eq!(output.code, 2, "{output:?}");
    assert!(
        output
            .stderr
            .contains("merge-brushes: --check takes no value"),
        "{output:?}"
    );
}
