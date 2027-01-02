//! `extract`: the prefab it writes, the instances it leaves, both files or
//! neither, and what it takes no word for. `walk_tests` has its refusals.
//!
//! See: context/lib/testing_guide.md

use std::path::Path;

use super::place_tests::{DOOR, LAMP, MAP, done, hall, lamp, links, refused, value};
use super::saved_tests::run_the_update;
use super::update_tests::vault;
use crate::map::document::Document;
use crate::map::prefab::test_mod::{Mod, as_printed, saved_at};
use crate::map::prefab::tests::saved;
use crate::map::save::batch::{AFTER_PLAN, AFTER_WRITE};
use crate::map::test_maps::{entity, plain, set_read_only};
use crate::map::view::View;

pub(super) const NEW: &str = "prefabs/new.prefab.map";
/// The pillar's brush, where it is made.
pub(super) const PILLAR: &str = "brush[16,0,0..48,64,128]";
const YARD: &str = "maps/yard.map";

/// A mod with no prefab, and a map that holds one plain group: a pillar and a
/// lamp, in `format`. The group is `group#1`.
pub(super) fn pillar(format: &str) -> Mod {
    let mod_ = Mod::new();
    let run = |verb: &str, words: &[&str]| done(&mod_, verb, words);
    run("new", &[MAP, "--format", format]);
    let wall = ["16,0,0..48,64,128", "--texture", "test/grid64"];
    run("brush", &[&["box", MAP][..], &wall].concat());
    let light = ["label=bulb", "light=300", "_falloff_range=256"];
    let lamp = [&[MAP, "light", "--origin", "32,96,64"][..], &light].concat();
    run("add", &lamp);
    done(
        &mod_,
        "group",
        &[MAP, PILLAR, "label:bulb", "--name", "pillar"],
    );
    mod_
}

/// The map's `prefab:` groups and the rest, by descriptor, in file order.
fn groups(mod_: &Mod, file: &str) -> Vec<(String, String)> {
    let (_, listed) = mod_.json("ls", &[file]);
    let groups = listed["files"][0]["groups"].as_array().expect("groups");
    let word = |value: &serde_json::Value| value.as_str().expect("a word").to_string();
    groups
        .iter()
        .map(|group| (word(&group["name"]), word(&group["descriptor"])))
        .collect()
}

pub(super) fn named(mod_: &Mod, file: &str, name: &str) -> Vec<String> {
    let groups = groups(mod_, file).into_iter();
    let named = groups.filter(|(held, _)| held == name || held.starts_with(&format!("{name}@")));
    named.map(|(_, descriptor)| descriptor).collect()
}

/// The bounds of every brush and light, as drawn, sorted.
pub(super) fn drawn(mod_: &Mod, file: &str) -> Vec<String> {
    let document = Document::parse(mod_.read(file)).expect("a map");
    let view = View::of(&document);
    let brushes = view.brushes.iter().map(|brush| brush.bounds);
    let entities = view.entities.iter().map(|entity| entity.bounds);
    let mut drawn: Vec<String> = brushes
        .chain(entities)
        .map(|bounds| {
            let round = |at: glam::DVec3| (at * 64.0).round() / 64.0 + 0.0;
            format!("{} {}", round(bounds.min), round(bounds.max))
        })
        .collect();
    drawn.sort_unstable();
    drawn
}

pub(super) const PLAIN: [&str; 6] = [MAP, "group#1", "--name", "new", "--pivot", "32,32,0"];

#[test]
fn extract_makes_every_copy_a_current_instance() {
    for format in ["standard", "valve"] {
        let hall = pillar(format);
        done(
            &hall,
            "clone",
            &[
                MAP, "group#1", "--by", "512,0,0", "--count", "2", "--linked",
            ],
        );
        let copies = named(&hall, MAP, "pillar");
        done(&hall, "rotate", &[MAP, &copies[1], "90"]);
        done(&hall, "mirror", &[MAP, &copies[2], "x"]);
        let copies = named(&hall, MAP, "pillar");
        // One protects a key, and has a value of its own.
        done(
            &hall,
            "protect",
            &[MAP, &format!("{}/label:bulb", copies[1]), "light"],
        );
        done(
            &hall,
            "set",
            &[MAP, &format!("{}/label:bulb", copies[1]), "light=450"],
        );
        let before = drawn(&hall, MAP);

        let told = done(
            &hall,
            "extract",
            &[MAP, &copies[0], "--name", "new", "--pivot", "32,32,0"],
        );
        assert!(told.contains("`place` takes bulb.light=300"), "{told}");
        let wrote = format!("{} and ", as_printed(NEW));
        assert!(told.contains(&wrote), "{told}");
        assert_eq!(hall.alike(MAP), ["current"; 3], "{format}: {told}");
        assert_eq!(drawn(&hall, MAP), before, "{format}");
        assert_eq!(value(&hall, MAP, "light", "light"), ["300", "450", "300"]);
        assert_eq!(value(&hall, NEW, "light", "origin"), ["0 64 64"]);
        assert!(hall.read(NEW).starts_with("// Game: "));

        // `place` at the pivot in another map makes the group again.
        hall.write(
            YARD,
            hall.read(MAP).split("// entity 1").next().expect("a head"),
        );
        done(&hall, "place", &[YARD, "new", "--at", "32,32,0"]);
        assert_eq!(hall.alike(YARD), ["current"]);
        let one = drawn(&hall, YARD);
        assert!(one.iter().all(|held| before.contains(held)), "{one:?}");
        // The next edit reaches every copy: their link holds.
        done(
            &hall,
            "retexture",
            &[
                MAP,
                &format!("{}/kind:brush", named(&hall, MAP, "prefab:new")[0]),
                "test/wide128x32",
            ],
        );
        assert_eq!(hall.read(MAP).matches("test/wide128x32").count(), 18);
    }
}

#[test]
fn a_new_prefab_reads_as_its_instances_do() {
    // The door TrenchBroom saved, made a prefab again.
    for format in ["standard", "valve"] {
        let hall = Mod::new();
        let prefab = saved(&format!("F_door.prefab_{format}"));
        hall.write(DOOR, &prefab);
        for (name, copies) in [
            ("F_door-placed", 1),
            ("F_door-mirror-x", 1),
            ("F_door-rot90", 1),
        ] {
            hall.write(MAP, &saved_at(&format!("{name}_{format}"), &prefab));
            let instance = &named(&hall, MAP, "prefab:door")[0];
            let new = format!("{}-{format}", name.to_lowercase());
            let before = drawn(&hall, MAP);
            done(
                &hall,
                "extract",
                &[MAP, instance, "--name", &new, "--pivot", "256,128,32"],
            );
            assert_eq!(hall.alike(MAP), vec!["current"; copies], "{name} {format}");
            assert_eq!(drawn(&hall, MAP), before, "{name} {format}");
            assert_eq!(hall.read(DOOR), prefab);
            let file = format!("prefabs/{new}.prefab.map");
            let names: Vec<String> = groups(&hall, &file)
                .into_iter()
                .map(|(name, _)| name)
                .collect();
            assert_eq!(names, ["leaf", "knob"]);
        }
    }
}

#[test]
fn overwrite_saves_in_the_prefabs_frame() {
    for format in ["standard", "valve"] {
        let hall = hall(format);
        for (at, turn) in [("0,0,0", "90"), ("0,1024,0", "0")] {
            done(&hall, "place", &[MAP, "lamp", "--at", at, "--rotate", turn]);
        }
        hall.write(YARD, &hall.read(MAP));
        let first = named(&hall, MAP, "prefab:lamp")[0].clone();
        let light = format!("{first}/label:bulb");
        // Nothing to save yet.
        let (lamp, before) = (hall.read(LAMP), hall.read(MAP));
        let told = done(&hall, "extract", &[MAP, &first, "--overwrite"]);
        assert!(told.contains("nothing to save"), "{told}");
        assert_eq!((hall.read(LAMP), hall.read(MAP)), (lamp, before));

        done(&hall, "set", &[MAP, &light, "light=900"]);
        done(&hall, "move", &[MAP, &light, "32,0,0"]);
        done(&hall, "protect", &[MAP, &light, "_falloff_range"]);
        done(&hall, "set", &[MAP, &light, "_falloff_range=99"]);
        let told = done(&hall, "extract", &[MAP, &first, "--overwrite"]);
        assert!(told.contains("spans"), "{told}");
        // Turned back by 90 degrees, and the prefab's own values kept.
        assert_eq!(value(&hall, LAMP, "light", "origin"), ["0 -32 16"]);
        assert_eq!(value(&hall, LAMP, "light", "light"), ["300"]);
        assert_eq!(value(&hall, LAMP, "light", "_falloff_range"), ["256"]);
        assert_eq!(value(&hall, MAP, "light", "light"), ["900", "300"]);
        assert_eq!(value(&hall, MAP, "light", "_falloff_range"), ["99", "256"]);
        // The other stands on a link of its own.
        assert_eq!(hall.alike(MAP), ["current", "outdated"], "{format}: {told}");
        assert_eq!(hall.alike(YARD), ["outdated"; 2]);
        // They update in place, each turned as it stands.
        done(&hall, "update-prefabs", &["lamp", "maps/"]);
        assert_eq!(hall.alike(MAP), ["current"; 2]);
        assert_eq!(hall.alike(YARD), ["current"; 2]);
        let moved = ["32 0 16", "0 992 16"];
        assert_eq!(value(&hall, YARD, "light", "origin"), moved);
        assert_eq!(value(&hall, YARD, "light", "light"), ["300"; 2]);
    }
}

#[test]
fn overwrite_saves_a_group_made_inside_and_a_siblings_parameter() {
    let hall = hall("valve");
    done(&hall, "place", &[MAP, "lamp", "--at", "0,0,0"]);
    let first = named(&hall, MAP, "prefab:lamp")[0].clone();
    let shade = [MAP, "group#1/label:bulb", "--name", "shade"];
    done(&hall, "group", &shade);
    let copy = [MAP, &first, "--by", "512,0,0", "--linked"];
    done(&hall, "clone", &copy);
    let copies = named(&hall, MAP, "prefab:lamp");
    let light = format!("{}/label:bulb", copies[1]);
    done(&hall, "protect", &[MAP, &light, "_falloff_range"]);
    done(&hall, "set", &[MAP, &light, "_falloff_range=99"]);
    done(&hall, "extract", &[MAP, &copies[0], "--overwrite"]);
    assert_eq!(hall.alike(MAP), ["current"; 2]);
    assert_eq!(named(&hall, LAMP, "shade").len(), 1);
    assert_eq!(value(&hall, MAP, "light", "_falloff_range"), ["256", "99"]);
    let (_, inner) = links(&hall, MAP);
    assert_eq!(inner.len(), 2);
    assert_eq!(inner[0], inner[1], "counterparts share a link");
}

#[test]
fn overwrite_leaves_the_prefabs_layers_and_worldspawn() {
    for format in ["standard", "valve"] {
        let hall = Mod::new();
        let prefab = saved(&format!("F_door.prefab-layered_{format}"));
        hall.write(DOOR, &prefab);
        hall.write(MAP, &saved_at(&format!("F_door-placed_{format}"), &prefab));
        let instance = named(&hall, MAP, "prefab:door")[0].clone();
        done(
            &hall,
            "set",
            &[MAP, &format!("{instance}/label:spot"), "light=77"],
        );
        done(&hall, "extract", &[MAP, &instance, "--overwrite"]);
        assert_eq!(hall.alike(MAP), ["current"]);
        let (was, now) = (prefab, hall.read(DOOR));
        for key in ["_tb_layer\"", "\"_tb_id\"", "_tb_linked_group_id"] {
            let lines = |text: &str| -> Vec<String> {
                let mut lines: Vec<String> = text
                    .lines()
                    .filter(|line| line.contains(key))
                    .map(str::to_string)
                    .collect();
                lines.sort_unstable();
                lines
            };
            assert_eq!(lines(&now), lines(&was), "{key} {format}");
        }
        assert!(now.contains("\"message\" \"a door\""));
        assert_eq!(value(&hall, DOOR, "light_spot", "light"), ["77"]);
        let changed = now.lines().filter(|line| !was.contains(line)).count();
        assert!(changed <= 3, "{changed} lines changed:\n{now}");
    }
}

#[test]
fn extract_makes_the_folder_and_a_dry_run_does_not() {
    let hall = pillar("valve");
    std::fs::remove_dir(hall.path("prefabs")).expect("an empty folder");
    let before = hall.read(MAP);
    let told = done(&hall, "extract", &[&PLAIN[..], &["--dry-run"]].concat());
    assert!(told.contains("was not written"), "{told}");
    assert!(!hall.path("prefabs").exists());
    assert_eq!(hall.read(MAP), before);
    let (code, told) = hall.json("extract", &PLAIN);
    assert_eq!(code, 0);
    assert_eq!(told["prefab"]["written"], true);
    let file = told["prefab"]["file"].as_str().expect("a file");
    assert!(Path::new(file).ends_with(NEW), "{file}");
    assert!(hall.path(NEW).is_file());
}

#[test]
fn extract_warns_of_scripts_that_name_the_group() {
    let hall = pillar("valve");
    hall.write("maps/hall.luau", "getMapGroups(\"pillar\")\nlocal x = 1\n");
    done(
        &hall,
        "set",
        &[MAP, "worldspawn", "data_script=hall.luau", "--undeclared"],
    );
    done(&hall, "clone", &[MAP, "group#1", "--by", "512,0,0"]);
    let told = done(&hall, "extract", &PLAIN);
    assert!(
        told.contains("hall.luau:1: getMapGroups(\"pillar\")"),
        "{told}"
    );
    assert!(told.contains("names `pillar`"), "{told}");
    // An instance under a new name.
    hall.write("maps/hall.luau", "\ngetMapGroups(\"new\")\n");
    let instance = named(&hall, MAP, "prefab:new")[0].clone();
    let told = done(
        &hall,
        "extract",
        &[MAP, &instance, "--name", "post", "--pivot", "0,0,0"],
    );
    assert!(told.contains("hall.luau:2: "), "{told}");
    // Its old name is the new one.
    let hall = pillar("valve");
    hall.write("maps/hall.luau", "getMapGroups(\"pillar\")\n");
    done(
        &hall,
        "set",
        &[MAP, "worldspawn", "data_script=hall.luau", "--undeclared"],
    );
    let told = done(
        &hall,
        "extract",
        &[MAP, "group#1", "--name", "pillar", "--pivot", "0,0,0"],
    );
    assert!(!told.contains("hall.luau"), "{told}");
    // Another copy the author renamed, and a group no one named.
    let scripted = |hall: &Mod, name: &str| {
        hall.write("maps/hall.luau", &format!("getMapGroups(\"{name}\")\n"));
        let set = [MAP, "worldspawn", "data_script=hall.luau", "--undeclared"];
        done(hall, "set", &set);
    };
    let hall = hall_with_lamp();
    scripted(&hall, "hall lamp");
    let clone = [MAP, "group#1", "--by", "512,0,0", "--linked"];
    done(&hall, "clone", &clone);
    done(&hall, "set", &[MAP, "light@0,0,16", "_falloff_range=99"]);
    let mut text = hall.read(MAP);
    let copy = text.rfind("prefab:lamp@").expect("a copy");
    text.replace_range(copy..copy + "prefab:lamp@".len() + 9, "hall lamp");
    hall.write(MAP, &text);
    let told = done(&hall, "extract", &[MAP, "group#1", "--overwrite"]);
    assert!(told.contains("names `hall lamp`"), "{told}");
    assert_eq!(hall.alike(MAP), ["current"; 2]);
    let hall = pillar("valve");
    hall.write(MAP, &hall.read(MAP).replace("\"pillar\"", "\"Unnamed\""));
    scripted(&hall, "Unnamed");
    let told = done(&hall, "extract", &PLAIN);
    assert!(!told.contains("hall.luau"), "{told}");
}

#[test]
fn extract_keeps_an_inner_link_in_the_prefab_and_cuts_it_in_the_map() {
    let hall = pillar("valve");
    let light = "group#1/label:bulb";
    done(&hall, "group", &[MAP, light, "--name", "shade"]);
    let shade = named(&hall, MAP, "shade")[0].clone();
    done(&hall, "clone", &[MAP, &shade, "--by", "0,0,32", "--linked"]);
    let pillar = named(&hall, MAP, "pillar")[0].clone();
    let told = done(
        &hall,
        "extract",
        &[MAP, &pillar, "--name", "new", "--pivot", "0,0,0"],
    );
    assert!(told.contains("was cut in the map"), "{told}");
    assert!(told.contains("the prefab keeps it"), "{told}");
    let (_, kept) = links(&hall, NEW);
    assert_eq!(kept.len(), 2);
    assert_eq!(kept[0], kept[1]);
    let (_, cut) = links(&hall, MAP);
    assert_ne!(cut[0], cut[1]);
    let instance = named(&hall, MAP, "prefab:new")[0].clone();
    done(
        &hall,
        "clone",
        &[MAP, &instance, "--by", "512,0,0", "--linked"],
    );
    assert_eq!(hall.alike(MAP), ["current"; 2]);
    // An instance saved over it unlinks them there.
    let instance = named(&hall, MAP, "prefab:new")[0].clone();
    done(
        &hall,
        "move",
        &[MAP, &format!("{instance}/kind:brush"), "0,0,16"],
    );
    let told = done(&hall, "extract", &[MAP, &instance, "--overwrite"]);
    assert!(told.contains("was cut in the prefab"), "{told}");
    let (_, cut) = links(&hall, NEW);
    assert_ne!(cut[0], cut[1]);
    assert_eq!(hall.alike(MAP), ["current"; 2]);
}

#[test]
fn separate_inside_an_instance_is_cut_by_extract() {
    let hall = Mod::new();
    let prefab = saved("F_door.prefab_valve");
    hall.write(DOOR, &prefab);
    hall.write(MAP, &saved_at("F_door-separate-1-of-3_valve", &prefab));
    for instance in named(&hall, MAP, "prefab:door") {
        let (_, all) = links(&hall, MAP);
        assert!(!all.is_empty(), "{instance}");
    }
    let last = named(&hall, MAP, "prefab:door").pop().expect("three");
    let told = done(
        &hall,
        "extract",
        &[MAP, &last, "--name", "new", "--pivot", "0,0,0"],
    );
    assert!(told.contains("no longer follow"), "{told}");
    assert_eq!(hall.alike(MAP), ["current"; 3]);
}

#[test]
fn a_lamp_in_linked_rooms_becomes_an_instance_in_each() {
    let hall = pillar("valve");
    done(&hall, "group", &[MAP, "group#1", "--name", "room"]);
    let room = named(&hall, MAP, "room")[0].clone();
    done(
        &hall,
        "clone",
        &[MAP, &room, "--by", "1024,0,0", "--count", "3", "--linked"],
    );
    done(&hall, "rotate", &[MAP, &named(&hall, MAP, "room")[2], "90"]);
    let before = drawn(&hall, MAP);
    let pillar = named(&hall, MAP, "pillar")[1].clone();
    done(
        &hall,
        "extract",
        &[MAP, &pillar, "--name", "new", "--pivot", "1056,32,0"],
    );
    assert_eq!(hall.alike(MAP), ["current"; 4]);
    assert_eq!(drawn(&hall, MAP), before);
    // The rooms are still linked: an edit in one reaches the rest.
    let light = format!("{}/label:bulb", named(&hall, MAP, "prefab:new")[0]);
    done(&hall, "set", &[MAP, &light, "light=9"]);
    assert_eq!(value(&hall, MAP, "light", "light"), ["9"; 4]);
}

#[test]
fn a_failed_map_write_says_where_the_edit_is() {
    // Between the plan and the write the map changes on disk: neither.
    let hall = pillar("valve");
    let path = hall.path(MAP);
    AFTER_PLAN.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || {
            let text = std::fs::read_to_string(&path).expect("reads");
            std::fs::write(&path, text + "// more\n").expect("writes");
        }));
    });
    let output = hall.run("extract", &PLAIN);
    assert_eq!(output.code, 1);
    assert!(
        output.stderr.contains("changed on disk"),
        "{}",
        output.stderr
    );
    assert!(!hall.path(NEW).exists());

    let hall = pillar("valve");
    set_read_only(hall.path(MAP).to_str().expect("a path"));
    refused(&hall, "extract", &PLAIN, 1, &["read-only"]);
    assert!(!hall.path(NEW).exists());

    let hall = super::place_tests::hall("valve");
    done(&hall, "place", &[MAP, "lamp", "--at", "0,0,0"]);
    done(
        &hall,
        "set",
        &[MAP, "group#1/label:bulb", "_falloff_range=99"],
    );
    set_read_only(hall.path(LAMP).to_str().expect("a path"));
    refused(
        &hall,
        "extract",
        &[MAP, "group#1", "--overwrite"],
        1,
        &["read-only", "lamp.prefab.map"],
    );
    assert_eq!(hall.read(LAMP), lamp());

    // A dry run writes neither, and a prefab changed since it was read stays
    // as the other hand left it.
    let hall = hall_with_lamp();
    let save = [MAP, "group#1", "--overwrite"];
    done(&hall, "set", &[MAP, "label:bulb", "_falloff_range=99"]);
    let before = hall.read(MAP);
    let told = done(&hall, "extract", &[&save[..], &["--dry-run"]].concat());
    assert!(told.contains("lamp.prefab.map was not written"), "{told}");
    assert_eq!((hall.read(LAMP), hall.read(MAP)), (lamp(), before));
    let path = hall.path(LAMP);
    AFTER_PLAN.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || {
            std::fs::write(&path, lamp() + "// more\n").expect("writes");
        }));
    });
    let says = ["lamp.prefab.map", "changed on disk"];
    refused(&hall, "extract", &save, 1, &says);
    assert_eq!(hall.read(LAMP), lamp() + "// more\n");
}

#[test]
fn extract_takes_no_odd_words_and_no_group_in_a_locked_region() {
    let hall = pillar("valve");
    for words in [
        &[MAP, "group#1"][..],
        &[MAP, "group#1", "--name", "new"],
        &[MAP, "group#1", "--pivot", "0,0,0"],
        &[MAP, "group#1", "--overwrite", "--name", "new"],
        &[MAP, "group#1", "--overwrite", "--pivot", "0,0,0"],
    ] {
        refused(&hall, "extract", words, 2, &[]);
    }
    let region = [
        ("classname", "map_region"),
        ("name", "vault"),
        ("locked", "1"),
    ];
    let region = entity(3, &region, &[plain([-64.0; 3], [256.0; 3])]);
    hall.write(MAP, &(hall.read(MAP) + &region));
    refused(&hall, "extract", &PLAIN, 1, &["vault"]);
    assert!(!hall.path(NEW).exists());
    let told = done(&hall, "extract", &[&PLAIN[..], &["--force-lock"]].concat());
    assert!(told.contains("(--force-lock)"), "{told}");

    // A link with one of its two copies in the region.
    let hall = hall_with_lamp();
    let clone = [MAP, "group#1", "--by", "1024,0,0", "--linked"];
    done(&hall, "clone", &clone);
    done(&hall, "set", &[MAP, "light@0,0,16", "_falloff_range=99"]);
    let region = vault([960.0, -64.0, -64.0], [1088.0, 64.0, 64.0]);
    hall.write(MAP, &(hall.read(MAP) + &region));
    let save = [MAP, "group#1", "--overwrite"];
    refused(&hall, "extract", &save, 1, &["vault"]);
    assert_eq!(hall.read(LAMP), lamp());
    let told = done(&hall, "extract", &[&save[..], &["--force-lock"]].concat());
    assert_eq!(told.matches("(--force-lock)").count(), 1, "{told}");
    assert_eq!(value(&hall, LAMP, "light", "_falloff_range"), ["99"]);
    assert_eq!(hall.alike(MAP), ["current"; 2]);
}

/// Make the write after the first fail: the map changes on disk between.
pub(super) fn then_change(hall: &Mod) {
    let path = hall.path(MAP);
    AFTER_WRITE.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || {
            let text = std::fs::read_to_string(&path).expect("reads");
            std::fs::write(&path, text + "// more\n").expect("writes");
        }));
    });
}

#[test]
fn a_map_write_that_fails_after_the_prefabs_names_what_was_written() {
    let hall = pillar("valve");
    then_change(&hall);
    let output = hall.run("extract", &PLAIN);
    let says = "new.prefab.map was written: delete it before you run this";
    assert!(
        output.code == 1 && output.stderr.contains(says),
        "{output:?}"
    );
    // As it says.
    std::fs::remove_file(hall.path(NEW)).expect("removes");
    done(&hall, "extract", &PLAIN);

    let hall = hall_with_lamp();
    let light = "group#1/label:bulb";
    done(&hall, "set", &[MAP, light, "_falloff_range=99"]);
    then_change(&hall);
    let output = hall.run("extract", &[MAP, "group#1", "--overwrite"]);
    let says = "The edit is safe in prefab ";
    assert!(
        output.code == 1 && output.stderr.contains(says),
        "{output:?}"
    );
    assert!(
        output.stderr.contains("`update-prefabs lamp "),
        "{output:?}"
    );
    assert_eq!(value(&hall, LAMP, "light", "_falloff_range"), ["99"]);
    run_the_update(&hall, &output.stderr);
    assert_eq!(hall.alike(MAP), ["current"]);
    assert_eq!(value(&hall, MAP, "light", "_falloff_range"), ["99"]);

    // Where the way on drops the edit of another link, it says so.
    for others in [0, 1] {
        let hall = hall_with_lamp();
        let copy = [MAP, "group#1", "--by", "0,512,0", "--linked"];
        done(&hall, "clone", &copy);
        done(&hall, "place", &[MAP, "lamp", "--at", "0,1024,0"]);
        // Each copy edited by another hand.
        let mut text = hall.read(MAP);
        for range in ["99", "98", "97"].iter().take(2 + others) {
            text = text.replacen("\"256\"", &format!("\"{range}\""), 1);
        }
        hall.write(MAP, &text);
        then_change(&hall);
        let output = hall.run("extract", &[MAP, "group#1", "--overwrite"]);
        let told = output.stderr;
        assert!(told.contains(" --overwrite` finishes this map"), "{told}");
        let says = "drops the edit of 1 other edited link of `lamp` there";
        assert_eq!(told.contains(says), others == 1, "{told}");
    }
}

/// A lamp placed in the hall, as `group#1`.
pub(super) fn hall_with_lamp() -> Mod {
    let hall = hall("valve");
    done(&hall, "place", &[MAP, "lamp", "--at", "0,0,0"]);
    hall
}

#[test]
fn a_save_that_drops_a_prefab_write_is_told() {
    // An editor that had the prefab open saves it as it was.
    let warned = |hall: &Mod, verb: &str, words: &[&str], told: bool| {
        let output = hall.run(verb, words);
        let lost = output
            .stderr
            .contains("the last write by postretro map is missing");
        let named = output.stderr.contains("lamp.prefab.map: ");
        assert_eq!((lost, named), (told, told), "{verb}: {}", output.stderr);
    };
    let each = |hall: &Mod, told: bool| {
        warned(hall, "ls", &[MAP], told);
        warned(hall, "check", &[MAP], told);
        let place = [MAP, "door", "--at", "0,512,0", "--dry-run"];
        warned(hall, "place", &place, told);
        let extract = [MAP, "group#1", "--overwrite", "--dry-run"];
        warned(hall, "extract", &extract, told);
        let update = ["lamp", MAP, "--dry-run"];
        warned(hall, "update-prefabs", &update, told);
        let (_, ran) = hall.json("update-prefabs", &update);
        let listed = ran["warnings"].to_string();
        let lost = listed.contains("lamp.prefab.map: warning: the last write");
        assert_eq!(lost, told, "{ran}");
        // It reads no prefab.
        warned(hall, "stats", &[MAP], false);
    };
    let hall = hall_with_lamp();
    done(
        &hall,
        "set",
        &[MAP, "group#1/label:bulb", "_falloff_range=99"],
    );
    done(&hall, "extract", &[MAP, "group#1", "--overwrite"]);
    each(&hall, false);
    hall.write(LAMP, &lamp());
    each(&hall, true);

    let hall = hall_with_lamp();
    let before = hall.read(LAMP);
    done(&hall, "protect", &[LAMP, "label:bulb", "_falloff_range"]);
    hall.write("prefabs/old.prefab.map", &before);
    let seen = hall.run("diff", &["prefabs/old.prefab.map", LAMP]);
    assert!(seen.stdout.contains("_tb_protected_properties"), "{seen:?}");
    each(&hall, false);
    hall.write(LAMP, &lamp());
    each(&hall, true);

    // One to the map itself.
    let hall = hall_with_lamp();
    let before = hall.read(MAP);
    done(&hall, "add", &[MAP, "player_spawn", "--origin", "0,0,8"]);
    hall.write(MAP, &before);
    let (_, ran) = hall.json("update-prefabs", &["lamp", MAP, "--dry-run"]);
    let listed = ran["files"][0]["warnings"].to_string();
    assert!(listed.contains("the last write"), "{ran}");

    // A new prefab, saved over by an empty map.
    let hall = pillar("valve");
    done(&hall, "extract", &PLAIN);
    let head = hall
        .read(NEW)
        .split("// entity 1")
        .next()
        .expect("a head")
        .to_string();
    hall.write(NEW, &head);
    let output = hall.run("ls", &[MAP]);
    assert!(
        output.stderr.contains("new.prefab.map: "),
        "{}",
        output.stderr
    );
}

#[test]
fn a_copy_edited_by_a_slope_is_a_current_instance() {
    for format in ["standard", "valve"] {
        let hall = pillar(format);
        let clone = ["--by", "512,0,0", "--count", "2", "--linked"];
        done(&hall, "clone", &[&[MAP, "group#1"][..], &clone].concat());
        let copies = named(&hall, MAP, "pillar");
        done(&hall, "rotate", &[MAP, &copies[1], "90"]);
        done(&hall, "mirror", &[MAP, &copies[2], "x"]);
        let copies = named(&hall, MAP, "pillar");
        let brush = format!("{}/kind:brush", copies[1]);
        // The cut's face is stated by other corners in each copy.
        let cut = ["528,0,128", "560,64,96", "560,0,96", "--grid", "none"];
        let before = drawn(&hall, MAP);
        done(&hall, "clip", &[&[MAP, &brush][..], &cut].concat());
        assert_ne!(drawn(&hall, MAP), before);
        let before = drawn(&hall, MAP);
        let told = done(
            &hall,
            "extract",
            &[MAP, &copies[1], "--name", "new", "--pivot", "544,32,0"],
        );
        assert!(!told.contains("cannot state"), "{told}");
        assert_eq!(hall.alike(MAP), ["current"; 3], "{format}");
        assert_eq!(drawn(&hall, MAP), before, "{format}");
        // The prefab changes: a copy that did not match its version would
        // read as edited.
        done(&hall, "set", &[NEW, "label:bulb", "light=9"]);
        assert_eq!(hall.alike(MAP), ["outdated"; 3], "{format}");
        done(&hall, "update-prefabs", &["new", MAP]);
        assert_eq!(hall.alike(MAP), ["current"; 3], "{format}");
        assert_eq!(drawn(&hall, MAP), before, "{format}");
    }
}

#[test]
fn a_prefab_and_its_map_each_end_their_lines_their_own_way() {
    let ends = |text: &str| {
        let lines = text.matches('\n').count();
        (text.matches("\r\n").count(), lines)
    };
    let crlf = |text: String| text.replace('\n', "\r\n");
    let hall = pillar("valve");
    hall.write(MAP, &crlf(hall.read(MAP)));
    done(&hall, "extract", &PLAIN);
    for file in [MAP, NEW] {
        let (crlf, lines) = ends(&hall.read(file));
        assert_eq!(crlf, lines, "{file}");
    }
    assert_eq!(hall.alike(MAP), ["current"]);
    for turned in [LAMP, MAP] {
        let hall = hall_with_lamp();
        done(
            &hall,
            "set",
            &[MAP, "group#1/label:bulb", "_falloff_range=99"],
        );
        hall.write(turned, &crlf(hall.read(turned)));
        let copy = [MAP, "group#1", "--overwrite"];
        done(&hall, "extract", &copy);
        for file in [MAP, LAMP] {
            let (crlf, lines) = ends(&hall.read(file));
            assert_eq!(crlf, if file == turned { lines } else { 0 }, "{file}");
        }
        assert_eq!(hall.alike(MAP), ["current"]);
    }
}

#[test]
fn a_copy_scaled_apart_is_named_and_extracts_once_unlinked() {
    let hall = pillar("valve");
    done(
        &hall,
        "clone",
        &[MAP, "group#1", "--by", "512,0,0", "--linked"],
    );
    // As TrenchBroom scales one copy along x: its place and what it holds.
    let mut text = hall.read(MAP);
    for (stood, stands) in [
        (
            "\"_tb_transformation\" \"1 0 0 512",
            "\"_tb_transformation\" \"2 0 0 512",
        ),
        ("( 528 ", "( 544 "),
        ("( 560 ", "( 608 "),
        ("\"544 96 64\"", "\"576 96 64\""),
    ] {
        assert!(text.contains(stood), "{stood}: {text}");
        text = text.replace(stood, stands);
    }
    hall.write(MAP, &text);
    let copy = named(&hall, MAP, "pillar")[1].clone();
    refused(&hall, "extract", &PLAIN, 1, &[&copy, "`unlink "]);
    done(&hall, "unlink", &[MAP, &copy]);
    done(&hall, "extract", &PLAIN);
    let apart = [MAP, &copy, "--name", "apart", "--pivot", "544,32,0"];
    done(&hall, "extract", &apart);
    assert_eq!(hall.alike(MAP), ["current"; 2]);
}
