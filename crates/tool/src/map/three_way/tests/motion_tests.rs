//! A group or a brush entity one side moved whole, and what the other did in
//! it.
//!
//! See: context/lib/testing_guide.md

use super::bench::{Trio, edited, id_of, one_after_the_other, same, trio, words};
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

fn strip(text: &str) -> String {
    let lines = text
        .lines()
        .filter(|line| !line.contains("_tb_transformation"));
    lines.collect::<Vec<_>>().join("\n") + "\n"
}

/// The same without the key that says where a group stands.
#[test]
fn a_move_no_key_records_is_read_off_the_members() {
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

/// A row of slabs, each where its neighbour comes to stand, with a post.
fn row(count: usize, with: &[&str]) -> String {
    let slabs = (0..count).map(|at| {
        let x = at * 64;
        let size = format!("{x},0,0..{},64,16", x + 64);
        format!("brush box {size} --texture test/grid64 --into @g")
    });
    let mut recipe = vec!["g = group --name row".to_string()];
    recipe.extend(slabs);
    recipe.extend(with.iter().map(|line| line.to_string()));
    edited(&Mod::new(), &hall(), &words(&recipe))
}

const LAMP: &str = "add light --origin 30,32,40 light=5 _falloff_range=256 --into group:row";

/// Moved by its own spacing, a part stands where another stood.
#[test]
fn a_group_moved_by_its_own_spacing_moves_whole() {
    let post = "brush box 16,16,16..32,32,64 --texture test/wide128x32 --into @g";
    let base = row(4, &[post]);
    let ours = ["move group:row 64,0,0"];
    let wanted = one_after_the_other(&base, &[LAMP], &ours);
    let [base, ours, theirs, wanted] = [
        base.clone(),
        edited(&Mod::new(), &base, &ours),
        edited(&Mod::new(), &base, &[LAMP]),
        wanted,
    ]
    .map(|text| strip(&text));
    Trio::texts(Mod::new(), &base, &ours, &theirs).holds(&wanted);
}

/// The same with nothing that tells it from a slab taken out at one end and
/// put in at the other.
#[test]
fn what_may_have_moved_by_its_own_spacing_is_a_doubt() {
    let base = strip(&row(4, &[]));
    let moved = strip(&edited(&Mod::new(), &base, &["move group:row 64,0,0"]));
    let theirs = edited(&Mod::new(), &base, &[LAMP]);
    Trio::texts(Mod::new(), &base, &moved, &theirs).refused();
    let door = edited(
        &Mod::new(),
        &hall(),
        &[
            "a = brush box 0,700,0..64,708,96 --texture test/grid64",
            "b = brush box 64,700,0..128,708,96 --texture test/grid64",
            "add kinematic_mover @a @b name=leaves --all",
        ],
    );
    let knob = "brush box 20,696,40..28,700,48 --texture test/wide128x32 --into name:leaves";
    trio(&door, &["move name:leaves 64,0,0"], &[knob]).refused();
    // A part more, or one less, is no move.
    for ours in [
        "brush box 256,0,0..320,64,16 --texture test/grid64 --into group:row",
        "remove 'brush[192,0,0..256,64,16]'",
    ] {
        trio(&base, &[ours], &[LAMP]).holds(&one_after_the_other(&base, &[ours], &[LAMP]));
    }
}

#[test]
fn a_group_of_many_parts_alike_moves_whole() {
    let base = strip(&row(70, &[]));
    let ours = ["move group:row 16,0,0"];
    let wanted = strip(&one_after_the_other(&base, &[LAMP], &ours));
    let moved = strip(&edited(&Mod::new(), &base, &ours));
    let theirs = edited(&Mod::new(), &base, &[LAMP]);
    Trio::texts(Mod::new(), &base, &moved, &theirs).holds(&wanted);
}

/// Nothing in the table is as it was, nor says it moved, and it still went
/// with its room.
#[test]
fn a_group_made_over_in_one_that_moved_goes_along() {
    let base = room();
    let ours = [
        "move group:room 0,16,0",
        "retexture members:table test/wide128x32 --all",
    ];
    let theirs = ["add light --origin 1136,80,64 light=3 _falloff_range=256 --into group:table"];
    let unplaced = |text: &str| {
        let (before, table) = text.split_once("\"_tb_name\" \"table\"").expect("a table");
        let (table, after) = table.split_once('}').expect("its end");
        format!("{before}\"_tb_name\" \"table\"{}}}{after}", strip(table))
    };
    let wanted = unplaced(&one_after_the_other(&base, &theirs, &ours));
    let ours = unplaced(&edited(&Mod::new(), &base, &ours));
    let theirs = edited(&Mod::new(), &base, &theirs);
    Trio::texts(Mod::new(), &base, &ours, &theirs).holds(&wanted);
}

/// An entity nobody declares turns with its group only as an editor turned
/// it, so its text is taken, not carried. What says nothing of where it
/// stands needs no carrying.
#[test]
fn a_turned_entity_of_no_known_class_is_taken_as_its_side_turned_it() {
    let base = edited(
        &Mod::new(),
        &room(),
        &["add mystery --origin 1060,40,64 angle=0 name=odd --into group:room --undeclared"],
    );
    let turn = ["remove name:odd", "rotate group:room 90 --about 1024,0,0"];
    let at = base.find("\"classname\" \"mystery\"").expect("it is there");
    let start = base[..at].rfind('{').expect("a brace");
    let end = at + base[at..].find('}').expect("a brace");
    let entity = base[start..=end]
        .replace("1060 40 64", "984 36 64")
        .replace("\"angle\" \"0\"", "\"angle\" \"90\"");
    let turned = format!("{}{entity}\n", edited(&Mod::new(), &base, &turn));
    let theirs = edited(&Mod::new(), &base, &["set name:odd mood=3 --undeclared"]);
    let angle = "\"angle\" \"90\"\n";
    let wanted = turned.replace(angle, &format!("{angle}\"mood\" \"3\"\n"));
    Trio::texts(Mod::new(), &base, &turned, &theirs).holds(&wanted);
}

/// A door of three leaves, the middle one of another texture.
fn leaves() -> String {
    edited(
        &Mod::new(),
        &hall(),
        &[
            "a = brush box 0,700,0..64,708,96 --texture test/grid64",
            "b = brush box 64,700,0..128,708,96 --texture test/wide128x32",
            "c = brush box 128,700,0..192,708,96 --texture test/grid64",
            "add kinematic_mover @a @b @c name=leaves --all",
        ],
    )
}

/// Steps to move them by, one of them their own spacing, and where the middle
/// one then stands.
const STEPS: [(&str, &str); 3] = [
    ("16,0,0", "80,700,0..144,708,96"),
    ("64,0,0", "128,700,0..192,708,96"),
    ("0,0,8", "64,700,8..128,708,104"),
];

// Regression: a move with an edit to one leaf read as no move, so a move both
// sides held was made twice.
#[test]
fn one_move_on_both_sides_is_one_though_a_side_edits_a_part_too() {
    for (step, middle) in STEPS {
        let base = leaves();
        let moved = format!("move name:leaves {step}");
        let dress = format!("retexture 'brush[{middle}]' test/plate32");
        let theirs = [moved.as_str(), &dress];
        trio(&base, &[&moved], &theirs).holds(&edited(&Mod::new(), &base, &theirs));
        // A door of one brush, which the edit makes over whole.
        let base = hall();
        let moved = format!("move name:door {step}");
        let theirs = [moved.as_str(), "retexture name:door test/plate32 --all"];
        trio(&base, &[&moved], &theirs).holds(&edited(&Mod::new(), &base, &theirs));
    }
    let base = strip(&room());
    let moved = "move members:room 16,0,0 --all";
    let theirs = [moved, "set light@1116,128,96 light=3"];
    let theirs = strip(&edited(&Mod::new(), &base, &theirs));
    let ours = strip(&edited(&Mod::new(), &base, &[moved]));
    Trio::texts(Mod::new(), &base, &ours, &theirs).holds(&theirs);
}

// Regression: moved and edited on one side, it left the other side's part
// where the door had stood.
#[test]
fn what_one_side_adds_to_a_door_goes_along_though_the_move_came_with_an_edit() {
    let base = leaves();
    let knob = "brush box 20,696,40..28,700,48 --texture test/wide128x32 --into name:leaves";
    for (step, middle) in STEPS {
        let moved = format!("move name:leaves {step}");
        let dress = format!("retexture 'brush[{middle}]' test/plate32");
        let wanted = one_after_the_other(&base, &[knob], &[&moved, &dress]);
        trio(&base, &[&moved, &dress], &[knob]).holds(&wanted);
    }
}

/// Both ends of it went one way, by unlike steps: it was moved and pushed.
#[test]
fn a_door_moved_and_resized_is_a_doubt_where_the_other_side_moved_it() {
    let ours = ["move name:door 16,0,0"];
    let theirs = [
        "move name:door 16,0,0",
        "push 'brush[272,0,0..336,16,96]:+x' 8",
    ];
    trio(&hall(), &ours, &theirs).refused();
    trio(&hall(), &ours, &theirs).swapped().refused();
}

// Regression: a push of one face took a door's one centre elsewhere, which
// read as a move.
#[test]
fn a_door_pushed_on_one_side_takes_the_others_keys() {
    let base = hall();
    for push in [
        "push 'brush[256,0,0..320,16,96]:+x' 16",
        "push 'brush[256,0,0..320,16,96]:-x' -8",
    ] {
        let (ours, theirs) = ([push], ["set name:door speed=200"]);
        trio(&base, &ours, &theirs).holds(&one_after_the_other(&base, &ours, &theirs));
    }
    let base = strip(&row(1, &[]));
    let ours = ["push members:row normal:+x 16"];
    trio(&base, &ours, &[LAMP]).holds(&one_after_the_other(&base, &ours, &[LAMP]));
}

// Regression: a lamp moved by a slab's width, over a floor made longer, read
// as the whole floor moving.
#[test]
fn a_floor_made_longer_whose_lamp_moved_has_not_moved() {
    let lamp = "add light --origin 128,32,64 light=10 _falloff_range=256 --into @g";
    let base = strip(&row(4, &[lamp]));
    let ours = [
        "x = brush box 256,0,0..320,64,16 --texture test/grid64 --into group:row",
        "clone @x --by 64,0,0",
        "move light@128,32,64 64,0,0",
    ];
    trio(&base, &ours, &[LAMP]).refused();
    // An edit that says nothing of a move lets the work in.
    for ours in [
        "move light@128,32,64 64,0,0",
        "remove 'brush[0,0,0..64,64,16]'",
        "retexture 'brush[192,0,0..256,64,16]' test/wide128x32",
        "push 'brush[192,0,0..256,64,16]:+x' 64",
    ] {
        trio(&base, &[ours], &[LAMP]).holds(&one_after_the_other(&base, &[ours], &[LAMP]));
    }
}
