//! `update-prefabs`: what one map, one link or one copy holds back, that the
//! rest is written, and that the way out it names lets it go.
//!
//! See: context/lib/testing_guide.md

use std::collections::BTreeSet;

use super::place_tests::{LAMP, MAP, done, hall, lamp, links};
use super::update_tests::{named, place, rooms, rows, update, wider};
use super::values_tests::{PREFAB, commands, run_all, saved_with, ways};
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
            assert!(held[2].2.contains("prefabs/post.prefab.map"), "{ran:?}");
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
fn a_nested_link_updates_once_unlinked() {
    let hall = rooms();
    // One beside it in each room, on its link, as TrenchBroom's linked
    // duplicate leaves it.
    let lamp = named(&hall, "prefab:lamp").remove(0);
    done(&hall, "clone", &[MAP, &lamp, "--by", "0,0,64"]);
    let (instances, _) = links(&hall, MAP);
    let distinct: BTreeSet<&String> = instances.iter().collect();
    let distinct: Vec<&String> = distinct.into_iter().collect();
    hall.write(MAP, &hall.read(MAP).replace(distinct[1], distinct[0]));
    hall.write(LAMP, &wider());
    let ran = rows(&hall, &["lamp", MAP]);
    assert_eq!(ran.len(), 1, "{ran:?}");
    assert_eq!(ran[0].1, "left", "{ran:?}");
    assert!(ran[0].2.contains("`unlink "), "{ran:?}");
    let way = commands(&ran[0].2);
    let way = way.iter().find(|words| words[0] == "unlink").expect("one");
    let words: Vec<&str> = way[1..].iter().map(String::as_str).collect();
    done(&hall, "unlink", &words);
    let told = update(&hall, &["lamp", MAP]);
    assert_eq!(hall.alike(MAP), ["current"; 8], "{told}");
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
