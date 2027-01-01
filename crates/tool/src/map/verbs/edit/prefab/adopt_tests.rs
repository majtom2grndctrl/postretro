//! Instances a project's own hand made come under `update-prefabs` with every
//! value they hold, and what the tool made keeps its own rules.
//!
//! See: context/lib/testing_guide.md

use super::place_tests::{MAP, done};
use super::update_tests::{named, rows, update};
use super::values_tests::{commands, protects, run_all};
use crate::map::prefab::test_mod::Mod;
use crate::map::test_maps::{cuboid, entity, map, worldspawn};

const GATE: &str = "prefabs/gate.prefab.map";

/// The prefab: a door, and the way it goes between two waypoints that differ
/// in name, next and height alone.
fn gate() -> Vec<String> {
    let stop = |name: &str, next: Option<&str>, z: f64| {
        let origin = format!("8 32 {z}");
        let mut keys = vec![
            ("classname", "kinematic_waypoint"),
            ("origin", &origin),
            ("label", name),
            ("name", name),
            ("_tb_protected_properties", "name;next"),
        ];
        keys.extend(next.map(|next| ("next", next)));
        entity(1, &keys, &[])
    };
    let door = [
        ("classname", "kinematic_mover"),
        ("label", "leaf"),
        ("name", "leaf"),
        ("path", "shut"),
        protects("name;path"),
    ];
    let solid = cuboid([0.0; 3], [16.0, 64.0, 96.0], ["grid64"; 6]);
    vec![
        entity(1, &door, &[solid]),
        stop("shut", Some("open"), 48.0),
        stop("open", None, 144.0),
    ]
}

fn prefab(parts: &[String]) -> String {
    map(&[&[worldspawn(&[])], parts].concat())
}

/// Every place of an instance in the map: its `--at` and its turn.
const PLACES: [(&str, &str, &str); 3] = [
    ("0,0,0", "0", "west"),
    ("512,0,0", "90", "north"),
    ("0,512,0", "0", "east"),
];

/// A map of gates, each with names of its own.
fn placed() -> Mod {
    let hall = Mod::new();
    hall.write(GATE, &prefab(&gate()));
    hall.write(MAP, &map(&[worldspawn(&[])]));
    for (at, turn, own) in PLACES {
        let values = [
            format!("leaf.name={own}_leaf"),
            format!("leaf.path={own}_shut"),
            format!("shut.name={own}_shut"),
            format!("shut.next={own}_open"),
            format!("open.name={own}_open"),
        ];
        let mut words = vec![MAP, "gate", "--at", at, "--rotate", turn];
        words.extend(values.iter().map(String::as_str));
        done(&hall, "place", &words);
    }
    hall
}

/// What marks the keys a gate protects are left, by the names of its parts.
type Marked = &'static [&'static str];

/// `text` as the project's own script would have written it: every instance
/// named with `stamp`, no label, and no mark but on those `marked`.
fn foreign(text: &str, stamp: &str, marked: Marked) -> String {
    let objects = text.split_inclusive("\n}\n");
    let object = |object: &str| {
        let marked = marked.iter().any(|name| object.contains(name));
        let lines = object.split_inclusive('\n');
        let kept = lines.filter(|line| {
            let label = line.starts_with("\"label\"");
            let mark = line.starts_with("\"_tb_protected_properties\"");
            !(label || mark && !marked)
        });
        let name = |line: &str| match line.split_once("\"prefab:gate@") {
            Some((key, _)) => format!("{key}\"prefab:gate{stamp}\"\n"),
            None => line.to_string(),
        };
        kept.map(name).collect::<String>()
    };
    objects.map(object).collect()
}

/// Each line of the map that states a name, a path or a next, sorted.
fn names(hall: &Mod) -> Vec<String> {
    let text = hall.read(MAP);
    let own = |line: &&str| {
        ["\"name\"", "\"path\"", "\"next\""]
            .iter()
            .any(|key| line.starts_with(key))
    };
    let mut names: Vec<String> = text.lines().filter(own).map(str::to_string).collect();
    names.sort_unstable();
    names
}

/// Every mark, none, and of two doors' waypoints one each.
const MARKS: [Marked; 4] = [
    &["leaf", "shut", "open"],
    &[],
    &["west_shut\"\n", "north_open\"\n"],
    &["_leaf"],
];

#[test]
fn a_projects_own_instances_update_with_every_name_kept() {
    for marked in MARKS {
        for stamp in ["@1", "@27", ""] {
            let hall = placed();
            let text = hall.read(MAP);
            let held = names(&hall);
            hall.write(MAP, &foreign(&text, stamp, marked));
            assert_eq!(hall.alike(MAP), ["outdated"; 3], "{marked:?} {stamp:?}");
            let told = update(&hall, &["gate", MAP]);
            assert!(!told.contains("not kept"), "{told}");
            assert!(!told.contains("own to give now"), "{told}");
            assert_eq!(names(&hall), held, "{marked:?} {stamp:?}");
            assert_eq!(hall.alike(MAP), ["current"; 3]);
            assert_eq!(hall.read(MAP), text, "where they stood, as placed");
        }
    }
}

#[test]
fn a_waypoint_with_no_next_goes_on_without_one() {
    let hall = placed();
    done(&hall, "set", &[GATE, "label:open", "next=shut"]);
    let text = foreign(&hall.read(MAP), "@1", &[]);
    hall.write(MAP, &text);
    update(&hall, &["gate", MAP]);
    assert_eq!(hall.alike(MAP), ["current"; 3]);
    let nexts = hall.read(MAP).matches("\"next\"").count();
    assert_eq!(nexts, 3, "{}", hall.read(MAP));
}

#[test]
fn beside_a_prefab_that_changed_they_are_edited() {
    let crate_ = cuboid([64.0, 0.0, 0.0], [80.0, 16.0, 16.0], ["grid64"; 6]);
    let bigger = || map(&[&[worldspawn(std::slice::from_ref(&crate_))], &gate()[..]].concat());
    let hall = placed();
    let held = names(&hall);
    hall.write(MAP, &foreign(&hall.read(MAP), "@1", &["_leaf"]));
    hall.write(GATE, &bigger());
    assert_eq!(hall.alike(MAP), ["edited"; 3]);
    let told = update(&hall, &["gate", MAP, "--overwrite"]);
    assert!(!told.contains("not kept"), "{told}");
    assert_eq!(names(&hall), held);
    assert_eq!(hall.alike(MAP), ["current"; 3]);

    // One brush more, or a label of its own.
    let hall = placed();
    hall.write(GATE, &bigger());
    update(&hall, &["gate", MAP]);
    let text = foreign(&hall.read(MAP), "@1", &[]);
    hall.write(GATE, &prefab(&gate()));
    hall.write(MAP, &text);
    assert_eq!(hall.alike(MAP), ["edited"; 3]);
    hall.write(GATE, &bigger());
    assert_eq!(hall.alike(MAP), ["outdated"; 3]);
    let labelled = "\"label\" \"flap\"\n\"name\" \"west_leaf\"";
    hall.write(MAP, &text.replace("\"name\" \"west_leaf\"", labelled));
    assert_eq!(hall.alike(MAP), ["edited", "outdated", "outdated"]);
}

#[test]
fn another_look_under_one_number_stays_as_it_is() {
    let hall = placed();
    let text = foreign(&hall.read(MAP), "@1", &["leaf", "shut", "open"]);
    let group = text.find("west_leaf").expect("the first gate");
    let (own, rest) = text.split_at(group);
    let (west, rest) = rest.split_once("\n}\n").expect("its end");
    let looks = format!("{own}{}\n}}\n{rest}", west.replace("grid64", "wide128x32"));
    hall.write(MAP, &looks);
    assert_eq!(hall.alike(MAP), ["edited", "outdated", "outdated"]);
    let told = update(&hall, &["gate", MAP]);
    assert_eq!(hall.alike(MAP), ["edited", "current", "current"]);
    assert!(hall.read(MAP).contains("wide128x32"));
    let at = |says: &str| told.find(says).unwrap_or_else(|| panic!("{says}: {told}"));
    let look = at("the texture `wide128x32`");
    // A protected key of an entity with no label is in the way of a save.
    let keep = at("label=<name>");
    let drop = at("--overwrite` drops");
    assert!(look < keep && keep < drop, "{told}");

    let labels = [
        ("kinematic_mover", "leaf"),
        ("name:west_shut", "shut"),
        ("name:west_open", "open"),
    ];
    let gate = named(&hall, "prefab:gate").remove(0);
    for (part, label) in labels {
        let part = part
            .replace("name:", "key:name=")
            .replace("kinematic_mover", "class:kinematic_mover");
        let part = format!("{gate}/{part}");
        done(&hall, "set", &[MAP, &part, &format!("label={label}")]);
    }
    let told = update(&hall, &["gate", MAP]);
    let keep = told
        .find("--name <new name>")
        .unwrap_or_else(|| panic!("{told}"));
    assert!(told.find("the texture `wide128x32`") < Some(keep), "{told}");
    assert!(Some(keep) < told.find("--overwrite` drops"), "{told}");
    let held = names(&hall);
    let ways = commands(&told.replace("<new name>", "gate_wide"));
    let extract: Vec<_> = ways.into_iter().filter(|way| way[0] == "extract").collect();
    run_all(&hall, &extract);
    assert_eq!(hall.alike(MAP), ["current"; 3]);
    assert_eq!(names(&hall), held);
    assert!(hall.read(MAP).contains("wide128x32"));
}

/// Two doors of one class at one place, which differ in their name alone.
fn twins(own: [&str; 2]) -> Mod {
    let hall = Mod::new();
    let door = |label: &str| {
        let keys = [
            ("classname", "kinematic_mover"),
            ("label", label),
            ("name", label),
            ("path", "way"),
            protects("name"),
        ];
        let solid = cuboid([0.0; 3], [16.0, 64.0, 96.0], ["grid64"; 6]);
        entity(1, &keys, &[solid])
    };
    hall.write(GATE, &prefab(&[door("left"), door("right")]));
    hall.write(MAP, &map(&[worldspawn(&[])]));
    let values = [0, 1].map(|at| format!("{}.name={}", ["left", "right"][at], own[at]));
    done(
        &hall,
        "place",
        &[MAP, "gate", "--at", "0,0,0", &values[0], &values[1]],
    );
    hall.write(MAP, &foreign(&hall.read(MAP), "@1", &[]));
    assert_eq!(hall.alike(MAP), ["outdated"]);
    hall
}

#[test]
fn doors_nothing_tells_apart_are_left_until_a_label_does() {
    let hall = twins(["east", "west"]);
    let before = hall.read(MAP);
    let mut told = String::new();
    for words in [&["gate", MAP][..], &["gate", MAP, "--overwrite"]] {
        told = update(&hall, words);
        assert_eq!(hall.read(MAP), before);
        assert_eq!(rows(&hall, words)[0].1, "left");
        for says in ["`name=east`", "`name=west`", "`left` and `right`"] {
            assert!(told.contains(says), "{says}: {told}");
        }
    }
    let gap = "<left or right>";
    let told = told.replacen(gap, "left", 1).replacen(gap, "right", 1);
    let mut sets = commands(&told);
    sets.retain(|way| way[0] == "set");
    assert_eq!(sets.len(), 2, "{told}");
    run_all(&hall, &sets);
    update(&hall, &["gate", MAP]);
    assert_eq!(hall.alike(MAP), ["current"]);
    assert_eq!(
        names(&hall)
            .iter()
            .filter(|name| name.contains("st\""))
            .count(),
        2
    );

    let hall = twins(["same", "same"]);
    update(&hall, &["gate", MAP]);
    assert_eq!(hall.alike(MAP), ["current"]);
}

#[test]
fn a_door_at_one_place_with_the_keys_of_another_is_left() {
    let hall = Mod::new();
    let door = |label: &str, x: f64, speed: &str| {
        let keys = [
            ("classname", "kinematic_mover"),
            ("label", label),
            ("name", label),
            ("speed", speed),
            protects("name"),
        ];
        let solid = cuboid([x, 0.0, 0.0], [x + 16.0, 64.0, 96.0], ["grid64"; 6]);
        entity(1, &keys, &[solid])
    };
    hall.write(
        GATE,
        &prefab(&[door("left", 0.0, "64"), door("right", 64.0, "128")]),
    );
    hall.write(MAP, &map(&[worldspawn(&[])]));
    done(
        &hall,
        "place",
        &[
            MAP,
            "gate",
            "--at",
            "0,0,0",
            "left.name=east",
            "right.name=west",
        ],
    );
    // The speeds trade places.
    let text = foreign(&hall.read(MAP), "@1", &[]);
    let text = text.replace("\"speed\" \"64\"", "\"speed\" \"1\"");
    let text = text.replace("\"speed\" \"128\"", "\"speed\" \"64\"");
    hall.write(MAP, &text.replace("\"speed\" \"1\"", "\"speed\" \"128\""));
    let before = hall.read(MAP);
    let told = update(&hall, &["gate", MAP, "--overwrite"]);
    assert_eq!(hall.read(MAP), before, "{told}");
    assert!(
        told.contains("`name=east`") && told.contains("`name=west`"),
        "{told}"
    );
}

#[test]
fn what_this_tool_made_keeps_its_own_rules() {
    let edit = |verb: &str, words: &[&str]| {
        let hall = placed();
        let words = [&[MAP, "label:leaf & key:name=west_leaf"][..], words].concat();
        let words: Vec<&str> = words
            .iter()
            .map(|word| match *word {
                "label:leaf & key:name=west_leaf" => "key:name=west_leaf",
                word => word,
            })
            .collect();
        done(&hall, verb, &words);
        assert_eq!(hall.alike(MAP)[0], "edited", "{verb} {words:?}");
        let before = hall.read(MAP);
        update(&hall, &["gate", MAP]);
        assert_eq!(hall.read(MAP), before, "{verb} {words:?}");
        let told = update(&hall, &["gate", MAP, "--overwrite"]);
        assert_eq!(hall.alike(MAP), ["current"; 3]);
        (hall, told)
    };
    let (hall, told) = edit("unset", &["label"]);
    assert!(!told.contains("not kept"), "{told}");
    assert!(hall.read(MAP).contains("west_leaf"));

    let (hall, told) = edit("unprotect", &["name"]);
    assert!(
        told.contains("`leaf.name=west_leaf` was not kept"),
        "{told}"
    );
    assert!(!hall.read(MAP).contains("west_leaf"));

    // A value neither protects.
    let (hall, told) = edit("set", &["speed=99"]);
    assert!(told.contains("`leaf.speed=99` was not kept"), "{told}");
    assert!(!hall.read(MAP).contains("\"99\""));
}
