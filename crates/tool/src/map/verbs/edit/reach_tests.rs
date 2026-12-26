//! What `rotate`, `mirror` and `clone` refuse to land past the farthest
//! coordinate the tool reads a solid at, and a row of copies that ends
//! there before any is made.
//!
//! See: context/lib/testing_guide.md

use super::clone_tests::{self, ok, values};
use super::face_carry_tests::in_mod;
use super::link_fixture::{mirror, rooms};
use super::tests::Bench;
use super::turn_tests::{group, light, refuses};
use crate::map::test_maps::{entity, map, parse, plain, worldspawn};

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

/// Where the row's end bounds nothing, or lies too far off, the count still
/// stops short of filling memory.
#[test]
fn a_count_nothing_else_bounds_has_a_limit() {
    let most = u32::MAX.to_string();
    let bench = Bench::new(&map(&[
        worldspawn(&[]),
        light(1, "600000 0 0", &[]),
        light(2, "0 0 128", &[]),
        group(3, "3", &[], &[]),
    ]));
    for (source, step, count) in [
        ("light@600000,0,0", "0,8,0", most.as_str()),
        ("light@0,0,128", "0.01,0,0", "1000000"),
        ("group#3", "0,8,0", &most),
    ] {
        let args = [source, "--by", step, "--count", count, "--grid", "none"];
        clone_tests::refuses(&bench, &args, &["is past 100000, the most copies"]);
    }
}

// Regression: a step within the stack test's tolerance wrote two copies of
// the count asked, with exit 0, where rounding or texture lock parted them.
#[test]
fn a_tiny_step_writes_every_copy_or_refuses() {
    let block = plain([0.5; 3], [64.5; 3]);
    let text = map(&[
        worldspawn(&[block]),
        light(1, "128 0 0", &[]),
        group(2, "2", &[], &[]),
    ]);
    for step in ["0.001,0,0", "0.0005,0,0", "0.0001,0,0"] {
        for source in ["kind:brush", "class:light", "group#2"] {
            let bench = Bench::new(&text);
            let args = [source, "--by", step, "--count", "5", "--grid", "none"];
            let output = bench.run("clone", &args);
            let added = values(&bench.text(), "light", "origin").len() - 1
                + values(&bench.text(), "func_group", "_tb_id").len()
                - 1
                + parse(&bench.text()).entities[0].brushes.len()
                - 1;
            let wanted = if output.code == 0 { 5 } else { 0 };
            assert_eq!(added, wanted, "{source} by {step}: {output:?}");
        }
    }
}

/// A copy of one brush of two does not stand on its source's like, so the
/// second copy is the first to stack.
#[test]
fn copies_that_stack_only_on_each_other_refuse() {
    let leaf = |x: f64| plain([x, 0.0, 0.0], [x + 16.0, 16.0, 48.0]);
    let keys = [("classname", "kinematic_mover")];
    let door = entity(1, &keys, &[leaf(0.0), leaf(16.0)]);
    let bench = Bench::new(&map(&[worldspawn(&[]), door]));
    let args = ["brush[0,0,0..16,16,48]", "--by", "0,0,0", "--count", "5"];
    clone_tests::refuses(&bench, &args, &["copy 1 of ", "copy 2 of "]);
}

// Regression: a member's row and its instance's each ended within the limit,
// and the member's copy inside the instance's landed past it with exit 0.
#[test]
fn a_member_copied_again_with_its_instance_past_the_limit_refuses() {
    let block = plain([0.0; 3], [64.0, 32.0, 16.0]);
    let id = "\"_tb_id\" \"2\"\n";
    let hall = group(3, "9", &[], &[]);
    let text = rooms(&[block], &[], &[mirror()], &[hall])
        .replace(id, &format!("{id}\"_tb_group\" \"9\"\n"));
    let (_root, bench) = in_mod(&text, &["wall"]);
    // `room` and `lamps`, and not the default layer: the first instance's
    // brush and the second instance whole.
    let args = ["members:*m*", "--all", "--by", "1024,200000,0", "--count"];
    clone_tests::refuses(
        &bench,
        &[&args[..], &["2"]].concat(),
        &["copy 1 of 'group#2'", PAST],
    );
    let output = bench.run("clone", &[&args[..], &["2"]].concat());
    assert_eq!(output.stderr.matches(PAST).count(), 1, "{output:?}");
    ok(&bench.run("clone", &[&args[..], &["1"]].concat()));
}

/// The counterpart of a member past the limit copies past it too, inside an
/// instance the run copies.
#[test]
fn a_member_already_past_the_limit_copies_with_its_instance() {
    let block = plain([0.0; 3], [64.0, 32.0, 16.0]);
    let id = "\"_tb_id\" \"2\"\n";
    let hall = group(3, "9", &[], &[]);
    let text = rooms(
        &[block],
        &[("player_spawn", "600000 8 24")],
        &[mirror()],
        &[hall],
    )
    .replace(id, &format!("{id}\"_tb_group\" \"9\"\n"));
    let (_root, bench) = in_mod(&text, &["wall"]);
    ok(&bench.run("clone", &["members:*m*", "--all", "--by", "64,128,0"]));
}

/// A fault every copy shares is said once.
#[test]
fn a_fault_in_the_source_is_said_once() {
    let bench = Bench::new(&map(&[
        worldspawn(&[]),
        light(1, "0 0", &[]),
        group(
            2,
            "18446744073709551615",
            &[],
            &[plain([0.0; 3], [64.0; 3])],
        ),
    ]));
    for (source, says) in [
        ("class:light", "three finite numbers"),
        ("kind:group", "the highest _tb_id"),
    ] {
        let output = bench.run("clone", &[source, "--by", "0,128,0", "--count", "7"]);
        assert_eq!(output.code, 1, "{output:?}");
        assert_eq!(output.stderr.matches(says).count(), 1, "{output:?}");
    }
}
