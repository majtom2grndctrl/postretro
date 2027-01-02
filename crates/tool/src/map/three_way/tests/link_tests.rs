//! Copies of one link, which hold alike: what tells one from the next.
//!
//! See: context/lib/testing_guide.md

use super::bench::{Trio, edited, numbers, one_after_the_other, renumbered, trio};
use super::loose_tests::hall;
use crate::map::prefab::test_mod::Mod;

/// A row of three linked lamps, 64 apart, each light with a name of its own.
fn row() -> String {
    edited(
        &Mod::new(),
        &hall(),
        &[
            "g = group --name lamp",
            "brush box 0,512,0..8,520,24 --texture test/grid64 --into @g",
            "add light --origin 4,516,40 light=10 _falloff_range=256 name=lit label=bulb --into @g --undeclared",
            "protect @g/class:light name --undeclared",
            "clone @g --linked --by 64,0,0 --count 2",
            "set light@68,516,40 name=second --undeclared",
            "set light@132,516,40 name=third --undeclared",
        ],
    )
}

/// What names the copy whose low corner stands at `x` in [`row`].
fn copy(base: &str, x: i32) -> String {
    named(base, "lamp", x)
}

/// What names the group called `name` whose low corner stands at `x`.
pub(super) fn named(base: &str, name: &str, x: i32) -> String {
    let at = format!("{name} {x},");
    let numbers = numbers(base);
    let mut found = numbers.iter().filter(|(_, held)| held.starts_with(&at));
    format!("group#{}", found.next().expect("a copy").0)
}

/// What selects the copies of [`row`].
fn link(base: &str) -> String {
    let key = "\"_tb_linked_group_id\" \"";
    let (_, after) = base.split_once(key).expect("a link");
    let (id, _) = after.split_once('"').expect("its end");
    format!("link:{id}")
}

#[test]
fn an_edit_of_one_copy_lands_in_each() {
    let base = row();
    let ours = ["set light@68,516,40 light=99"];
    let theirs = ["set light@64,64,96 light=7"];
    trio(&base, &ours, &theirs).holds(&one_after_the_other(&base, &ours, &theirs));
}

/// Refused whichever side is `ours`, naming the middle copy, which held the
/// value, and the first, which a step along brings to its place.
#[track_caller]
fn doubts(trio: &Trio) {
    let names = [0, 64].map(|x| copy(&trio.base, x));
    let names = names.each_ref().map(String::as_str);
    trio.refused_over(&names);
    trio.swapped().refused_over(&names);
}

const NAMED: [&str; 1] = ["set light@68,516,40 name=mine --undeclared"];

#[test]
fn a_row_moved_along_by_its_spacing_refuses_a_value_of_the_middle_one() {
    let trio = trio(&row(), &["move group:lamp 64,0,0 --all"], &NAMED);
    doubts(&trio);
    assert_eq!(trio.refused().len(), 1);
    assert_eq!(trio.swapped().refused().len(), 1);
}

#[test]
fn a_row_moved_and_renumbered_refuses_too() {
    let base = row();
    let hall = Mod::new();
    let before = [
        "h = group --name before",
        "add light --origin 0,900,0 light=1 _falloff_range=256 --into @h",
    ];
    let along = ["move group:lamp 64,0,0 --all"];
    let spaced = [
        "move group:lamp 0,200,0 --all",
        "move group:lamp bounds:64,712,0..72,720,42 17,0,0",
    ];
    for moves in [&along[..], &spaced] {
        let moved = edited(&hall, &base, &[moves, &before].concat());
        let moved = renumbered(&moved, |id| (id + 1) % 97);
        let named = edited(&hall, &base, &NAMED);
        doubts(&Trio::texts(Mod::new(), &base, &moved, &named));
    }
}

#[test]
fn copies_whose_ids_trade_places_stay_as_they_are() {
    let base = row();
    let hall = Mod::new();
    let ids = [0, 64, 128].map(|x| copy(&base, x));
    let ids = ids.map(|id| id.trim_start_matches("group#").parse().expect("an id"));
    let [first, middle, last]: [u64; 3] = ids;
    let traded = renumbered(&base, |id| match id {
        _ if id == first => last,
        _ if id == middle => first,
        _ if id == last => middle,
        _ => id,
    });
    let more = [
        "h = group --name before",
        "add light --origin 0,900,0 light=1 _falloff_range=256 --into @h",
    ];
    let traded = edited(&hall, &traded, &more);
    // A value of one copy, and one of every copy.
    for edit in [NAMED, ["set light@68,516,40 light=99"]] {
        let trio = Trio::texts(Mod::new(), &base, &traded, &edited(&hall, &base, &edit));
        trio.holds(&edited(&hall, &traded, &edit));
        trio.keeps_ids();
    }
}

#[test]
fn one_copy_moved_alone_takes_the_value_where_it_stands_now() {
    let base = row();
    let ours = ["move group:lamp bounds:64,512,0..72,520,42 0,256,0"];
    let theirs = ["set name:second name=mine --undeclared"];
    trio(&base, &ours, &theirs).holds(&one_after_the_other(&base, &ours, &theirs));
}

#[test]
fn a_copy_off_its_link_stays_off_it() {
    let base = row();
    let ours = ["unlink group:lamp bounds:64,512,0..72,520,42"];
    let theirs = ["set light@64,64,96 light=7"];
    trio(&base, &ours, &theirs).holds(&one_after_the_other(&base, &ours, &theirs));
}

#[test]
fn a_link_under_another_id_is_the_same_link() {
    let base = row();
    let hall = Mod::new();
    let link = base
        .lines()
        .find_map(|line| line.strip_prefix("\"_tb_linked_group_id\" \""))
        .expect("a link")
        .trim_end_matches('"');
    let ours = base.replace(link, "another");
    let edit = ["set name:second light=99"];
    let trio = Trio::texts(Mod::new(), &base, &ours, &edited(&hall, &base, &edit));
    trio.holds(&one_after_the_other(&base, &edit, &[]));
}

#[test]
fn a_copy_added_to_a_link_joins_it() {
    let base = row();
    let ours = ["clone group:lamp bounds:0,512,0..8,520,42 --linked --by 0,64,0"];
    let theirs = ["set light@64,64,96 light=7"];
    trio(&base, &ours, &theirs).holds(&one_after_the_other(&base, &ours, &theirs));
}

#[test]
fn a_copy_of_the_old_content_refuses() {
    let base = row();
    let trio = trio(
        &base,
        &["set name:second light=99"],
        &["clone group:lamp bounds:0,512,0..8,520,42 --linked --by 0,64,0"],
    );
    // The copies that took the edit, and the one that did not.
    let names = [0, 64, 128].map(|x| copy(&base, x));
    let why = format!("the copies of `{}` would no longer match", link(&base));
    let names = [&names[0], &names[1], &names[2], &why].map(String::as_str);
    trio.refused_over(&[&names[..], &["0,576,0"]].concat());
    trio.swapped().refused_over(&names);
}

#[test]
fn a_change_of_what_the_other_side_links_refuses() {
    let lit = ["set light@64,64,96 _falloff_range=256"];
    let base = edited(&Mod::new(), &hall(), &lit);
    let ours = [
        "g = group --name pair",
        "put light@64,64,96 --into @g",
        "clone @g --linked --by 0,512,0",
    ];
    let trio = trio(&base, &ours, &["set light@64,64,96 light=7"]);
    trio.refused_over(&["light@64,64,96", "light@64,576,96"]);
    trio.parts_over(&["light@64,64,96"]);
}

/// One side links a copy that the other makes in the same place on its own.
#[test]
fn a_copy_linked_by_one_side_alone_refuses() {
    let base = edited(
        &Mod::new(),
        &hall(),
        &[
            "g = group --name room",
            "brush box 700,0,0..716,16,16 --texture test/grid64 --into @g",
        ],
    );
    trio(
        &base,
        &["clone group:room --by 0,200,0"],
        &["clone group:room --by 0,200,0 --linked"],
    )
    .parts_over(&["group#6", "link"]);
}
