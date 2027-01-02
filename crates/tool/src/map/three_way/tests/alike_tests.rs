//! What both sides did alike, and what only looks like the thing one of them
//! took out.
//!
//! See: context/lib/testing_guide.md

use super::bench::{Trio, edited, held, id_of, ids, one_after_the_other, trio};
use super::instance_tests::made_a_prefab;
use super::loose_tests::hall;
use crate::map::prefab::test_mod::Mod;
use crate::map::three_way::{Fault, Who};

const ROOM: [&str; 5] = [
    "r = group --name room",
    "brush box 1024,0,0..1280,192,16 --texture test/grid64 --into @r",
    "brush box 1024,0,16..1040,192,128 --texture test/wide128x32 --into @r",
    "brush box 1100,50,16..1132,82,48 --texture test/plate32 --into @r",
    "add light --origin 1144,100,100 light=9 _falloff_range=300 --into @r",
];
const FLOOR: &str = "brush[1024,0,0..1280,192,16]";

fn room() -> String {
    edited(&Mod::new(), &hall(), &ROOM)
}

// Regression: after a squash both sides hold an edit, and what a branch then
// did besides, a prefab or a move, hid that it was one.
#[test]
fn an_edit_both_sides_have_is_one_though_one_side_went_on() {
    let base = room();
    for edit in [
        "brush box 1200,100,16..1216,116,40 --texture test/plate32 --into group:room".to_string(),
        format!("retexture '{FLOOR}' test/plate32"),
        format!("push '{FLOOR}:+z' 16"),
        "move 'brush[1100,50,16..1132,82,48]' 0,20,0".to_string(),
    ] {
        let edit = [edit.as_str()];
        let ours = edited(&Mod::new(), &base, &edit);
        for step in [
            "move group:room 0,1000,0",
            "move group:room 0,0,64",
            "rotate group:room 90 --about 0,0,0",
        ] {
            let theirs = edited(&Mod::new(), &ours, &[step]);
            Trio::texts(Mod::new(), &base, &ours, &theirs).holds(&theirs);
        }
        let mod_ = Mod::new();
        let theirs = made_a_prefab(&mod_, &ours, &[], "room", "1024,0,0");
        let trio = Trio::texts(mod_, &base, &ours, &theirs);
        for trio in [trio.swapped(), trio] {
            assert_eq!(held(&trio.merged()), held(&theirs), "{edit:?}");
        }
    }
}

// Regression: each read the post it took out as the one it placed.
#[test]
fn an_instance_under_a_new_id_is_not_the_one_that_is_gone() {
    let mod_ = Mod::new();
    let post = [
        "p = group --name post",
        "brush box 790,990,16..806,1006,80 --texture test/plate32 --into @p",
        "add light --origin 814,998,56 light=5 _falloff_range=300 --into @p",
    ];
    let base = made_a_prefab(&mod_, &hall(), &post, "post", "800,1000,0");
    let mut ids = ids(&base).into_iter();
    let old = ids.find(|(name, _)| name.starts_with("prefab:post"));
    let old = format!("remove group#{}", old.expect("an instance").1);
    mod_.write("maps/side.map", &base);
    let output = mod_.run("place", &["maps/side.map", "post", "--at", "2000,0,0"]);
    assert_eq!(output.code, 0, "{}", output.stderr);
    let placed = mod_.read("maps/side.map");
    let [without, both] = [&base, &placed].map(|text| edited(&mod_, text, &[&old]));
    // Both placed one, and one side then took out the old.
    Trio::texts(Mod::new(), &base, &placed, &both).holds(&both);
    // Both took out the old, and one placed another.
    Trio::texts(Mod::new(), &base, &without, &both).holds(&both);
}

// Regression: a lamp like the one it took out, in a room it built, took what
// the other side did to the old one.
#[test]
fn a_lamp_taken_out_is_not_one_like_it_in_a_new_room() {
    let built = [
        "remove light@1144,100,100",
        "n = group --name new",
        "brush box 6024,0,0..6280,192,16 --texture test/grid64 --into @n",
        "add light --origin 6144,100,100 light=9 _falloff_range=300 --into @n",
    ];
    let set = ["set light@1144,100,100 light=77"];
    let trio = trio(&room(), &built, &set);
    let conflicts = trio.refused_over(&["light@1144,100,100"]);
    let [conflict] = &conflicts[..] else {
        panic!("{conflicts:#?}");
    };
    let faults: Vec<&Fault> = conflict.faults.iter().map(|(_, fault)| fault).collect();
    assert_eq!(faults, [&Fault::Elsewhere(Who::Ours)]);
    trio.swapped().refused();
    // Put in a group where it stands, or moved in its own, it is the same.
    for step in [
        "group light@1144,100,100 --name lit",
        "move light@1144,100,100 0,40,0",
    ] {
        let wanted = one_after_the_other(&room(), &set, &[step]);
        super::bench::trio(&room(), &[step], &set).holds(&wanted);
    }
}

// Regression: a door that stood elsewhere read as moved there, and so as near.
#[test]
fn a_door_taken_out_is_not_one_like_it_in_a_new_room() {
    let door = |at: i32, into: &str| {
        let (x, to) = (at + 200, at + 216);
        [
            format!("d = brush box {x},100,16..{to},164,112 --texture test/plate64"),
            format!("add kinematic_mover @d speed=90 --into {into}"),
        ]
    };
    let base = edited(
        &Mod::new(),
        &room(),
        &door(1000, "group:room").each_ref().map(String::as_str),
    );
    let new = door(5900, "@n");
    let taken = [
        "remove kinematic_mover[1200,100,16..1216,164,112]",
        "remove group:room",
    ];
    for gone in taken {
        let built = [
            gone,
            "n = group --name new",
            "brush box 6024,0,0..6280,192,16 --texture test/grid64 --into @n",
            &new[0],
            &new[1],
        ];
        let set = ["set kinematic_mover[1200,100,16..1216,164,112] speed=50"];
        let trio = trio(&base, &built, &set);
        trio.refused();
        trio.swapped().refused();
    }
}

// Regression: with the old room gone, any two things in both rooms made the
// new one's lamp the old one's.
#[test]
fn a_lamp_of_a_room_taken_out_is_not_one_like_it_in_another() {
    let built = [
        "remove group:room",
        "n = group --name new",
        "brush box 6024,0,0..6280,192,16 --texture test/grid64 --into @n",
        "brush box 6200,20,16..6232,52,48 --texture test/plate64 --into @n",
        "add light --origin 6044,150,100 light=9 _falloff_range=300 --into @n",
    ];
    let trio = trio(&room(), &built, &["set light@1144,100,100 light=77"]);
    trio.refused();
    trio.swapped().refused();
}

// Regression: any other thing at the same distance told a door, here the floor.
#[test]
fn a_room_that_shares_a_floor_is_another_room() {
    let lamp = "remove light@1144,100,100";
    let door = |x: i32| {
        [
            format!(
                "d = brush box {x},64,16..{},128,112 --texture test/plate64",
                x + 8
            ),
            "add kinematic_mover @d speed=90".to_string(),
        ]
    };
    let [slab, mover] = door(1272);
    let mover = format!("{mover} --into group:room");
    let base = edited(&Mod::new(), &room(), &[lamp, &slab, &mover]);
    for x in [6000, 6248] {
        let [slab, mover] = door(x);
        let mover = format!("{mover} --into @n");
        let built = [
            "remove group:room",
            "n = group --name new",
            "brush box 6000,0,0..6256,192,16 --texture test/grid64 --into @n",
            "brush box 6120,176,16..6250,192,128 --texture test/wide128x32 --into @n",
            "brush box 6020,20,16..6084,84,80 --texture test/plate32 --into @n",
            &slab,
            &mover,
        ];
        let set = ["set kinematic_mover[1272,64,16..1280,128,112] speed=50"];
        let trio = trio(&base, &built, &set);
        trio.refused();
        trio.swapped().refused();
    }
}

// Regression: of several lamps alike, the nearest or the first was taken for
// the one that the other side changed.
#[test]
fn a_room_moved_out_of_its_group_tells_its_lamps_apart() {
    let second = "add light --origin 1224,60,100 light=9 _falloff_range=300 --into group:room";
    let base = edited(&Mod::new(), &room(), &[second]);
    let turns = [
        "rotate group:room 180 --about 1152,96,0",
        "rotate group:room 180 --about 1700,300,0",
        "rotate group:room 90 --about 1152,96,0",
        "mirror group:room x --about 1152",
        "move group:room 80,-40,0",
    ];
    let set = ["set light@1144,100,100 light=77"];
    for turn in turns {
        let steps = [turn, "ungroup group:room"];
        let wanted = one_after_the_other(&base, &set, &steps);
        trio(&base, &steps, &set).holds(&wanted);
        trio(&base, &set, &steps).holds(&wanted);
    }
    // Loose, and grouped.
    let loose = edited(&Mod::new(), &base, &["ungroup group:room"]);
    let wall = "brush[1024,0,16..1040,192,128]";
    let group =
        format!("n = group '{FLOOR}' '{wall}' light@1144,100,100 light@1224,60,100 --name new");
    for turn in ["rotate @n 180 --about 1152,96,0", "move @n 80,-40,0"] {
        let steps = [group.as_str(), turn];
        let wanted = one_after_the_other(&loose, &set, &steps);
        trio(&loose, &steps, &set).holds(&wanted);
        trio(&loose, &set, &steps).holds(&wanted);
    }
}

// Regression: a lamp that both sides hold passed on one for the like lamp it
// took out elsewhere, so a merge run again wrote it twice.
#[test]
fn what_both_added_stands_once_though_one_took_out_its_like() {
    let other = [
        "o = group --name other",
        "brush box 3000,0,0..3256,192,16 --texture test/grid64 --into @o",
        "brush box 3100,50,16..3132,82,48 --texture test/plate32 --into @o",
        "add light --origin 3144,100,100 light=9 _falloff_range=300 --into @o",
    ];
    let base = edited(&Mod::new(), &room(), &other);
    let cases = [
        (
            "add light --origin 1200,60,90 light=9 _falloff_range=300 --into group:room",
            "remove light@3144,100,100",
        ),
        (
            "brush box 1200,50,16..1232,82,48 --texture test/plate32 --into group:room",
            "remove 'brush[3100,50,16..3132,82,48]'",
        ),
    ];
    for (add, remove) in cases {
        let wanted = edited(&Mod::new(), &base, &[add, remove]);
        trio(&base, &[add, remove], &[add]).holds(&wanted);
        trio(&base, &[add], &[add, remove]).holds(&wanted);
        let moved = "move group:room 0,640,0";
        let wanted = edited(&Mod::new(), &base, &[add, remove, moved]);
        trio(&base, &[add, remove, moved], &[add]).holds(&wanted);
    }
}

/// Rooms alike but for their names and where they stand, each `y` with a floor,
/// a wall, a lamp and a door.
fn rooms_alike(rooms: &[(&str, i32)]) -> String {
    let mut steps = Vec::new();
    for (name, y) in rooms {
        let [low, high] = [y + 64, y + 128];
        steps.extend([
            format!("{name} = group --name {name}"),
            format!(
                "brush box 1024,{y},0..1280,{},16 --texture test/grid64 --into @{name}",
                y + 192
            ),
            format!(
                "brush box 1024,{y},16..1040,{},128 --texture test/wide128x32 --into @{name}",
                y + 192
            ),
            format!(
                "add light --origin 1144,{},100 light=9 _falloff_range=300 --into @{name}",
                y + 100
            ),
            format!("d{name} = brush box 1200,{low},16..1216,{high},112 --texture test/plate64"),
            format!("add kinematic_mover @d{name} speed=90 --into @{name}"),
        ]);
    }
    let steps: Vec<&str> = steps.iter().map(String::as_str).collect();
    edited(&Mod::new(), &hall(), &steps)
}

/// An edit of the lamp, and one of the door, of the room at `y`.
fn edits_at(y: i32) -> [String; 2] {
    let door = format!("kinematic_mover[1200,{},16..1216,{},112]", y + 64, y + 128);
    [
        format!("set light@1144,{},100 light=77", y + 100),
        format!("set '{door}' speed=50"),
    ]
}

/// What `into` takes of the room at `y`.
fn put_all(y: i32, into: &str) -> String {
    let [low, high, top] = [y + 64, y + 128, y + 192];
    format!(
        "put 'brush[1024,{y},0..1280,{top},16]' 'brush[1024,{y},16..1040,{top},128]' \
         light@1144,{},100 'kinematic_mover[1200,{low},16..1216,{high},112]' --into {into}",
        y + 100
    )
}

// Regression: of two rooms alike, the copy of one passed for what the other
// held, though that stood where it had.
#[test]
fn what_stands_as_it_stood_is_not_in_a_room_like_its_own() {
    let base = rooms_alike(&[("one", 0), ("two", 1000)]);
    let layer = put_all(0, "layer:attic");
    let cases: [&[&str]; 5] = [
        &["ungroup group:one", "clone group:two --by 0,3000,0"],
        &["clone group:two --by 0,640,0", "ungroup group:one"],
        &[
            "layer --name attic",
            &layer,
            "clone group:two --by 0,3000,0",
        ],
        &["layer --name attic", &layer, "ungroup group:two"],
        &["ungroup group:one", "ungroup group:two"],
    ];
    for steps in cases {
        for set in edits_at(0).iter().chain(&edits_at(1000)) {
            let set = [set.as_str()];
            let wanted = one_after_the_other(&base, steps, &set);
            trio(&base, steps, &set).holds(&wanted);
            trio(&base, &set, steps).holds(&wanted);
        }
    }
}

// Regression: the edit of a room cloned, and then grouped anew where it stood,
// went to the clone, which has its name.
#[test]
fn a_room_grouped_anew_where_it_stands_is_not_its_copy() {
    let base = rooms_alike(&[("one", 0), ("two", 1000)]);
    let old = format!("ungroup group#{}", id_of(&base, "one"));
    let clone = "clone group:one --by 0,3000,0";
    let anew = put_all(0, "@n")
        .replace("put ", "n = group ")
        .replace(" --into @n", " --name anew");
    let into = put_all(0, "group:two");
    let cases: [&[&str]; 3] = [&[clone, &old], &[clone, &old, &anew], &[clone, &into]];
    for steps in cases {
        for set in &edits_at(0) {
            let wanted = one_after_the_other(&base, steps, &[set]);
            trio(&base, steps, &[set]).holds(&wanted);
            trio(&base, &[set], steps).holds(&wanted);
        }
    }
}

// Two rooms alike left their groups. Where both went their own way, or one
// went and the other was cloned about there, either may be either.
#[test]
fn rooms_alike_that_went_apart_are_a_doubt() {
    let base = rooms_alike(&[("one", 0), ("two", 1000)]);
    let apart = [
        "move group:one 0,900,0",
        "ungroup group:one",
        "move group:two 5000,0,0",
        "ungroup group:two",
    ];
    let cloned = [
        "group group:one --name wing",
        "move group:wing 5000,0,0",
        "ungroup group:one",
        "clone group:two --by 0,-900,0",
    ];
    for steps in [apart, cloned] {
        for set in &edits_at(0) {
            let trio = trio(&base, &steps, &[set]);
            trio.refused();
            trio.swapped().refused();
        }
    }
    // One that turned where it stands is told, and so are two that went
    // together.
    let turned = [
        "mirror group:one y --about 96",
        "ungroup group:one",
        "move group:two 5000,0,0",
        "ungroup group:two",
    ];
    let together = [
        "move group:one 0,1000,0",
        "ungroup group:one",
        "move group:two 0,1000,0",
        "ungroup group:two",
    ];
    for steps in [turned, together] {
        for set in edits_at(0).iter().chain(&edits_at(1000)) {
            // Where one stands on the other, the edit goes first.
            let wanted = edited(&Mod::new(), &edited(&Mod::new(), &base, &[set]), &steps);
            trio(&base, &steps, &[set]).holds(&wanted);
            trio(&base, &[set], &steps).holds(&wanted);
        }
    }
}

// Regression: rooms unlike each other, out of one layer or group and each moved
// its own way, read as places where one room may be.
#[test]
fn rooms_out_of_one_container_go_each_its_way() {
    const ROOMS: i32 = 10;
    for into in ["", " --into @suite"] {
        let mut steps = vec!["suite = group --name suite".to_string()];
        steps.push(format!(
            "brush box 0,9000,0..64,9064,16 --texture test/grid64{into}"
        ));
        for at in 0..ROOMS {
            let (x, wide) = (1000 * at, 1000 * at + 128 + 32 * at);
            steps.push(format!(
                "brush box {x},0,0..{wide},192,16 --texture test/grid64{into}"
            ));
            steps.push(format!(
                "brush box {x},0,16..{},192,128 --texture test/plate32{into}",
                x + 16
            ));
            steps.push(format!(
                "add light --origin {},100,100 light=9 _falloff_range=300{into}",
                x + 64
            ));
        }
        if into.is_empty() {
            steps.remove(0);
        }
        let steps: Vec<&str> = steps.iter().map(String::as_str).collect();
        let base = edited(&Mod::new(), &hall(), &steps);
        let mut moves = Vec::new();
        for at in 0..ROOMS {
            let (x, wide) = (1000 * at, 1000 * at + 128 + 32 * at);
            moves.push(format!(
                "n{at} = group 'brush[{x},0,0..{wide},192,16]' 'brush[{x},0,16..{},192,128]' \
                 light@{},100,100 --name new{at}",
                x + 16,
                x + 64
            ));
            moves.push(format!("move @n{at} 0,{},{}", 640 + 64 * at, 16 * at));
        }
        let moves: Vec<&str> = moves.iter().map(String::as_str).collect();
        for at in 0..ROOMS {
            let set = format!("set light@{},100,100 light=77", 1000 * at + 64);
            let wanted = one_after_the_other(&base, &[&set], &moves);
            trio(&base, &moves, &[&set]).holds(&wanted);
            trio(&base, &[&set], &moves).holds(&wanted);
        }
    }
}

// Regression: a clone may take the id of a group that is gone, and then what
// the other side added to that one went into the clone.
#[test]
fn a_clone_under_an_id_given_anew_is_not_the_group_that_is_gone() {
    let other = [
        "o = group --name room",
        "brush box 3000,0,0..3512,256,16 --texture test/plate64 --into @o",
        "brush box 3000,0,16..3512,24,200 --texture test/wide128x32 --into @o",
        "add light --origin 3100,60,180 light=5 _falloff_range=256 --into @o",
    ];
    let base = edited(&Mod::new(), &room(), &other);
    let all = ids(&base);
    let last = all.iter().map(|(_, id)| *id).max().expect("a group");
    let first = id_of(&room(), "room");
    assert!(all.contains(&("room".to_string(), last)) && first != last);
    let clone = format!("clone group#{first} --by 0,3000,0");
    let add =
        format!("add light --origin 3060,60,180 light=5 _falloff_range=256 --into group#{last}");
    for gone in ["ungroup", "remove"] {
        let gone = format!("{gone} group#{last}");
        let trio = trio(&base, &[&gone, &clone], &[&add]);
        trio.refused();
        trio.swapped().refused();
    }
    let set = ["set light@3100,60,180 light=77"];
    let steps = [format!("ungroup group#{last}"), clone];
    let steps = [steps[0].as_str(), steps[1].as_str()];
    let wanted = one_after_the_other(&base, &set, &steps);
    trio(&base, &steps, &set).holds(&wanted);
}

// Regression: a brush reshaped and another repainted left nothing alike, so the
// group read as another under its id.
#[test]
fn a_group_reworked_and_moved_is_the_group_it_was() {
    let steps = [
        "b = group --name booth",
        "brush box 3000,0,0..3256,192,16 --texture test/grid64 --into @b",
        "brush box 3000,0,16..3016,192,128 --texture test/wide128x32 --into @b",
        "add light --origin 3100,60,100 light=5 _falloff_range=256 --into @b",
    ];
    let base = edited(&Mod::new(), &hall(), &steps);
    let floor = "brush[3000,0,0..3256,192,16]";
    let wall = "brush[3000,0,16..3016,192,128]";
    let rework = [
        format!("push '{floor}:+x' 8"),
        format!("retexture '{wall}' test/plate32"),
        "move group:booth 0,3000,0".to_string(),
    ];
    let empty = [
        format!("remove '{floor}' '{wall}'"),
        "move group:booth 0,3000,0".to_string(),
    ];
    let add = "add light --origin 3060,60,60 light=7 _falloff_range=256 --into group:booth";
    let set = "set light@3100,60,100 light=77";
    // Of a group left with a lamp alone nothing says that it moved as a whole.
    for (steps, edits) in [(&rework[..], &[add, set][..]), (&empty[..], &[set][..])] {
        let steps: Vec<&str> = steps.iter().map(String::as_str).collect();
        for edit in edits {
            let wanted = one_after_the_other(&base, &[edit], &steps);
            trio(&base, &steps, &[edit]).holds(&wanted);
            trio(&base, &[edit], &steps).holds(&wanted);
        }
    }
}

// Regression: a door that both added was carried back with one that moved, and
// so stood nowhere the other had it.
#[test]
fn a_door_both_added_stands_once() {
    let base = rooms_alike(&[("one", 0), ("two", 1000)]);
    let door = [
        "d = brush box 1100,1064,16..1116,1128,112 --texture test/plate64",
        "add kinematic_mover @d speed=90 --into group:two",
    ];
    let lamp = ["add light --origin 1100,1040,100 light=9 _falloff_range=300 --into group:two"];
    let removes = [0, 1000].map(|y| {
        let door = format!(
            "'kinematic_mover[1200,{},16..1216,{},112]'",
            y + 64,
            y + 128
        );
        [
            format!("remove light@1144,{},100", y + 100),
            format!("remove {door}"),
        ]
    });
    for (at, added) in [&lamp[..], &door[..]].into_iter().enumerate() {
        let [one, two] = [0, 1].map(|room: usize| removes[room][at].as_str());
        let both = [added, &[one][..]].concat();
        let wanted = edited(&Mod::new(), &base, &both);
        trio(&base, &both, added).holds(&wanted);
        trio(&base, added, &both).holds(&wanted);
        // Each took out another like it.
        let other = [added, &[two][..]].concat();
        let wanted = edited(&Mod::new(), &base, &[&both[..], &[two][..]].concat());
        trio(&base, &both, &other).holds(&wanted);
        trio(&base, &other, &both).holds(&wanted);
    }
}

// A door put elsewhere after its room moved is that door.
#[test]
fn a_door_put_elsewhere_from_a_room_that_moved_is_the_same_door() {
    let base = edited(
        &Mod::new(),
        &room(),
        &[
            "d = brush box 1200,100,16..1216,164,112 --texture test/plate64",
            "add kinematic_mover @d speed=90 --into group:room",
        ],
    );
    let steps = [
        "move group:room 0,2000,0",
        "put 'kinematic_mover[1200,2100,16..1216,2164,112]' --into group:sconce",
    ];
    let set = ["set 'kinematic_mover[1200,100,16..1216,164,112]' speed=50"];
    let wanted = one_after_the_other(&base, &set, &steps);
    trio(&base, &steps, &set).holds(&wanted);
    trio(&base, &set, &steps).holds(&wanted);
}

// Regression: with no file for the texture, offsets whole texels apart read as
// one, and the one side's was lost.
#[test]
fn offsets_apart_on_a_texture_with_no_file_are_apart() {
    let wall = "brush[1024,0,16..1040,192,128]";
    let gone = format!("retexture '{wall}' test/gone");
    let base = edited(&Mod::new(), &room(), &[&gone]);
    let slide = |by: i32| format!("face set '{wall}:+z' offset={by},0");
    let trio = super::bench::trio(&base, &[&slide(8)], &[&slide(16)]);
    trio.refused();
    trio.swapped().refused();
    let one = super::bench::trio(&base, &[&slide(8)], &[&slide(8)]);
    one.holds(&edited(&Mod::new(), &base, &[&slide(8)]));
    // The move wraps the offsets of each face, and the slide comes after.
    let moved = "brush[1024,640,16..1040,832,128]";
    let steps = [
        "move group:room 0,640,0",
        &format!("face set '{moved}:+x' offset=8,0"),
    ];
    let other = format!("retexture '{wall}:+z' test/grid64");
    let trio = super::bench::trio(&base, &steps, &[&other]);
    trio.refused();
    trio.swapped().refused();
    let trio = super::bench::trio(&base, &steps[..1], &[&slide(8)]);
    trio.merged();
    trio.swapped().merged();
}

// Regression: the copy stood in for the group it was made of.
#[test]
fn a_copy_does_not_pass_for_the_group_that_turned() {
    let room_id = format!("group#{}", id_of(&room(), "room"));
    let turn = format!("rotate {room_id} 90 --about 1100,0,0");
    let paint = format!("retexture '{FLOOR}' test/plate32");
    for (linked, is_told) in [("", true), (" --linked", false)] {
        let copy = format!("clone {room_id} --by 0,12000,0{linked}");
        let trio = trio(&room(), &[&copy, &turn], &[&paint]);
        if is_told {
            trio.holds(&one_after_the_other(&room(), &[&copy], &[&paint, &turn]));
        } else {
            trio.refused();
            trio.swapped().refused();
            let why = trio.conflicts().1.conflicts;
            let why: Vec<&String> = why.iter().flat_map(|stuck| &stuck.why).collect();
            assert!(
                !why.iter().any(|line| line.contains("removed it")),
                "{why:?}"
            );
        }
    }
}

// Regression: a lamp put into a suite whose own floor moved stayed behind,
// since the rooms in it had stayed.
#[test]
fn a_group_whose_own_things_moved_is_no_group_that_stood() {
    for rooms in 1..4 {
        let mut steps: Vec<String> = ROOM.map(String::from).to_vec();
        for at in 1..=rooms {
            let y = 400 * at;
            let top = y + 64;
            steps.push(format!("i{at} = group --name inner{at} --into @r"));
            for x in [1100, 1200] {
                let end = x + 32;
                steps.push(format!(
                    "brush box {x},{y},16..{end},{top},48 --texture test/plate32 --into @i{at}"
                ));
            }
        }
        let steps: Vec<&str> = steps.iter().map(String::as_str).collect();
        let base = edited(&Mod::new(), &hall(), &steps);
        let moves = [
            FLOOR,
            "brush[1024,0,16..1040,192,128]",
            "brush[1100,50,16..1132,82,48]",
            "light@1144,100,100",
        ]
        .map(|held| format!("move '{held}' 0,640,0"));
        let add = "add light --origin 1200,60,60 light=5 _falloff_range=256 --into group:room";
        let trio = trio(&base, &moves.each_ref().map(String::as_str), &[add]);
        trio.refused();
        trio.swapped().refused();
    }
}

// Regression: a new copy of a link that the other side made a prefab stood
// under its old name, where no update reached it.
#[test]
fn a_copy_of_a_link_made_a_prefab_refuses() {
    let base = edited(
        &Mod::new(),
        &room(),
        &["clone group:room --linked --by 0,1000,0"],
    );
    let old = format!("group#{}", id_of(&base, "room"));
    let copy = format!("clone {old} --linked --by 0,5000,0");
    for pivot in ["0,0,0", "1024,0,0"] {
        let mod_ = Mod::new();
        mod_.write("maps/side.map", &base);
        let words = ["maps/side.map", &old, "--name", "room", "--pivot", pivot];
        let output = mod_.run("extract", &words);
        assert_eq!(output.code, 0, "{}", output.stderr);
        let ours = mod_.read("maps/side.map");
        let trio = Trio::texts(
            Mod::new(),
            &base,
            &ours,
            &edited(&Mod::new(), &base, &[&copy]),
        );
        trio.refused_over(&["the copies of"]);
        trio.swapped().refused();
    }
}

// Regression: a lamp grouped anew and moved read as taken out, and one like it
// as added.
#[test]
fn a_lamp_grouped_anew_and_moved_is_the_same_lamp() {
    let (crate_, lamp) = ("brush[1100,50,16..1132,82,48]", "light@1144,100,100");
    let split = format!("h = group '{crate_}' {lamp} --name half");
    let steps: [&[&str]; 7] = [
        &[&split, "move @h 0,0,16"],
        &[&split, "move @h 0,3000,0"],
        &[
            "group light@1144,100,100 --name lit",
            "move group:lit 16,0,0",
        ],
        &[
            "put light@1144,100,100 --into group:sconce",
            "move light@1144,100,100 16,0,0",
        ],
        &["move group:room 0,640,0", "ungroup group:room"],
        &["ungroup group:room", "move light@1144,100,100 0,16,0"],
        // The lamp stays, and the room it was in goes.
        &[
            "put light@1144,100,100 --into group:sconce",
            "move group:room 0,0,320",
        ],
    ];
    let set = ["set light@1144,100,100 light=77"];
    for steps in steps {
        let wanted = one_after_the_other(&room(), &set, steps);
        trio(&room(), steps, &set).holds(&wanted);
        let removed = trio(&room(), steps, &["remove light@1144,100,100"]);
        removed.refused();
        removed.swapped().refused();
    }
}
