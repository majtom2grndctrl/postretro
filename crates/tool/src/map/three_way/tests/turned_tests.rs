//! A group that no key says moved: which of the motions its parts allow it
//! was, where a side edited parts of it too, or where a turn leaves much of it
//! looking as it did.
//!
//! See: context/lib/testing_guide.md

use super::bench::{Trio, edited, id_of, ids, one_after_the_other, renumbered, trio, words};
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
// the table moving with them. The lines of its other faces say that it stands.
#[test]
fn lamps_slid_along_a_table_made_longer_move_by_themselves() {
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
    merges(&base, &ours, &[WORK]);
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

/// `text` with each box as a generator writes one: six lines from its two
/// corners, a unit along each axis.
fn restated(text: &str) -> String {
    let map = Document::parse(text.to_string()).expect("parses");
    let brushes = map.entities.iter().flat_map(|entity| &entity.brushes);
    let mut boxes = brushes.map(|brush| brush.reading().bounds);
    let mut out = String::new();
    let mut line_of = 0;
    for line in text.lines() {
        if !line.starts_with("( ") {
            line_of = 0;
            out += &format!("{line}\n");
            continue;
        }
        line_of += 1;
        if line_of > 1 {
            continue;
        }
        let held = boxes.next().expect("a box");
        let (_, wears) = line.rsplit_once(") ").expect("a face");
        let texture = wears.split_whitespace().next().expect("a texture");
        for (corner, turns) in [
            (held.min, [[1, 2], [2, 0], [0, 1]]),
            (held.max, [[1, 0], [0, 2], [2, 1]]),
        ] {
            let corner = corner.to_array();
            for turn in turns {
                let step = |axis: usize| {
                    let mut point = corner;
                    point[axis] += 1.0;
                    point
                };
                for point in [corner, step(turn[0]), step(turn[1])] {
                    out += &format!("( {} {} {} ) ", point[0], point[1], point[2]);
                }
                let along = if turn.contains(&0) { "1 0 0" } else { "0 1 0" };
                let down = if turn.contains(&2) {
                    "0 0 -1"
                } else {
                    "0 -1 0"
                };
                out += &format!("{texture} [ {along} 0 ] [ {down} 0 ] 0 1 1\n");
            }
        }
    }
    out
}

// Regression: lines that state a corner and a step along each edge read the
// same of a floor of squares turned as of one mirrored, and the turn was taken.
#[test]
fn a_floor_whose_lines_read_the_same_turned_and_mirrored_is_a_doubt() {
    let base = restated(&group(&words(&tiles(3, 3, [-1, -1]))));
    is_doubt(&base, &["mirror group:g y --about 0"], &[WORK]);
    is_doubt(&base, &["rotate group:g 270 --about 0,0,0"], &[WORK]);
    merges(&base, &["move group:g 512,0,0"], &[WORK]);
}

// A generator states the lines of a turned floor anew, which then read as of a
// shift. A lamp slid in a room that was shifted looks the same.
#[test]
fn a_turned_floor_written_anew_is_a_doubt() {
    let lamp = "add light --origin 1045,10,90 light=10 _falloff_range=256 --into @g";
    let tiles = tiles(3, 3, [-1, -1]);
    let base = restated(&group(&[&words(&tiles)[..], &[lamp]].concat()));
    let ours = edited(&Mod::new(), &base, &["rotate group:g 90 --about 0,0,0"]);
    let theirs = edited(&Mod::new(), &base, &[WORK]);
    let trio = Trio::texts(Mod::new(), &base, &restated(&bare(&ours)), &bare(&theirs));
    trio.refused();
    trio.swapped().refused();
}

// Regression: the lines of a floor that was edited told nothing, so a mirror
// that a shift fits too was read as the shift.
#[test]
fn a_floor_pushed_and_mirrored_is_told_by_the_lines_it_kept() {
    let lamp =
        |x: i32| format!("add light --origin {x},96,64 light=10 _falloff_range=256 --into @g");
    let lamps = [1088, 1216].map(lamp);
    let base = group(&[&[FLOOR], &words(&lamps)[..]].concat());
    let ours = [
        "push 'brush[1024,0,0..1280,192,16]:+z' 16",
        "mirror group:g x --about 1024",
    ];
    merges(&base, &ours, &[WORK]);
}

// Regression: a colour merged into a row in doubt, onto the lamp that now
// stood where the one it was given to had.
#[test]
fn a_key_of_one_of_several_lamps_in_doubt_is_a_doubt() {
    let lamp = |at: i32| {
        let x = 1040 + 32 * at;
        format!("add light --origin {x},16,64 light=10 _falloff_range=256 --into @g")
    };
    let spot = "add light_spot --origin 1060,24,80 light=10 _falloff_range=256 --into @g";
    let parts = [tiles(4, 1, [-1, -1]), (0..4).map(lamp).collect()].concat();
    let base = group(&[&words(&parts)[..], &[spot]].concat());
    // One lamp out of line, and nothing says whether the row moved.
    let ours = ["move light_spot@1060,24,80 0,8,0", "move group:g 32,0,0"];
    is_doubt(&base, &ours, &["set light@1040,16,64 light=3"]);
    // The one spotlight is no other, wherever it stands.
    merges(&base, &ours, &["set light_spot@1060,24,80 light=3"]);
}

/// One of two tiles edited, and both moved by one, is the file that is left
/// where one of them was taken out and another put in.
#[test]
fn two_tiles_moved_by_one_and_edited_are_a_doubt() {
    let base = group(&words(&tiles(2, 1, [-1, -1])));
    let ours = [
        "retexture 'brush[1056,0,0..1088,32,16]' test/plate32",
        "move group:g 32,0,0",
    ];
    is_doubt(&base, &ours, &[WORK]);
    let base = group(&words(&tiles(3, 1, [-1, -1])));
    let ours = ["push 'brush[1088,0,0..1120,32,16]:+x' 8", ours[1]];
    is_doubt(&base, &ours, &[WORK]);
}

/// A room with a group of `parts` in it.
fn nested(parts: &[String]) -> String {
    let inner: Vec<String> = parts
        .iter()
        .map(|part| part.replace("--into @g", "--into @inner"))
        .collect();
    let first = ["g = group --name g", "inner = group --name inner --into @g"];
    let recipe = [&first[..], &[FLOOR, WALLS[0]], &words(&inner)].concat();
    bare(&edited(&Mod::new(), &hall(), &recipe))
}

// Regression: three parts of a group that moved besides outvoted the two of
// the room around it.
#[test]
fn a_room_is_told_by_its_own_parts_and_not_by_a_group_in_it() {
    let base = nested(&[
        "brush box 1100,40,16..1120,60,40 --texture test/grid64 --into @g".to_string(),
        "brush box 1130,40,16..1180,50,32 --texture test/wide128x32 --into @g".to_string(),
        "brush box 1100,90,16..1108,130,64 --texture test/plate32 --into @g".to_string(),
    ]);
    let ours = ["move group:inner 32,0,0", "move group:g 512,128,0"];
    merges(&base, &ours, &[WORK]);
    merges(&base, &ours, &[&WORK.replace("group:g", "group:inner")]);
}

// Regression: a row in a room that moved stood where one like it came with
// the room, and the step it took besides was lost.
#[test]
fn a_row_that_moved_by_its_spacing_in_a_room_that_moved_takes_both() {
    let row = tiles(4, 1, [-1, -1]);
    let lamp = "add light --origin 1100,20,70 light=10 _falloff_range=256 --into @g";
    let ours = ["move group:inner 32,0,0", "move group:g 0,64,0"];
    let work = WORK.replace("group:g", "group:inner");
    merges(
        &nested(&[&row[..], &[lamp.to_string()]].concat()),
        &ours,
        &[&work],
    );
    is_doubt(&nested(&row), &ours, &[&work]);
}

// Regression: edits of each thing in a room, none of which moved it, were
// refused.
#[test]
fn a_room_edited_all_over_has_not_moved() {
    let base = group(&[FLOOR, LAMPS[0]]);
    let floor = "retexture 'brush[1024,0,0..1280,192,16]' test/plate32";
    for lamp in [
        "set light@1088,48,96 light=7",
        "move light@1088,48,96 0,0,16",
    ] {
        merges(&base, &[floor, lamp], &[WORK]);
    }
    let slid = [
        "move light@1088,48,96 16,0,0",
        "move light@1224,150,96 16,0,0",
        "push 'brush[1024,0,0..1280,192,16]:+x' 8",
    ];
    merges(&group(&[&[FLOOR], &LAMPS[..]].concat()), &slid, &[WORK]);
}

// Regression: lamps moved together to the wall across, where a mirror of the
// room would have them too, were refused.
#[test]
fn lamps_moved_to_the_wall_across_are_no_mirror() {
    let lamp =
        |y: i32| format!("add light --origin 1048,{y},96 light=10 _falloff_range=256 --into @g");
    let lamps = [48, 144].map(lamp);
    let parts = [&[FLOOR], &WALLS[..], &words(&lamps)].concat();
    let ours = [
        "move light@1048,48,96 208,0,0",
        "move light@1048,144,96 208,0,0",
    ];
    merges(&group(&parts), &ours, &[WORK]);
}

// Regression: a lamp on the axis of a mirror, and a brush that came to stand
// where another did, said that the room stands. No brush in it kept a line.
#[test]
fn a_room_of_which_no_brush_kept_a_line_does_not_stand() {
    let on_the_axis = "add light --origin 1100,64,90 light=10 _falloff_range=256 --into @g";
    let floor = "'brush[1024,0,0..1280,192,16]";
    let base = group(&[FLOOR, on_the_axis]);
    let ours = [
        &format!("retexture {floor}' test/plate32"),
        "mirror group:g y --about 64",
    ];
    is_doubt(&base, &ours, &[WORK]);
    let base = group(&[FLOOR, LAMPS[0], LAMPS[1]]);
    let ours = [
        &format!("push {floor}:-x' 16"),
        "remove light@1224,150,96",
        "move group:g 16,0,0",
    ];
    is_doubt(&base, &ours, &[WORK]);
    // The face that was pushed back is the one line that says it stands.
    let base = group(&[
        FLOOR,
        "add light --origin 1104,16,96 light=10 _falloff_range=256 --into @g",
        "add light --origin 1296,80,40 light=20 _falloff_range=256 --into @g",
    ]);
    let ours = [
        &format!("push {floor}:-x' 16"),
        "remove light@1104,16,96",
        "move group:g 16,0,0",
    ];
    is_doubt(&base, &ours, &[WORK]);
}

#[test]
fn a_floor_moved_under_lamps_that_stayed_leaves_the_room() {
    let base = group(&[FLOOR, LAMPS[0], LAMPS[1]]);
    let ours = ["move 'brush[1024,0,0..1280,192,16]' 64,0,0"];
    merges(&base, &ours, &[WORK]);
}

// Regression: one lamp that stood where one like it had stood outweighed all
// else of a room that had moved.
#[test]
fn a_room_that_moved_but_for_one_lamp_is_a_doubt() {
    let base = group(&[&[FLOOR], &WALLS[..], &LAMPS[..]].concat());
    let lamp = "light=10 _falloff_range=256 --into group:g";
    for after in [
        "move light@1736,150,96 -512,0,0".to_string(),
        format!("add light --origin 1088,48,96 {lamp}"),
    ] {
        is_doubt(&base, &["move group:g 512,0,0", &after], &[WORK]);
    }
}

// Regression: a handle slid to the other edge of its door, which then moved,
// read as a mirror of both, against each line of the door.
#[test]
fn a_part_slid_to_its_mirrored_place_makes_no_mirror() {
    let door = |with: &[&str]| {
        let parts = [
            "a = brush box 1024,0,0..1088,8,128 --texture test/grid64",
            "b = brush box 1076,8,56..1082,12,64 --texture test/plate32",
            "add kinematic_mover @a @b name=gate",
        ];
        bare(&edited(&Mod::new(), &hall(), &[&parts[..], with].concat()))
    };
    let base = door(&[]);
    let ours = [
        "move 'brush[1076,8,56..1082,12,64]' -46,0,0",
        "move name:gate 512,0,0",
    ];
    let sign = "brush box 1029,13,16..1045,20,32 --texture test/plate32 --into name:gate";
    is_doubt(&base, &ours, &[sign]);
    merges(&base, &ours[1..], &[sign]);
}

// Regression: a door that fills its old space was not looked at, and one with
// a face pushed after a turn named no turn.
#[test]
fn a_door_turned_about_its_middle_is_no_door_that_stands() {
    let parts = [
        "a = brush box 1024,0,0..1152,128,16 --texture test/grid64",
        "b = brush box 1024,0,16..1040,128,48 --texture test/plate32",
        "c = brush box 1136,112,16..1152,128,48 --texture test/plate32",
        "add kinematic_mover @a @b @c name=lift",
    ];
    let base = edited(&Mod::new(), &hall(), &parts);
    let sign = "brush box 1060,13,16..1076,45,32 --texture test/plate32 --into name:lift";
    merges(&base, &["rotate name:lift 90 --about 1088,64,0"], &[sign]);
    let pad = "add kinematic_mover @a name=lift";
    let slab = "a = brush box 1024,0,0..1152,64,16 --texture test/grid64";
    let base = edited(&Mod::new(), &hall(), &[slab, pad]);
    let ours = [
        "rotate name:lift 90 --about 1088,32,0",
        "push 'brush[1056,-32,0..1120,96,16]:+y' 8",
    ];
    is_doubt(&base, &ours, &[sign]);
}

// Regression: a room with a row in it, moved by the spacing of the row, was a
// doubt as soon as one thing in it was edited too.
#[test]
fn a_room_moved_by_the_spacing_of_its_row_and_edited_goes_along() {
    let lamp =
        |at: i32| format!("add light --origin {at},96,64 light=10 _falloff_range=256 --into @g");
    let lamps = [1064, 1128, 1192].map(lamp);
    let base = group(&[&[FLOOR], &WALLS[..], &words(&lamps)].concat());
    let floor = "retexture 'brush[1024,0,0..1280,192,16]' test/plate32";
    merges(&base, &[floor, "move group:g 64,0,0"], &[WORK]);
}

// Regression: a hall that holds but lamps and a room went where the room did,
// though its own lamp says otherwise.
#[test]
fn a_hall_of_lamps_does_not_go_with_the_room_in_it() {
    let lamp = "light=10 _falloff_range=256";
    let parts = [
        "h = group --name hall",
        &format!("add light --origin 1300,300,100 {lamp} --into @h"),
        "g = group --name room",
        "brush box 1024,0,0..1280,192,16 --texture test/grid64 --into @g",
        "brush box 1024,0,16..1040,192,128 --texture test/plate32 --into @g",
        &format!("add light --origin 1088,48,96 {lamp} --into @g"),
        "put @g --into @h",
    ];
    let base = edited(&Mod::new(), &hall(), &parts);
    let ours = ["move group:room 48,0,0", "move light@1300,300,100 0,0,-8"];
    let work = format!("add light --origin 1320,300,100 {lamp} --into group:hall");
    // The placement of the room says that it moved, and alone.
    let wanted = one_after_the_other(&base, &[&work], &ours);
    let [a, b] = [&ours[..], &[&work]].map(|steps| edited(&Mod::new(), &base, steps));
    Trio::texts(Mod::new(), &base, &a, &b).holds(&wanted);
    is_doubt(&bare(&base), &ours, &[&work]);
    merges(&bare(&base), &ours[..1], &[&work]);
}

// Regression: a door without a name was mirrored whole and read as removed.
#[test]
fn a_door_without_a_name_is_still_that_door() {
    let parts = [
        "a = brush box 1024,0,0..1088,8,128 --texture test/grid64",
        "b = brush box 1076,8,56..1082,12,64 --texture test/plate32",
        "add kinematic_mover @a @b",
    ];
    let base = edited(&Mod::new(), &hall(), &parts);
    let door = "kinematic_mover[1024,0,0..1088,12,128]";
    let ours = [&format!("mirror '{door}' x --about 1200")[..]];
    merges(&base, &ours, &[&format!("set '{door}' speed=7")]);
}

// Regression: a generator that counted anew, and moved and edited the one group
// of a name, was said to have removed it.
#[test]
fn the_one_group_of_a_name_is_that_group_under_any_id() {
    let base = group(&[&[FLOOR], &WALLS[..], &LAMPS[..]].concat());
    let floor = "retexture 'brush[1024,0,0..1280,192,16]' test/plate32";
    let ours = bare(&edited(
        &Mod::new(),
        &base,
        &[floor, "move group:g 512,0,0"],
    ));
    let theirs = bare(&edited(&Mod::new(), &base, &[WORK]));
    let anew = super::bench::renumbered(&ours, |id| if id == 0 { 0 } else { id + 7 });
    let wanted = one_after_the_other(&base, &[WORK], &[floor, "move group:g 512,0,0"]);
    Trio::texts(Mod::new(), &base, &anew, &theirs).holds(&bare(&wanted));
}

// Regression: a row moved by its spacing, one end of it gone, read as standing
// because the other end stands where the next one stood.
#[test]
fn a_row_moved_by_its_spacing_that_lost_one_is_a_doubt() {
    let lamp = "add light --origin 1248,176,96 light=10 _falloff_range=256 --into @g";
    let base = group(&[&words(&tiles(3, 1, [-1, -1]))[..], &[lamp]].concat());
    let ours = [
        "remove 'brush[1088,0,0..1120,32,16]'",
        "move group:g 32,0,0",
    ];
    is_doubt(&base, &ours, &[WORK]);
}

// Regression: a door taken out, and another of its size built in another room,
// read as the one door moved, and took what the other side had added to it.
#[test]
fn a_door_of_another_name_is_another_door() {
    let slab = "a = brush box 1024,0,0..1088,16,96 --texture test/grid64";
    let door = "add kinematic_mover @a name=west label=west_door speed=2";
    let base = edited(&Mod::new(), &hall(), &[slab, door]);
    let ours = [
        "remove name:west",
        "a = brush box 2024,0,0..2088,16,96 --texture test/grid64",
        "add kinematic_mover @a name=east label=east_door speed=3",
    ];
    let knob = "brush box 1030,-4,40..1040,0,50 --texture test/plate32 --into name:west";
    for work in [knob, "set name:west speed=7"] {
        is_doubt(&base, &ours, &[work]);
    }
}

// A door of two parts moved, and one was taken out. Which of the two stayed
// the door, the file does not tell.
#[test]
fn a_door_that_moved_and_lost_its_handle_is_a_doubt() {
    let parts = [
        "a = brush box 1024,0,0..1088,8,128 --texture test/grid64",
        "b = brush box 1076,8,56..1082,12,64 --texture test/plate32",
        "add kinematic_mover @a @b name=gate",
    ];
    let base = edited(&Mod::new(), &hall(), &parts);
    let ours = [
        "remove 'brush[1076,8,56..1082,12,64]'",
        "move name:gate 200,0,0",
    ];
    let sign = "brush box 1029,13,16..1045,20,32 --texture test/plate32 --into name:gate";
    for ours in [
        &ours[..],
        // Regression: the slab was reworked and the handle moved on it.
        &[
            "push 'brush[1024,0,0..1088,8,128]:+z' 32",
            "retexture 'brush[1024,0,0..1088,8,160]' test/wide128x32",
            "move 'brush[1076,8,56..1082,12,64]' 0,0,16",
        ],
    ] {
        trio(&base, ours, &[sign]).refused();
        trio(&base, &[sign], ours).refused();
    }
}

// Regression: a motion that the placements state was passed over for one that
// more of the parts told.
#[test]
fn a_stated_motion_holds_whatever_moved_in_the_room_besides() {
    let crates = [
        "brush box 1084,50,16..1116,82,48 --texture test/plate32 --into @g",
        "brush box 1184,50,16..1216,82,48 --texture test/plate32 --into @g",
    ];
    let floor = "brush box 1024,0,0..1280,192,16 --texture test/grid64 --into @g";
    let room = [&["g = group --name room", floor][..], &crates].concat();
    let base = edited(&Mod::new(), &hall(), &room);
    let moved = edited(&Mod::new(), &base, &["move group:room 0,1024,0"]);
    let nested = [
        "m = group --name mach",
        "brush box 1100,100,16..1108,108,40 --texture test/plate32 --into @m",
        "brush box 1112,100,16..1120,108,48 --texture test/plate32 --into @m",
        "brush box 1124,100,16..1132,108,56 --texture test/plate32 --into @m",
        "r = group --name room",
        "brush box 1024,0,0..1280,192,16 --texture test/grid64 --into @r",
        "put @m --into @r",
    ];
    let nested = edited(&Mod::new(), &hall(), &nested);
    let pad = [
        "g = group --name room",
        "brush box 1024,0,0..1088,64,16 --texture test/grid64 --into @g",
    ];
    let pad = edited(&Mod::new(), &hall(), &pad);
    let nudge = "move texture:test/plate32 --all 16,0,0";
    let shift = "move group:room 500,0,0";
    let reworked = [
        "push 'brush[1024,0,0..1088,64,16]:+z' 8",
        "retexture 'brush[1024,0,0..1088,64,24]' test/plate32",
    ];
    let turned = [&reworked[..], &["rotate group:room 90 --about 1056,32,0"]].concat();
    let gone = [&reworked[..], &[shift]].concat();
    for (base, ours, lamp) in [
        (&moved, &[shift, nudge][..], "1144,1120,100"),
        (&base, &[shift, nudge], "1144,96,100"),
        (&nested, &[shift, "move group:mach 0,20,0"], "1074,60,90"),
        (&pad, &turned, "1074,60,90"),
        (&pad, &gone, "1074,60,90"),
    ] {
        let lamp =
            format!("add light --origin {lamp} light=77 _falloff_range=300 --into group:room");
        let wanted = one_after_the_other(base, &[&lamp], ours);
        trio(base, ours, &[&lamp]).holds(&wanted);
        trio(base, &[&lamp], ours).holds(&wanted);
    }
}

// Regression: TrenchBroom gives the groups in a linked copy new ids, and with
// one of two gone, the one left was read as the other.
#[test]
fn one_of_two_like_groups_in_a_linked_room_is_told_by_its_place() {
    let recipe = [
        "a = group --name post",
        "brush box 1024,0,0..1040,16,64 --texture test/grid64 --into @a",
        "add light --origin 1048,8,40 light=33 _falloff_range=200 --into @a",
        "b = group --name post",
        "brush box 1424,0,0..1440,16,64 --texture test/grid64 --into @b",
        "add light --origin 1448,8,40 light=33 _falloff_range=200 --into @b",
        "r = group --name room",
        "brush box 1000,-50,-16..1500,100,0 --texture test/grid64 --into @r",
        "put @a @b --into @r",
        "clone @r --linked --by 0,1024,0",
    ];
    let base = edited(&Mod::new(), &hall(), &recipe);
    let gone = ["remove group:post 'bounds:1000,-50,0..1100,50,90'"];
    let posts: Vec<u64> = ids(&base)
        .into_iter()
        .filter_map(|(name, id)| (name == "post").then_some(id))
        .collect();
    let anew = |id: u64| if posts.contains(&id) { id + 500 } else { id };
    let ours = renumbered(&edited(&Mod::new(), &base, &gone), anew);
    let lamp = ["set light@1448,8,40 light=77"];
    let theirs = edited(&Mod::new(), &base, &lamp);
    let wanted = one_after_the_other(&base, &lamp, &gone);
    let merge = Trio::texts(Mod::new(), &base, &ours, &theirs);
    merge.holds(&wanted);
    merge.swapped().holds(&wanted);
}

// Regression: with every brush pushed and retextured too, no part was left to
// tell of the turn, and the door was held to have stood.
#[test]
fn a_door_turned_about_its_middle_and_reworked_is_a_doubt() {
    let parts = [
        "a = brush box 1024,0,0..1088,8,128 --texture test/grid64",
        "add kinematic_mover @a name=gate",
    ];
    let base = edited(&Mod::new(), &hall(), &parts);
    let knob = "brush box 1078,8,56..1084,12,64 --texture test/plate32 --into name:gate";
    let rework = [
        "push 'brush[1024,0,0..1088,8,128]:+z' 16",
        "retexture 'brush[1024,0,0..1088,8,144]' test/plate32",
    ];
    merges(&base, &rework, &[knob]);
    for turn in [
        "mirror name:gate x --about 1056",
        "rotate name:gate 180 --about 1056,4,0",
    ] {
        is_doubt(&base, &[&[turn], &rework[..]].concat(), &[knob]);
    }
}

// Regression: a group taken apart and grouped anew states no placement, and
// that read as a move to where the group was first made.
#[test]
fn a_group_that_lost_its_placement_moved_as_what_it_holds_did() {
    let recipe = [
        &["g = group --name g", FLOOR],
        &WALLS[..],
        &["move @g 0,1024,0"],
    ];
    let base = edited(&Mod::new(), &hall(), &recipe.concat());
    let add = |at: &str| {
        format!("add light --origin {at} light=5 _falloff_range=256 label=new --into group:g")
    };
    for (steps, lamp) in [
        (&[][..], "1048 1048 64"),
        (&["move group:g 64,0,0"], "1112 1048 64"),
        (&["move group:g 0,-1024,0"], "1048 24 64"),
    ] {
        let ours = bare(&edited(&Mod::new(), &base, steps));
        let theirs = edited(&Mod::new(), &base, &[&add("1048,1048,64")]);
        let trio = Trio::texts(Mod::new(), &base, &ours, &theirs);
        for trio in [trio.swapped(), trio] {
            let merged = trio.merged();
            assert!(merged.contains(lamp), "{lamp} in {merged}");
        }
    }
}

// Regression: a copy of one group passed for another that was taken out or
// apart, and the lamp put into that went to where neither stood.
#[test]
fn a_copy_is_not_the_group_that_its_side_took_out() {
    let recipe = [
        &["g = group --name g", FLOOR][..],
        &WALLS,
        &["clone @g --by 0,2000,0"],
    ];
    let both = bare(&edited(&Mod::new(), &hall(), &recipe.concat()));
    let one = group(&[&[FLOOR][..], &WALLS].concat());
    let [first, second] = [0, 1].map(|at| {
        let held = ids(&both);
        let mut groups = held.iter().filter(|(name, _)| name == "g");
        groups.nth(at).expect("two groups").1
    });
    let clone = format!("clone group#{first} --by 0,12000,0");
    let lamp = "label=new light=5 _falloff_range=256";
    let add = format!("add light --origin 1048,2024,64 {lamp} --into group#{second}");
    for gone in ["remove", "ungroup"] {
        let gone = format!("{gone} group#{second}");
        let trio = trio(&both, &[&add], &[&clone, &gone]);
        trio.refused();
        trio.swapped().refused();
    }
    let trio = trio(
        &one,
        &[WORK],
        &[
            "clone group:g --by 0,12000,0",
            &format!("ungroup group#{}", id_of(&one, "g")),
        ],
    );
    trio.refused();
    trio.swapped().refused();
}
