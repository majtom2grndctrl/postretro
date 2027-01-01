//! Groups and layers, which pair by what they hold and where they stand, and
//! what each side adds.
//!
//! See: context/lib/testing_guide.md

use super::bench::{
    Trio, apart, edited, id_of, ids, one_after_the_other, renumbered, same, trio, words,
};
use super::loose_tests::hall;
use crate::map::prefab::test_mod::Mod;
use crate::map::view::containers::{ID_KEY, LINK_KEY};

const LAMP: &str = "light=10 _falloff_range=256";

/// A group of one light and one brush at `x`, and another group in it.
fn sconce(name: &str, x: i32) -> Vec<String> {
    vec![
        format!("{name} = group --name {name}"),
        format!(
            "brush box {x},0,0..{},16,24 --texture test/grid64 --into @{name}",
            x + 16
        ),
        format!("add light --origin {x},32,40 {LAMP} --into @{name}"),
        format!("inner_{name} = group --name inner_{name} --into @{name}"),
        format!("add light --origin {x},32,80 {LAMP} --into @inner_{name}"),
    ]
}

/// No two groups or layers state one id, and no two groups one link.
#[track_caller]
fn own_ids(text: &str) {
    apart(text, ID_KEY);
    apart(text, LINK_KEY);
}

#[test]
fn groups_both_sides_add_get_ids_of_their_own() {
    let one = (sconce("ours", 700), sconce("theirs", 800));
    let two = (
        [sconce("ours", 700), sconce("more", 900)].concat(),
        [sconce("theirs", 800), sconce("other", 1000)].concat(),
    );
    // The same lines on both sides, which mint the same ids.
    let same = (
        [sconce("a", 700), sconce("b", 800)].concat(),
        [sconce("a", 900), sconce("b", 1000)].concat(),
    );
    for (ours, theirs) in [one, two, same] {
        let [ours, theirs] = [words(&ours), words(&theirs)];
        let trio = trio(&hall(), &ours, &theirs);
        trio.holds(&one_after_the_other(&hall(), &ours, &theirs));
        trio.keeps_ids();
        own_ids(&trio.merged());
        own_ids(&trio.swapped().merged());
    }
}

#[test]
fn one_name_over_different_contents_apart_stays_two_groups() {
    let (ours, theirs) = (sconce("lamp", 700), sconce("lamp", 900));
    let trio = trio(&hall(), &words(&ours), &words(&theirs));
    own_ids(&trio.merged());
    trio.holds(&one_after_the_other(
        &hall(),
        &words(&ours),
        &words(&theirs),
    ));
}

#[test]
fn layers_both_sides_add_get_ids_and_places_of_their_own() {
    let layer = |name: &str, x: i32| {
        vec![
            format!("l = layer --name {name}"),
            format!("add light --origin {x},0,0 {LAMP} --into @l"),
        ]
    };
    let (ours, theirs) = (layer("upper", 700), layer("lower", 800));
    let trio = trio(&hall(), &words(&ours), &words(&theirs));
    let merged = trio.merged();
    own_ids(&merged);
    trio.holds(&one_after_the_other(
        &hall(),
        &words(&ours),
        &words(&theirs),
    ));
    for index in ["0", "1"] {
        let line = format!("\"_tb_layer_sort_index\" \"{index}\"");
        assert_eq!(merged.matches(&line).count(), 1, "{merged}");
    }
}

/// What a generator writes, each id the next: a sconce for each of `groups`,
/// and a lamp in each of `layers`, where each says it stands.
fn generated(groups: &[(&str, i32)], layers: &[(&str, i32)]) -> String {
    let mut lines: Vec<String> = Vec::new();
    for (name, x) in groups {
        lines.extend(sconce(name, *x));
    }
    for (name, x) in layers {
        lines.push(format!("{name} = layer --name {name}"));
        lines.push(format!("add light --origin {x},64,0 {LAMP} --into @{name}"));
    }
    edited(&Mod::new(), &hall(), &words(&lines))
}

const GROUPS: [(&str, i32); 2] = [("one", 700), ("two", 800)];
const LAYERS: [(&str, i32); 2] = [("upper", 700), ("lower", 764)];

fn stocked() -> String {
    generated(&GROUPS, &LAYERS)
}

#[test]
fn a_generator_that_adds_mid_file_changes_nothing_else() {
    let base = stocked();
    let [(one, two), (upper, lower)] = [GROUPS, LAYERS].map(|[a, b]| (a, b));
    let made = generated(&[one, ("mid", 900), two], &[upper, ("attic", 828), lower]);
    for edit in [
        "set members:two light@800,32,40 light=77",
        "set members:two light@800,32,80 light=77",
        "set members:one light@700,32,40 light=77",
        "add light --origin 764,64,64 light=5 _falloff_range=256 --into layer:lower",
    ] {
        let trio = Trio::texts(
            Mod::new(),
            &base,
            &made,
            &edited(&Mod::new(), &base, &[edit]),
        );
        trio.holds(&edited(&Mod::new(), &made, &[edit]));
        trio.keeps_ids();
    }
}

#[test]
fn a_layer_under_another_name_takes_what_the_other_side_adds_to_it() {
    let base = stocked();
    let renamed = base.replace("\"upper\"", "\"loft\"");
    let add = |layer: &str| {
        format!("add light --origin 700,64,96 light=5 _falloff_range=256 --into layer:{layer}")
    };
    let trio = Trio::texts(
        Mod::new(),
        &base,
        &renamed,
        &edited(&Mod::new(), &base, &[&add("upper")]),
    );
    trio.holds(&edited(&Mod::new(), &renamed, &[&add("loft")]));
}

#[test]
fn a_side_that_renumbers_every_group_changes_none() {
    let base = stocked();
    let ours = ["set members:one light@700,32,40 light=99"];
    let theirs = [
        "set members:two light@800,32,40 light=77",
        "add light --origin 764,64,64 light=5 _falloff_range=256 --into layer:lower",
    ];
    let wanted = one_after_the_other(&base, &ours, &theirs);
    let hall = Mod::new();
    let (ours, theirs) = (edited(&hall, &base, &ours), edited(&hall, &base, &theirs));
    // Each id moves along by one, as where a generator adds a group before
    // them all.
    for along in [1, 3] {
        let theirs = renumbered(&theirs, |id| id + along);
        let trio = Trio::texts(Mod::new(), &base, &ours, &theirs);
        trio.holds(&wanted);
        let held = ids(&trio.merged());
        assert_eq!(held, ids(&ours));
    }
}

#[test]
fn an_id_given_to_another_group_is_no_change_of_the_old_one() {
    let base = stocked();
    let other = edited(
        &Mod::new(),
        &base,
        &[
            "remove group:one",
            "g = group --name other",
            "add light --origin 2000,0,0 light=4 _falloff_range=256 --into @g",
        ],
    );
    let (one, minted) = (id_of(&base, "one"), id_of(&other, "other"));
    let other = renumbered(&other, |id| if id == minted { one } else { id });
    assert_eq!(id_of(&other, "other"), one);
    let lamp = ["add light --origin 700,64,96 light=3 _falloff_range=256 --into group:one"];
    let lamp = edited(&Mod::new(), &base, &lamp);
    let trio = Trio::texts(Mod::new(), &base, &lamp, &other);
    let names = [&format!("group#{one}"), "light@700,64,96"];
    trio.refused_over(&names);
    trio.swapped().refused_over(&names);
}

/// A light that each side gives one group, and a doorway that each carves in
/// a wall of its own in it.
#[test]
fn work_of_both_sides_in_one_group_all_lands() {
    let base = edited(
        &Mod::new(),
        &hall(),
        &[
            "g = group --name room",
            "brush box 700,0,0..716,256,128 --texture test/grid64 --into @g",
            "brush box 900,0,0..916,256,128 --texture test/grid64 --into @g",
        ],
    );
    for (ours, theirs) in [
        (
            "add light --origin 760,64,96 light=3 _falloff_range=256 --into group:room",
            "add light --origin 860,64,96 light=4 _falloff_range=256 --into group:room",
        ),
        (
            "carve 'brush[700,0,0..716,256,128]' 700,32,0..716,80,96",
            "carve 'brush[900,0,0..916,256,128]' 900,32,0..916,80,96",
        ),
    ] {
        let (ours, theirs) = ([ours], [theirs]);
        trio(&base, &ours, &theirs).holds(&one_after_the_other(&base, &ours, &theirs));
    }
}

#[test]
fn what_both_add_alike_is_kept_once() {
    let lines = [
        "g = group --name lamp",
        "add light --origin 700,0,0 light=10 _falloff_range=256 --into @g",
        "add light --origin 720,0,0 light=10 _falloff_range=256",
        "brush box 700,0,100..716,16,116 --texture test/grid64",
    ];
    let other = [
        "h = group --name before",
        "add light --origin 0,900,0 light=1 _falloff_range=256 --into @h",
    ];
    let both: Vec<&str> = other.iter().chain(&lines).copied().collect();
    trio(&hall(), &lines, &lines).holds(&one_after_the_other(&hall(), &lines, &[]));
    // Under another id.
    trio(&hall(), &lines, &both).holds(&one_after_the_other(&hall(), &lines, &other));
}

#[test]
fn a_side_as_the_base_leaves_the_other() {
    let ours = sconce("ours", 700);
    let trio = trio(&hall(), &words(&ours), &[]);
    same(
        &trio.merged(),
        &one_after_the_other(&hall(), &words(&ours), &[]),
    );
}
