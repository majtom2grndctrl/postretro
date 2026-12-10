//! The light check through `set` and `unset`. Its `add` row,
//! `light_check_add_without_falloff_range_refuses`, lives in
//! `remove_tests.rs` beside the other `add` tests.
//!
//! See: context/lib/testing_guide.md

use super::tests::Bench;
use crate::map::test_maps::{entity, map, worldspawn};

fn one_light(keys: &[(&str, &str)]) -> Bench {
    let mut all = vec![("classname", "light"), ("origin", "0 0 64")];
    all.extend_from_slice(keys);
    Bench::new(&map(&[worldspawn(&[]), entity(1, &all, &[])]))
}

#[test]
fn light_check_unset_falloff_range_refuses_with_compiler_message() {
    let bench = one_light(&[("light", "200"), ("_falloff_range", "256")]);
    let before = bench.text();
    let output = bench.run("unset", &["light@0,0,64", "_falloff_range"]);
    assert_eq!(output.code, 1, "{output:?}");
    assert_eq!(bench.text(), before);
    assert!(
        output.stderr.contains("compiler refuses"),
        "{}",
        output.stderr
    );
    assert!(
        output.stderr.contains("_falloff_range"),
        "{}",
        output.stderr
    );
}

#[test]
fn light_check_broken_light_warns_and_repair_is_silent() {
    let bench = one_light(&[("light", "200")]);
    let output = bench.run("set", &["light@0,0,64", "_color=255 200 160"]);
    assert_eq!(output.code, 0, "{output:?}");
    assert!(bench.text().contains("\"_color\" \"255 200 160\""));
    assert!(
        output.stderr.contains("_falloff_range"),
        "{}",
        output.stderr
    );
    assert!(
        output.stderr.contains("did before this edit"),
        "{}",
        output.stderr
    );

    let output = bench.run("set", &["light@0,0,64", "_falloff_range=256"]);
    assert_eq!(output.code, 0, "{output:?}");
    assert_eq!(output.stderr, "");
}

#[test]
fn light_check_start_inactive_two_refuses() {
    let bench = one_light(&[("light", "200"), ("_falloff_range", "256")]);
    let before = bench.text();
    let output = bench.run("set", &["light@0,0,64", "_start_inactive=2"]);
    assert_eq!(output.code, 1, "{output:?}");
    assert_eq!(bench.text(), before);
    assert!(
        output.stderr.contains("_start_inactive"),
        "{}",
        output.stderr
    );
    assert!(
        output.stderr.contains("compiler refuses"),
        "{}",
        output.stderr
    );
}

#[test]
fn light_check_missing_color_writes_silently() {
    let bench = one_light(&[("light", "200"), ("_falloff_range", "256")]);
    let output = bench.run("set", &["light@0,0,64", "light=250"]);
    assert_eq!(output.code, 0, "{output:?}");
    assert_eq!(output.stderr, "");
    assert!(!bench.text().contains("_color"));
}
