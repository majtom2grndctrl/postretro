//! The fraction of a facing through every turn the tool makes, and the turns
//! that round or add none.
//!
//! See: context/lib/testing_guide.md

use glam::DVec3;

use super::face_carry_tests::in_mod;
use super::link_fixture::{Placed, mirror, quarter, rooms, still, turned};
use super::linked_tests::proves;
use super::prefab::place_tests::{LAMP, MAP, done, hall};
use super::tests::Bench;
use super::turn_tests::{notes, ok, point, value};
use crate::map::style::origin_value;
use crate::map::test_maps::{entity, map, plain, worldspawn};

/// A light of its own, with `key` at `value`.
fn lit(key: &str, value: &str) -> String {
    map(&[
        worldspawn(&[]),
        point(
            1,
            "light_spot",
            "0 0 0",
            &[(key, value), ("_falloff_range", "256")],
        ),
    ])
}

#[test]
fn quarter_turns_and_mirrors_keep_a_facings_fraction() {
    for (key, held, runs) in [
        (
            "angles",
            "0 87.3 0",
            [
                ("rotate", "90", "0 177.3 0"),
                ("rotate", "180", "0 267.3 0"),
                ("rotate", "270", "0 357.3 0"),
                ("mirror", "x", "0 92.7 0"),
                ("mirror", "y", "0 272.7 0"),
            ],
        ),
        (
            "angles",
            "-12.6 300.05 0.4",
            [
                ("rotate", "90", "-12.6 30.05 0.4"),
                ("rotate", "180", "-12.6 120.05 0.4"),
                ("rotate", "270", "-12.6 210.05 0.4"),
                ("mirror", "x", "-12.6 239.95 -0.4"),
                ("mirror", "y", "-12.6 59.95 -0.4"),
            ],
        ),
        (
            "mangle",
            "87.3 -33.25 0",
            [
                ("rotate", "90", "177.3 -33.25 0"),
                ("rotate", "180", "267.3 -33.25 0"),
                ("rotate", "270", "357.3 -33.25 0"),
                ("mirror", "x", "92.7 -33.25 0"),
                ("mirror", "y", "272.7 -33.25 0"),
            ],
        ),
        (
            "angle",
            "87.3",
            [
                ("rotate", "90", "177.3"),
                ("rotate", "180", "267.3"),
                ("rotate", "270", "357.3"),
                ("mirror", "x", "92.7"),
                ("mirror", "y", "272.7"),
            ],
        ),
    ] {
        for (verb, last, expected) in runs {
            let text = lit(key, held);
            let bench = Bench::new(&text);
            let run = || ok(&bench.run(verb, &["light_spot@0,0,0", last]));
            run();
            let after = value(&bench.text(), 1, key);
            assert_eq!(after.as_deref(), Some(expected), "{verb} {last} {held}");
            let whole = match (verb, last) {
                ("rotate", "180") | ("mirror", _) => 2,
                _ => 4,
            };
            (1..whole).for_each(|_| run());
            assert_eq!(bench.text(), text, "{verb} {last} {whole} times");
        }
        let bench = Bench::new(&lit(key, held));
        for _ in 0..2 {
            ok(&bench.run("mirror", &["light_spot@0,0,0", "z"]));
        }
        let after = value(&bench.text(), 1, key);
        assert_eq!(after.as_deref(), Some(held), "mirror z");
    }
}

/// What `class` holds for each facing key after `verb`.
fn given(class: &str, own: &[(&str, &str)], verb: &str, last: &str) -> Vec<(String, String)> {
    let text = map(&[worldspawn(&[]), point(1, class, "0 0 0", own)]);
    let bench = Bench::new(&text);
    ok(&bench.run(verb, &[&format!("{class}@0,0,0"), last]));
    let text = bench.text();
    let keys = ["angle", "angles", "mangle"].into_iter();
    keys.filter_map(|key| Some((key.to_string(), value(&text, 1, key)?)))
        .collect()
}

#[test]
fn a_turn_adds_a_facing_only_where_the_class_declares_one() {
    for (verb, last) in [("rotate", "90"), ("rotate", "180"), ("mirror", "x")] {
        assert_eq!(given("kinematic_waypoint", &[], verb, last), []);
        assert_eq!(given("player_spawn", &[], verb, last).len(), 1);
    }
    // One TrenchBroom added stays, and turns.
    let held = given("kinematic_waypoint", &[("angle", "90")], "rotate", "90");
    assert_eq!(held, [("angle".to_string(), "180".to_string())]);
}

/// The instance's room, which proves where each stands, with a member of
/// `class` in it: unturned, and at each of `places`.
fn linked(class: &str, places: &[Placed], own: &[&[(&str, &str)]]) -> String {
    let stands = [&[still()], places].concat();
    let members: Vec<String> = stands
        .iter()
        .enumerate()
        .map(|(at, placed)| {
            let origin = placed.point_entity(class, DVec3::new(16.0, 8.0, 24.0));
            let (origin, id) = (origin_value(origin), (at + 1).to_string());
            let mut keys = vec![("classname", class), ("origin", origin.as_str())];
            keys.extend(own[at]);
            keys.push(("_tb_group", id.as_str()));
            entity(8 + at, &keys, &[])
        })
        .collect();
    let floor = [plain([0.0; 3], [64.0, 32.0, 16.0])];
    let text = rooms(&floor, &[], places, &members);
    assert!(proves(&text));
    text
}

fn held(text: &str, key: &str) -> Vec<Option<String>> {
    let entities = crate::map::test_maps::parse(text).entities;
    let inside = entities.iter().filter(|entity| {
        entity.property("_tb_group").is_some() && entity.property("origin").is_some()
    });
    inside
        .map(|entity| entity.property(key).map(str::to_string))
        .collect()
}

/// Exact in a copy a quarter turn on, and as TrenchBroom's own sync leaves it
/// in one at 45 degrees.
#[test]
fn set_gives_a_turned_copy_the_fraction_a_quarter_turn_keeps() {
    let places = [quarter(), turned(45.0, DVec3::new(-512.0, 0.0, 0.0))];
    let own: [&[(&str, &str)]; 3] = [&[("label", "pick"), ("_falloff_range", "256")], &[], &[]];
    let (_root, bench) = in_mod(&linked("light_spot", &places, &own), &["wall"]);
    ok(&bench.run("set", &["label:pick", "angles=0 87.3 0"]));
    let some = |values: [&str; 3]| values.map(|value| Some(value.to_string()));
    let expected = some(["0 87.3 0", "0 177.3 0", "0 132 0"]);
    assert_eq!(held(&bench.text(), "angles"), expected);

    // A copy TrenchBroom's sync rounded since holds no value of its own.
    let text = bench.text().replace("0 177.3 0", "0 177 0");
    let (_root, bench) = in_mod(&text, &["wall"]);
    for (verb, last, angles) in [
        (
            "set",
            "angles=0 40.4 0",
            ["0 40.4 0", "0 130.4 0", "0 85 0"],
        ),
        ("rotate", "90", ["0 130.4 0", "0 220.4 0", "0 175 0"]),
    ] {
        let output = bench.run(verb, &["light_spot@16,8,24", last, "--json"]);
        ok(&output);
        assert_eq!(held(&bench.text(), "angles"), some(angles), "{verb}");
        let notes = notes(&output);
        assert!(
            !notes.iter().any(|note| note.contains("linked copy")),
            "{notes:?}"
        );
    }
}

/// An `angle` TrenchBroom gave a waypoint in one copy alone is no difference.
#[test]
fn a_waypoint_given_an_angle_in_one_copy_keeps_its_link() {
    let angle: &[(&str, &str)] = &[("name", "stop"), ("angle", "90")];
    let plain: &[(&str, &str)] = &[("name", "stop")];
    for own in [
        [plain, angle, plain],
        [angle, plain, plain],
        [plain, angle, angle],
    ] {
        let text = linked("kinematic_waypoint", &[quarter(), mirror()], &own);
        let (_root, bench) = in_mod(&text, &["wall"]);
        let first = "kinematic_waypoint@16,8,24";
        ok(&bench.run("set", &[first, "name=shut"]));
        let had = held(&bench.text(), "angle");
        for (verb, last) in [("rotate", "90"), ("rotate", "270")] {
            let output = bench.run(verb, &[first, last, "--json"]);
            ok(&output);
            let notes = notes(&output);
            assert!(
                !notes.iter().any(|note| note.contains("linked copy")),
                "{notes:?}"
            );
        }
        assert_eq!(held(&bench.text(), "angle"), had, "{own:?}");
        let names = held(&bench.text(), "name");
        assert_eq!(names, vec![Some("shut".to_string()); 3]);
        assert!(proves(&bench.text()));
    }
}

/// Linked groups with no brush are proved by their members, facings too.
#[test]
fn copies_of_waypoints_alone_differ_by_no_angle() {
    let angle: &[(&str, &str)] = &[("angle", "90")];
    for own in [[&[][..], angle], [&[], &[]], [angle, &[]]] {
        let text = linked("kinematic_waypoint", &[quarter()], &own);
        let brushless: Vec<_> = crate::map::test_maps::parse(&text).entities;
        let rows: Vec<String> = brushless
            .iter()
            .enumerate()
            .map(|(at, entity_)| {
                let keys = entity_.properties.iter();
                let keys: Vec<(&str, &str)> = keys
                    .map(|(key, value)| (key.as_str(), value.as_str()))
                    .collect();
                entity(at, &keys, &[])
            })
            .collect();
        let text = map(&rows);
        let bench = Bench::new(&text);
        ok(&bench.run("set", &["kinematic_waypoint@16,8,24", "name=shut"]));
        let checked = bench.run("check", &[]);
        assert!(
            checked.stdout.contains("0 errors, 0 warnings"),
            "{}",
            checked.stdout
        );
    }
}

fn lamp(angles: &str) -> String {
    let keys = [
        ("classname", "light_spot"),
        ("origin", "0 0 16"),
        ("angles", angles),
        ("light", "300"),
        ("_falloff_range", "256"),
    ];
    let waypoint = [("classname", "kinematic_waypoint"), ("origin", "0 32 0")];
    map(&[
        worldspawn(&[]),
        entity(1, &keys, &[]),
        entity(2, &waypoint, &[]),
    ])
}

/// A re-aimed instance saves its fraction in the prefab's own frame, and the
/// map keeps what the author gave it.
#[test]
fn extract_overwrite_turns_a_fraction_back() {
    let hall = hall("valve");
    hall.write(LAMP, &lamp("0 40 0"));
    done(
        &hall,
        "place",
        &[MAP, "lamp", "--at", "64,0,0", "--rotate", "90"],
    );
    done(&hall, "set", &[MAP, "class:light_spot", "angles=0 177.3 0"]);
    done(
        &hall,
        "extract",
        &[MAP, "group:prefab:lamp*", "--overwrite"],
    );
    let line = "\"angles\" \"0 87.3 0\"";
    assert!(hall.read(LAMP).contains(line), "{}", hall.read(LAMP));
    assert!(hall.read(MAP).contains("\"angles\" \"0 177.3 0\""));
    assert_eq!(hall.alike(MAP), ["current"]);
}

/// Neither `place` nor an update gives a waypoint an `angle`, and one it has
/// from TrenchBroom is no edit.
#[test]
fn a_waypoint_in_an_instance_gains_no_angle() {
    let hall = hall("valve");
    hall.write(LAMP, &lamp("0 40 0"));
    for (at, turn) in [("64,0,0", "90"), ("128,0,0", "180")] {
        done(&hall, "place", &[MAP, "lamp", "--at", at, "--rotate", turn]);
    }
    assert!(!hall.read(MAP).contains("\"angle\""));
    hall.write(LAMP, &lamp("0 40 0").replace("300", "310"));
    assert_eq!(hall.alike(MAP), ["outdated"; 2]);
    done(&hall, "update-prefabs", &["lamp", "maps/"]);
    assert_eq!(hall.alike(MAP), ["current"; 2]);
    assert!(!hall.read(MAP).contains("\"angle\""));
    let class = "\"classname\" \"kinematic_waypoint\"\n";
    let given = hall
        .read(MAP)
        .replace(class, &format!("{class}\"angle\" \"90\"\n"));
    hall.write(MAP, &given);
    assert_eq!(hall.alike(MAP), ["current"; 2]);
    hall.write(LAMP, &lamp("0 40 0").replace("300", "320"));
    assert_eq!(hall.alike(MAP), ["outdated"; 2]);
    done(&hall, "update-prefabs", &["lamp", "maps/"]);
    assert_eq!(hall.alike(MAP), ["current"; 2]);
}
