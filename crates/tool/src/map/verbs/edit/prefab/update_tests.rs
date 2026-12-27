//! `update-prefabs`: what it rebuilds and what stays through it, what holds
//! a link back, and that each way out it names then lets it go.
//!
//! See: context/lib/testing_guide.md

use std::collections::BTreeSet;

use serde_json::Value;

use super::place_tests::{DOOR, LAMP, MAP, done, hall, lamp, links, value};
use super::values_tests::commands;
use crate::map::document::Document;
use crate::map::prefab::test_mod::{Mod, saved_at};
use crate::map::prefab::tests::saved;
use crate::map::test_maps::{entity, map, plain, worldspawn};
use crate::map::view::View;

/// The lamp, one version on: its fall-off changed.
pub(super) fn wider() -> String {
    lamp().replace("\"256\"", "\"512\"")
}

pub(super) fn place(hall: &Mod, words: &[&str]) {
    done(hall, "place", &[&[MAP][..], words].concat());
}

pub(super) fn update(hall: &Mod, words: &[&str]) -> String {
    done(hall, "update-prefabs", words)
}

/// A locked region over `min..max`.
pub(super) fn vault(min: [f64; 3], max: [f64; 3]) -> String {
    let keys = [
        ("classname", "map_region"),
        ("name", "vault"),
        ("locked", "1"),
    ];
    entity(90, &keys, &[plain(min, max)])
}

/// Each instance row of the run: its copies, what was done, its reasons.
pub(super) fn rows(hall: &Mod, words: &[&str]) -> Vec<(String, String, String)> {
    let (code, ran) = hall.json("update-prefabs", words);
    assert_eq!(code, 0, "{ran}");
    let list = |held: &Value| -> String {
        let words = held.as_array().expect("a list").iter();
        let words: Vec<&str> = words.map(|word| word.as_str().expect("a word")).collect();
        words.join(" ")
    };
    let files = ran["files"].as_array().expect("files").iter();
    files
        .flat_map(|file| file["instances"].as_array().expect("instances"))
        .map(|row| {
            let done = row["done"].as_str().expect("a word").to_string();
            (list(&row["copies"]), done, list(&row["reasons"]))
        })
        .collect()
}

/// The `_tb_id`, link id and placement of each group, by its name less any
/// version.
fn standing(hall: &Mod, file: &str) -> Vec<(String, String)> {
    let document = Document::parse(hall.read(file)).expect("a map");
    let view = View::of(&document);
    let groups = view.groups.iter().map(|group| {
        let entity = &document.entities[group.source];
        let word = |key: &str| entity.property(key).unwrap_or("none").to_string();
        let name = group.name.split('@').next().unwrap_or_default().to_string();
        let keys = ["_tb_id", "_tb_linked_group_id", "_tb_transformation"];
        (name, keys.map(word).join(" | "))
    });
    groups.collect()
}

#[test]
fn update_rebuilds_every_outdated_instance_in_place() {
    for format in ["standard", "valve"] {
        let hall = hall(format);
        place(&hall, &["lamp", "--at", "512,64,-32", "--rotate", "90"]);
        place(&hall, &["lamp", "--at", "0,0,0", "bulb.light=450"]);
        place(&hall, &["door", "--at", "0,1024,0"]);
        done(
            &hall,
            "clone",
            &[MAP, "group#1", "--by", "0,512,0", "--linked"],
        );
        let before = standing(&hall, MAP);
        let lamp = hall.read(LAMP);
        hall.write(
            LAMP,
            &lamp
                .replace("\"256\"", "\"512\"")
                .replace("0 0 16", "8 0 32"),
        );
        assert_eq!(
            hall.alike(MAP)
                .iter()
                .filter(|held| *held == "outdated")
                .count(),
            3
        );

        let dry = hall.read(MAP);
        let told = update(&hall, &["lamp", MAP, "--dry-run"]);
        assert!(told.contains("`lamp`, outdated; rebuilt"), "{told}");
        assert_eq!(hall.read(MAP), dry);
        let told = update(&hall, &["lamp", MAP]);
        assert!(told.contains("written"), "{told}");
        assert_eq!(hall.alike(MAP), ["current"; 4], "{format}: {told}");
        assert_eq!(standing(&hall, MAP), before);
        let mut lights = value(&hall, MAP, "light", "light");
        lights.sort_unstable();
        assert_eq!(lights[..3], ["300", "300", "300"], "{lights:?}");
        assert!(lights.contains(&"450".to_string()), "{lights:?}");
        // The turned one's light stands beside its pivot as the prefab's does.
        let origins = value(&hall, MAP, "light", "origin");
        assert!(origins.contains(&"512 72 0".to_string()), "{origins:?}");

        let after = hall.read(MAP);
        let told = update(&hall, &["lamp", MAP]);
        assert!(told.contains("Nothing changed"), "{told}");
        assert_eq!(hall.read(MAP), after);
    }
}

#[test]
fn update_takes_one_prefab_or_all() {
    let hall = hall("valve");
    place(&hall, &["lamp", "--at", "0,0,0"]);
    place(&hall, &["door", "--at", "0,1024,0"]);
    hall.write(LAMP, &wider());
    let door = hall.read(DOOR);
    let changed = door.replace("\"_falloff_range\" \"", "\"_falloff_range\" \"1");
    assert_ne!(door, changed);
    hall.write(DOOR, &changed);
    update(&hall, &["lamp", MAP]);
    assert_eq!(hall.alike(MAP), ["current", "outdated"]);
    // A folder reaches the map, and a map two paths reach updates once.
    let told = update(&hall, &["--all", "maps/", MAP]);
    assert!(told.contains("Wrote 1 of 1 maps"), "{told}");
    assert_eq!(hall.alike(MAP), ["current"; 2]);

    for words in [&[MAP][..], &["lamp"], &["--all"], &[], &["maps/", MAP]] {
        let output = hall.run("update-prefabs", words);
        assert_eq!(output.code, 2, "{words:?}: {output:?}");
        assert!(output.stderr.contains("--all"), "{words:?}: {output:?}");
    }
    let output = hall.run("update-prefabs", &["lmap", MAP]);
    assert_eq!(output.code, 1, "{output:?}");
    assert!(output.stderr.contains("did you mean `lamp`"), "{output:?}");
}

#[test]
fn one_edited_copy_holds_its_link() {
    for edit in ["key", "name"] {
        let hall = hall("valve");
        place(&hall, &["lamp", "--at", "0,0,0"]);
        done(
            &hall,
            "clone",
            &[
                MAP, "group#1", "--by", "0,512,0", "--count", "3", "--linked",
            ],
        );
        let text = hall.read(MAP);
        // TrenchBroom carries neither to the other copies here: one of them
        // was saved by another hand.
        let text = match edit {
            "key" => text.replacen("\"256\"", "\"64\"", 1),
            _ => {
                let at = text.find("\"prefab:lamp@").expect("an instance");
                let end = at + 1 + text[at + 1..].find('"').expect("its end");
                format!("{}\"hall lamp{}", &text[..at], &text[end..])
            }
        };
        hall.write(MAP, &text);
        let ran = rows(&hall, &["lamp", MAP]);
        assert_eq!(ran.len(), 1, "{ran:?}");
        assert_eq!(ran[0].1, "left", "{ran:?}");
        assert!(ran[0].2.contains("update-prefabs lamp"), "{ran:?}");
        assert_eq!(hall.read(MAP), text);
        let told = update(&hall, &["lamp", MAP, "--overwrite"]);
        assert_eq!(told.matches(", as before").count(), 4, "{told}");
        assert_eq!(hall.alike(MAP), ["current"; 4], "{edit}: {told}");
    }
}

#[test]
fn an_unlinked_instance_still_updates() {
    let hall = hall("valve");
    place(&hall, &["lamp", "--at", "0,0,0"]);
    done(
        &hall,
        "clone",
        &[MAP, "group#1", "--by", "0,512,0", "--linked"],
    );
    done(&hall, "unlink", &[MAP, "group#1"]);
    hall.write(LAMP, &wider());
    assert_eq!(hall.alike(MAP), ["outdated"; 2]);
    update(&hall, &["lamp", MAP]);
    assert_eq!(hall.alike(MAP), ["current"; 2]);
    let (instances, _) = links(&hall, MAP);
    assert_ne!(instances[0], instances[1]);
}

/// Four linked rooms, each with one lamp, the first at the origin.
pub(super) fn rooms() -> Mod {
    let hall = hall("valve");
    place(&hall, &["lamp", "--at", "0,0,0"]);
    let wall = ["32,0,0..48,64,128", "--texture", "test/grid64"];
    done(&hall, "brush", &[&["box", MAP][..], &wall].concat());
    let words = [MAP, "group#1", "brush[32,0,0..48,64,128]", "--name", "room"];
    done(&hall, "group", &words);
    let room = named(&hall, "room").remove(0);
    done(
        &hall,
        "clone",
        &[MAP, &room, "--by", "0,512,0", "--count", "3", "--linked"],
    );
    hall
}

pub(super) fn named(hall: &Mod, name: &str) -> Vec<String> {
    named_in(hall, MAP, name)
}

fn named_in(hall: &Mod, file: &str, name: &str) -> Vec<String> {
    let (_, listed) = hall.json("ls", &[file]);
    let groups = listed["files"][0]["groups"].as_array().expect("groups");
    let groups = groups.iter().filter(|group| {
        let held = group["name"].as_str().expect("a name");
        held.split('@').next() == Some(name)
    });
    groups
        .map(|group| group["descriptor"].as_str().expect("one").to_string())
        .collect()
}

#[test]
fn a_lamp_in_linked_rooms_updates_in_every_room() {
    let hall = rooms();
    let (_, before) = links(&hall, MAP);
    hall.write(LAMP, &wider());
    let ran = rows(&hall, &["lamp", MAP]);
    assert_eq!(ran.len(), 1, "one unit: {ran:?}");
    assert_eq!(ran[0].1, "rebuilt", "{ran:?}");
    assert_eq!(hall.alike(MAP), ["current"; 4]);
    let (_, after) = links(&hall, MAP);
    assert_eq!(before, after);
    // The rooms are still copies: an edit in one reaches all.
    let lamp = named(&hall, "prefab:lamp").remove(0);
    done(
        &hall,
        "set",
        &[MAP, &format!("{lamp}/label:bulb"), "_falloff_range=64"],
    );
    assert_eq!(value(&hall, MAP, "light", "_falloff_range"), ["64"; 4]);
    done(&hall, "update-prefabs", &["lamp", MAP, "--overwrite"]);
    assert_eq!(value(&hall, MAP, "light", "_falloff_range"), ["512"; 4]);
    assert_eq!(hall.alike(MAP), ["current"; 4]);
}

#[test]
fn a_newly_protected_key_takes_the_prefabs_value() {
    let hall = hall("valve");
    place(&hall, &["lamp", "--at", "0,0,0"]);
    place(&hall, &["lamp", "--at", "0,512,0"]);
    done(&hall, "protect", &[LAMP, "label:bulb", "_falloff_range"]);
    let told = update(&hall, &["lamp", MAP]);
    assert_eq!(told.matches("own to give now").count(), 2, "{told}");
    assert_eq!(told.matches("_falloff_range=<value>`").count(), 2, "{told}");
    // The command it gives, for one of them.
    let lamp = named(&hall, "prefab:lamp").remove(0);
    assert!(
        told.contains(&format!("'{lamp}/label:bulb'")),
        "{lamp}: {told}"
    );
    done(
        &hall,
        "set",
        &[MAP, &format!("{lamp}/label:bulb"), "_falloff_range=64"],
    );
    assert_eq!(value(&hall, MAP, "light", "_falloff_range"), ["64", "256"]);
    assert_eq!(hall.alike(MAP), ["current"; 2]);
}

#[test]
fn values_an_update_dropped_are_named() {
    let prefab = |change: &dyn Fn(String) -> String| {
        let hall = hall("valve");
        place(&hall, &["lamp", "--at", "0,0,0", "bulb.light=450"]);
        hall.write(LAMP, &change(lamp()));
        let told = update(&hall, &["lamp", MAP]);
        assert_eq!(hall.alike(MAP), ["current"]);
        assert!(told.contains("`bulb.light=450` was not kept"), "{told}");
    };
    prefab(&|lamp| lamp.replace("\"_tb_protected_properties\" \"light\"\n", ""));
    prefab(&|lamp| lamp.replace("\"bulb\"", "\"globe\""));
}

#[test]
fn one_locked_copy_holds_its_link() {
    let hall = hall("valve");
    place(&hall, &["lamp", "--at", "0,0,0"]);
    done(
        &hall,
        "clone",
        &[MAP, "group#1", "--by", "0,512,0", "--linked"],
    );
    place(&hall, &["lamp", "--at", "0,2048,0"]);
    let text = hall.read(MAP);
    hall.write(LAMP, &wider());
    hall.write(
        MAP,
        &(text + &vault([-64.0, 448.0, -64.0], [64.0, 576.0, 64.0])),
    );
    let before = hall.read(MAP);
    let ran = rows(&hall, &["lamp", MAP]);
    assert_eq!(ran[0].1, "left", "{ran:?}");
    assert!(ran[0].2.contains("--force-lock"), "{ran:?}");
    assert_eq!(ran[1].1, "rebuilt", "{ran:?}");
    assert_ne!(hall.read(MAP), before);
    let told = update(&hall, &["lamp", MAP, "--force-lock"]);
    assert!(told.contains("(--force-lock)"), "{told}");
    assert_eq!(hall.alike(MAP), ["current"; 3]);
}

#[test]
fn ids_hold_over_an_update() {
    let hall = hall("valve");
    for at in ["0,0,0", "0,1024,0"] {
        place(&hall, &["door", "--at", at]);
    }
    let before = standing(&hall, MAP);
    let prefab = hall.read(DOOR);
    // One group renamed, and one the prefab gains.
    let renamed = prefab.replace("\"_tb_name\" \"leaf\"", "\"_tb_name\" \"panel\"");
    assert_ne!(renamed, prefab);
    hall.write(DOOR, &renamed);
    done(
        &hall,
        "add",
        &[
            DOOR,
            "light",
            "--origin",
            "0,0,8",
            "label=glow",
            "light=9",
            "_falloff_range=9",
        ],
    );
    done(&hall, "group", &[DOOR, "label:glow", "--name", "glow"]);
    let told = update(&hall, &["door", MAP]);
    assert_eq!(hall.alike(MAP), ["current"; 2], "{told}");
    let after = standing(&hall, MAP);
    for (name, stood) in &before {
        let name = if name == "leaf" { "panel" } else { name };
        let held = after
            .iter()
            .any(|(held, stands)| held == name && stands == stood);
        assert!(held, "{name} {stood}: {after:?}");
    }
    // A leaf, its knob and the new group, in each.
    let (_, inner) = links(&hall, MAP);
    let distinct: BTreeSet<&String> = inner.iter().collect();
    assert_eq!((inner.len(), distinct.len()), (6, 6), "{inner:?}");
}

#[test]
fn an_update_inside_a_group_or_a_layer_stays_there() {
    let hall = hall("valve");
    place(&hall, &["lamp", "--at", "0,0,0"]);
    place(&hall, &["lamp", "--at", "0,512,0"]);
    done(&hall, "layer", &[MAP, "--name", "props"]);
    let lamps = named(&hall, "prefab:lamp");
    done(&hall, "put", &[MAP, &lamps[0], "--into", "layer:props"]);
    let lamps = named(&hall, "prefab:lamp");
    done(&hall, "group", &[MAP, &lamps[1], "--name", "set"]);
    let around = |hall: &Mod| {
        let document = Document::parse(hall.read(MAP)).expect("a map");
        let entities = document.entities.iter();
        let around = entities.filter(|entity| {
            entity
                .property("_tb_name")
                .is_some_and(|name| name.starts_with("prefab:"))
        });
        let word = |entity: &crate::map::document::Entity, key: &str| {
            entity.property(key).map(str::to_string)
        };
        around
            .map(|entity| (word(entity, "_tb_layer"), word(entity, "_tb_group")))
            .collect::<Vec<_>>()
    };
    let before = around(&hall);
    hall.write(LAMP, &wider());
    update(&hall, &["lamp", MAP]);
    assert_eq!(around(&hall), before);
    assert_eq!(hall.alike(MAP), ["current"; 2]);
}

#[test]
fn a_protected_mangle_turns_with_its_instance() {
    let spot = |protects: &str| {
        let keys = [
            ("classname", "light_spot"),
            ("origin", "0 0 16"),
            ("label", "spot"),
            ("light", "300"),
            ("_falloff_range", "256"),
            ("mangle", "-90 0 0"),
            ("_tb_protected_properties", protects),
        ];
        let lit = map(&[worldspawn(&[]), entity(1, &keys, &[])]);
        lit.replace("-90 0 0", "0 -30 0")
    };
    let hall = hall("valve");
    hall.write(LAMP, &spot("light"));
    place(&hall, &["lamp", "--at", "0,0,0"]);
    place(&hall, &["lamp", "--at", "0,512,0", "--rotate", "90"]);
    let aimed = value(&hall, MAP, "light_spot", "mangle");
    assert_ne!(aimed[0], aimed[1]);
    hall.write(LAMP, &spot("light;mangle"));
    update(&hall, &["lamp", MAP]);
    assert_eq!(value(&hall, MAP, "light_spot", "mangle"), aimed);
    assert_eq!(hall.alike(MAP), ["current"; 2]);
    // Its own value then outlives the next change.
    let turned = named(&hall, "prefab:lamp").remove(1);
    done(
        &hall,
        "set",
        &[
            MAP,
            &format!("{turned}/label:spot"),
            "mangle=45 -30 0",
            "--undeclared",
        ],
    );
    hall.write(LAMP, &spot("light;mangle").replace("\"256\"", "\"512\""));
    update(&hall, &["lamp", MAP]);
    let aimed = value(&hall, MAP, "light_spot", "mangle");
    assert_eq!(aimed[1], "45 -30 0");
    assert_eq!(hall.alike(MAP), ["current"; 2]);
}

#[test]
fn the_warnings_steps_give_one_instance_its_own_value() {
    let hall = hall("valve");
    for at in ["0,0,0", "0,512,0"] {
        place(&hall, &["lamp", "--at", at]);
    }
    let lamp = named(&hall, "prefab:lamp").remove(0);
    let told = done(
        &hall,
        "set",
        &[MAP, &format!("{lamp}/label:bulb"), "_falloff_range=64"],
    );
    let steps = commands(&told);
    for verb in ["protect", "extract", "update-prefabs"] {
        let step = steps.iter().find(|words| words[0] == verb);
        let step = step.unwrap_or_else(|| panic!("{verb}: {told}"));
        let words = step[1..].iter().map(String::as_str);
        // The author's own: every map the prefab is in.
        let words = words.map(|word| if word == "<maps>" { "maps/" } else { word });
        done(&hall, verb, &words.collect::<Vec<_>>());
    }
    assert_eq!(value(&hall, MAP, "light", "_falloff_range"), ["64", "256"]);
    assert_eq!(hall.alike(MAP), ["current"; 2]);
}

#[test]
fn update_prefabs_warns_once_a_name() {
    let hall = hall("valve");
    hall.write("maps/hall.luau", "getMapGroups(\"leaf\")\n");
    let script = [MAP, "worldspawn", "data_script=hall.luau", "--undeclared"];
    done(&hall, "set", &script);
    place(&hall, &["door", "--at", "0,0,0"]);
    place(&hall, &["door", "--at", "0,1024,0"]);
    hall.write("maps/yard.map", &hall.read(MAP));
    let prefab = hall.read(DOOR);
    hall.write(
        DOOR,
        &prefab.replace("\"_tb_name\" \"leaf\"", "\"_tb_name\" \"panel\""),
    );
    let told = update(&hall, &["door", "maps/"]);
    assert_eq!(told.matches("names `leaf`").count(), 1, "{told}");
    assert!(told.contains("hall.luau:1"), "{told}");
    assert!(told.contains("Wrote 2 of 2 maps"), "{told}");
    // A name a prefab holds in no group any more is gone.
    hall.write("maps/hall.luau", "getMapGroups(\"panel\")\n");
    let panel = named_in(&hall, DOOR, "panel").remove(0);
    done(&hall, "ungroup", &[DOOR, &panel]);
    let told = update(&hall, &["door", "maps/"]);
    assert_eq!(told.matches("which is gone").count(), 1, "{told}");
}

#[test]
fn groups_inside_follow_only_their_counterparts() {
    let hall = Mod::new();
    let prefab = saved("F_door.prefab_valve");
    hall.write(DOOR, &prefab);
    let apart = saved_at("F_door-separate-1-of-3_valve", &prefab);
    hall.write(MAP, &apart);
    let told = update(&hall, &["door", MAP]);
    assert_eq!(hall.read(MAP), apart, "{told}");
    hall.write(DOOR, &prefab.replace("\"512\"", "\"256\""));
    let ran = rows(&hall, &["door", MAP, "--dry-run"]);
    let done: Vec<&str> = ran.iter().map(|row| row.1.as_str()).collect();
    assert_eq!(done, ["rebuilt"; 2], "{ran:?}");
    let told = update(&hall, &["door", MAP]);
    assert!(told.contains("was cut"), "{told}");
    assert_eq!(hall.alike(MAP), ["current"; 3]);
    let (instances, leaves) = links(&hall, MAP);
    // Each holds a leaf and the knob inside it.
    let copies: Vec<_> = instances.iter().zip(leaves.chunks(2)).collect();
    for (one, inner) in &copies {
        for (other, held) in &copies {
            for at in 0..2 {
                assert_eq!(one == other, inner[at] == held[at], "{copies:?}");
            }
        }
    }
}
