//! `update-prefabs`: what one map, one link or one copy holds back, that the
//! rest is written, and that the way out it names lets it go.
//!
//! See: context/lib/testing_guide.md

use super::place_tests::{LAMP, MAP, done, hall, lamp, value};
use super::update_tests::{named, place, rows, update, wider};
use super::values_tests::{PREFAB, run_all, saved_with, ways};
use crate::map::index::descriptor::shell_word;
use crate::map::prefab::test_mod::{Mod, as_printed};
use crate::map::test_maps::{entity, set_read_only};

const YARD: &str = "maps/yard.map";
const POST: &str = "prefabs/post.prefab.map";
const BUST: &str = "prefabs/bust.prefab.map";

#[test]
fn a_folder_updates_what_it_can_and_reports_the_rest() {
    let hall = hall("valve");
    hall.write(POST, &lamp());
    hall.write(BUST, &lamp());
    for (at, prefab) in ["lamp", "lamp", "post", "bust"].into_iter().enumerate() {
        place(&hall, &[prefab, "--at", &format!("0,{},0", at * 512)]);
    }
    let edited = named(&hall, "prefab:lamp").remove(1);
    let bulb = format!("{edited}/label:bulb");
    done(&hall, "set", &[MAP, &bulb, "_falloff_range=64"]);
    hall.write(YARD, &hall.read(MAP));
    std::fs::remove_file(hall.path(POST)).expect("removes");
    hall.write(BUST, "<<<<<<< ours\n");
    hall.write(LAMP, &wider());

    for dry in [true, false] {
        let words = ["--all", "maps/", "--dry-run"];
        let ran = rows(&hall, &words[..2 + usize::from(dry)]);
        assert_eq!(ran.len(), 8, "{ran:?}");
        for held in ran.chunks(4) {
            let done: Vec<&str> = held.iter().map(|row| row.1.as_str()).collect();
            assert_eq!(done, ["rebuilt", "left", "left", "left"], "{ran:?}");
            assert!(held[1].2.contains("--overwrite"), "{ran:?}");
            assert!(held[2].2.contains(&as_printed(POST)), "{ran:?}");
            assert!(held[3].2.contains("line 1"), "{ran:?}");
        }
    }
    for map in [MAP, YARD] {
        let states: Vec<String> = hall.alike(map);
        let expected = ["current", "edited", "no usable prefab", "no usable prefab"];
        assert_eq!(states, expected, "{map}");
    }
}

#[test]
fn a_map_that_does_not_read_or_write_stops_the_run() {
    let hall = hall("valve");
    place(&hall, &["lamp", "--at", "0,0,0"]);
    hall.write(LAMP, &wider());
    hall.write("maps/broken.map", "{\n");
    let before = hall.read(MAP);
    let output = hall.run("update-prefabs", &["lamp", "maps/"]);
    assert_eq!(output.code, 2, "{output:?}");
    assert_eq!(hall.read(MAP), before);
    hall.write("maps/broken.map", &before);
    set_read_only(hall.path(MAP).to_str().expect("a path"));
    let output = hall.run("update-prefabs", &["lamp", "maps/"]);
    assert_eq!(output.code, 1, "{output:?}");
    assert_eq!(hall.read("maps/broken.map"), before);
}

#[test]
fn a_rebuild_another_verb_would_refuse_is_left_with_its_reason() {
    let hall = hall("valve");
    let named = |name: &str| {
        let keys = [
            ("classname", "kinematic_waypoint"),
            ("origin", "0 0 16"),
            ("label", "way"),
            ("name", name),
        ];
        let header = lamp();
        let world = header.split("// entity 1").next().expect("a world");
        format!("{world}{}", entity(1, &keys, &[]))
    };
    hall.write(POST, &named("stop"));
    place(&hall, &["post", "--at", "0,0,0"]);
    place(&hall, &["lamp", "--at", "0,512,0"]);
    let mover = entity(
        91,
        &[
            ("classname", "kinematic_waypoint"),
            ("origin", "0 0 256"),
            ("name", "from"),
            ("next", "stop"),
        ],
        &[],
    );
    hall.write(MAP, &(hall.read(MAP) + &mover));
    hall.write(POST, &named("halt"));
    hall.write(LAMP, &wider());
    let ran = rows(&hall, &["--all", MAP]);
    assert_eq!(ran[0].1, "left", "{ran:?}");
    assert!(ran[0].2.contains("next"), "{ran:?}");
    assert_eq!(ran[1].1, "rebuilt", "{ran:?}");
    assert_eq!(hall.alike(MAP), ["outdated", "current"]);
}

#[test]
fn a_cut_reference_holds_its_link_until_the_named_set() {
    let hall = saved_with("door_east");
    // As an editor saved it, the prefab the same: nothing to rebuild, still
    // told.
    let prefab = hall.read(PREFAB);
    hall.write(PREFAB, &prefab.replace("\"64\"", "\"96\""));
    for words in [&["door", MAP][..], &["door", MAP, "--overwrite"]] {
        let ran = rows(&hall, words);
        let done: Vec<&str> = ran.iter().map(|row| row.1.as_str()).collect();
        let expected = match words.len() {
            2 => ["rebuilt", "left"],
            _ => ["none", "left"],
        };
        assert_eq!(done, expected, "{ran:?}");
        assert!(ran[1].2.contains("target_tag"), "{ran:?}");
    }
    let told = rows(&hall, &["door", MAP]).remove(1).2;
    run_all(&hall, &ways(&told)[0]);
    update(&hall, &["door", MAP]);
    assert_eq!(hall.alike(MAP), ["current"; 2]);
}

#[test]
fn a_prefabs_new_tag_holds_back_the_value_it_cuts() {
    let hall = saved_with("door door_east");
    let prefab = hall.read(PREFAB);
    let retagged = prefab
        .replace("\"_tags\" \"door\"", "\"_tags\" \"gate\"")
        .replace("\"target_tag\" \"door\"", "\"target_tag\" \"gate\"");
    hall.write(PREFAB, &retagged);
    let ran = rows(&hall, &["door", MAP]);
    assert!(ran.iter().all(|row| row.1 == "left"), "{ran:?}");
    for (_, _, told) in &ran {
        run_all(&hall, &ways(told)[0]);
    }
    update(&hall, &["door", MAP]);
    assert_eq!(hall.alike(MAP), ["current"; 2]);
}

#[test]
fn a_prefab_file_under_the_paths_holds_no_instance_to_update() {
    let hall = hall("valve");
    let told = update(&hall, &["--all", "prefabs/"]);
    assert!(told.contains("No prefab instance in 2 maps"), "{told}");
}

/// The notes of each row of a run.
fn notes(hall: &Mod, words: &[&str]) -> Vec<String> {
    let (code, ran) = hall.json("update-prefabs", words);
    assert_eq!(code, 0, "{ran}");
    let rows = ran["files"][0]["instances"].as_array().expect("rows");
    rows.iter().map(|row| row["notes"].to_string()).collect()
}

const DRY: [&str; 4] = ["--all", "maps/", "--overwrite", "--dry-run"];

// Regression: an instance a rebuild around it had dropped was looked up in the
// map as written by its place in the map as read, and the run panicked.
#[test]
fn an_instance_inside_a_rebuilt_one_is_told_as_gone() {
    for missing in [true, false] {
        let hall = hall("valve");
        place(&hall, &["lamp", "--at", "0,0,0"]);
        place(&hall, &["door", "--at", "0,1024,0"]);
        let lamp = named(&hall, "prefab:lamp").remove(0);
        let door = named(&hall, "prefab:door").remove(0);
        done(&hall, "put", &[MAP, &lamp, "--into", &door]);
        if missing {
            std::fs::remove_file(hall.path(LAMP)).expect("removes");
        }
        let before = hall.read(MAP);
        for words in [&DRY[..], &DRY[..3]] {
            assert_eq!(hall.read(MAP), before);
            let ran = notes(&hall, words);
            let told = format!("was rebuilt without '{lamp}', an instance of `lamp`");
            assert!(ran.iter().any(|row| row.contains(&told)), "{ran:?}");
            hall.write(MAP, &before);
            let mut ran = rows(&hall, words);
            ran.sort_unstable();
            let done: Vec<_> = ran.iter().map(|row| (&*row.0, &*row.1)).collect();
            assert_eq!(done, [(&*lamp, "gone"), (&*door, "rebuilt")]);
            assert_eq!(ran[0].2, "");
        }
        assert_eq!(hall.alike(MAP), ["current"]);
        assert_eq!(value(&hall, MAP, "light", "light").len(), 1);
    }
}

#[test]
fn a_link_one_copy_of_goes_names_those_left() {
    let hall = hall("valve");
    place(&hall, &["lamp", "--at", "0,0,0"]);
    let copies = ["--by", "0,512,0", "--linked"];
    done(&hall, "clone", &[&[MAP, "group#1"][..], &copies].concat());
    place(&hall, &["door", "--at", "0,1024,0"]);
    let lamps = named(&hall, "prefab:lamp");
    let door = named(&hall, "prefab:door").remove(0);
    done(&hall, "put", &[MAP, &lamps[0], "--into", &door]);
    std::fs::remove_file(hall.path(LAMP)).expect("removes");
    let before = hall.read(MAP);
    for words in [&DRY[..], &DRY[..3]] {
        let ran = notes(&hall, words);
        let told = format!("'{}' is gone", lamps[0]);
        assert!(ran.iter().any(|row| row.contains(&told)), "{ran:?}");
        hall.write(MAP, &before);
        let ran = rows(&hall, words);
        let row = ran.iter().find(|row| row.0.contains(&lamps[0]));
        let (_, done, told) = row.expect("the link's row");
        assert_eq!(done, "left", "{ran:?}");
        assert!(told.contains(&format!("'{}' --adopt", lamps[1])), "{told}");
        assert!(!told.contains(&lamps[0]), "{told}");
    }
}

/// A prefab file of one waypoint.
fn waypoint(label: &str, keys: &[(&str, &str)]) -> String {
    let own = [
        ("classname", "kinematic_waypoint"),
        ("origin", "0 0 16"),
        ("label", label),
    ];
    let header = lamp();
    let world = header.split("// entity 1").next().expect("a world");
    format!("{world}{}", entity(1, &[&own[..], keys].concat(), &[]))
}

/// Halving parts two that wait for each other, once a third is refused.
#[test]
fn two_that_pass_only_together_pass_beside_one_that_never_does() {
    let hall = hall("valve");
    // Each of the first two names the other.
    let files = |[stop, go, last]: [&str; 3]| {
        hall.write(POST, &waypoint("way", &[("name", stop), ("next", go)]));
        hall.write(BUST, &waypoint("start", &[("name", go), ("next", stop)]));
        hall.write(LAMP, &waypoint("end", &[("name", last)]));
    };
    files(["stop", "go", "last"]);
    for (at, prefab) in ["post", "bust", "lamp"].into_iter().enumerate() {
        place(&hall, &[prefab, "--at", &format!("0,{},0", at * 512)]);
    }
    let own = [
        ("classname", "kinematic_waypoint"),
        ("origin", "0 0 256"),
        ("name", "from"),
        ("next", "last"),
    ];
    hall.write(MAP, &(hall.read(MAP) + &entity(91, &own, &[])));
    files(["halt", "gone", "done"]);
    for alone in ["post", "bust"] {
        assert_eq!(rows(&hall, &[alone, MAP])[0].1, "left", "{alone}");
    }
    let ran = rows(&hall, &["--all", MAP]);
    let done: Vec<&str> = ran.iter().map(|row| row.1.as_str()).collect();
    assert_eq!(done, ["rebuilt", "rebuilt", "left"], "{ran:?}");
    assert_eq!(hall.alike(MAP), ["current", "current", "outdated"]);
}

#[test]
fn an_unreadable_project_fgd_warns_once_a_run() {
    let hall = hall("valve");
    place(&hall, &["lamp", "--at", "0,0,0"]);
    hall.write(YARD, &hall.read(MAP));
    let project = "[package]\nname = \"m\"\nmod = \"m\"\n\n[trenchbroom]\n\
                   definitions = [\"broken.fgd\"]\n";
    hall.write("postretro.toml", project);
    hall.write("broken.fgd", "@PointClass = sconce : \"Sconce\"\n[\n");
    let told = update(&hall, &["--all", "maps/"]);
    let says = "the tool goes on without";
    assert_eq!(told.matches(says).count(), 1, "{told}");
}

/// A note of an edit of one map leaves the map out of its commands.
#[test]
fn a_note_on_a_turned_reference_names_the_map() {
    let hall = hall("valve");
    hall.write(POST, &waypoint("way", &[("name", "aside")]));
    place(&hall, &["post", "--at", "0,0,0"]);
    let point = |id: usize, origin: &str, keys: &[(&str, &str)]| {
        let own = [("classname", "kinematic_waypoint"), ("origin", origin)];
        entity(id, &[&own[..], keys].concat(), &[])
    };
    let walk = point(91, "0 0 0", &[("name", "from"), ("next", "stop")]);
    let stop = point(92, "0 4096 0", &[("name", "stop")]);
    hall.write(MAP, &(hall.read(MAP) + &walk + &stop));
    let words = [MAP, "group#1", "kinematic_waypoint@0,0,0", "--name", "set"];
    done(&hall, "group", &words);
    let words = [POST, "kinematic_waypoint", "--origin", "0,0,48"];
    done(
        &hall,
        "add",
        &[&words[..], &["name=stop", "label=near"]].concat(),
    );
    let output = hall.run("update-prefabs", &["post", MAP]);
    let told = output.stdout + &output.stderr;
    assert!(told.contains("`set "), "{told}");
    let file = hall.path(MAP).display().to_string();
    let map = shell_word(&file);
    for command in told.split("`set ").skip(1) {
        assert!(command.starts_with(&*map), "{told}");
    }
}
