//! An instance of a prefab as one unit: two versions of it never mix, and
//! each value an author gave one survives or stops the merge.
//!
//! See: context/lib/testing_guide.md

use super::bench::{Trio, edited, id_of, same, trio};
use super::loose_tests::hall;
use crate::map::prefab::test_mod::Mod;
use crate::map::three_way::{Fault, Outcome, Who};

/// A map with two gates, and three versions of their prefab.
pub(super) struct Gates {
    pub(super) base: String,
    /// As the base's gates were made, with a brush more, and with that and
    /// another.
    pub(super) prefabs: [String; 3],
}

const FILE: &str = "prefabs/gate.prefab.map";
/// The brush of the second version, in the prefab's place and in the first
/// gate's.
const LINTEL: &str = "brush box 0,0,96..64,8,112 --texture test/grid64";

impl Gates {
    pub(super) fn new() -> Self {
        let mod_ = Mod::new();
        let base = edited(
            &mod_,
            &hall(),
            &[
                "g = group --name gate",
                "b = brush box 0,512,0..64,520,96 --texture test/grid64 --into @g",
                "add kinematic_mover @b name=west label=leaf speed=90 --into @g",
                "add light --origin 32,500,80 light=10 _falloff_range=256 label=lamp --into @g",
                "protect name:west name",
                // So that what the offsets wrap by shows.
                "face set members:gate offset=16,8 --all",
            ],
        );
        mod_.write("maps/gates.map", &base);
        let run = |verb: &str, words: &[&str]| {
            let output = mod_.run(verb, words);
            assert_eq!(output.code, 0, "{verb} {words:?}: {}", output.stderr);
        };
        let pivot = ["--name", "gate", "--pivot", "0,512,0"];
        run(
            "extract",
            &[&["maps/gates.map", "group:gate"][..], &pivot].concat(),
        );
        run(
            "place",
            &[
                "maps/gates.map",
                "gate",
                "--at",
                "256,512,0",
                "leaf.name=east",
            ],
        );
        let base = mod_.read("maps/gates.map");
        let first = mod_.read(FILE);
        let second = edited(&mod_, &first, &[LINTEL]);
        let third = edited(
            &mod_,
            &second,
            &["brush box 0,0,112..64,8,120 --texture test/wide128x32"],
        );
        Self {
            base,
            prefabs: [first, second, third],
        }
    }

    /// `text` after `recipe`, with its gates brought to `prefab` first.
    #[track_caller]
    pub(super) fn side(&self, prefab: Option<&str>, recipe: &[&str]) -> String {
        let mod_ = Mod::new();
        mod_.write("maps/side.map", &self.base);
        if let Some(prefab) = prefab {
            mod_.write(FILE, prefab);
            let output = mod_.run("update-prefabs", &["gate", "maps/side.map"]);
            assert_eq!(output.code, 0, "{}", output.stderr);
        }
        edited(&mod_, &mod_.read("maps/side.map"), recipe)
    }

    /// The same with the first gate in a room, and `more` after it.
    fn in_a_room(self, more: &[&str]) -> Self {
        let room = [
            "r = group --name room",
            "put 'group:prefab:gate@*' bounds:0,512,0..64,520,96 --into @r",
            "brush box -64,480,-16..128,640,0 --texture test/grid64 --into @r",
        ];
        Self {
            base: edited(&Mod::new(), &self.base, &[&room[..], more].concat()),
            prefabs: self.prefabs,
        }
    }

    pub(super) fn merge(&self, present: &str, ours: &str, theirs: &str) -> Trio {
        let mod_ = Mod::new();
        mod_.write(FILE, present);
        Trio::texts(mod_, &self.base, ours, theirs)
    }
}

impl Trio {
    /// What each instance of the merge reads as.
    #[track_caller]
    fn states(&self) -> Vec<String> {
        self.hall.write("maps/merged.map", &self.merged());
        self.hall.alike("maps/merged.map")
    }

    /// The same with the sides in each other's place, in the same mod.
    pub(super) fn turned_about(self) -> Self {
        let Self {
            hall,
            base,
            ours,
            theirs,
        } = self;
        Self {
            hall,
            base,
            ours: theirs,
            theirs: ours,
        }
    }
}

pub(super) const MOVE: [&str; 2] = [
    "rotate 'group:prefab:gate@*' bounds:0,512,0..64,520,96 90 --about 0,512,0",
    "move 'group:prefab:gate@*' bounds:-8,512,0..0,576,96 0,256,0",
];

#[test]
fn a_new_version_lands_where_the_other_side_moved_the_instance() {
    let gates = Gates::new();
    let [_, second, _] = &gates.prefabs;
    let updated = gates.side(Some(second), &[]);
    for values in [&[][..], &["set name:west name=north"]] {
        let ours = gates.side(None, &[values, &MOVE].concat());
        // An update of what already stands there.
        let wanted = gates.side(Some(second), &[values, &MOVE].concat());
        let trio = gates.merge(second, &ours, &updated);
        trio.holds(&wanted);
        assert_eq!(trio.states(), ["current", "current"]);
        let trio = trio.turned_about();
        assert_eq!(trio.states(), ["current", "current"]);
    }
    // A value on the side that updated.
    let named = ["set name:west name=north"];
    let trio = gates.merge(
        second,
        &gates.side(None, &MOVE),
        &gates.side(Some(second), &named),
    );
    trio.holds(&gates.side(Some(second), &[&named[..], &MOVE].concat()));
    assert_eq!(trio.states(), ["current", "current"]);
}

#[test]
fn two_versions_merge_as_the_one_ours_has() {
    let gates = Gates::new();
    let [_, second, third] = &gates.prefabs;
    let (ours, theirs) = (gates.side(Some(second), &[]), gates.side(Some(third), &[]));
    let trio = gates.merge(third, &ours, &theirs);
    same(&trio.merged(), &ours);
    assert_eq!(trio.warned().updated.len(), 2);
    assert_eq!(trio.states(), ["outdated", "outdated"]);
    let output = trio
        .hall
        .run("update-prefabs", &["gate", "maps/merged.map"]);
    assert_eq!(output.code, 0, "{}", output.stderr);
    assert_eq!(trio.hall.alike("maps/merged.map"), ["current", "current"]);
    same(&trio.hall.read("maps/merged.map"), &theirs);
}

#[test]
fn an_instance_edited_by_hand_survives_alone_and_refuses_beside_another_change() {
    let gates = Gates::new();
    let [first, second, _] = &gates.prefabs;
    let by_hand = gates.side(None, &["set light@32,500,80 light=99"]);
    let apart = gates.side(None, &["set light@448,64,96 light=7"]);
    let trio = gates.merge(first, &by_hand, &apart);
    trio.holds(&gates.side(
        None,
        &[
            "set light@32,500,80 light=99",
            "set light@448,64,96 light=7",
        ],
    ));
    for (other, states) in [
        (gates.side(None, &MOVE), ["edited", "current"]),
        (gates.side(Some(second), &[]), ["edited", "outdated"]),
    ] {
        for editor in Who::BOTH {
            let trio = match editor {
                Who::Ours => gates.merge(first, &by_hand, &other),
                Who::Theirs => gates.merge(first, &other, &by_hand),
            };
            let refused = trio.refused();
            assert_eq!(refused.len(), 1, "{refused:#?}");
            let edited = Fault::Edited {
                missing: Vec::new(),
            };
            assert!(refused[0].faults.iter().any(|(_, fault)| *fault == edited));
            same(&trio.preferring(editor.other()), &other);
            // The other gate is as `other` left it on either side.
            trio.hall.write("maps/merged.map", &trio.preferring(editor));
            let found = trio.hall.states("maps/merged.map");
            let found: Vec<&str> = found.iter().map(|(own, _)| own.as_str()).collect();
            assert_eq!(found, states);
        }
    }
}

#[test]
fn a_texture_with_no_file_is_named_where_an_instance_refuses() {
    let gates = Gates::new();
    let [first, _, _] = &gates.prefabs;
    let renamed = first.replace("test/grid64", "test/plate64");
    let mod_ = Mod::new();
    std::fs::copy(
        mod_.path("textures/test/grid64.png"),
        mod_.path("textures/test/plate64.png"),
    )
    .expect("a texture");
    mod_.write("maps/side.map", &gates.base);
    mod_.write(FILE, &renamed);
    let output = mod_.run("update-prefabs", &["gate", "maps/side.map"]);
    assert_eq!(output.code, 0, "{}", output.stderr);
    let ours = mod_.read("maps/side.map");
    let theirs = gates.side(None, &MOVE);
    std::fs::rename(
        mod_.path("textures/test/grid64.png"),
        mod_.path("textures/test/old.png"),
    )
    .expect("renames");
    let trio = Trio::texts(mod_, &gates.base, &ours, &theirs);
    let refused = trio.refused();
    let told = refused.iter().flat_map(|conflict| &conflict.faults);
    let missing = Fault::Edited {
        missing: vec!["test/grid64".to_string()],
    };
    assert!(
        told.clone().any(|(_, fault)| *fault == missing),
        "{refused:#?}"
    );
    std::fs::rename(
        trio.hall.path("textures/test/old.png"),
        trio.hall.path("textures/test/grid64.png"),
    )
    .expect("renames");
    assert_eq!(trio.states(), ["current", "current"]);
}

#[test]
fn an_update_lands_where_the_other_side_moved_the_instance_in_each_linked_room() {
    let gates = Gates::new().in_a_room(&[
        "far = clone @r --linked --by 0,2048,0",
        "rotate @far 90 --about 0,2560,0",
    ]);
    let second = &gates.prefabs[1];
    let trio = gates.merge(
        second,
        &gates.side(None, &MOVE),
        &gates.side(Some(second), &[]),
    );
    trio.holds(&gates.side(Some(second), &MOVE));
    assert_eq!(trio.states(), ["current"; 3]);
    assert_eq!(trio.turned_about().states(), ["current"; 3]);
}

// Regression: an update names an instance anew, and one inside a linked room
// was then no longer the one that had moved, so it read as removed.
#[test]
fn an_update_lands_where_an_instance_in_a_room_with_a_plain_copy_moved() {
    let gates = Gates::new().in_a_room(&["clone @r --linked --by 0,2048,0"]);
    let second = &gates.prefabs[1];
    let gate = "'group:prefab:gate@*' bounds:0,512,0..64,520,96";
    let moved = [&format!("move {gate} 0,64,0")[..]];
    let ours = gates.side(None, &moved);
    let trio = gates.merge(second, &ours, &gates.side(Some(second), &[]));
    trio.holds(&gates.side(Some(second), &moved));
    assert_eq!(trio.states(), ["current"; 3]);
    assert_eq!(trio.turned_about().states(), ["current"; 3]);
}

/// A group of `parts` made into a prefab by a pivot far from nought, then
/// `after`: the other side's lamp in it goes where the group went.
#[track_caller]
fn extracted(parts: &[&str], before: &[&str], after: &[&str], lamp: [&str; 2]) {
    let trio = of_extracted(parts, before, after, lamp[0]);
    for trio in [trio.swapped(), trio] {
        let merged = trio.merged();
        let wanted = format!("\"origin\" \"{}\"", lamp[1].replace(',', " "));
        assert!(merged.contains(&wanted), "{wanted} in {merged}");
    }
}

/// A group of `parts` that one side made a prefab, with `before` and `after` as
/// its other steps, and that the other gave a lamp at `lamp`.
fn of_extracted(parts: &[&str], before: &[&str], after: &[&str], lamp: &str) -> Trio {
    let mod_ = Mod::new();
    let recipe = [&["g = group --name box"], parts].concat();
    let text = edited(&mod_, &hall(), &recipe);
    let lines = text.lines();
    let lines: Vec<&str> = lines
        .filter(|line| !line.contains("_tb_transformation"))
        .collect();
    let base = lines.join("\n") + "\n";
    mod_.write("maps/side.map", &edited(&mod_, &base, before));
    let pivot = ["--name", "box", "--pivot", "0,1000,0"];
    let words = [&["maps/side.map", "group:box"][..], &pivot].concat();
    let output = mod_.run("extract", &words);
    assert_eq!(output.code, 0, "{}", output.stderr);
    let ours = edited(&mod_, &mod_.read("maps/side.map"), after);
    let light = format!("light=8 _falloff_range=300 label=new --origin {lamp}");
    let theirs = edited(
        &mod_,
        &base,
        &[&format!("add light {light} --into group:box")],
    );
    Trio::texts(mod_, &base, &ours, &theirs)
}

// Regression: one that moved and then lost all it held was held to stand, as
// was one that lost all but the group in it, and the lamp stayed behind.
#[test]
fn a_new_instance_that_moved_and_was_emptied_is_a_doubt() {
    let floor = "brush box 0,1000,0..50,1050,16 --texture test/grid64 --into @g";
    let moved = "move group:*box* 300,0,0";
    let emptied = [moved, "remove 'brush[300,1000,0..350,1050,16]'"];
    let nested = [
        floor,
        "m = group --name mach --into @g",
        "brush box 20,1020,16..28,1028,40 --texture test/plate32 --into @m",
    ];
    for parts in [&nested[..1], &nested] {
        let trio = of_extracted(parts, &[], &emptied, "40,1040,50");
        trio.refused();
        trio.swapped().refused();
    }
}

// Regression: of a group that held a placement already, and whose one brush was
// reworked, the pivot was read as the motion.
#[test]
fn a_group_moved_before_and_made_an_instance_has_not_moved() {
    let mod_ = Mod::new();
    let recipe = [
        "g = group --name box",
        "brush box 0,0,0..64,64,16 --texture test/grid64 --into @g",
        "move @g 0,1128,0",
    ];
    let base = edited(&mod_, &hall(), &recipe);
    let reworked = [
        "push 'brush[0,1128,0..64,1192,16]:+z' 8",
        "retexture 'brush[0,1128,0..64,1192,24]' test/plate32",
    ];
    mod_.write("maps/side.map", &edited(&mod_, &base, &reworked));
    let pivot = ["--name", "box", "--pivot", "0,1000,0"];
    let words = [&["maps/side.map", "group:box"][..], &pivot].concat();
    assert_eq!(mod_.run("extract", &words).code, 0);
    let ours = mod_.read("maps/side.map");
    let add = "add light --origin 50,1188,90 light=8 _falloff_range=300 --into group:box";
    let theirs = edited(&mod_, &base, &[add]);
    let trio = Trio::texts(mod_, &base, &ours, &theirs);
    for trio in [trio.swapped(), trio] {
        assert!(trio.merged().contains("\"origin\" \"50 1188 90\""));
    }
}

// Regression: `extract` writes the faces of the group anew, and that read as an
// edit of each brush in it.
#[test]
fn a_group_made_an_instance_takes_an_edit_of_a_brush() {
    let mod_ = Mod::new();
    let brush = "brush[0,1000,0..50,1050,16]";
    let recipe = [
        "g = group --name box",
        "brush box 0,1000,0..50,1050,16 --texture test/grid64 --into @g",
        "brush box 0,1000,16..8,1050,64 --texture test/wide128x32 --into @g",
    ];
    let base = edited(&mod_, &hall(), &recipe);
    mod_.write("maps/side.map", &base);
    let words = [
        "maps/side.map",
        "group:box",
        "--name",
        "box",
        "--pivot",
        "0,1000,0",
    ];
    assert_eq!(mod_.run("extract", &words).code, 0);
    let ours = mod_.read("maps/side.map");
    for work in [
        format!("retexture '{brush}' test/plate32"),
        format!("push '{brush}:-z' 16"),
    ] {
        let theirs = edited(&mod_, &base, &[&work]);
        let wanted = edited(&mod_, &ours, &[&work]);
        let trio = Trio::texts(Mod::new(), &base, &ours, &theirs);
        trio.holds(&wanted);
        trio.swapped().holds(&wanted);
    }
}

// Regression: a group that became an instance got a placement, which says
// where its pivot is, and was read as moved by it.
#[test]
fn the_placement_of_a_group_made_an_instance_is_no_motion() {
    let floor = "brush box 0,1000,0..50,1050,16 --texture test/grid64 --into @g";
    let rest = [
        floor,
        "brush box 0,1000,16..8,1050,64 --texture test/wide128x32 --into @g",
        "add light --origin 15,1030,50 light=5 _falloff_range=300 --into @g",
    ];
    let instance = "'group:prefab:box@*'";
    extracted(&rest, &[], &[], ["40,1040,50", "40 1040 50"]);
    let moved = format!("move {instance} 300,0,0");
    extracted(&rest, &[], &[&moved], ["40,1040,50", "340 1040 50"]);
    let turned = format!("rotate {instance} 90 --about 0,1000,0");
    extracted(&rest, &[], &[&turned], ["40,1040,50", "-40 1040 50"]);
    let worn = ["retexture 'brush[0,1000,0..50,1050,16]' test/wide128x32"];
    extracted(&[floor], &worn, &[], ["40,1040,50", "40 1040 50"]);
    // Regression: the group in it states that it moved, and that was held to
    // say that the room did not.
    let nested = [
        "m = group --name mach --into @g",
        "brush box 20,1020,16..28,1028,40 --texture test/plate32 --into @m",
    ];
    let nested = [&rest[..], &nested].concat();
    extracted(&nested, &[], &[&moved], ["40,1040,50", "340 1040 50"]);
    let nudged = "move group:mach 0,0,8";
    extracted(&nested, &[], &[nudged], ["40,1040,50", "40 1040 50"]);
}

#[test]
fn an_instance_in_a_moved_room_goes_along_updated_or_edited() {
    let gates = Gates::new().in_a_room(&[]);
    let [first, second, _] = &gates.prefabs;
    let moved = [
        "rotate group:room 90 --about 0,512,0",
        "move group:room 0,0,256",
    ];
    let ours = gates.side(None, &moved);
    let trio = gates.merge(second, &ours, &gates.side(Some(second), &[]));
    trio.holds(&gates.side(Some(second), &moved));
    assert_eq!(trio.states(), ["current", "current"]);
    let edit = ["set light@32,500,80 light=99"];
    let trio = gates.merge(first, &ours, &gates.side(None, &edit));
    trio.holds(&gates.side(None, &[&edit[..], &moved].concat()));
    let mut states = trio.states();
    states.sort();
    assert_eq!(states, ["current", "edited"]);
}

#[test]
fn a_value_the_version_taken_has_no_place_for_refuses() {
    let gates = Gates::new();
    let [first, second, _] = &gates.prefabs;
    let mod_ = Mod::new();
    let bare = edited(&mod_, first, &["remove class:kinematic_mover"]);
    let open = edited(&mod_, first, &["unprotect class:kinematic_mover name"]);
    let named = ["set name:west name=north"];
    let base = gates.side(None, &named);
    // Only the version not taken protects the key.
    let both = gates.side(Some(second), &named);
    for prefab in [&bare, &open] {
        let updated = gates.side(Some(prefab), &[]);
        for (ours, theirs, who) in [
            (&updated, &base, Who::Theirs),
            (&updated, &both, Who::Theirs),
            (&base, &updated, Who::Ours),
        ] {
            let refused = gates.merge(prefab, ours, theirs).refused_over(&["north"]);
            let lost = Fault::Value(who, "name".to_string());
            let mut told = refused.iter().flat_map(|conflict| &conflict.faults);
            assert!(told.any(|(_, fault)| *fault == lost), "{refused:#?}");
        }
    }
}

#[test]
fn an_instance_both_place_at_one_spot_is_kept_once_or_refuses() {
    let gates = Gates::new();
    let [first, second, _] = &gates.prefabs;
    let place = |prefab: &str, at: &str, name: &str| {
        let mod_ = Mod::new();
        mod_.write("maps/side.map", &gates.base);
        mod_.write(FILE, prefab);
        let words = ["maps/side.map", "gate", "--at", at, name];
        let output = mod_.run("place", &words);
        assert_eq!(output.code, 0, "{}", output.stderr);
        mod_.read("maps/side.map")
    };
    let ours = place(first, "0,2048,0", "leaf.name=north");
    gates.merge(first, &ours, &ours).holds(&ours);
    let apart = place(first, "512,2048,0", "leaf.name=south");
    assert_eq!(gates.merge(first, &ours, &apart).states().len(), 4);
    // At one spot under another name, or in another version.
    for (other, names) in [
        (
            place(first, "0,2048,0", "leaf.name=south"),
            ["north", "south"],
        ),
        (
            place(second, "0,2048,0", "leaf.name=north"),
            [
                "brush[0,2048,0..64,2056,96]",
                "brush[0,2048,96..64,2056,112]",
            ],
        ),
    ] {
        let trio = gates.merge(second, &ours, &other);
        assert_eq!(trio.refused_over(&names).len(), 1);
        assert_eq!(trio.turned_about().refused_over(&names).len(), 1);
    }
}

#[test]
fn an_instance_no_side_or_one_side_touched_needs_no_prefab() {
    let gates = Gates::new();
    let trio = trio(&gates.base, &MOVE, &["set light@448,64,96 light=7"]);
    trio.holds(&gates.side(
        None,
        &[&MOVE[..], &["set light@448,64,96 light=7"]].concat(),
    ));
}

/// What a version brings is one part in both copies, and what an author then
/// set in it survives.
#[test]
fn a_value_in_a_part_the_new_version_brings_survives_or_refuses() {
    let gates = Gates::new();
    let [first, second, _] = &gates.prefabs;
    let bell = [
        "add mystery --origin 32,4,60 label=bell tone=low --undeclared",
        "protect class:mystery tone",
    ];
    let made = |prefab: &str| edited(&Mod::new(), prefab, &bell);
    let [newer, newest] = [made(first), made(second)];
    let bare = gates.side(Some(&newer), &[]);
    let rung = bare.replacen("\"tone\" \"low\"", "\"tone\" \"high\"", 1);
    assert_ne!(rung, bare);
    let whole = gates.side(Some(&newest), &[]);
    // The body of the newest has the value the prefab gives, and the other a
    // value set by hand.
    for trio in [
        gates.merge(&newest, &whole, &rung),
        gates.merge(&newest, &rung, &whole),
    ] {
        let merged = trio.merged();
        assert!(merged.contains("\"tone\" \"high\""), "{merged}");
    }
    // Two values, and neither is the prefab's.
    let low = whole.replacen("\"tone\" \"low\"", "\"tone\" \"flat\"", 1);
    for trio in [
        gates.merge(&newest, &low, &rung),
        gates.merge(&newest, &rung, &low),
    ] {
        trio.refused_over(&["high", "flat"]);
    }
}

/// A conflict over the group alone takes the version's name with its body.
#[test]
fn a_preferred_side_gives_an_instance_its_name_with_its_body() {
    let gates = Gates::new();
    let [_, second, third] = &gates.prefabs;
    let sides = [(second, "rooms"), (third, "halls")].map(|(prefab, layer)| {
        let layer = [
            format!("l = layer --name {layer}"),
            "put 'group:prefab:gate@*' bounds:0,512,0..64,528,128 --into @l".to_string(),
        ];
        gates.side(Some(prefab), &layer.each_ref().map(String::as_str))
    });
    let trio = gates.merge(third, &sides[0], &sides[1]);
    trio.refused_over(&["group#5", "another group, layer"]);
    for (who, side) in [(Who::Ours, &sides[0]), (Who::Theirs, &sides[1])] {
        let merged = trio.preferring(who);
        let Outcome::Merged(told) = trio.outcome(Some(who)) else {
            panic!("it is settled");
        };
        let of = match who {
            Who::Ours => "the one of ours",
            Who::Theirs => "the one of theirs",
        };
        let told = told.report.warnings.join("\n");
        assert!(told.contains(of), "{told}");
        let read = |text: &str| {
            trio.hall.write("maps/read.map", text);
            let mut states = trio.hall.alike("maps/read.map");
            states.sort();
            states
        };
        let all = read(&merged);
        for state in read(side) {
            assert!(all.contains(&state), "{who:?}: {state} is not in {all:#?}");
        }
    }
}

/// A key an editor wrote that no version knows of is an author's too.
#[test]
fn an_editors_own_key_in_an_updated_instance_survives() {
    let gates = Gates::new();
    let second = &gates.prefabs[1];
    let named = "\"name\" \"west\"";
    let theirs = gates
        .base
        .replacen(named, &format!("{named}\n\"_tb_mark\" \"7\""), 1);
    assert_ne!(theirs, gates.base);
    let ours = gates.side(Some(second), &[]);
    for trio in [
        gates.merge(second, &ours, &theirs),
        gates.merge(second, &theirs, &ours),
    ] {
        let merged = trio.merged();
        assert!(merged.contains("\"_tb_mark\" \"7\""), "{merged}");
    }
}

// Regression: `extract` gives the copies on a link a new name and states their
// places anew, and they read as removed and others added.
#[test]
fn linked_copies_made_instances_take_what_the_other_side_did() {
    let mod_ = Mod::new();
    let recipe = [
        "g = group --name box",
        "brush box 0,1000,0..50,1050,16 --texture test/grid64 --into @g",
        "brush box 0,1000,16..8,1050,64 --texture test/wide128x32 --into @g",
        "add light --origin 15,1030,50 light=5 _falloff_range=300 --into @g",
        "clone @g --linked --by 0,1000,0",
        "clone @g --linked --by 0,2000,0",
    ];
    let base = edited(&mod_, &hall(), &recipe);
    let copy = |at: u32| format!("'group:*box*' bounds:0,{at},0..50,{},64", at + 50);
    for pivot in ["0,1000,0", "0,0,0"] {
        let mod_ = Mod::new();
        mod_.write("maps/side.map", &base);
        let pivot = ["--name", "box", "--pivot", pivot];
        let group = format!("group#{}", id_of(&base, "box"));
        let words = [&["maps/side.map", &group][..], &pivot].concat();
        let output = mod_.run("extract", &words);
        assert_eq!(output.code, 0, "{}", output.stderr);
        let ours = mod_.read("maps/side.map");
        for work in [
            format!("move {} 300,0,0", copy(2000)),
            format!("rotate {} 90 --about 25,3025,0", copy(3000)),
            "set light@15,1030,50 light=9".to_string(),
            "remove 'brush[0,1000,16..8,1050,64]'".to_string(),
        ] {
            let theirs = edited(&mod_, &base, &[&work]);
            let wanted = edited(&mod_, &ours, &[&work]);
            let trio = Trio::texts(Mod::new(), &base, &ours, &theirs);
            for trio in [trio.swapped(), trio] {
                trio.holds(&wanted);
                assert_eq!(placements(&trio.merged()), placements(&wanted));
            }
        }
    }
}

fn placements(text: &str) -> Vec<&str> {
    let lines = text.lines();
    let mut found: Vec<&str> = lines
        .filter(|line| line.contains("_tb_transformation"))
        .collect();
    found.sort_unstable();
    found
}

/// `steps` on the map, then the group `name` made a prefab about `pivot`.
pub(super) fn made_a_prefab(
    mod_: &Mod,
    text: &str,
    steps: &[&str],
    name: &str,
    pivot: &str,
) -> String {
    mod_.write("maps/side.map", &edited(mod_, text, steps));
    let group = format!("group:{name}");
    let words = ["maps/side.map", &group, "--name", name, "--pivot", pivot];
    let output = mod_.run("extract", &words);
    assert_eq!(output.code, 0, "{}", output.stderr);
    mod_.read("maps/side.map")
}

const NOOK: [&str; 3] = [
    "n = group --name nook --into @s",
    "brush box 256,1032,16..480,1192,24 --texture test/plate32 --into @n",
    "brush box 280,1048,24..312,1080,60 --texture test/grid64 --into @n",
];

// Regression: one side's version stood with the other side's pivot, so the next
// update rebuilt the instance off its place.
#[test]
fn an_instance_keeps_the_pivot_of_the_side_its_version_is_from() {
    let suite = [
        "s = group --name suite",
        "brush box 0,1000,0..512,1384,16 --texture test/grid64 --into @s",
    ];
    let base = edited(&Mod::new(), &hall(), &[&suite[..], &NOOK].concat());
    let (pivot, there) = ("280,1048,0", "280,1688,0");
    let outer = ["move group:suite 0,640,0"];
    let inner = ["move group:*nook* 0,640,0"];
    let none = &[][..];
    for (ours, before, pivot, after) in [
        (&outer[..], none, pivot, none),
        (&inner[..], none, pivot, &inner[..]),
        (&inner[..], &inner[..], there, none),
    ] {
        let mod_ = Mod::new();
        let made = made_a_prefab(&mod_, &base, before, "nook", pivot);
        let made = edited(&mod_, &made, after);
        let trio = Trio::texts(mod_, &base, &edited(&Mod::new(), &base, ours), &made);
        for trio in [trio.swapped(), trio] {
            let merged = trio.merged();
            let wanted = "\"_tb_transformation\" \"1 0 0 280 0 1 0 1688 0 0 1 0 0 0 0 1\"";
            assert!(merged.contains(wanted), "{merged}");
        }
    }
}

#[test]
fn a_preferred_version_of_a_new_instance_brings_its_own_pivot() {
    let mut nook = NOOK;
    nook[0] = "n = group --name nook";
    let base = edited(&Mod::new(), &hall(), &nook);
    let [first, second] = ["256,1032,0", "280,1048,0"].map(|pivot| {
        let mod_ = Mod::new();
        let text = made_a_prefab(&mod_, &base, &[], "nook", pivot);
        (mod_, text)
    });
    let trio = Trio::texts(first.0, &base, &first.1, &second.1);
    for (trio, [ours, theirs]) in [
        (trio.swapped(), [&second.1, &first.1]),
        (trio, [&first.1, &second.1]),
    ] {
        trio.refused();
        for (who, text) in [(Who::Ours, ours), (Who::Theirs, theirs)] {
            assert_eq!(placements(&trio.preferring(who)), placements(text));
        }
    }
}
