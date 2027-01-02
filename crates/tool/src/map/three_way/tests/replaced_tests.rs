//! One thing each side replaced, and two in one place.
//!
//! See: context/lib/testing_guide.md

use super::bench::{one_after_the_other, trio, words};
use super::loose_tests::hall;

const WALL: &str = "brush[0,0,0..16,256,128]";
const LAMP: &str = "light@64,64,96";

#[track_caller]
fn refuses(base: &str, ours: &[&str], theirs: &[&str], names: &[&str]) {
    trio(base, ours, theirs).clashes_over(names);
}

fn carve(y: i32) -> String {
    format!("carve '{WALL}' 0,{y},0..16,{},96", y + 48)
}

fn light(at: &str, value: u32) -> String {
    format!("add light --origin {at} light={value} _falloff_range=256")
}

#[test]
fn two_doorways_in_one_wall_refuse() {
    let (ours, theirs) = (carve(32), carve(160));
    let jambs = ["brush[0,0,0..16,32,128]", "brush[0,0,0..16,160,128]"];
    refuses(
        &hall(),
        &[&ours],
        &[&theirs],
        &[&[WALL][..], &jambs].concat(),
    );
    refuses(
        &hall(),
        &[&format!("push '{WALL}:+x' 16")],
        &[&format!("push '{WALL}:+x' 32")],
        &["brush[0,0,0..32,256,128]", "brush[0,0,0..48,256,128]"],
    );
}

#[test]
fn a_wall_each_merges() {
    let ours = carve(32);
    let theirs = "carve 'brush[512,0,0..528,256,128]' 512,32,0..528,80,96";
    trio(&hall(), &[&ours], &[theirs]).holds(&one_after_the_other(&hall(), &[&ours], &[theirs]));
}

const CRATE: &str = "brush[600,600,0..632,632,32]";
const SPOT: &str = "add light_spot --origin 64,64,96 light=9 _falloff_range=256 angles='0 0 0'";

#[test]
fn a_light_each_side_makes_another_of_refuses() {
    let gone = format!("remove '{LAMP}'");
    // Moved and retuned.
    let (ours, theirs) = (light("80,64,96", 20), light("64,90,96", 30));
    let names = [LAMP, "light@80,64,96", "light@64,90,96"];
    refuses(&hall(), &[&gone, &ours], &[&gone, &theirs], &names);
    // Another class where it stood, and gone, or a third class.
    let names = [LAMP, "light_spot@64,64,96", "light_dynamic@64,64,96"];
    let other = "add light_dynamic --origin 64,64,96 light=9 _falloff_range=256";
    refuses(&hall(), &[&gone, SPOT], &[&gone], &names[..2]);
    refuses(&hall(), &[&gone, SPOT], &[&gone, other], &names);
}

#[test]
fn what_one_side_may_have_moved_is_warned_of() {
    let base = one_after_the_other(
        &hall(),
        &["brush box 600,600,0..632,632,32 --texture test/grid64"],
        &[],
    );
    for (gone, added, now) in [
        (LAMP, light("900,64,96", 20), "light@900,64,96"),
        (
            CRATE,
            "brush box 900,600,0..964,632,32 --texture test/grid64".to_string(),
            "brush[900,600,0..964,632,32]",
        ),
    ] {
        let gone_line = format!("remove '{gone}'");
        let trio = trio(&base, &[&gone_line, &added], &[&gone_line]);
        trio.holds(&one_after_the_other(&base, &[&gone_line, &added], &[]));
        for trio in [&trio, &trio.swapped()] {
            assert_eq!(trio.warned().replaced.len(), 1);
            let told = trio.told();
            assert_eq!(told.len(), 1, "{told:?}");
            assert!(told[0].contains(gone) && told[0].contains(now), "{told:?}");
        }
    }
}

/// Three columns in a row.
fn columns(step: i32, from: i32) -> Vec<String> {
    (0..3)
        .map(|at| {
            let x = from + at * step;
            format!(
                "brush box {x},400,0..{},416,128 --texture test/grid64",
                x + 16
            )
        })
        .collect()
}

/// The hall with a row of columns, and that row spaced anew.
fn row() -> String {
    one_after_the_other(&hall(), &words(&columns(64, 100)), &[])
}

fn anew(step: i32, from: i32) -> Vec<String> {
    let mut lines = vec!["remove 'bounds:100,400,0..300,416,128' --all".to_string()];
    lines.extend(columns(step, from));
    lines
}

#[test]
fn a_row_spaced_anew_twice_refuses() {
    let (ours, theirs) = (anew(48, 110), anew(80, 90));
    let [ours, theirs] = [words(&ours), words(&theirs)];
    let (middle, mine) = (
        "brush[164,400,0..180,416,128]",
        "brush[158,400,0..174,416,128]",
    );
    let names = [middle, mine, "brush[170,400,0..186,416,128]"];
    refuses(&row(), &ours, &theirs, &names);
    refuses(
        &row(),
        &ours,
        &[&format!("remove '{middle}'")],
        &[middle, mine],
    );
}

/// Each edit on both sides, alone and where one adds another of the kind
/// elsewhere.
#[test]
fn one_edit_on_both_sides_is_one() {
    let gone = format!("remove '{LAMP}'");
    let wall = "brush box 900,0,0..916,128,128 --texture wall".to_string();
    let lamp = light("900,64,96", 30);
    for (edit, more) in [
        (vec![carve(32)], &wall),
        (vec![format!("push '{WALL}:+x' 16")], &wall),
        (vec![gone.clone(), light("80,64,96", 20)], &lamp),
        (vec![gone, SPOT.to_string()], &lamp),
        (
            anew(48, 110),
            &"brush box 900,400,0..932,416,128 --texture test/grid64".to_string(),
        ),
    ] {
        let edit = words(&edit);
        for theirs in [edit.clone(), [&edit[..], &[more]].concat()] {
            let trio = trio(&row(), &edit, &theirs);
            trio.holds(&one_after_the_other(&row(), &theirs, &[]));
            for trio in [&trio, &trio.swapped()] {
                assert!(trio.told().is_empty(), "{theirs:?}: {:?}", trio.told());
            }
        }
    }
}

#[test]
fn one_edit_on_both_sides_beside_a_twin_of_what_it_replaced_is_one() {
    let twin = "brush box 900,0,0..916,256,128 --texture wall";
    for edit in [carve(32), format!("push '{WALL}:+x' 16")] {
        let theirs = [edit.as_str(), twin];
        trio(&hall(), &[&edit], &theirs).holds(&one_after_the_other(&hall(), &theirs, &[]));
    }
}

/// A room paved by a group of slabs.
fn paved(step: i32) -> Vec<String> {
    (0..4)
        .map(|at| {
            let x = 1024 + at * step;
            format!(
                "brush box {x},0,0..{},64,8 --texture test/grid64 --into group:floor",
                x + step - 2
            )
        })
        .collect()
}

#[test]
fn a_floor_paved_twice_refuses_and_paved_alike_merges() {
    let made = |first: &[&str], step: i32| -> Vec<String> {
        let first = first.iter().map(|line| line.to_string());
        first.chain(paved(step)).collect()
    };
    let made_first = made(&["group --name floor"], 32);
    let base = one_after_the_other(&hall(), &words(&made_first), &[]);
    let slabs = ["brush[1024,0,0..1062,64,8]", "brush[1024,0,0..1046,64,8]"];
    for empty in [
        &["remove members:floor --all"][..],
        &["remove group:floor", "group --name floor"],
    ] {
        let (ours, theirs) = (made(empty, 40), made(empty, 24));
        let [ours, theirs] = [words(&ours), words(&theirs)];
        refuses(&base, &ours, &theirs, &slabs);
        trio(&base, &ours, &ours).holds(&one_after_the_other(&base, &ours, &[]));
    }
    // A bare room, paved by each.
    let (ours, theirs) = (
        made(&["group --name floor"], 40),
        made(&["group --name floor"], 24),
    );
    let [ours, theirs] = [words(&ours), words(&theirs)];
    refuses(&hall(), &ours, &theirs, &slabs);
}

#[test]
fn two_things_in_one_place_are_warned_of() {
    let brush = |low: i32| {
        format!(
            "brush box {low},700,0..{},764,64 --texture test/grid64",
            low + 64
        )
    };
    let found = trio(&hall(), &[&brush(0)], &[&brush(32)]).warned();
    assert_eq!(found.piles.len(), 1);
    let found = trio(&hall(), &[&light("0,900,0", 10)], &[&light("0,900,0", 20)]).warned();
    assert_eq!(found.piles.len(), 1);
    let found = trio(&hall(), &[&light("10,710,10", 10)], &[&brush(0)]).warned();
    assert_eq!(found.piles.len(), 1);
}
