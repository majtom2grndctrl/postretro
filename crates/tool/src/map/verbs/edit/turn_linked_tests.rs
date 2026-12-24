//! `rotate` and `mirror` on linked groups in turned and mirrored instances:
//! a member lands in every instance's frame, a whole instance goes alone,
//! and the link still proves its instances copies.
//!
//! See: context/lib/testing_guide.md

use glam::DVec3;

use super::face_carry_tests::in_mod;
use super::link_fixture::{
    Placed, assert_moved, mirror, mirror_across, quarter, quarter_about, rooms, turned,
};
use super::linked_tests::proves;
use super::tests::json;
use super::turn_tests::{notes, ok, refuses, value};
use crate::map::edit::facing::carried_origin;
use crate::map::edit::ops::parse_vector;
use crate::map::style::origin_value;
use crate::map::test_maps::{entity, parse, plain};

/// The first instance's room.
fn floor() -> String {
    plain([0.0; 3], [64.0, 32.0, 16.0])
}

/// A `kinematic_mover` of `brushes` in the first instance and in each of
/// `placements`, with no facing key: entities `first..`.
fn doors(first: usize, brushes: &[String], placements: &[Placed]) -> Vec<String> {
    members(
        first,
        &[("classname", "kinematic_mover"), ("label", "door")],
        brushes,
        placements,
    )
}

/// The brush entity `keys` and `brushes` give, as [`doors`] places one.
fn members(
    first: usize,
    keys: &[(&str, &str)],
    brushes: &[String],
    placements: &[Placed],
) -> Vec<String> {
    let still = turned(0.0, DVec3::ZERO);
    std::iter::once(&still)
        .chain(placements)
        .enumerate()
        .map(|(instance, placed)| {
            let id = (instance + 1).to_string();
            let mut keys = keys.to_vec();
            keys.push(("_tb_group", id.as_str()));
            let brushes: Vec<String> = brushes
                .iter()
                .map(|brush| {
                    if instance == 0 {
                        brush.clone()
                    } else {
                        placed.brush(brush)
                    }
                })
                .collect();
            entity(first + instance, &keys, &brushes)
        })
        .collect()
}

/// `text` with its entities after worldspawn in the opposite order.
fn reversed(text: &str) -> String {
    let mut chunks: Vec<&str> = text.split("// entity ").collect();
    chunks[2..].reverse();
    chunks.join("// entity ")
}

/// The document entity of `class` in the group whose `_tb_id` is `group`.
fn member(text: &str, class: &str, group: &str) -> usize {
    let found = |at: &usize| {
        value(text, *at, "classname").as_deref() == Some(class)
            && value(text, *at, "_tb_group").as_deref() == Some(group)
    };
    (0..parse(text).entities.len())
        .find(found)
        .expect("a member")
}

/// The document entity of the group whose `_tb_id` is `id`.
fn instance(text: &str, id: &str) -> usize {
    (0..parse(text).entities.len())
        .find(|&at| value(text, at, "_tb_id").as_deref() == Some(id))
        .expect("a group")
}

fn numbers(text: &str) -> Vec<f64> {
    text.split_whitespace()
        .map(|token| token.parse().expect("a number"))
        .collect()
}

/// `text`'s group `id` stands at `placed`.
fn assert_stands(text: &str, id: &str, placed: Placed) {
    let held = value(text, instance(text, id), "_tb_transformation").expect("a transformation");
    let gaps = numbers(&held)
        .into_iter()
        .zip(numbers(&placed.text()))
        .map(|(held, want)| (held - want).abs())
        .fold(0.0, f64::max);
    assert!(gaps < 1e-9, "{held}\n{}", placed.text());
}

/// What `rotate` and `mirror` do in the tests below, as typed, and as the
/// motion it is.
fn motions() -> [(&'static str, [&'static str; 3], Placed); 5] {
    let turn = quarter_about(DVec3::new(256.0, 8.0, 0.0));
    [
        ("rotate", ["90", "--about", "256,8,0"], turn),
        ("rotate", ["180", "--about", "256,8,0"], turn.after(&turn)),
        ("mirror", ["x", "--about", "256"], mirror_across(0, 256.0)),
        ("mirror", ["y", "--about", "-40"], mirror_across(1, -40.0)),
        ("mirror", ["z", "--about", "4"], mirror_across(2, 4.0)),
    ]
}

/// A member turns and flips in each instance's own frame,
/// beside a quarter turn, a mirror and 30 degrees; a point entity as well.
#[test]
fn mirror_inside_a_link_uses_each_frames_plane() {
    let placements = [
        quarter(),
        mirror(),
        turned(30.0, DVec3::new(0.0, 2048.0, 8.0)),
    ];
    let door = plain([128.0, 0.0, 0.0], [160.0, 16.0, 48.0]);
    let before = rooms(
        &[floor()],
        &[("light", "16 8 8")],
        &placements,
        &doors(9, &[door], &placements),
    );
    assert!(proves(&before));
    for (verb, args, motion) in motions() {
        let (_root, bench) = in_mod(&before, &["wall"]);
        ok(&bench.run(verb, &[&["brush[128,0,0..160,16,48]"], &args[..]].concat()));
        ok(&bench.run(verb, &[&["light@16,8,8"], &args[..]].concat()));
        let after = bench.text();
        assert!(proves(&after), "{verb} {args:?}: {after}");
        let source = member(&before, "kinematic_mover", "1");
        let still = turned(0.0, DVec3::ZERO);
        for (at, placed) in std::iter::once(&still).chain(&placements).enumerate() {
            let id = (at + 1).to_string();
            let copy = member(&after, "kinematic_mover", &id);
            assert_moved((&before, source), (&after, copy), placed.after(&motion));
            let light = value(&after, member(&after, "light", &id), "origin");
            let light = parse_vector(&light.expect("an origin")).expect("a point");
            let want = placed.after(&motion).point(DVec3::new(16.0, 8.0, 8.0));
            assert!(
                light.distance(want) < 1e-2,
                "{verb} {args:?}: {light} {want}"
            );
        }
    }
}

/// The 30 degree copy lands off every grid and still proves; with
/// the member chosen in the 30 degree instance the grid test runs there,
/// where no vertex was on the grid.
#[test]
fn rigid_verbs_land_beside_a_30_degree_instance() {
    let placements = [turned(30.0, DVec3::new(1024.0, 0.0, 0.0)), mirror()];
    let door = plain([128.0, 0.0, 0.0], [160.0, 16.0, 48.0]);
    let before = rooms(
        &[floor()],
        &[],
        &placements,
        &doors(4, &[door], &placements),
    );
    for (verb, last) in [("rotate", "90"), ("mirror", "x"), ("mirror", "z")] {
        let (_root, bench) = in_mod(&before, &["wall"]);
        ok(&bench.run(
            verb,
            &[
                "--all",
                "label:door",
                "bounds:900,-99,-99..1400,999,99",
                last,
            ],
        ));
        let after = bench.text();
        assert_ne!(after, before);
        assert!(proves(&after), "{verb} {last}: {after}");
    }
}

/// Only the selected object's vertices meet the grid; its copy at 30
/// degrees stands off it, before and after.
#[test]
fn rotate_beside_a_30_degree_instance_passes_the_grid() {
    let placements = [turned(30.0, DVec3::new(1024.0, 0.0, 0.0))];
    let before = rooms(&[floor()], &[], &placements, &[]);
    let (_root, bench) = in_mod(&before, &["wall"]);
    let brush = "brush[0,0,0..64,32,16]";
    ok(&bench.run("rotate", &[brush, "90", "--grid", "16"]));
    let after = bench.text();
    assert!(proves(&after), "{after}");
    let motion = quarter_about(DVec3::new(32.0, 16.0, 16.0));
    for (at, placed) in [(1, motion), (2, placements[0].after(&motion))] {
        assert_moved((&before, 1), (&after, at), placed);
    }
    let bench = in_mod(&before, &["wall"]);
    refuses(
        &bench.1,
        "rotate",
        &[brush, "90", "--about", "0.5,0,0"],
        &[brush, "would land on"],
    );
}

/// The default pivot is the centre of the selection as read, a
/// counterpart in a turned instance counted where it stands.
#[test]
fn default_pivot_counts_a_counterpart() {
    let placements = [quarter(), mirror()];
    let before = rooms(&[floor()], &[("light", "16 8 8")], &placements, &[]);
    let (_root, bench) = in_mod(&before, &["wall"]);
    // The lights at 16 8 8 and 504 16 8.
    let output = bench.run(
        "rotate",
        &[
            "--all",
            "class:light",
            "bounds:0,0,0..512,99,99",
            "180",
            "--json",
        ],
    );
    ok(&output);
    assert_eq!(
        notes(&output)[0],
        "turned about 260,12,8 (TrenchBroom's default pivot); --about sets another"
    );
    let after = bench.text();
    assert!(proves(&after));
    let light = |id| value(&after, member(&after, "light", id), "origin").expect("an origin");
    assert_eq!(light("1"), "504 16 8");
    // The first of the two leads: its copy follows, and does not turn again.
    let half = quarter_about(DVec3::new(260.0, 12.0, 8.0));
    let half = half.after(&half);
    for (id, placed) in [("2", quarter()), ("3", mirror())] {
        let want = placed.after(&half).point(DVec3::new(16.0, 8.0, 8.0));
        assert_eq!(light(id), origin_value(want));
    }
}

#[test]
fn rotate_of_a_member_and_its_counterpart_turns_each_once() {
    let placements = [quarter(), mirror()];
    let door = plain([128.0, 0.0, 0.0], [160.0, 16.0, 48.0]);
    let before = rooms(
        &[floor()],
        &[],
        &placements,
        &doors(4, &[door], &placements),
    );
    for (verb, args, motion) in motions() {
        let (_root, both) = in_mod(&before, &["wall"]);
        let output = both.run(
            verb,
            &[&["--all", "label:door"], &args[..], &["--json"]].concat(),
        );
        ok(&output);
        // Once each in the report, a door in every instance.
        let mut changed: Vec<String> = json(&output)["changed"]
            .as_array()
            .expect("a list")
            .iter()
            .filter(|entry| entry["kind"] == "entity")
            .map(|entry| entry["old"].to_string())
            .collect();
        let listed = changed.len();
        changed.sort_unstable();
        changed.dedup();
        assert_eq!((listed, changed.len()), (3, 3), "{changed:?}");
        let after = both.text();
        let source = member(&before, "kinematic_mover", "1");
        let still = turned(0.0, DVec3::ZERO);
        for (id, placed) in [("1", still), ("2", quarter()), ("3", mirror())] {
            let copy = member(&after, "kinematic_mover", id);
            assert_moved((&before, source), (&after, copy), placed.after(&motion));
        }
        assert!(proves(&after), "{verb} {args:?}");
    }
}

/// A whole instance goes alone and its transformation composes; the other
/// instances keep their bytes.
#[test]
fn rotate_whole_instance_or_member() {
    let placements = [quarter(), mirror()];
    let before = rooms(&[floor()], &[("light", "16 8 8")], &placements, &[]);
    for (verb, args, motion) in motions() {
        let (_root, bench) = in_mod(&before, &["wall"]);
        ok(&bench.run(verb, &[&["group#2"], &args[..]].concat()));
        let after = bench.text();
        assert!(proves(&after), "{verb} {args:?}: {after}");
        assert_stands(&after, "2", motion.after(&quarter()));
        assert_moved((&before, 3), (&after, 3), motion);
        let (read, wrote): (Vec<&str>, Vec<&str>) = (
            before.split("// entity ").collect(),
            after.split("// entity ").collect(),
        );
        for at in [1, 2, 3, 6, 7] {
            assert_eq!(read[at], wrote[at], "{verb} {args:?}");
        }

        // The member instead: every instance, and no transformation.
        let (_root, bench) = in_mod(&before, &["wall"]);
        ok(&bench.run(verb, &[&["brush[0,0,0..64,32,16]"], &args[..]].concat()));
        let after = bench.text();
        assert!(proves(&after), "{verb} {args:?}: {after}");
        assert_stands(&after, "2", quarter());
        for (at, placed) in [
            (1, motion),
            (3, quarter().after(&motion)),
            (5, mirror().after(&motion)),
        ] {
            assert_moved((&before, 1), (&after, at), placed);
        }
    }
}

/// A whole instance and members of another, a brush entity and a
/// light. Their copies in the whole instance take the members' motion in the
/// frame as read, then go with the instance, whichever stands first in the
/// file. `members:pick` takes both: the second instance sits in an unlinked
/// group of that name, and the first holds the members in one.
#[test]
fn whole_instance_and_member_turn_once_each_in_either_order() {
    let door = plain([300.0, 0.0, 0.0], [316.0, 16.0, 16.0]);
    let still = turned(0.0, DVec3::ZERO);
    let far = turned(90.0, DVec3::new(-2048.0, 0.0, 0.0));
    let nested = |number: usize, id: &str, name: &str, parent: &[(&str, &str)]| {
        let mut keys = vec![
            ("classname", "func_group"),
            ("_tb_type", "_tb_group"),
            ("_tb_name", name),
            ("_tb_id", id),
        ];
        keys.extend_from_slice(parent);
        entity(number, &keys, &[])
    };
    let origin = DVec3::new(300.0, 8.0, 24.0);
    for placed in [quarter(), mirror_across(0, 512.0)] {
        let mut held = vec![nested(4, "20", "pick", &[])];
        for (at, (stands, name)) in [(still, "pick"), (placed, "sub"), (far, "sub")]
            .into_iter()
            .enumerate()
        {
            let (id, parent) = (format!("1{}", at + 1), (at + 1).to_string());
            let brush = if at == 0 {
                door.clone()
            } else {
                stands.brush(&door)
            };
            let keys = [("classname", "kinematic_mover"), ("_tb_group", id.as_str())];
            let light = origin_value(stands.point(origin));
            let lit = [
                ("classname", "light"),
                ("origin", light.as_str()),
                ("_tb_group", id.as_str()),
            ];
            held.push(nested(5 + 3 * at, &id, name, &[("_tb_group", &parent)]));
            held.push(entity(6 + 3 * at, &keys, &[brush]));
            held.push(entity(7 + 3 * at, &lit, &[]));
        }
        let text = rooms(&[floor()], &[], &[placed, far], &held).replace(
            "\"_tb_id\" \"2\"\n",
            "\"_tb_id\" \"2\"\n\"_tb_group\" \"20\"\n",
        );
        for before in [text.clone(), reversed(&text)] {
            assert!(proves(&before));
            for (verb, args, motion) in motions() {
                let (_root, bench) = in_mod(&before, &["wall"]);
                ok(&bench.run(verb, &[&["--all", "members:pick"], &args[..]].concat()));
                let after = bench.text();
                assert!(proves(&after), "{verb} {args:?}: {after}");
                let whole = motion.after(&placed);
                assert_stands(&after, "2", whole);
                assert_stands(&after, "3", far);
                for (id, inner, stands) in
                    [("1", "11", still), ("2", "12", whole), ("3", "13", far)]
                {
                    let (read, wrote) = (instance(&before, "1"), instance(&after, id));
                    assert_moved((&before, read), (&after, wrote), stands);
                    let read = member(&before, "kinematic_mover", "11");
                    let wrote = member(&after, "kinematic_mover", inner);
                    let carried = stands.after(&motion);
                    assert_moved((&before, read), (&after, wrote), carried);
                    let light = value(&after, member(&after, "light", inner), "origin");
                    assert_eq!(light, Some(origin_value(carried.point(origin))));
                }
            }
        }
    }
}

/// Several regions of one name, one in each instance: `region:<name>` takes
/// them as the counterparts they are, each in its frame.
#[test]
fn rigid_verbs_carry_a_region_of_each_instance_in_its_frame() {
    let placements = [quarter(), mirror()];
    let keys = [("classname", "map_region"), ("name", "vault")];
    let brush = plain([128.0, 0.0, 0.0], [160.0, 16.0, 48.0]);
    let regions = members(4, &keys, &[brush], &placements);
    let before = rooms(&[floor()], &[], &placements, &regions);
    let up = turned(0.0, DVec3::new(0.0, 8.0, 0.0));
    let runs = motions()
        .into_iter()
        .map(|(verb, args, motion)| (verb, args.to_vec(), motion));
    for (verb, args, motion) in runs.chain([("move", vec!["0,8,0"], up)]) {
        let (_root, bench) = in_mod(&before, &["wall"]);
        ok(&bench.run(verb, &[&["--all", "region:vault"], &args[..]].concat()));
        let after = bench.text();
        assert!(proves(&after), "{verb} {args:?}: {after}");
        let source = member(&before, "map_region", "1");
        let still = turned(0.0, DVec3::ZERO);
        for (id, placed) in [("1", still), ("2", quarter()), ("3", mirror())] {
            let copy = member(&after, "map_region", id);
            assert_moved((&before, source), (&after, copy), placed.after(&motion));
        }
    }
}

/// A brush entity whose two brushes go by two motions, one chosen in each
/// of two instances, has no one turn for its facing.
#[test]
fn a_brush_entity_in_two_motions_keeps_its_facing() {
    let placements = [quarter()];
    let brushes = [
        plain([300.0, 0.0, 0.0], [316.0, 16.0, 16.0]),
        plain([200.0, 0.0, 0.0], [216.0, 16.0, 16.0]),
    ];
    let doors = doors(3, &brushes, &placements);
    let doors = [
        doors[0].replace("\"label\"", "\"angle\" \"30\"\n\"label\""),
        doors[1].replace("\"label\"", "\"angle\" \"120\"\n\"label\""),
    ];
    let before = rooms(&[floor()], &[], &placements, &doors);
    assert!(proves(&before));
    let (_root, bench) = in_mod(&before, &["wall"]);
    let brushes = ["--all", "kind:brush", "bounds:290,-10,-10..520,220,30"];
    ok(&bench.run(
        "rotate",
        &[&brushes[..], &["90", "--about", "0,0,0"]].concat(),
    ));
    let after = bench.text();
    assert!(proves(&after), "{after}");
    for (id, angle) in [("1", "30"), ("2", "120")] {
        let door = member(&after, "kinematic_mover", id);
        assert_eq!(value(&after, door, "angle").as_deref(), Some(angle));
    }
}

/// The facing of each copy goes with its frame: a spawn's `angle` beside a
/// quarter turn and a mirror.
#[test]
fn rigid_verbs_turn_a_copys_facing_in_its_frame() {
    let placements = [quarter(), mirror()];
    let spawn = |number: usize, id: &str, placed: Option<Placed>, angle: &str| {
        let origin = DVec3::new(16.0, 8.0, 24.0);
        let origin = placed.map_or(origin, |placed| {
            carried_origin(&placed.motion(), "player_spawn", origin).expect("a class")
        });
        let keys = [
            ("classname", "player_spawn"),
            ("origin", &origin_value(origin)),
            ("angle", angle),
            ("_tb_group", id),
        ];
        entity(number, &keys, &[])
    };
    let spawns = [
        spawn(4, "1", None, "30"),
        spawn(5, "2", Some(quarter()), "120"),
        spawn(6, "3", Some(mirror()), "150"),
    ];
    let before = rooms(&[floor()], &[], &placements, &spawns);
    assert!(proves(&before));
    for (verb, last, angles) in [
        // 30 goes to 120, and that to 210 and 60 in the other frames.
        ("rotate", "90", ["120", "210", "60"]),
        // 30 goes to 150, and that to 240 and 30.
        ("mirror", "x", ["150", "240", "30"]),
    ] {
        let (_root, bench) = in_mod(&before, &["wall"]);
        ok(&bench.run(verb, &["player_spawn@16,8,24", last]));
        let after = bench.text();
        assert!(proves(&after), "{after}");
        for (id, angle) in ["1", "2", "3"].into_iter().zip(angles) {
            let held = value(&after, member(&after, "player_spawn", id), "angle");
            assert_eq!(held.as_deref(), Some(angle), "{verb} in {id}");
        }
    }
}
