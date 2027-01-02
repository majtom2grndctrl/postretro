//! Loose objects, their keys, and what one side changes and the other takes
//! out.
//!
//! See: context/lib/testing_guide.md

use super::bench::{Trio, edited, held, one_after_the_other, same, trio};
use crate::map::prefab::test_mod::Mod;
use crate::map::test_maps::{entity, map, plain, worldspawn};
use crate::map::three_way::Who;
use crate::map::verbs::edit::tests::Bench;

/// Two walls, two lamps, a door, and a sconce in a group.
pub(super) fn hall() -> String {
    map(&[
        worldspawn(&[
            plain([0.0, 0.0, 0.0], [16.0, 256.0, 128.0]),
            plain([512.0, 0.0, 0.0], [528.0, 256.0, 128.0]),
        ]),
        entity(
            1,
            &[
                ("classname", "light"),
                ("origin", "64 64 96"),
                ("light", "300"),
            ],
            &[],
        ),
        entity(
            2,
            &[
                ("classname", "light"),
                ("origin", "448 64 96"),
                ("light", "300"),
            ],
            &[],
        ),
        entity(
            3,
            &[
                ("classname", "kinematic_mover"),
                ("name", "door"),
                ("speed", "100"),
            ],
            &[plain([256.0, 0.0, 0.0], [320.0, 16.0, 96.0])],
        ),
        entity(
            4,
            &[
                ("classname", "func_group"),
                ("_tb_type", "_tb_group"),
                ("_tb_name", "sconce"),
                ("_tb_id", "4"),
            ],
            &[plain([64.0, 192.0, 64.0], [80.0, 208.0, 80.0])],
        ),
        entity(
            5,
            &[
                ("classname", "light"),
                ("origin", "72 200 88"),
                ("light", "150"),
                ("_tb_group", "4"),
            ],
            &[],
        ),
    ])
}

const LAMP: &str = "light@64,64,96";
const FAR_LAMP: &str = "light@448,64,96";
const WALL: &str = "brush[0,0,0..16,256,128]";
const FAR_WALL: &str = "brush[512,0,0..528,256,128]";

/// The two recipes merge to what they leave run one after the other.
#[track_caller]
fn commutes(ours: &[&str], theirs: &[&str]) {
    let base = hall();
    trio(&base, ours, theirs).holds(&one_after_the_other(&base, ours, theirs));
}

fn set(what: &str, value: &str) -> String {
    format!("set '{what}' {value}")
}

#[test]
fn edits_of_different_objects_all_land() {
    commutes(&[&set(LAMP, "light=200")], &[&set(FAR_LAMP, "light=100")]);
    commutes(
        &[&set(LAMP, "light=200")],
        &[&format!("remove '{FAR_LAMP}'")],
    );
    commutes(
        &[&format!("move '{WALL}' -16,0,0")],
        &[&format!("remove '{FAR_WALL}'")],
    );
    commutes(
        &["add light --origin 128,64,96 light=10 _falloff_range=256"],
        &["brush box 32,32,0..48,48,16 --texture test/grid64"],
    );
    commutes(
        &["move name:door 0,0,32"],
        &[
            &set("light@72,200,88", "light=10 _falloff_range=256"),
            "move group:sconce 0,8,0",
        ],
    );
}

#[test]
fn keys_of_one_entity_land_from_both_sides() {
    commutes(&["set name:door speed=50"], &["set name:door name=gate"]);
    commutes(&["set name:door speed=50"], &["set name:door speed=50"]);
    let apart = trio(
        &hall(),
        &["set name:door speed=50"],
        &["set name:door speed=75"],
    );
    assert_eq!(apart.refused().len(), 1);
    same(
        &apart.preferring(Who::Ours),
        &one_after_the_other(&hall(), &["set name:door speed=50"], &[]),
    );
    same(
        &apart.preferring(Who::Theirs),
        &one_after_the_other(&hall(), &["set name:door speed=75"], &[]),
    );
}

#[test]
fn a_change_and_a_removal_of_one_object_refuse() {
    for (name, ours, theirs) in [
        (
            WALL,
            format!("move '{WALL}' -16,0,0"),
            format!("remove '{WALL}'"),
        ),
        (
            WALL,
            format!("push '{WALL}:+x' 16"),
            format!("remove '{WALL}'"),
        ),
        (LAMP, set(LAMP, "light=200"), format!("remove '{LAMP}'")),
        (
            "name:door",
            "set name:door speed=50".to_string(),
            "remove name:door".to_string(),
        ),
        (
            "light@72,200,88",
            set("light@72,200,88", "light=10 _falloff_range=256"),
            "remove group:sconce".to_string(),
        ),
        (
            "group#4",
            "add light --origin 72,200,104 light=10 _falloff_range=256 --into group:sconce"
                .to_string(),
            "remove group:sconce".to_string(),
        ),
    ] {
        let trio = trio(&hall(), &[&ours], &[&theirs]);
        trio.clashes_over(&[name]);
        assert_eq!(trio.refused().len(), 1, "{ours:?} {theirs:?}");
        assert_eq!(trio.swapped().refused().len(), 1);
    }
}

#[test]
fn two_walls_one_side_joins_refuse_a_push_of_either() {
    let (near, far) = (
        "brush[900,0,0..916,128,128]",
        "brush[900,128,0..916,256,128]",
    );
    let base = edited(
        &Mod::new(),
        &hall(),
        &[
            "brush box 900,0,0..916,128,128 --texture test/grid64",
            "brush box 900,128,0..916,256,128 --texture test/grid64",
        ],
    );
    let bench = Bench::new(&base);
    let output = bench.merge_brushes(&[]);
    assert_eq!(output.code, 0, "{}", output.stderr);
    let joined = bench.text();
    let whole = "brush[900,0,0..916,256,128]";
    for wall in [near, far] {
        let pushed = edited(&Mod::new(), &base, &[&format!("push '{wall}:+x' 16")]);
        let trio = Trio::texts(Mod::new(), &base, &joined, &pushed);
        trio.clashes_over(&[near, far, whole]);
    }
}

#[test]
fn what_neither_side_changed_keeps_its_bytes() {
    let base = hall();
    let trio = trio(
        &base,
        &[&set(LAMP, "light=200")],
        &["add light --origin 128,64,96 light=10 _falloff_range=256"],
    );
    let merged = trio.merged();
    let ours = one_after_the_other(&base, &[&set(LAMP, "light=200")], &[]);
    assert!(merged.starts_with(ours.trim_end()), "{merged}");
    assert_eq!(held(&merged).len(), held(&base).len() + 1);
}

/// The one that moved it to where the other put one like it moved it all the
/// same.
#[test]
fn a_move_onto_a_copy_the_other_side_made_still_moves() {
    let base = edited(
        &Mod::new(),
        &hall(),
        &["add light --origin 700,0,64 light=5 _falloff_range=256"],
    );
    let trio = trio(
        &base,
        &["move light@700,0,64 100,0,0"],
        &["add light --origin 800,0,64 light=5 _falloff_range=256"],
    );
    for trio in [&trio, &trio.swapped()] {
        let merged = held(&trio.merged()).join("\n");
        assert!(!merged.contains("\"700 0 64\""), "{merged}");
    }
}

// Regression: a locked move there and back turns the rotation each face
// states, which read as an edit beside the other side's.
#[test]
fn a_brush_moved_there_and_back_has_not_changed() {
    let wall = "brush[0,0,0..16,256,128]";
    let there = format!("move '{wall}' 16,0,0");
    let back = "move 'brush[16,0,0..32,256,128]' -16,0,0";
    let base = hall();
    for work in [
        format!("retexture '{wall}' test/grid64"),
        format!("push '{wall}:+z' 16"),
        format!("remove '{wall}'"),
    ] {
        let ours = edited(&Mod::new(), &base, &[&there, back]);
        assert_ne!(ours, base);
        let theirs = edited(&Mod::new(), &base, &[&work]);
        let trio = Trio::texts(Mod::new(), &base, &ours, &theirs);
        trio.holds(&theirs);
        trio.swapped().holds(&theirs);
    }
}

// Regression: a texture with no file has no size to wrap an offset by, and an
// edit of one read as none.
#[test]
fn an_offset_on_a_texture_with_no_file_is_an_edit() {
    let wall = "brush[0,0,0..16,256,128]";
    let base = edited(
        &Mod::new(),
        &hall(),
        &[&format!("retexture '{wall}' gone/wall")],
    );
    let offset = "face set texture:gone/wall kind:face --all offset=16,0";
    let post = "brush box 900,0,0..916,16,128 --texture test/grid64";
    let wanted = edited(&Mod::new(), &base, &[offset, post]);
    assert_ne!(wanted, edited(&Mod::new(), &base, &[post]));
    trio(&base, &[offset], &[post]).holds(&wanted);
    trio(&base, &[post], &[offset]).holds(&wanted);
}
