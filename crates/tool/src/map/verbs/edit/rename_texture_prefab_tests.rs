//! `rename-texture` over prefabs and their instances: the state each reads
//! in afterwards, that an edit can still be saved, the order of the writes,
//! and the run that would leave a prefab behind.
//!
//! See: context/lib/testing_guide.md

use super::moves_tests::write_png;
use super::prefab::place_tests::{DOOR, LAMP, MAP, done, hall, value};
use super::prefab::update_tests::restated;
use super::prefab::values_tests::commands;
use crate::map::document::Document;
use crate::map::output::Output;
use crate::map::prefab::Reason;
use crate::map::prefab::test_mod::{Mod, saved_at};
use crate::map::prefab::tests::saved;
use crate::map::save::batch::AFTER_WRITE;
use crate::map::test_maps::{entity, plain};
use crate::map::view::View;

/// The texture the door is made of, and others of its size.
const OLD: &str = "test/grid64";
const NEW: &str = "test/stone";
const NEXT: &str = "test/slate";
const YARD: &str = "maps/yard.map";
const FORMATS: [&str; 2] = ["standard", "valve"];

/// [`hall`], with a texture of the same size to rename to, twice.
fn walls(format: &str) -> Mod {
    let hall = hall(format);
    for texture in [NEW, NEXT] {
        write_png(&hall.path(&format!("textures/{texture}.png")), 64, 64);
    }
    hall
}

fn rename(hall: &Mod, old: &str, new: &str, paths: &[&str]) -> String {
    done(hall, "rename-texture", &[&[old, new], paths].concat())
}

fn place(hall: &Mod, at: &str, more: &[&str]) {
    done(hall, "place", &[&[MAP, "door", "--at", at], more].concat());
}

/// The name of each instance of the map, in file order.
fn names(hall: &Mod, file: &str) -> Vec<String> {
    let document = Document::parse(hall.read(file)).expect("a map");
    let view = View::of(&document);
    let names = view.groups.iter().map(|group| group.name.clone());
    names.filter(|name| name.starts_with("prefab:")).collect()
}

/// The name an instance placed now takes.
fn present(hall: &Mod) -> String {
    let format = match hall.read(DOOR).contains("Format: Valve") {
        true => "valve",
        false => "standard",
    };
    done(hall, "new", &["maps/fresh.map", "--format", format]);
    let words = ["maps/fresh.map", "door", "--at", "0,0,0"];
    done(hall, "place", &words);
    let name = names(hall, "maps/fresh.map").remove(0);
    std::fs::remove_file(hall.path("maps/fresh.map")).expect("removes");
    name
}

fn faces(hall: &Mod, file: &str, texture: &str) -> usize {
    hall.read(file).matches(&format!(" {texture} ")).count()
}

/// The door, one version on: its lamp reaches less far.
fn change_door(hall: &Mod) {
    let door = hall.read(DOOR);
    let changed = door.replace("\"_falloff_range\" \"512\"", "\"_falloff_range\" \"256\"");
    assert_ne!(door, changed);
    hall.write(DOOR, &changed);
}

/// Two outdated instances, one turned, and four current ones: moved, turned,
/// mirrored, and a linked copy. A loose brush wears the texture too.
fn mixed(format: &str) -> Mod {
    let hall = walls(format);
    place(&hall, "0,0,0", &[]);
    place(&hall, "0,1000,0", &["--rotate", "90"]);
    change_door(&hall);
    place(&hall, "1000,24,8", &[]);
    place(&hall, "1000,1000,0", &["--rotate", "270"]);
    done(
        &hall,
        "clone",
        &[MAP, "group#7", "--by", "1000,0,0", "--linked"],
    );
    let copy = instances(&hall).pop().expect("the clone");
    done(&hall, "mirror", &[MAP, &copy, "x"]);
    let wall = ["box", MAP, "-512,0,0..-448,64,64", "--texture", OLD];
    done(&hall, "brush", &wall);
    assert_eq!(hall.alike(MAP), MIXED, "{format}");
    hall
}

const MIXED: [&str; 5] = ["outdated", "outdated", "current", "current", "current"];

fn instances(hall: &Mod) -> Vec<String> {
    let (_, listed) = hall.json("ls", &[MAP]);
    let groups = listed["files"][0]["groups"].as_array().expect("groups");
    let instances = groups
        .iter()
        .filter(|group| group.get("instance").is_some());
    let word = |group: &serde_json::Value| group["descriptor"].as_str().expect("one").to_string();
    instances.map(word).collect()
}

/// Every instance of [`mixed`] is in step: those of the prefab as it is by
/// its version, the others by that of the prefab they came from, `was`.
fn assert_in_step(hall: &Mod, was: &str, told: &str) {
    assert_eq!(hall.alike(MAP), MIXED, "{told}");
    let is = present(hall);
    let names = names(hall, MAP);
    assert_eq!(names, [was, was, &is, &is, &is], "{told}");
    // A prefab that then gains a brush updates them all.
    let block = ["box", DOOR, "0,-64,0..32,-32,32", "--texture", NEW];
    done(hall, "brush", &block);
    assert_eq!(hall.alike(MAP), ["outdated"; 5], "{told}");
    done(hall, "update-prefabs", &["door", MAP]);
    assert_eq!(hall.alike(MAP), ["current"; 5], "{told}");
    assert_eq!(faces(hall, MAP, OLD), 0, "{told}");
}

/// The name of an instance of the first door, once that is renamed.
fn renamed_first(format: &str) -> String {
    let hall = walls(format);
    rename(&hall, OLD, NEW, &[DOOR]);
    present(&hall)
}

#[test]
fn a_rename_keeps_instances_in_step() {
    for format in FORMATS {
        let was = renamed_first(format);
        // In one run, the maps named first; and the prefab in a run before.
        let hall = mixed(format);
        let told = rename(&hall, OLD, NEW, &["maps/", DOOR]);
        assert!(
            told.contains("the names of 5 prefab instances take new versions"),
            "{told}"
        );
        assert_in_step(&hall, &was, &told);

        let hall = mixed(format);
        let told = rename(&hall, OLD, NEW, &[DOOR]);
        assert!(!told.contains("prefab instance"), "{told}");
        let told = rename(&hall, OLD, NEW, &["maps/"]);
        assert_in_step(&hall, &was, &told);

        // With no file an instance goes by its own name, and is in step once
        // the file is back and renamed too.
        let hall = mixed(format);
        let door = hall.read(DOOR);
        std::fs::remove_file(hall.path(DOOR)).expect("removes");
        let told = rename(&hall, OLD, NEW, &["maps/"]);
        assert_eq!(hall.alike(MAP), ["no usable prefab"; 5], "{told}");
        hall.write(DOOR, &door);
        rename(&hall, OLD, NEW, &[DOOR]);
        assert_in_step(&hall, &was, &told);
    }
}

#[test]
fn instances_trenchbroom_turned_stay_in_step() {
    for format in FORMATS {
        for turn in ["rot45", "rot45-at-5300", "rot90", "mirror-x"] {
            for runs in [&[&[DOOR, MAP][..]][..], &[&[DOOR], &[MAP]]] {
                let hall = walls(format);
                let prefab = saved(&format!("F_door.prefab_{format}"));
                hall.write(MAP, &saved_at(&format!("F_door-{turn}_{format}"), &prefab));
                let told: Vec<String> = runs
                    .iter()
                    .map(|paths| rename(&hall, OLD, NEW, paths))
                    .collect();
                assert_eq!(hall.alike(MAP), ["current"], "{turn} {format}: {told:?}");
                assert_eq!(names(&hall, MAP), [present(&hall)], "{turn} {format}");
            }
        }
    }
}

#[test]
fn a_texture_of_another_size_leaves_a_wrapped_instance_outdated() {
    for format in FORMATS {
        let hall = walls(format);
        place(&hall, "0,0,0", &[]);
        // Its offsets wrap by 64 texels, which is half of the new texture.
        place(&hall, "72,72,0", &[]);
        done(&hall, "move", &[MAP, "group#4", "0,1024,0"]);
        assert_eq!(hall.alike(MAP), ["current"; 2]);
        rename(&hall, OLD, "test/wide128x32", &[DOOR, MAP]);
        assert_eq!(hall.alike(MAP), ["current", "outdated"], "{format}");
        done(&hall, "update-prefabs", &["door", MAP]);
        assert_eq!(hall.alike(MAP), ["current"; 2], "{format}");
    }
}

// Regression: an instance whose faces other points state than the prefab's do
// took the prefab's version, and read as edited at its next change.
#[test]
fn an_instance_of_a_prefab_stated_anew_keeps_its_own_version() {
    for format in FORMATS {
        let hall = walls(format);
        place(&hall, "0,0,0", &[]);
        hall.write(DOOR, &restated(&hall.read(DOOR)));
        assert_eq!(hall.alike(MAP), ["current"]);
        rename(&hall, OLD, NEW, &[DOOR, MAP]);
        assert_eq!(hall.alike(MAP), ["current"], "{format}");
        change_door(&hall);
        assert_eq!(hall.alike(MAP), ["outdated"], "{format}");
    }
}

/// One instance edited by a key, one by a texture put in place of the old
/// one, and one with no edit, all from the prefab as it is.
fn edited(format: &str) -> Mod {
    let hall = walls(format);
    for at in ["0,0,0", "0,1000,0", "0,2000,0"] {
        place(&hall, at, &[]);
    }
    let held = instances(&hall);
    let bulb = format!("{}/label:bulb", held[0]);
    done(&hall, "set", &[MAP, &bulb, "_falloff_range=99"]);
    done(&hall, "retexture", &[MAP, &held[1], "test/wide128x32"]);
    assert_eq!(hall.alike(MAP), EDITED);
    hall
}

const EDITED: [&str; 3] = ["edited", "edited", "current"];

#[test]
fn an_edit_saves_after_a_rename() {
    let one: &[(&str, &str, &[&str])] = &[(OLD, NEW, &[MAP, DOOR])];
    let apart: &[(&str, &str, &[&str])] = &[(OLD, NEW, &[DOOR]), (OLD, NEW, &[MAP])];
    let twice: &[(&str, &str, &[&str])] = &[
        (OLD, NEW, &[DOOR]),
        (NEW, NEXT, &[DOOR]),
        (OLD, NEW, &[MAP]),
        (NEW, NEXT, &[MAP]),
    ];
    for format in FORMATS {
        for runs in [one, apart, twice] {
            for (at, range) in [(0, "99"), (1, "512")] {
                let hall = edited(format);
                for (old, new, paths) in runs {
                    rename(&hall, old, new, paths);
                }
                assert_eq!(hall.alike(MAP), EDITED, "{format} {runs:?}");
                let is = present(&hall);
                assert_eq!(names(&hall, MAP), [&*is; 3], "{format} {runs:?}");
                let held = instances(&hall);
                done(&hall, "extract", &[MAP, &held[at], "--overwrite"]);
                assert_eq!(value(&hall, DOOR, "light", "_falloff_range"), [range]);
                assert_eq!(faces(&hall, DOOR, OLD), 0);
                let states = hall.alike(MAP);
                assert_eq!(states[at], "current", "{format} {runs:?}");
                assert_eq!(states[2], "outdated", "{format} {runs:?}");
            }
        }
    }
}

/// Nothing tells such a prefab from one an author changed.
#[test]
fn an_edit_refuses_where_the_prefab_used_the_new_texture_before() {
    let hall = walls("valve");
    let block = ["box", DOOR, "0,-64,0..32,-32,32", "--texture", NEW];
    done(&hall, "brush", &block);
    place(&hall, "0,0,0", &[]);
    place(&hall, "0,1000,0", &[]);
    let held = instances(&hall);
    let bulb = format!("{}/label:bulb", held[0]);
    done(&hall, "set", &[MAP, &bulb, "_falloff_range=99"]);
    let named = names(&hall, MAP).remove(0);
    let before = [DOOR, MAP].map(|file| hall.read(file));

    rename(&hall, OLD, NEW, &[DOOR]);
    rename(&hall, OLD, NEW, &[MAP]);
    assert_eq!(hall.alike(MAP), ["edited", "current"]);
    assert_eq!(names(&hall, MAP), [named, present(&hall)]);
    let output = hall.run("extract", &[MAP, &held[0], "--overwrite"]);
    assert_eq!(output.code, 1, "{output:?}");
    assert!(output.stderr.contains("--name"), "{output:?}");

    // One run over both knows the prefab it renames in.
    for (file, text) in [DOOR, MAP].into_iter().zip(&before) {
        hall.write(file, text);
    }
    rename(&hall, OLD, NEW, &[DOOR, MAP]);
    done(&hall, "extract", &[MAP, &held[0], "--overwrite"]);
}

#[test]
fn a_link_with_one_edited_copy_keeps_one_version() {
    for format in FORMATS {
        for prefab in ["as it is", "changed since", "gone"] {
            let hall = walls(format);
            place(&hall, "0,0,0", &[]);
            let copies = ["--by", "0,1000,0", "--count", "3", "--linked"];
            done(&hall, "clone", &[&[MAP, "group#1"][..], &copies].concat());
            // One copy was saved by another hand.
            let text = hall.read(MAP);
            let edit = text.replacen("\"_falloff_range\" \"512\"", "\"_falloff_range\" \"99\"", 1);
            assert_ne!(edit, text);
            hall.write(MAP, &edit);
            let door = hall.read(DOOR);
            match prefab {
                "changed since" => change_door(&hall),
                "gone" => std::fs::remove_file(hall.path(DOOR)).expect("removes"),
                _ => {}
            }
            let own = |hall: &Mod| -> Vec<String> {
                hall.states(MAP).into_iter().map(|(own, _)| own).collect()
            };
            let before = own(&hall);
            let paths = if prefab == "gone" {
                &[MAP][..]
            } else {
                &[MAP, DOOR]
            };
            rename(&hall, OLD, NEW, paths);
            assert_eq!(own(&hall), before, "{prefab}");
            let was = renamed_first(format);
            assert_eq!(names(&hall, MAP), [&*was; 4], "{format} {prefab}");
            // The edit put back, the copy is one of them again.
            if prefab != "gone" {
                let state = if prefab == "as it is" {
                    "current"
                } else {
                    "outdated"
                };
                let text = hall.read(MAP);
                hall.write(MAP, &text.replace("\"99\"", "\"512\""));
                assert_eq!(hall.alike(MAP), [state; 4], "{format} {prefab}");
            }
            hall.write(DOOR, &door);
        }
    }
}

/// An instance edited since an older version that no copy shows keeps its
/// name: nothing says what that version is once renamed.
#[test]
fn an_edited_instance_of_an_older_version_keeps_its_name() {
    let hall = edited("valve");
    change_door(&hall);
    let before = names(&hall, MAP);
    rename(&hall, OLD, NEW, &[MAP, DOOR]);
    let after = names(&hall, MAP);
    assert_eq!(after[..2], before[..2]);
    assert_eq!(after[2], renamed_first("valve"));
    assert_eq!(hall.alike(MAP), ["edited", "edited", "outdated"]);
}

fn refuses(hall: &Mod, words: &[&str]) -> Output {
    let files = [MAP, DOOR];
    let before = files.map(|file| hall.read(file));
    let output = hall.run("rename-texture", words);
    assert_eq!(output.code, 1, "{output:?}");
    assert_eq!(files.map(|file| hall.read(file)), before, "{output:?}");
    output
}

#[test]
fn a_rename_that_leaves_the_prefab_behind_refuses() {
    for format in FORMATS {
        let hall = mixed(format);
        done(&hall, "new", &[YARD, "--format", format]);
        let wall = ["box", YARD, "0,0,0..64,64,64", "--texture", OLD];
        done(&hall, "brush", &wall);
        let yard = hall.read(YARD);
        for more in [&[][..], &["--dry-run"], &["--json"]] {
            let words = [&["TEST/Grid64", NEW, "maps/"][..], more].concat();
            let output = refuses(&hall, &words);
            assert_eq!(hall.read(YARD), yard);
            let field = "\u{1}";
            let reason = Reason::each(field)
                .into_iter()
                .find(|reason| matches!(reason, Reason::KeepsOldName { .. }));
            let message = reason.expect("the reason").to_string();
            for says in message
                .split(field)
                .chain(["and 4 more are instances of `door`"])
            {
                assert!(output.stderr.contains(says), "{says}: {output:?}");
            }
        }
        // The run it names, as printed.
        let output = refuses(&hall, &[OLD, NEW, "maps/"]);
        let steps = commands(&output.stderr);
        let step = steps.iter().find(|words| words[0] == "rename-texture");
        let words: Vec<&str> = step.expect("the way out")[1..]
            .iter()
            .map(String::as_str)
            .collect();
        let told = done(&hall, "rename-texture", &words);
        assert!(told.contains("Wrote 3 of 3 maps"), "{told}");
        assert_in_step(&hall, &renamed_first(format), &told);

        // One face of one instance is an edit, and no business of the prefab.
        let hall = mixed(format);
        let held = instances(&hall);
        done(&hall, "retexture", &[MAP, &held[0], NEW]);
        assert!(faces(&hall, MAP, NEW) > 0);
    }
}

/// A prefab counts as renamed too by the file it is, not by its spelling.
#[cfg(unix)]
#[test]
fn a_prefab_under_another_spelling_is_in_the_run() {
    let hall = mixed("valve");
    std::fs::create_dir(hall.path("other")).expect("a folder");
    let linked = hall.path("other/any.map");
    std::os::unix::fs::symlink(hall.path(DOOR), &linked).expect("a link");
    let linked = linked.display().to_string();
    let dotted = hall.path("maps/../prefabs/door.prefab.map");
    let dotted = dotted.display().to_string();
    for spelled in [linked, dotted] {
        let hall_before = [MAP, DOOR].map(|file| hall.read(file));
        // The prefab is written first here too.
        stop_after_one(&hall);
        let output = hall.run("rename-texture", &[OLD, NEW, MAP, &spelled]);
        assert_eq!(output.code, 1, "{output:?}");
        assert_eq!(faces(&hall, DOOR, OLD), 0, "{output:?}");
        for (file, text) in [MAP, DOOR].into_iter().zip(&hall_before) {
            hall.write(file, text);
        }
        rename(&hall, OLD, NEW, &[MAP, &spelled, "--dry-run"]);
    }
}

/// A prefab of the same name in another mod is another prefab.
#[test]
fn a_prefab_of_another_mod_is_not_the_instances_own() {
    let (hall, other) = (mixed("valve"), mixed("valve"));
    let theirs = other.path(DOOR).display().to_string();
    let output = refuses(&hall, &[OLD, NEW, MAP, &theirs]);
    let own = hall.path(DOOR).display().to_string();
    assert!(output.stderr.contains(&own), "{output:?}");
    // Both mods in one run.
    let their_map = other.path(MAP).display().to_string();
    rename(&hall, OLD, NEW, &[MAP, &their_map, &theirs, DOOR]);
    for held in [&hall, &other] {
        assert_in_step(held, &renamed_first("valve"), "both");
    }
}

/// Change the map on disk after the run's first write, so that its own
/// write fails.
fn stop_after_one(hall: &Mod) {
    let path = hall.path(MAP);
    AFTER_WRITE.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || {
            let text = std::fs::read_to_string(&path).expect("reads");
            std::fs::write(&path, format!("{text}// saved\n")).expect("writes");
        }));
    });
}

#[test]
fn a_write_that_fails_leaves_a_rename_update_prefabs_finishes() {
    for format in FORMATS {
        // Either finishes it: the update inside the instances, the same
        // rename everywhere.
        for finish in ["update-prefabs", "rename-texture"] {
            let hall = mixed(format);
            stop_after_one(&hall);
            let (code, ran) = hall.json("rename-texture", &[OLD, NEW, MAP, DOOR]);
            assert_eq!(code, 1, "{ran}");
            let files = ran["files"].as_array().expect("files").iter();
            let written: Vec<(bool, bool)> = files
                .map(|file| {
                    let name = file["file"].as_str().expect("a name");
                    let written = file["written"].as_bool().expect("a flag");
                    (name.ends_with("door.prefab.map"), written)
                })
                .collect();
            assert_eq!(written, [(false, false), (true, true)], "{ran}");
            assert_eq!(hall.alike(MAP), ["outdated"; 5]);
            let door = hall.read(DOOR);
            match finish {
                "update-prefabs" => {
                    done(&hall, finish, &["door", MAP]);
                    assert_eq!(hall.alike(MAP), ["current"; 5]);
                    // The loose brush alone is left.
                    assert_eq!(faces(&hall, MAP, OLD), 6);
                }
                _ => {
                    rename(&hall, OLD, NEW, &[MAP, DOOR]);
                    assert_in_step(&hall, &renamed_first(format), finish);
                    continue;
                }
            }
            assert_eq!(hall.read(DOOR), door);
        }
    }
}

#[test]
fn a_rename_by_case_alone_keeps_instances_in_step() {
    let new = "TEST/Grid64";
    for paths in [&[&[MAP, DOOR][..]][..], &[&[DOOR], &[MAP]]] {
        let hall = edited("valve");
        for paths in paths {
            rename(&hall, OLD, new, paths);
        }
        assert_eq!(hall.alike(MAP), EDITED);
        assert_eq!(names(&hall, MAP), [&*present(&hall); 3]);
    }
}

#[test]
fn an_instance_in_a_locked_region_holds_its_name_unless_forced() {
    let hall = edited("valve");
    let region = [
        ("classname", "map_region"),
        ("name", "vault"),
        ("locked", "1"),
    ];
    // Around the one that holds no face of the old name.
    let around = plain([-512.0, 900.0, -512.0], [512.0, 1500.0, 512.0]);
    hall.write(MAP, &(hall.read(MAP) + &entity(90, &region, &[around])));
    let output = refuses(&hall, &[OLD, NEW, MAP, DOOR]);
    assert!(output.stderr.contains("`vault`"), "{output:?}");
    let told = rename(&hall, OLD, NEW, &[MAP, DOOR, "--force-lock"]);
    assert!(told.contains("(--force-lock)"), "{told}");
    assert_eq!(names(&hall, MAP), [&*present(&hall); 3]);
}

/// A map whose instances hold another texture by now is written for their
/// names alone, and the report says so.
#[test]
fn a_map_with_no_face_to_rename_may_have_a_name_to_change() {
    let hall = walls("valve");
    place(&hall, "0,0,0", &[]);
    done(&hall, "retexture", &[MAP, "group#1", "test/wide128x32"]);
    rename(&hall, OLD, NEW, &[DOOR]);
    let before = hall.read(MAP);
    let dry = rename(&hall, OLD, NEW, &[MAP, "--dry-run"]);
    assert_eq!(hall.read(MAP), before);
    assert!(dry.contains("not written (dry run)"), "{dry}");
    let (_, ran) = hall.json("rename-texture", &[OLD, NEW, MAP, "--dry-run"]);
    let note = ran["files"][0]["notes"][0].as_str().expect("a note");
    let told = rename(&hall, OLD, NEW, &[MAP]);
    assert!(told.contains("no face to rename; written"), "{told}");
    assert!(told.contains(note), "{note}: {told}");
    assert_eq!(names(&hall, MAP), [present(&hall)]);
    done(&hall, "extract", &[MAP, "group#1", "--overwrite"]);
    // Nothing is left to do.
    let output = hall.run("rename-texture", &[OLD, NEW, MAP]);
    assert_eq!(output.code, 1, "{output:?}");
}

/// The texture's file may be renamed before the maps, or after them.
#[test]
fn the_textures_file_may_go_first_or_last() {
    let file = |hall: &Mod, name: &str| hall.path(&format!("textures/{name}.png"));
    let to = "test/basalt";
    for paths in [&[&[MAP, DOOR][..]][..], &[&[DOOR], &[MAP]]] {
        let hall = mixed("valve");
        std::fs::rename(file(&hall, OLD), file(&hall, to)).expect("renames");
        for paths in paths {
            rename(&hall, OLD, to, paths);
        }
        assert_eq!(hall.alike(MAP), MIXED);
        assert_eq!(names(&hall, MAP)[2..], [&*present(&hall); 3]);
    }

    for paths in [&[&[MAP, DOOR][..]][..], &[&[DOOR], &[MAP]]] {
        let hall = mixed("valve");
        // One more, edited.
        place(&hall, "0,4000,0", &[]);
        let held = instances(&hall).pop().expect("the edited one");
        let bulb = format!("{held}/label:bulb");
        done(&hall, "set", &[MAP, &bulb, "_falloff_range=99"]);
        let told: Vec<String> = paths
            .iter()
            .map(|paths| rename(&hall, OLD, to, paths))
            .collect();
        let last = told.last().expect("a run");
        assert!(last.contains("take it to be the size of"), "{last}");
        std::fs::rename(file(&hall, OLD), file(&hall, to)).expect("renames");
        assert_eq!(hall.alike(MAP), [&MIXED[..], &["edited"]].concat());
        assert_eq!(names(&hall, MAP)[2..], [&*present(&hall); 4]);
        done(&hall, "extract", &[MAP, &held, "--overwrite"]);
    }
}

/// A lamp has no face, so no rename is its business.
#[test]
fn an_instance_of_an_untouched_prefab_keeps_its_name() {
    let hall = mixed("valve");
    done(&hall, "place", &[MAP, "lamp", "--at", "0,4000,0"]);
    let lamp = hall.read(LAMP);
    hall.write(LAMP, &lamp.replace("\"256\"", "\"512\""));
    let before = names(&hall, MAP).pop();
    rename(&hall, OLD, NEW, &[MAP, "prefabs/"]);
    assert_eq!(names(&hall, MAP).pop(), before);
    assert_eq!(hall.alike(MAP).pop().as_deref(), Some("outdated"));
}
