//! A group that no key says moved: which of the motions its parts allow it
//! was, where a side edited parts of it too, or where a turn leaves much of it
//! looking as it did.
//!
//! See: context/lib/testing_guide.md

use super::bench::{Trio, edited, one_after_the_other, words};
use super::loose_tests::hall;
use crate::map::document::{Document, Entity};
use crate::map::prefab::test_mod::Mod;

const FLOOR: &str = "brush box 1024,0,0..1280,192,16 --texture test/grid64 --into @g";
const WALLS: [&str; 2] = [
    "brush box 1024,0,16..1040,192,128 --texture test/wide128x32 --into @g",
    "brush box 1264,0,16..1280,192,128 --texture test/wide128x32 --into @g",
];
const LAMPS: [&str; 2] = [
    "add light --origin 1088,48,96 light=10 _falloff_range=256 --into @g",
    "add light --origin 1224,150,96 light=10 _falloff_range=256 --into @g",
];
/// What the other side adds.
const WORK: &str = "add light --origin 1048,24,64 light=5 _falloff_range=256 --into group:g";

/// No group of `text` says where it stands, as a generator writes them.
fn bare(text: &str) -> String {
    let lines = text.lines();
    let lines = lines.filter(|line| !line.contains("_tb_transformation"));
    lines.collect::<Vec<_>>().join("\n") + "\n"
}

fn group(parts: &[&str]) -> String {
    let recipe = [&["g = group --name g"], parts].concat();
    bare(&edited(&Mod::new(), &hall(), &recipe))
}

fn bare_trio(base: &str, ours: &[&str], theirs: &[&str]) -> Trio {
    let [ours, theirs] = [ours, theirs].map(|steps| bare(&edited(&Mod::new(), base, steps)));
    Trio::texts(Mod::new(), base, &ours, &theirs)
}

/// The merge holds what `ours`, run after `work`, leaves, both ways round.
fn merges(base: &str, ours: &[&str], work: &[&str]) {
    let wanted = bare(&one_after_the_other(base, work, ours));
    bare_trio(base, ours, work).holds(&wanted);
}

fn is_doubt(base: &str, ours: &[&str], work: &[&str]) {
    let trio = bare_trio(base, ours, work);
    trio.refused();
    trio.swapped().refused();
}

// Regression: lamps name no turn, and a floor turned about its middle stands
// where it stood, so the work stayed behind.
#[test]
fn a_room_turned_about_its_own_middle_takes_the_work_along() {
    let base = group(&[&[FLOOR], &WALLS[..], &LAMPS[..]].concat());
    for turn in [
        "rotate group:g 180",
        "rotate group:g 90",
        "mirror group:g x",
        "mirror group:g y",
    ] {
        merges(&base, &[turn], &[WORK]);
        merges(&base, &["set light@1088,48,96 light=3", turn], &[WORK]);
    }
}

/// One lamp dragged to where a turn of the room would put it is a lamp
/// dragged: the lines of the floor say that it was not turned.
#[test]
fn a_lamp_dragged_across_a_room_is_no_turn() {
    let base = group(&[&[FLOOR], &WALLS[..], &LAMPS[..1]].concat());
    merges(&base, &["move light@1088,48,96 128,0,0"], &[WORK]);
    merges(&base, &["move light@1088,48,96 128,96,0"], &[WORK]);
}

// Regression: a lamp over the middle of a pad fits a shift as well as a turn,
// and was asked alone.
#[test]
fn a_turned_pad_with_a_lamp_over_its_middle_is_told_by_its_lines() {
    let base = group(&[
        "brush box 1024,0,0..1088,64,16 --texture test/grid64 --into @g",
        "add light --origin 1056,32,64 light=10 _falloff_range=256 --into @g",
    ]);
    let moved = ["rotate group:g 90", "move group:g 128,0,0"];
    merges(&base, &moved, &[WORK]);
    merges(&base, &["mirror group:g x --about 1024"], &[WORK]);
}

/// Tiles 32 wide, `odd` of them in another texture.
fn tiles(across: i32, along: i32, odd: [i32; 2]) -> Vec<String> {
    let mut tiles = Vec::new();
    for x in 0..across {
        for y in 0..along {
            let texture = match [x, y] == odd {
                true => "test/wide128x32",
                false => "test/grid64",
            };
            let low = [1024 + 32 * x, 32 * y];
            tiles.push(format!(
                "brush box {},{},0..{},{},16 --texture {texture} --into @g",
                low[0],
                low[1],
                low[0] + 32,
                low[1] + 32,
            ));
        }
    }
    tiles
}

// Regression: a shift that few tiles spoke against went before the turn that
// none did.
#[test]
fn a_floor_mirrored_and_edited_is_no_floor_shifted() {
    let base = group(&words(&tiles(4, 3, [2, 2])));
    let ours = [
        "retexture 'brush[1024,64,0..1056,96,16]' test/plate32",
        "mirror group:g x --about 1152",
    ];
    merges(&base, &ours, &[WORK]);
    let ours = [ours[0], "rotate group:g 90 --about 1152,96,0"];
    merges(&base, &ours, &[WORK]);
}

// Regression: a floor moved by one tile, its corner gone, read as standing.
#[test]
fn a_floor_moved_by_a_tile_that_lost_one_is_a_doubt() {
    let base = group(&words(&tiles(12, 4, [-1, -1])));
    let ours = [
        "remove 'brush[1024,0,0..1056,32,16]'",
        "move group:g 32,0,0",
    ];
    is_doubt(&base, &ours, &[WORK]);
}

// Regression: lamps slid by the step one end of a table was pushed by read as
// the table moving with them.
#[test]
fn lamps_slid_along_a_table_made_longer_are_a_doubt() {
    let lamp =
        |x: i32| format!("add light --origin {x},32,64 light=10 _falloff_range=256 --into @g");
    let table = "brush box 1088,0,0..1280,64,32 --texture test/grid64 --into @g";
    let lamps = [1056, 1184, 1312].map(lamp);
    let base = group(&[&[table], &words(&lamps)[..]].concat());
    let slid = [
        "move light@1056,32,64 16,0,0",
        "move light@1184,32,64 16,0,0",
        "move light@1312,32,64 16,0,0",
    ];
    let push = "push 'brush[1088,0,0..1280,64,32]:+x' 16";
    let ours = [&slid[..], &[push]].concat();
    is_doubt(&base, &ours, &[WORK]);
    // How bright a lamp is hangs on no place.
    merges(&base, &ours, &["set light@1056,32,64 light=3"]);
    // The lamps alone say nothing of the table, which stands.
    merges(&base, &slid, &[WORK]);
}

/// Three crates 100 apart, each with a lamp in it.
fn crates(lights: [u32; 3]) -> String {
    let mut recipe = Vec::new();
    for (at, light) in lights.iter().enumerate() {
        let x = 1000 + 100 * at;
        recipe.extend([
            format!("g{at} = group --name crate"),
            format!(
                "brush box {x},0,0..{},32,32 --texture test/grid64 --into @g{at}",
                x + 32
            ),
            format!(
                "add light --origin {},16,64 light={light} _falloff_range=256 --into @g{at}",
                x + 16
            ),
        ]);
    }
    edited(&Mod::new(), &hall(), &words(&recipe))
}

/// The light of the group that holds the lamp `work` adds.
fn beside_the_work(text: &str) -> Option<String> {
    let map = Document::parse(text.to_string()).expect("parses");
    let light = |entity: &&Entity, value: &str| entity.property("light") == Some(value);
    let work = map.entities.iter().find(|entity| light(entity, "5"))?;
    let group = work.property("_tb_group")?;
    let mut lights = map.entities.iter().filter(|entity| {
        entity.property("_tb_group") == Some(group) && entity.property("light") != Some("5")
    });
    lights.next()?.property("light").map(str::to_string)
}

// Regression: a row of crates moved by its spacing puts each where the next
// one stood, and there it paired, whatever its id said.
#[test]
fn a_row_of_groups_moved_by_its_spacing_keeps_each_its_own() {
    let work = "add light --origin 1104,4,80 light=5 _falloff_range=256 --into \
                'group[1100,0,0..1132,32,64]'";
    let moved = "move group:crate 100,0,0 --all";
    let base = crates([100, 200, 300]);
    for strip in [bare, str::to_string] {
        let base = strip(&base);
        let wanted = strip(&one_after_the_other(&base, &[work], &[moved]));
        let [ours, theirs] = [moved, work].map(|step| strip(&edited(&Mod::new(), &base, &[step])));
        let trio = Trio::texts(Mod::new(), &base, &ours, &theirs);
        trio.holds(&wanted);
        assert_eq!(beside_the_work(&trio.merged()).as_deref(), Some("200"));
    }
}
