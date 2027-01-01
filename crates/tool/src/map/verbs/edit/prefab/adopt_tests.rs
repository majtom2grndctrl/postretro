//! Instances a project's own hand made come under `update-prefabs` with every
//! value they hold, and what the tool made keeps its own rules.
//!
//! See: context/lib/testing_guide.md

use super::place_tests::{MAP, done};
use super::update_tests::{named, rows, update};
use super::values_tests::{commands, protects, run_all};
use crate::map::prefab::test_mod::Mod;
use crate::map::test_maps::{cuboid, entity, map, worldspawn};

pub(super) const GATE: &str = "prefabs/gate.prefab.map";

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

pub(super) fn prefab(parts: &[String]) -> String {
    map(&[&[worldspawn(&[])], parts].concat())
}

/// Every place of an instance in the map: its `--at` and its turn.
const PLACES: [(&str, &str, &str); 3] = [
    ("0,0,0", "0", "west"),
    ("512,0,0", "90", "north"),
    ("0,512,0", "0", "east"),
];

/// A map of gates, each with names of its own.
pub(super) fn placed() -> Mod {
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
pub(super) type Marked = &'static [&'static str];

/// `text` as the project's own script would have written it: every instance
/// named with `stamp`, no label, and no mark but on those `marked`.
pub(super) fn foreign(text: &str, stamp: &str, marked: Marked) -> String {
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
pub(super) fn names(hall: &Mod) -> Vec<String> {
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

    // Or the project gives it that name itself, and makes the file of it.
    let hall = placed();
    let named = looks.replacen("prefab:gate@1", "prefab:gate_wide@1", 1);
    hall.write(MAP, &named);
    assert_eq!(
        hall.alike(MAP),
        ["no usable prefab", "outdated", "outdated"]
    );
    let held = names(&hall);
    label(&hall, "west");
    done(&hall, "extract", &[MAP, "group#1", "--adopt"]);
    assert_eq!(hall.alike(MAP), ["current", "outdated", "outdated"]);
    assert_eq!(names(&hall), held);
    for file in [MAP, "prefabs/gate_wide.prefab.map"] {
        let wide = hall.read(file).matches("wide128x32").count();
        assert_eq!(wide, looks.matches("wide128x32").count(), "{file}");
    }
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
fn of_two_doors_for_one_label_the_reader_says_which_keeps_its_name() {
    let hall = || {
        let hall = twins(["east", "west"]);
        let keys = [
            ("classname", "kinematic_mover"),
            ("label", "leaf"),
            ("name", "leaf"),
            ("path", "other"),
            protects("name"),
        ];
        let solid = cuboid([64.0, 0.0, 0.0], [80.0, 64.0, 96.0], ["grid64"; 6]);
        hall.write(GATE, &prefab(&[entity(1, &keys, &[solid])]));
        hall
    };
    let words = ["gate", MAP, "--overwrite"];
    for (at, [kept, gone]) in [["east", "west"], ["west", "east"]].iter().enumerate() {
        let hall = hall();
        let told = update(&hall, &words);
        for says in [
            "`leaf`",
            "room for 1 of these 2",
            "drops what the others hold",
        ] {
            assert!(told.contains(says), "{says}: {told}");
        }
        assert!(!told.contains("keeps each value"), "{told}");
        let sets = named_in(&told, &["set"]);
        assert_eq!(sets.len(), 2, "{told}");
        run_all(&hall, &sets[at..=at]);
        // One is enough, and the report names what went.
        let told = update(&hall, &words);
        let lost = format!("`name={gone}`, `path=way`, of a `kinematic_mover` with no label");
        assert!(told.contains(&lost), "{lost}: {told}");
        assert_eq!(hall.alike(MAP), ["current"]);
        assert_eq!(
            names(&hall),
            [format!("\"name\" \"{kept}\""), "\"path\" \"other\"".into()]
        );
    }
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
        let words = [&[MAP, "key:name=west_leaf"][..], words].concat();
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

/// The same gates in a second map, and no prefab file: what a project that
/// never had the tool holds.
pub(super) fn project(stamp: &str, marked: Marked) -> Mod {
    let hall = placed();
    let text = foreign(&hall.read(MAP), stamp, marked);
    hall.write(MAP, &text);
    hall.write(YARD, &text);
    std::fs::remove_file(hall.path(GATE)).expect("removes");
    hall
}

/// Each command `told` prints of `verbs`, with a path, in order.
pub(super) fn named_in(told: &str, verbs: &[&str]) -> Vec<Vec<String>> {
    let mut ways = commands(told);
    ways.retain(|way| way.len() > 1 && verbs.contains(&way[0].as_str()));
    ways
}

/// Label the parts of the gate `own`.
fn label(hall: &Mod, own: &str) {
    for part in ["leaf", "shut", "open"] {
        let named = format!("key:name={own}_{part}");
        done(hall, "set", &[MAP, &named, &format!("label={part}")]);
    }
}

/// Label the parts of the gate `own`, then `extract --adopt` it. Returns what
/// the run said.
pub(super) fn adopt(hall: &Mod, own: &str) -> String {
    label(hall, own);
    let at = PLACES.iter().position(|place| place.2 == own);
    let group = named(hall, "prefab:gate").remove(at.expect("a gate"));
    done(hall, "extract", &[MAP, &group, "--adopt"])
}

pub(super) const YARD: &str = "maps/yard.map";

/// A map with no version, and no label: a new one goes last in its entity.
fn plain(text: &str) -> String {
    let lines = text.lines().filter(|line| !line.starts_with("\"label\" "));
    let lines = lines.map(|line| match line.split_once("prefab:gate@") {
        Some((before, _)) => format!("{before}prefab:gate\""),
        None => line.to_string(),
    });
    lines.collect::<Vec<String>>().join("\n")
}

#[test]
fn a_project_adopts_its_own_instances_with_every_name_kept() {
    // The one the file is made from marks its keys; of the rest some do.
    let marks: [Marked; 3] = [
        &["leaf", "shut", "open"],
        &["west_", "north_leaf"],
        &["north_"],
    ];
    for (marked, own) in marks.into_iter().zip(["west", "west", "north"]) {
        for stamp in ["@1", "@27", ""] {
            let hall = project(stamp, marked);
            let held = names(&hall);
            let yard = hall.read(YARD);
            let told = adopt(&hall, own);
            assert_eq!(hall.read(YARD), yard, "{told}");
            assert_eq!(names(&hall), held, "{told}");
            let current = hall
                .alike(MAP)
                .iter()
                .filter(|state| *state == "current")
                .count();
            assert_eq!(current, 1, "{told}");

            let update = named_in(&told, &["update-prefabs"]);
            assert_eq!(update.len(), 1, "{told}");
            assert!(!update[0].contains(&"--overwrite".to_string()));
            run_all(&hall, &update);
            for file in [MAP, YARD] {
                assert_eq!(hall.alike(file), ["current"; 3], "{marked:?} {stamp:?}");
                // Where they stood, as `place` puts them.
                if own == "west" {
                    assert_eq!(plain(&hall.read(file)), plain(&placed().read(MAP)));
                }
            }
            assert_eq!(names(&hall), held, "{marked:?} {stamp:?}");
        }
    }
}

/// Each command that meets the missing file, as one names `gate`, the status
/// it gives, and the map whose instance it names: its own where it holds one.
/// A `check` that has no compiler, as here, gives 2.
type Meets = (&'static str, Vec<&'static str>, i32, &'static str);

fn over_the_missing() -> [Meets; 4] {
    let wall = vec![YARD, "group:wall", "--name", "gate", "--pivot", "0,0,0"];
    [
        ("check", vec![MAP], 2, MAP),
        ("update-prefabs", vec!["gate", "maps/"], 0, MAP),
        ("place", vec![YARD, "gate", "--at", "0,2048,0"], 1, MAP),
        ("extract", wall, 1, YARD),
    ]
}

#[test]
fn each_command_over_a_missing_file_names_git_then_an_adopt_that_works() {
    for (verb, words, code, own) in over_the_missing() {
        let hall = project("@1", &["west", "north", "east"]);
        for part in ["leaf", "shut", "open"] {
            let named = format!("key:name=west_{part}");
            done(&hall, "set", &[own, &named, &format!("label={part}")]);
        }
        done(
            &hall,
            "clone",
            &[own, "group#1", "--by", "0,1024,0", "--linked"],
        );
        let light = ["light", "--origin", "0,2048,0", "light=300", "label=plain"];
        done(
            &hall,
            "add",
            &[&[YARD][..], &light, &["_falloff_range=64"]].concat(),
        );
        done(&hall, "group", &[YARD, "label:plain", "--name", "wall"]);
        let maps = || [hall.read(MAP), hall.read(YARD)];
        let before = maps();

        let output = hall.run(verb, &words);
        assert_eq!(output.code, code, "{verb}: {output:?}");
        assert_eq!(maps(), before, "{verb}");
        assert!(!hall.path(GATE).exists(), "{verb}");
        let told = [output.stdout, output.stderr].concat();
        let adopts = named_in(&told, &["extract"]);
        let adopts = adopts.iter().filter(|way| way[3..] == ["--adopt"]);
        let adopts: Vec<_> = adopts.collect();
        assert!(!adopts.is_empty(), "{verb}: {told}");
        let (git, adopt) = (told.find("from git"), told.find("--adopt`"));
        assert!(git.is_some() && git < adopt, "{verb}: {told}");

        let adopt: Vec<&str> = adopts[0].iter().map(String::as_str).collect();
        let told = done(&hall, adopt[0], &adopt[1..]);
        let paths = hall.path("maps");
        for says in [
            "the pivot of prefab `gate` is where the instance had it, at 0,0,0 in the map",
            &format!("`update-prefabs gate {}` brings", paths.display()),
            "the other instances of `gate` to it, in 2 maps",
        ] {
            assert!(told.contains(says), "{says}: {told}");
        }
        assert!(hall.path(GATE).is_file());
        // The names of the instance and of its copy, and no other byte.
        for ((file, was), is) in [MAP, YARD].into_iter().zip(&before).zip(maps()) {
            let lines = was.lines().zip(is.lines());
            let changed: Vec<_> = lines.filter(|(was, is)| was != is).collect();
            assert_eq!(was.lines().count(), is.lines().count(), "{verb}");
            let count = if file == own { 2 } else { 0 };
            assert_eq!(changed.len(), count, "{verb} {file}: {changed:?}");
            for (was, is) in changed {
                assert_eq!(was, "\"_tb_name\" \"prefab:gate@1\"");
                assert!(is.starts_with("\"_tb_name\" \"prefab:gate@a"), "{is}");
            }
        }
        let mut states = hall.alike(own);
        states.sort_unstable();
        assert_eq!(states, ["current", "current", "outdated", "outdated"]);
    }
}

#[test]
fn an_adopt_says_how_far_the_pivot_lies() {
    // As TrenchBroom leaves a group it made: no place of its own, so the
    // map's origin is the pivot.
    let hall = project("@1", &["west", "north", "east"]);
    let text = hall.read(MAP);
    let own = "\"_tb_transformation\" \"1 0 0 0 0 1 0 512 0 0 1 0 0 0 0 1\"\n";
    assert!(text.contains(own), "{text}");
    hall.write(MAP, &text.replace(own, ""));
    let told = adopt(&hall, "east");
    let group = named(&hall, "prefab:gate").remove(2);
    let says = format!(
        "at 0,0,0 in the map, 512 units outside '{group}', which spans 0,512,0..16,576,144; \
         `place` puts that point at its --at"
    );
    assert!(told.contains(&says), "{says}: {told}");
    assert!(hall.read(GATE).contains("( 0 512 0 )"));
    assert_eq!(hall.alike(MAP)[2], "current");

    // The only one there is: nothing is left to bring to it.
    let hall = project("@1", &["west"]);
    std::fs::remove_file(hall.path(YARD)).expect("removes");
    for group in named(&hall, "prefab:gate").iter().skip(1).rev() {
        done(&hall, "remove", &[MAP, group]);
    }
    let told = adopt(&hall, "west");
    assert!(!told.contains("update-prefabs"), "{told}");
    assert_eq!(hall.alike(MAP), ["current"]);
}

#[test]
fn what_adopt_refuses_writes_nothing() {
    let refused = |hall: &Mod, words: &[&str], code: i32| {
        let before = (hall.read(MAP), hall.path(GATE).is_file());
        let output = hall.run("extract", words);
        assert_eq!(output.code, code, "{words:?}: {output:?}");
        assert_eq!((hall.read(MAP), hall.path(GATE).is_file()), before);
        output.stderr
    };
    let hall = project("@1", &["west", "north", "east"]);
    let west = named(&hall, "prefab:gate").remove(0);
    let adopt = [MAP, &west, "--adopt"];

    // Each part with a protected key and no label, and each `set` once.
    let told = refused(&hall, &adopt, 1);
    let sets = named_in(&told.replace("<name>", "part"), &["set"]);
    assert_eq!(sets.len(), 3, "{told}");
    for (at, mut set) in sets.into_iter().enumerate() {
        assert_eq!(set.pop().as_deref(), Some("label=part"), "{told}");
        set.push(format!("label=part_{at}"));
        run_all(&hall, &[set]);
    }

    for beside in [
        &["--name", "gate"][..],
        &["--pivot", "0,0,0"],
        &["--name", "gate", "--pivot", "0,0,0"],
        &["--overwrite"],
    ] {
        let told = refused(&hall, &[&adopt[..], beside].concat(), 2);
        assert!(told.contains("--adopt"), "{told}");
    }

    let words = [&adopt[..], &["--dry-run"]].concat();
    let text = hall.read(MAP);
    let told = done(&hall, "extract", &words);
    assert!(told.contains("the pivot of prefab `gate`"), "{told}");
    assert_eq!(hall.read(MAP), text);
    assert!(!hall.path("prefabs/gate.prefab.map").exists());

    done(&hall, "extract", &adopt);
    let told = refused(&hall, &adopt, 1);
    assert!(told.contains("prefab `gate` has its file"), "{told}");
    done(&hall, "group", &[MAP, "--name", "plain"]);
    let told = refused(&hall, &[MAP, "group:plain", "--adopt"], 1);
    assert!(told.contains("is no prefab instance"), "{told}");
}
