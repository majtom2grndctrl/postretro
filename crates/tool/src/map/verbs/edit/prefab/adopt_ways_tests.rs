//! What the tool says of instances a project's own hand made, and that each
//! way on it names keeps the values it says it does.
//!
//! See: context/lib/testing_guide.md

use super::adopt_tests::{GATE, YARD, adopt, foreign, named_in, names, placed, project};
use super::place_tests::{MAP, done, value};
use super::update_tests::{named, update, vault};
use super::update_ways_tests::{PLACEMENT, scaled, stated};
use super::values_tests::run_all;
use crate::map::prefab::test_mod::Mod;
use crate::map::test_maps::{cuboid, map, worldspawn};

/// What `check` says of the map's instances.
fn checked(hall: &Mod) -> String {
    hall.run("check", &[MAP]).stdout
}

#[test]
fn a_sound_one_in_place_of_a_scaled_one_takes_its_values_unlabelled() {
    let hall = placed();
    let held = names(&hall);
    hall.write(MAP, &foreign(&hall.read(MAP), "@1", &[]));
    stated(&hall, 1, PLACEMENT, scaled);
    let told = update(&hall, &["gate", MAP, "--overwrite"]);
    assert!(told.contains("east_leaf"), "{told}");
    assert!(!told.contains("but for"), "{told}");
    let ways = named_in(&told, &["place", "remove"]);
    assert_eq!(ways.len(), 2, "{told}");
    run_all(&hall, &ways);
    assert_eq!(hall.alike(MAP), ["current"; 3]);
    assert_eq!(names(&hall), held);
}

#[test]
fn a_copy_under_a_name_of_its_own_keeps_what_its_link_does() {
    let hall = placed();
    hall.write(MAP, &foreign(&hall.read(MAP), "@1", &[]));
    let gate = named(&hall, "prefab:gate").remove(0);
    done(
        &hall,
        "clone",
        &[MAP, &gate, "--by", "0,2048,0", "--linked"],
    );
    let text = hall.read(MAP);
    let (before, copy) = text.split_at(text.rfind("prefab:gate@1").expect("the copy"));
    let copy = copy.replace("prefab:gate@1", "hall gate");
    hall.write(
        MAP,
        &(before.to_string() + &copy.replace("west_leaf", "far_leaf")),
    );
    let held = names(&hall);
    assert!(held.iter().any(|name| name.contains("far_leaf")));
    let told = update(&hall, &["gate", MAP, "--overwrite"]);
    assert!(!told.contains("not kept"), "{told}");
    assert_eq!(hall.alike(MAP), ["current"; 4]);
    assert_eq!(names(&hall), held);
}

#[test]
fn an_adopt_names_the_keys_the_others_differ_in() {
    let hall = project("@1", &[]);
    let held = names(&hall);
    let hint = "it protects no key";
    let differ = "others differ from it in `name` of ";
    let told = checked(&hall);
    assert!(told.contains(differ), "{told}");
    let place = hall.run("place", &[YARD, "gate", "--at", "0,4096,0"]);
    assert!(place.stderr.contains(differ), "{place:?}");

    let told = done(&hall, "extract", &[MAP, "group#1", "--adopt"]);
    assert!(
        told.contains("protects no key, so prefab `gate` has no parameter"),
        "{told}"
    );
    // The others read as edited, for the same reason.
    assert_eq!(hall.alike(MAP), ["current", "edited", "edited"]);
    let left = update(&hall, &["gate", MAP]);
    let file = |told: &str| {
        let ways = named_in(told, &["set", "protect"]);
        ways.into_iter()
            .filter(|way| way[1].ends_with(".prefab.map"))
            .collect::<Vec<_>>()
    };
    let mut ways = file(&told);
    let same = &file(&left)[..ways.len()];
    assert!(
        ways.iter()
            .zip(same)
            .all(|(way, other)| way[2..] == other[2..]),
        "{left}"
    );
    for (at, way) in ways.iter_mut().filter(|way| way[0] == "set").enumerate() {
        way[3] = format!("label=part_{at}");
    }
    run_all(&hall, &ways);
    update(&hall, &["gate", "maps/"]);
    for file in [MAP, YARD] {
        assert_eq!(hall.alike(file), ["current"; 3]);
    }
    assert_eq!(names(&hall), held);

    // One that protects all they differ in, and one no other differs from.
    let hall = project("@1", &["west", "north", "east"]);
    let told = [checked(&hall), adopt(&hall, "west")].concat();
    assert!(!told.contains("differ"), "{told}");
    assert!(!told.contains("protects no key"), "{told}");
    for alone in named(&hall, "prefab:gate").iter().skip(1).rev() {
        done(&hall, "remove", &[MAP, alone]);
    }
    std::fs::remove_file(hall.path(YARD)).expect("removes");
    std::fs::remove_file(hall.path(GATE)).expect("removes");
    let gate = named(&hall, "prefab:gate").remove(0);
    done(&hall, "unprotect", &[MAP, "label:leaf", "name"]);
    done(&hall, "unprotect", &[MAP, "label:leaf", "path"]);
    for part in ["shut", "open"] {
        for key in ["name", "next"] {
            done(&hall, "unprotect", &[MAP, &format!("label:{part}"), key]);
        }
    }
    let told = checked(&hall);
    assert!(told.contains(hint), "{told}");
    let told = done(&hall, "extract", &[MAP, &gate, "--adopt"]);
    assert!(
        told.contains("a value of its own for any key reads as edited"),
        "{told}"
    );
}

/// The one `extract --adopt` that `check` names, for every instance.
fn chosen(hall: &Mod) -> Vec<String> {
    let mut ways = named_in(&checked(hall), &["extract"]);
    ways.retain(|way| way[3..] == ["--adopt"]);
    ways.dedup();
    assert_eq!(ways.len(), 1, "{ways:?}");
    ways.remove(0)
}

#[test]
fn an_adopt_named_is_one_that_runs() {
    let gates = || {
        let hall = project("@1", &[]);
        std::fs::remove_file(hall.path(YARD)).expect("removes");
        hall
    };
    // The first stands in a locked region.
    let hall = gates();
    assert_eq!(chosen(&hall)[2], "group#1");
    let near = vault([-32.0; 3], [128.0; 3]);
    hall.write(MAP, &(hall.read(MAP) + &near));
    let way = chosen(&hall);
    assert_eq!(way[2], "group#2");
    run_all(&hall, &[way]);

    // It has a copy that is none.
    let hall = gates();
    done(
        &hall,
        "clone",
        &[MAP, "group#1", "--by", "0,2048,0", "--linked"],
    );
    let text = hall.read(MAP);
    let (before, copy) = text.split_at(text.rfind("prefab:gate@1").expect("the copy"));
    hall.write(
        MAP,
        &(before.to_string() + &copy.replace("grid64", "wide128x32")),
    );
    let way = chosen(&hall);
    assert_eq!(way[2], "group#2");
    run_all(&hall, &[way]);

    // None runs as it stands: the first, with what it says then.
    let hall = gates();
    let all = vault([-4096.0; 3], [4096.0; 3]);
    hall.write(MAP, &(hall.read(MAP) + &all));
    assert_eq!(chosen(&hall)[2], "group#1");
}

#[test]
fn an_adopt_says_what_it_changed_in_a_linked_copy() {
    let hall = project("@1", &[]);
    done(
        &hall,
        "clone",
        &[MAP, "group#1", "--by", "0,2048,0", "--linked"],
    );
    let text = hall.read(MAP);
    let (before, copy) = text.split_at(text.rfind("west_leaf").expect("the copy"));
    hall.write(
        MAP,
        &(before.to_string() + &copy.replacen("west_leaf", "far_leaf", 1)),
    );
    let told = done(&hall, "extract", &[MAP, "group#1", "--adopt"]);
    assert!(
        told.contains("`name=far_leaf` is `west_leaf` now"),
        "{told}"
    );
    assert_eq!(
        value(&hall, MAP, "kinematic_mover", "name")
            .iter()
            .filter(|name| *name == "west_leaf")
            .count(),
        2
    );
}

#[test]
fn an_instance_a_project_made_is_not_told_the_prefab_changed() {
    let hall = placed();
    hall.write(MAP, &foreign(&hall.read(MAP), "@1", &[]));
    let told = checked(&hall);
    assert!(
        told.contains("outdated: no run of this tool made this instance"),
        "{told}"
    );
    assert!(!told.contains("has changed"), "{told}");
}

/// Gates of a project, the last put `at` and given no place.
fn unplaced(at: &str) -> Mod {
    let hall = placed();
    done(
        &hall,
        "place",
        &[MAP, "gate", "--at", at, "leaf.name=far_leaf"],
    );
    let text = foreign(&hall.read(MAP), "@1", &[]);
    let (before, last) = text.split_at(text.rfind("prefab:gate@1").expect("the last"));
    let lines = last.split_inclusive('\n');
    let last = lines.filter(|line| !line.starts_with("\"_tb_transformation\""));
    hall.write(MAP, &(before.to_string() + &last.collect::<String>()));
    hall
}

#[test]
fn one_that_says_no_place_is_moved_by_no_flag() {
    for at in ["0,64,0", "0,2048,0"] {
        let hall = unplaced(at);
        let held = names(&hall);
        assert_eq!(hall.alike(MAP)[3], "edited", "{at}");
        let told = update(&hall, &["gate", MAP, "--overwrite"]);
        assert!(told.contains("has no `_tb_transformation`"), "{told}");
        assert_eq!(hall.alike(MAP)[3], "edited", "{at}");
        assert_eq!(names(&hall), held);
        let ways = named_in(&told, &["place", "remove"]);
        let to = ways[0]
            .iter()
            .position(|word| word == "--at")
            .expect("a place");
        assert_eq!(ways[0][to + 1], at);
        run_all(&hall, &ways);
        assert_eq!(hall.alike(MAP), ["current"; 4]);
        assert_eq!(names(&hall), held);
    }
}

#[test]
fn one_near_the_origin_of_another_shape_is_told_where_a_rebuild_puts_it() {
    let hall = unplaced("0,64,0");
    let crate_ = cuboid([64.0, 0.0, 0.0], [80.0, 16.0, 16.0], ["grid64"; 6]);
    let parts = hall.read(GATE);
    let (_, parts) = parts.split_once("\n}\n").expect("its worldspawn");
    hall.write(GATE, &map(&[worldspawn(&[crate_]), parts.to_string()]));
    let told = checked(&hall);
    assert!(
        told.contains("so a rebuild puts its pivot at the map's origin"),
        "{told}"
    );
    // Off its place, only its labels tell its waypoints apart.
    for part in ["shut", "open"] {
        let label = format!("label={part}");
        done(&hall, "set", &[MAP, &format!("key:name={part}"), &label]);
    }
    update(&hall, &["gate", MAP, "--overwrite"]);
    assert_eq!(hall.alike(MAP), ["current"; 4]);
}
