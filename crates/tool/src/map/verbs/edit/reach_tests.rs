//! What `rotate`, `mirror` and `clone` refuse to land past the farthest
//! coordinate the tool reads a solid at, and a row of copies that ends
//! there before any is made.
//!
//! See: context/lib/testing_guide.md

use super::clone_tests::{self, ok, values};
use super::tests::Bench;
use super::turn_tests::{light, refuses};
use crate::map::test_maps::{entity, map, plain, worldspawn};

const PAST: &str = "would land past 524288";

/// A block and a light, both near the limit along x.
fn far() -> Bench {
    let block = plain([524_160.0, 0.0, 0.0], [524_224.0, 64.0, 64.0]);
    Bench::new(&map(&[worldspawn(&[block]), light(1, "524200 0 128", &[])]))
}

// Regression: past the limit a brush read as open, and the report named
// wrong brushes with exit 0.
#[test]
fn a_turn_past_the_limit_refuses_and_names_the_object() {
    let bench = far();
    for (source, named) in [
        ("kind:brush", "brush["),
        ("class:light", "light@524200,0,128"),
    ] {
        refuses(
            &bench,
            "rotate",
            &[source, "180", "--about", "600000,0,0"],
            &[named, PAST],
        );
        refuses(
            &bench,
            "mirror",
            &[source, "x", "--about", "524300"],
            &[named, PAST],
        );
        ok(&bench.run("mirror", &[source, "y", "--about", "0"]));
    }
}

#[test]
fn an_object_already_past_the_limit_may_stay_past() {
    let bench = Bench::new(&map(&[worldspawn(&[]), light(1, "600000 0 0", &[])]));
    ok(&bench.run("rotate", &["class:light", "90", "--about", "0,0,0"]));
    assert_eq!(values(&bench.text(), "light", "origin"), ["0 600000 0"]);
    ok(&bench.run("clone", &["class:light", "--by", "0,8,0"]));
}

#[test]
fn a_copy_may_reach_the_limit_and_not_pass_it() {
    let bench = Bench::new(&map(&[worldspawn(&[]), light(1, "524280 0 0", &[])]));
    clone_tests::refuses(
        &bench,
        &["class:light", "--by", "4,0,0", "--count", "3"],
        &["copy 3 of light@524280,0,0", PAST],
    );
    ok(&bench.run("clone", &["class:light", "--by", "4,0,0", "--count", "2"]));
    let origins = values(&bench.text(), "light", "origin");
    assert_eq!(origins, ["524280 0 0", "524284 0 0", "524288 0 0"]);
}

/// The first copy past the limit is named, of the object that reaches it
/// first. No copy is made, so the largest count refuses as fast as any.
#[test]
fn the_largest_count_refuses_at_its_first_copy_past_the_limit() {
    let (pick, block) = (("pick", "1"), plain([0.0; 3], [64.0; 3]));
    let block = entity(2, &[("classname", "kinematic_mover"), pick], &[block]);
    let light = light(1, "0 0 1152", &[pick]);
    let bench = Bench::new(&map(&[worldspawn(&[]), light, block]));
    let most = u32::MAX.to_string();
    let args = ["--all", "key:pick=1"];
    let row = |by| [&args[..], &["--by", by, "--count", &most]].concat();
    clone_tests::refuses(
        &bench,
        &row("0,0,1"),
        &["copy 523137 of light@0,0,1152", PAST, "--count"],
    );
    clone_tests::refuses(&bench, &row("0,0,-1024"), &["copy 513 of 'brush[", PAST]);
}

#[test]
fn a_step_of_nothing_refuses_as_a_stack_at_any_count() {
    let bench = Bench::new(&map(&[worldspawn(&[]), light(1, "0 0 128", &[])]));
    let most = u32::MAX.to_string();
    let args = ["class:light", "--by", "0,0,0", "--count", &most];
    clone_tests::refuses(&bench, &args, &["copy 1 of ", "exactly duplicate"]);
}
