//! A group or a brush entity one side moved whole, and what the other did in
//! it.
//!
//! See: context/lib/testing_guide.md

use super::bench::{Trio, edited, id_of, one_after_the_other, same, trio};
use super::loose_tests::hall;
use crate::map::document::{Document, Face, SurfaceField};
use crate::map::edit::uv::offset_fields;
use crate::map::prefab::test_mod::Mod;
use crate::map::three_way::Who;

/// A room in a group, and a table in a group in it.
fn room() -> String {
    edited(
        &Mod::new(),
        &hall(),
        &[
            "g = group --name room",
            "brush box 1024,0,0..1280,256,16 --texture test/grid64 --into @g",
            "brush box 1024,0,16..1040,256,128 --texture test/wide128x32 --into @g",
            "add light --origin 1100,128,96 light=10 _falloff_range=256 --into @g",
            "t = group --name table --into @g",
            "brush box 1120,64,16..1152,96,40 --texture test/grid64 --into @t",
        ],
    )
}

const MOVES: [&[&str]; 4] = [
    &["move group:room 0,512,0"],
    &["rotate group:room 90 --about 1024,0,0"],
    &["mirror group:room x --about 1024"],
    // With work of its own in the room.
    &[
        "move group:room 0,512,0",
        "add light --origin 1200,700,64 light=9 _falloff_range=256 --into group:room",
        "brush box 1040,700,16..1056,716,64 --texture test/grid64 --into group:room",
    ],
];

const WORK: [&[&str]; 4] = [
    &["add light --origin 1060,40,64 light=5 _falloff_range=256 --into group:room"],
    &["brush box 1200,64,16..1216,80,64 --texture test/grid64 --into group:room"],
    &["set light@1100,128,96 light=77"],
    &["move group:table 32,0,0"],
];

#[test]
fn what_the_other_side_does_in_a_moved_group_goes_along() {
    let base = room();
    for ours in MOVES {
        for theirs in WORK {
            // The work first, where it stood, then the move.
            trio(&base, ours, theirs).holds(&one_after_the_other(&base, theirs, ours));
        }
    }
}

/// The same without the key that says where a group stands.
#[test]
fn a_move_no_key_records_is_read_off_the_members() {
    let strip = |text: &str| {
        let lines = text
            .lines()
            .filter(|line| !line.contains("_tb_transformation"));
        lines.collect::<Vec<_>>().join("\n") + "\n"
    };
    let base = strip(&room());
    let hall = Mod::new();
    for ours in MOVES {
        let moved = strip(&edited(&hall, &base, ours));
        for theirs in WORK {
            let wanted = strip(&one_after_the_other(&base, theirs, ours));
            let theirs = strip(&edited(&hall, &base, theirs));
            Trio::texts(Mod::new(), &base, &moved, &theirs).holds(&wanted);
        }
    }
}

#[test]
fn a_moved_door_takes_what_the_other_side_did_to_it() {
    let base = hall();
    for ours in [
        ["move name:door 0,64,0"],
        ["rotate name:door 90 --about 256,0,0"],
        ["mirror name:door x --about 500"],
    ] {
        for theirs in [
            ["set name:door speed=7"],
            ["retexture name:door test/grid64 --all"],
            ["brush box 320,0,0..336,16,96 --texture test/grid64 --into name:door"],
        ] {
            trio(&base, &ours, &theirs).holds(&one_after_the_other(&base, &theirs, &ours));
        }
    }
}

#[test]
fn a_move_that_reshapes_the_room_too_takes_the_work_along_or_refuses() {
    let base = room();
    let ours = [
        "move group:room 0,512,0",
        "push 'brush[1024,512,0..1280,768,16]:-z' 16",
    ];
    for theirs in WORK {
        trio(&base, &ours, theirs).holds(&one_after_the_other(&base, theirs, &ours));
    }
}

#[test]
fn one_move_on_both_sides_is_one() {
    let base = room();
    let ours = ["move group:room 0,512,0"];
    let theirs = [
        "move group:room 0,512,0",
        "add light --origin 1060,552,64 light=5 _falloff_range=256 --into group:room",
    ];
    trio(&base, &ours, &theirs).holds(&one_after_the_other(&base, &theirs, &[]));
}

#[test]
fn two_moves_of_one_door_refuse() {
    let ours = ["move name:door 0,64,0"];
    for theirs in [
        ["move name:door 0,0,32"],
        ["rotate name:door 90 --about 256,0,0"],
        ["mirror name:door x --about 500"],
    ] {
        let trio = trio(&hall(), &ours, &theirs);
        trio.parts_over(&["name:door"]);
        assert_eq!(trio.refused().len(), 1);
    }
}

#[test]
fn two_moves_of_one_group_refuse() {
    let trio = trio(&room(), MOVES[0], MOVES[1]);
    let name = format!("group#{}", id_of(&trio.base, "room"));
    for trio in [&trio, &trio.swapped()] {
        let (conflicts, report) = trio.conflicts();
        assert_eq!(conflicts.len(), 1);
        let why = &report.conflicts[0].why;
        assert!(why.iter().any(|why| why.contains(&name)), "{why:?}");
        same(&trio.preferring(Who::Ours), &trio.ours);
        same(&trio.preferring(Who::Theirs), &trio.theirs);
    }
}

#[test]
fn two_moves_of_one_group_list_both() {
    let trio = trio(&room(), MOVES[0], MOVES[1]);
    trio.refused_over(&[&format!("group#{}", id_of(&trio.base, "room"))]);
}

fn faces(document: &Document) -> impl Iterator<Item = &Face> {
    let brushes = document.entities.iter().flat_map(|entity| &entity.brushes);
    brushes.flat_map(|brush| &brush.faces)
}

/// The offsets a face states, each within its texture.
fn offsets(face: &Face) -> [f64; 2] {
    let size = match face.surface.texture.as_str() {
        "test/wide128x32" => [128.0, 32.0],
        _ => [64.0, 64.0],
    };
    let at = offset_fields(&face.surface);
    [0, 1].map(|axis| match face.surface.fields[at[axis]] {
        SurfaceField::Number(offset) => offset.rem_euclid(size[axis]),
        SurfaceField::Word(_) => panic!("{face:?}"),
    })
}

#[test]
fn a_brush_carried_without_its_textures_file_draws_as_with_it() {
    let work = [
        "b = brush box 1200,64,16..1216,80,64 --texture test/wide128x32 --into group:room",
        "face set @b offset=40,11",
    ];
    for moves in [&["move group:room 37,500,5"][..], MOVES[1], MOVES[2]] {
        let trio = trio(&room(), moves, &work);
        for trio in [&trio, &trio.swapped()] {
            let drawn = trio.merged();
            let file = trio.hall.path("textures/test/wide128x32.png");
            std::fs::remove_file(file).expect("a texture");
            let carried = trio.merged();
            let [drawn, carried] =
                [drawn, carried].map(|text| Document::parse(text).expect("a map"));
            let mut slid = 0;
            for (drawn, carried) in faces(&drawn).zip(faces(&carried)) {
                assert_eq!(drawn.points, carried.points);
                let [drawn, carried] = [drawn, carried].map(offsets);
                let apart = [0, 1].map(|axis| (drawn[axis] - carried[axis]).abs());
                assert!(
                    apart.iter().all(|apart| *apart < 1e-6),
                    "{carried:?} for {drawn:?}"
                );
                slid += usize::from(drawn.iter().all(|offset| *offset > 1.0));
            }
            assert!(slid > 0);
        }
    }
}
