//! The facing a rotate or mirror of a member leaves its copies in the other
//! linked instances: the source's carried, unless a copy protects the key.
//!
//! See: context/lib/testing_guide.md

use std::f64::consts::FRAC_PI_2;

use glam::{DMat3, DVec3};

use super::face_carry_tests::in_mod;
use super::link_fixture::{Placed, about, mirror, quarter, rooms, still};
use super::linked_tests::proves;
use super::tests::Bench;
use super::turn_tests::{group, notes, ok, value};
use crate::map::edit::facing::carried_origin;
use crate::map::style::origin_value;
use crate::map::test_maps::{entity, parse, plain};

const PROTECTED: (&str, &str) = ("_tb_protected_properties", "angle");
const PICKED: (&str, &str) = ("label", "pick");

type Keys = Vec<(&'static str, &'static str)>;

fn placements() -> [Placed; 2] {
    [quarter(), mirror()]
}

/// The instance's room, which proves the placements.
fn floor() -> [String; 1] {
    [plain([0.0; 3], [64.0, 32.0, 16.0])]
}

/// Three instances, unturned, a quarter turn and mirrored, each with a
/// `player_spawn` holding `keys` of its own.
fn spawns(keys: &[Keys; 3]) -> String {
    let member = |at: usize, placed: Placed| {
        let origin = DVec3::new(16.0, 8.0, 24.0);
        let origin = carried_origin(&placed.motion(), "player_spawn", origin).expect("a class");
        let (origin, id) = (origin_value(origin), (at + 1).to_string());
        let mut all = vec![("classname", "player_spawn"), ("origin", origin.as_str())];
        all.extend(&keys[at]);
        all.push(("_tb_group", id.as_str()));
        entity(4 + at, &all, &[])
    };
    placed_members(member)
}

/// As [`spawns`], of a `kinematic_mover` with two brushes.
fn doors(keys: &[Keys; 3]) -> String {
    let member = |at: usize, placed: Placed| {
        let leaves = [
            plain([128.0, 0.0, 0.0], [144.0, 16.0, 48.0]),
            plain([144.0, 0.0, 0.0], [160.0, 16.0, 48.0]),
        ];
        let id = (at + 1).to_string();
        let mut all = vec![("classname", "kinematic_mover")];
        all.extend(&keys[at]);
        all.push(("_tb_group", id.as_str()));
        entity(4 + at, &all, &leaves.map(|leaf| placed.brush(&leaf)))
    };
    placed_members(member)
}

fn placed_members(member: impl Fn(usize, Placed) -> String) -> String {
    let stands = [still(), quarter(), mirror()];
    let members: Vec<String> = (0..3).map(|at| member(at, stands[at])).collect();
    let text = rooms(&floor(), &[], &placements(), &members);
    assert!(proves(&text));
    text
}

/// What `key` holds on the member of each instance.
fn held(text: &str, key: &str) -> [Option<String>; 3] {
    [4, 5, 6].map(|at| value(text, at, key))
}

fn some(values: [&str; 3]) -> [Option<String>; 3] {
    values.map(|value| Some(value.to_string()))
}

/// The map `verb` leaves of `text`, and what it notes.
fn run(text: &str, verb: &str, args: &[&str]) -> (String, Vec<String>) {
    let (_root, bench) = in_mod(text, &["wall"]);
    let output = bench.run(verb, &[args, &["--json"]].concat());
    ok(&output);
    let after = bench.text();
    assert!(proves(&after), "{verb} {args:?}: {after}");
    (after, notes(&output))
}

fn sync_notes(notes: &[String]) -> Vec<&String> {
    let synced = |note: &&String| note.contains("this linked copy");
    notes.iter().filter(synced).collect()
}

/// Each instance's facing as TrenchBroom's next sync would leave it, not
/// the copy's own turned.
#[test]
fn a_turned_member_gives_every_copy_its_facing() {
    let cases = [
        // 30 goes to 120, and that to 210 and 60 in the other frames.
        ("rotate", "90", ["120", "210", "60"]),
        ("mirror", "x", ["150", "240", "30"]),
    ];
    let leading = vec![("angle", "30"), PICKED];
    let differing = [leading, vec![("angle", "10")], vec![("angle", "150")]];
    for text in [spawns(&differing), doors(&differing)] {
        for (verb, last, angles) in cases {
            let (after, notes) = run(&text, verb, &["label:pick", last]);
            assert_eq!(held(&after, "angle"), some(angles), "{verb}: {after}");
            // The mirrored copy held what a sync writes; the turned one did
            // not.
            let notes = sync_notes(&notes);
            assert_eq!(notes.len(), 1, "{notes:?}");
            let now = format!("held 120; it now holds {}, as TrenchBroom", angles[1]);
            assert!(notes[0].contains("held `angle` 10 where"), "{notes:?}");
            assert!(notes[0].contains(&now), "{notes:?}");
        }
    }
}

/// The copy chosen leads, whichever instance it stands in.
#[test]
fn a_member_of_a_turned_instance_leads_from_its_own_frame() {
    let text = spawns(&[
        vec![("angle", "30")],
        vec![("angle", "10"), PICKED],
        vec![("angle", "150")],
    ]);
    let (after, notes) = run(&text, "rotate", &["label:pick", "90"]);
    assert_eq!(held(&after, "angle"), some(["10", "100", "170"]));
    assert_eq!(sync_notes(&notes).len(), 2, "{notes:?}");
}

/// A key any copy protects changes only on what the user chose, each from
/// its own value.
#[test]
fn a_protected_facing_turns_only_where_it_was_chosen() {
    let alone = [
        vec![("angle", "30"), PICKED],
        vec![("angle", "10"), PROTECTED],
        vec![("angle", "77")],
    ];
    let mut both = alone.clone();
    both[1].push(PICKED);
    for (keys, verb, last, angles) in [
        (&alone, "rotate", "90", ["120", "10", "77"]),
        (&alone, "mirror", "x", ["150", "10", "77"]),
        (&both, "rotate", "90", ["120", "100", "77"]),
        // `mirror x` flips y in the quarter turn's frame.
        (&both, "mirror", "x", ["150", "350", "77"]),
    ] {
        for text in [spawns(keys), doors(keys)] {
            let (after, notes) = run(&text, verb, &["--all", "label:pick", last]);
            assert_eq!(held(&after, "angle"), some(angles), "{verb}: {after}");
            assert!(sync_notes(&notes).is_empty(), "{notes:?}");
        }
    }
}

/// Choosing every brush of a copy chooses the copy.
#[test]
fn a_protected_door_chosen_by_its_brushes_turns_its_own_facing() {
    let text = doors(&[
        vec![("angle", "30")],
        vec![("angle", "10"), PROTECTED],
        vec![("angle", "77")],
    ]);
    // The doors of the first two instances.
    let brushes = ["--all", "kind:brush", "bounds:120,-10,-10..520,170,60"];
    let bounded = |last| [&brushes[..], &[last, "--about", "0,0,0"]].concat();
    let (after, _) = run(&text, "rotate", &bounded("90"));
    assert_eq!(held(&after, "angle"), some(["120", "100", "77"]), "{after}");
}

/// The source holds `angle`, one copy `mangle`: TrenchBroom's sync leaves
/// that copy the source's keys, so its own does not go on facing elsewhere.
#[test]
fn a_copy_facing_by_another_key_takes_the_sources() {
    let text = spawns(&[
        vec![("angle", "30"), PICKED],
        vec![("mangle", "0 45 0")],
        vec![("angle", "150")],
    ]);
    let (after, notes) = run(&text, "rotate", &["label:pick", "90"]);
    assert_eq!(held(&after, "angle"), some(["120", "210", "60"]));
    assert_eq!(held(&after, "mangle"), [None, None, None]);
    assert_eq!(sync_notes(&notes).len(), 2, "{notes:?}");

    // Every one of them, a value no turn can carry included.
    for own in [
        vec![("angles", "0 10 0"), ("mangle", "0 45 0")],
        vec![("mangle", "nan 0 0")],
    ] {
        let text = spawns(&[vec![("angle", "30"), PICKED], own, vec![("angle", "150")]]);
        let (after, _) = run(&text, "rotate", &["label:pick", "90"]);
        assert_eq!(held(&after, "angle"), some(["120", "210", "60"]));
        assert_eq!(held(&after, "angles"), [None, None, None]);
        assert_eq!(held(&after, "mangle"), [None, None, None]);
    }
}

// Regression: a copy of a light with no facing kept, of several facing keys
// of its own, all but the one it turned by, and then faced by another.
#[test]
fn a_copy_of_a_member_with_no_facing_loses_every_facing() {
    let lights = |own: &[(&'static str, &'static str)]| {
        placed_members(|at, placed| {
            let origin = placed.motion().point(DVec3::new(16.0, 8.0, 24.0));
            let (origin, id) = (origin_value(origin), (at + 1).to_string());
            let mut all = vec![("classname", "light"), ("origin", origin.as_str())];
            all.extend([vec![PICKED], own.to_vec(), vec![]][at].iter());
            all.push(("_tb_group", id.as_str()));
            entity(4 + at, &all, &[])
        })
    };
    for own in [
        &[("angles", "0 10 0"), ("mangle", "0 45 0")][..],
        &[("angle", "10"), ("mangle", "90 0 0")],
        &[("mangle", "nan 0 0")],
    ] {
        let (after, notes) = run(&lights(own), "rotate", &["label:pick", "90"]);
        for key in ["angle", "angles", "mangle"] {
            assert_eq!(held(&after, key), [None, None, None], "{own:?}");
        }
        assert_eq!(sync_notes(&notes).len(), own.len(), "{notes:?}");
    }
}

/// A shift turns no facing, so it carries none: `move` leaves a copy that
/// faces otherwise as it is.
#[test]
fn a_shifted_member_leaves_its_copies_facing_alone() {
    let angles = ["30", "10", "nan"];
    let text = spawns(&[
        vec![("angle", angles[0]), PICKED],
        vec![("angle", angles[1])],
        vec![("angle", angles[2])],
    ]);
    let (after, notes) = run(&text, "move", &["label:pick", "0,8,0"]);
    assert_eq!(held(&after, "angle"), some(angles));
    assert!(notes.is_empty(), "{notes:?}");
}

/// A copy's own facing no turn can carry does not refuse the run that
/// replaces it; the source's does, once, by name.
#[test]
fn a_facing_that_is_not_finite_refuses_only_where_it_leads() {
    let text = spawns(&[
        vec![("angle", "30"), PICKED],
        vec![("angle", "inf")],
        vec![("angle", "150")],
    ]);
    let (after, _) = run(&text, "rotate", &["label:pick", "90"]);
    assert_eq!(held(&after, "angle"), some(["120", "210", "60"]));

    let text = text.replace("\"30\"", "\"nan\"");
    let (_root, bench) = in_mod(&text, &["wall"]);
    let output = bench.run("rotate", &["label:pick", "90"]);
    assert_eq!(output.code, 1, "{output:?}");
    assert_eq!(output.stderr.matches("not finite").count(), 1, "{output:?}");
    assert!(
        output
            .stderr
            .contains("label:pick: its `angle` holds `nan`")
    );
    assert_eq!(bench.text(), text);
    // `set` still replaces it, in every instance.
    ok(&bench.run("set", &["label:pick", "angle=30", "--undeclared"]));
    assert_eq!(held(&bench.text(), "angle"), some(["30", "120", "150"]));
}

/// The member's copy in an instance that goes whole takes the source's
/// facing in the frame as read, then turns with the instance, and the note
/// says where it ends.
#[test]
fn a_copy_in_an_instance_that_also_turns_ends_with_both() {
    let spawn = |number, id: &str, placed: Placed, angle: &str| {
        let origin = DVec3::new(16.0, 8.0, 24.0);
        let origin = carried_origin(&placed.motion(), "player_spawn", origin).expect("a class");
        let keys = [
            ("classname", "player_spawn"),
            ("origin", &origin_value(origin)),
            ("angle", angle),
            ("_tb_group", id),
        ];
        entity(number, &keys, &[])
    };
    let held = [
        group(3, "20", &[], &[]),
        group(4, "11", &[("_tb_group", "1")], &[]),
        spawn(5, "11", still(), "30"),
        group(6, "12", &[("_tb_group", "2")], &[]).replace("lamps", "sub"),
        spawn(7, "12", quarter(), "10"),
    ];
    // `members:lamps` holds the second instance whole and the first's spawn.
    let text = rooms(&floor(), &[], &[quarter()], &held).replace(
        "\"_tb_id\" \"2\"\n",
        "\"_tb_id\" \"2\"\n\"_tb_group\" \"20\"\n",
    );
    assert!(proves(&text));
    let (after, notes) = run(&text, "rotate", &["--all", "members:lamps", "90"]);
    let angles = [5, 7].map(|at| value(&after, at, "angle"));
    assert_eq!(angles, ["120", "300"].map(|angle| Some(angle.to_string())));
    let notes = sync_notes(&notes);
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].contains("it now holds 300"), "{notes:?}");

    // Protected, it turns once, with its instance: `members:lamps` names the
    // copy too, but the instance takes it along.
    let own = "\"angle\" \"10\"\n";
    let protected = format!("{own}\"_tb_protected_properties\" \"angle\"\n");
    let text = text.replace(own, &protected);
    let (after, notes) = run(&text, "rotate", &["--all", "members:lamps", "90"]);
    let angles = [5, 7].map(|at| value(&after, at, "angle"));
    assert_eq!(angles, ["120", "100"].map(|angle| Some(angle.to_string())));
    assert!(sync_notes(&notes).is_empty(), "{notes:?}");
}

/// `clone` copies each key as its source holds it, in every instance.
#[test]
fn a_cloned_member_keeps_each_copys_own_facing() {
    let text = spawns(&[
        vec![("angle", "30"), PICKED],
        vec![("angle", "10")],
        vec![("angle", "77")],
    ]);
    let bench = Bench::new(&text);
    ok(&bench.run("clone", &["label:pick", "--by", "0,0,64"]));
    let mut angles: Vec<String> = parse(&bench.text())
        .entities
        .iter()
        .filter_map(|entity| entity.property("angle").map(str::to_string))
        .collect();
    angles.sort_unstable();
    assert_eq!(angles, ["10", "10", "30", "30", "77", "77"]);
}

// Regression: `set` refused a copy whose frame stands the facing it replaces
// upright, though it carries the new one.
#[test]
fn set_replaces_a_facing_a_copy_cannot_hold() {
    let tipped = about(DMat3::from_rotation_y(FRAC_PI_2), DVec3::ZERO);
    let lamps = [("1", still(), "0"), ("2", tipped, "45")].map(|(id, placed, angle)| {
        let origin = placed.motion().tidy().point(DVec3::new(16.0, 8.0, 24.0));
        let keys = [
            ("classname", "light"),
            ("origin", &origin_value(origin)),
            ("angle", angle),
            ("_tb_group", id),
        ];
        entity(3, &keys, &[])
    });
    let text = rooms(&floor(), &[], &[tipped], &lamps);
    assert!(proves(&text), "{text}");
    let (after, _) = run(&text, "set", &["light@16,8,24", "angle=90", "--undeclared"]);
    let angles = [3, 4].map(|at| value(&after, at, "angle"));
    assert_eq!(angles, ["90", "90"].map(|angle| Some(angle.to_string())));
}
