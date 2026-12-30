//! The refusals over a group in a prefab's file or in an instance, whose ways
//! lead to the same contents through a map.
//!
//! See: context/lib/testing_guide.md

use super::super::extract_tests::{NEW, named};
use super::super::place_tests::{DOOR, LAMP, MAP, done, hall, lamp, links};
use super::super::update_tests::place;
use super::*;

pub(super) const ORIGIN: [f64; 3] = [0.0; 3];

pub(super) fn in_prefab_file() -> Walk {
    // A label of its own, since the door's bulb has the lamp's.
    let glow = || {
        let hall = hall("valve");
        hall.write(LAMP, &lamp().replace("\"bulb\"", "\"glow\""));
        hall
    };
    let steps = |hall: &Mod, verb: &str, run: &dyn Fn(&[&str])| {
        let one = |name: &str| named(hall, MAP, name).remove(0);
        match verb {
            "place" => {
                run(&[MAP, "lamp", "--at", "0,0,64"]);
                run(&[MAP, "door", "--at", "0,0,0"]);
            }
            "ungroup" => run(&[MAP, &one("prefab:lamp")]),
            "put" => run(&[MAP, "label:glow", "--into", &one("prefab:door")]),
            "set" => run(&[DOOR, "label:glow", "light=300"]),
            _ => run(&[MAP, &one("prefab:door"), "--overwrite"]),
        }
    };
    let both = way(&["place…", "ungroup…", "put…", "extract…", "set…"])
        .described(steps)
        .done()
        .asked(|hall| {
            let mut whole = holds(&self::hall("valve").read(DOOR), None, ORIGIN);
            whole.extend(holds(&hall.read(LAMP), None, [0.0, 0.0, -64.0]));
            whole.sort_unstable();
            assert_eq!(holds(&hall.read(DOOR), None, ORIGIN), whole);
            assert_eq!(hall.alike(MAP), ["current"]);
        });
    let first = refuses(&["place", DOOR, "lamp", "--at", "0,0,64"]);
    walk("into a prefab's file", glow, first, vec![both]).says("`put` what it held `--into`")
}

pub(super) fn from_prefab_file() -> Walk {
    let steps = |hall: &Mod, verb: &str, run: &dyn Fn(&[&str])| match verb {
        "place" => run(&[MAP, "door", "--at", "0,0,0"]),
        "ungroup" => run(&[MAP, &loose(hall, "prefab:door")]),
        _ => {
            let leaf = loose(hall, "leaf");
            run(&[MAP, &leaf, "--name", "new", "--pivot", "0,0,0"]);
        }
    };
    let leaf = way(&["place…", "ungroup…", "extract…"])
        .described(steps)
        .done()
        .asked(|hall| {
            let leaf = holds(&hall.read(DOOR), Some("leaf"), ORIGIN);
            assert_eq!(holds(&hall.read(NEW), None, ORIGIN), leaf);
            assert_eq!(hall.alike(MAP), ["current"]);
        });
    let first = refuses(&[
        "extract", DOOR, "group#2", "--name", "new", "--pivot", "0,0,0",
    ]);
    walk("from a prefab's file", || hall("valve"), first, vec![leaf])
}

fn current() -> Mod {
    let hall = hall("valve");
    place(&hall, &["door", "--at", "0,0,0"]);
    hall
}

/// One edited, with its prefab's file gone.
fn gone() -> Mod {
    let hall = current();
    let switch = format!("{}/class:switch", named(&hall, MAP, "leaf")[0]);
    done(&hall, "move", &[MAP, &switch, "0,0,16"]);
    std::fs::remove_file(hall.path(DOOR)).expect("removes");
    hall
}

/// One in each of two linked rooms.
fn rooms() -> Mod {
    let hall = current();
    let door = named(&hall, MAP, "prefab:door").remove(0);
    done(&hall, "group", &[MAP, &door, "--name", "room"]);
    let room = named(&hall, MAP, "room").remove(0);
    let clone = [MAP, &room, "--linked", "--by", "0,1024,0"];
    done(&hall, "clone", &clone);
    hall
}

/// The leaf of a door that is an instance: current, edited with no prefab
/// left to place, and in linked rooms.
pub(super) fn inside_instance() -> Vec<Walk> {
    let steps = |hall: &Mod, verb: &str, run: &dyn Fn(&[&str])| match verb {
        "ungroup" => {
            // The copy, and the instance in it where that is a room.
            for around in ["room", "prefab:door"] {
                if !named(hall, MAP, around).is_empty() {
                    run(&[MAP, &loose(hall, around)]);
                }
            }
        }
        "extract" => {
            let leaf = loose(hall, "leaf");
            run(&[MAP, &leaf, "--name", "new", "--pivot", "0,0,8192"]);
        }
        _ => {
            let left = "bounds:-4096,-4096,6144..4096,4096,10240";
            run(&[MAP, &loose(hall, "prefab:new")]);
            run(&[MAP, left, "--all"]);
        }
    };
    let walk = |name: &str, hall: fn() -> Mod| {
        let leaf = way(&["clone", "ungroup…", "extract…", "remove…"])
            .gap("<x,y,z>", "0,0,8192")
            .described(steps)
            .done()
            .asked(move |walked| {
                let (before, map) = (hall(), walked.read(MAP));
                let stood = before.read(MAP);
                let leaf = holds(&stood, Some("leaf"), ORIGIN);
                assert_eq!(holds(&walked.read(NEW), None, ORIGIN), leaf);
                // The instance is as it was, on the links it had.
                assert_eq!(holds(&map, None, ORIGIN), holds(&stood, None, ORIGIN));
                assert_eq!(walked.states(MAP), before.states(MAP));
                let tied = |ids: Vec<String>| {
                    let first = |id| ids.iter().position(|held| held == id);
                    ids.iter().map(first).collect::<Vec<_>>()
                };
                let (own, others) = links(walked, MAP);
                let (own_before, others_before) = links(&before, MAP);
                assert_eq!(tied(own), tied(own_before));
                assert_eq!(tied(others), tied(others_before));
            });
        let first = refuses(&[
            "extract", MAP, "group#2", "--name", "new", "--pivot", "0,0,0",
        ]);
        super::walk(name, hall, first, vec![leaf])
    };
    vec![
        walk("a leaf in an instance", current),
        walk("a leaf in one edited, its prefab gone", gone),
        walk("a leaf in one in linked rooms", rooms),
    ]
}
