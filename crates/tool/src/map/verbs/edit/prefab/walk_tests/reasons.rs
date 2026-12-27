//! Every [`Reason`], over `place`, `extract` and what gives an instance a
//! protected value.
//!
//! See: context/lib/testing_guide.md

use super::super::extract_tests::{NEW, PLAIN, drawn, hall_with_lamp, named, pillar};
use super::super::place_tests::{DOOR, LAMP, MAP, done, hall, lamp, value};
use super::super::update_tests::place;
use super::super::values_tests::{commands, run_all, unholdable, ways};
use super::inside::{ORIGIN, from_prefab_file, in_prefab_file, inside_instance};
use super::*;
use crate::map::prefab::Reason;
use crate::map::prefab::test_mod::saved_at;
use crate::map::prefab::tests::saved;

const YARD: &str = "maps/yard.map";
const PLACE: [&str; 5] = ["place", MAP, "lamp", "--at", "0,0,0"];

/// Every way each reason is worded, with a mod that reaches it.
fn walks(reason: &Reason) -> Vec<Walk> {
    match reason {
        Reason::InPrefabFile { .. } => vec![in_prefab_file()],
        Reason::NoPrefab { .. } => no_prefab(),
        Reason::UnreadPrefab { .. } => vec![unread_prefab()],
        Reason::OtherFormat { .. } => {
            let other = || {
                let hall = hall("valve");
                hall.write(MAP, &hall.read(MAP).replace("Valve", "Standard"));
                hall
            };
            vec![walk("the other format", other, refuses(&PLACE), Vec::new())]
        }
        // Each thing no prefab may hold is walked by `unfit`.
        Reason::HeldBack { .. } => super::unfit::held_back(),
        Reason::FromPrefabFile { .. } => vec![from_prefab_file()],
        Reason::InsideInstance { .. } => inside_instance(),
        Reason::BadName { .. } => bad_name(),
        Reason::NameTaken { .. } => vec![name_taken()],
        Reason::NameHeld { .. } => name_held(),
        Reason::OffAxes { .. } => off_axes(),
        Reason::NamesDiffer { .. } => names_differ(),
        Reason::ReachesOut { .. } => vec![reaches_out()],
        Reason::NoInstance { .. } => vec![no_instance()],
        Reason::ChangedSince { .. } => changed_since(),
        Reason::KeepsOldName { .. } => vec![keeps_old_name()],
        Reason::Stands { .. } => vec![stands()],
        Reason::CutsReference { .. } => {
            holding(reason, "a scoped switch", 2);
            Vec::new()
        }
        Reason::CutsPool { .. } => {
            holding(reason, "a pool's spawner", 1);
            Vec::new()
        }
        Reason::TurnsReference { .. } => {
            holding(reason, "a waypoint's name another there has", 1);
            Vec::new()
        }
    }
}

#[test]
fn every_reason_names_ways_out_that_work() {
    for reason in Reason::each(FIELD) {
        for walk in walks(&reason) {
            walk.take(&reason.to_string());
        }
    }
}

/// `extract` of `group` in the map, as a new prefab `name` with its pivot at
/// `pivot`.
fn anew(group: &str, name: &str, pivot: &str) -> First {
    refuses(&["extract", MAP, group, "--name", name, "--pivot", pivot])
}

fn no_prefab() -> Vec<Walk> {
    let post = refuses(&["place", MAP, "post", "--at", "0,512,0"]);
    let make = || {
        way(&["extract"])
            .gap("<map>", MAP)
            .gap("<group>", "group#1")
            .gap("<x,y,z>", "32,32,0")
            .asked(|hall| assert_eq!(hall.alike(MAP), ["current"; 2]))
    };
    let none = walk("no file", || pillar("valve"), post, vec![make()]);

    let near = || {
        let hall = pillar("valve");
        hall.write(LAMP, &lamp());
        hall
    };
    let typed = refuses(&["place", MAP, "lapm", "--at", "0,512,0"]);
    let meant = way(&[])
        .instead(&PLACE)
        .asked(|hall| assert_eq!(hall.alike(MAP), ["current"]));
    let close = walk("a name like it", near, typed, vec![meant, make()]);

    // Another map holds the instance, and `check` of that names the way.
    let gone = || {
        let hall = hall_with_lamp();
        hall.write(YARD, &hall.read(MAP));
        hall.write(MAP, &self::hall("valve").read(MAP));
        std::fs::remove_file(hall.path(LAMP)).expect("removes");
        hall
    };
    let kept = || {
        way(&["check"]).done().asked(|hall| {
            let told = hall.run("check", &[YARD]).stdout;
            let mut named = commands(&told).into_iter();
            let extract = named.find(|words| words[0] == "extract" && words.len() > 1);
            let extract = extract.unwrap_or_else(|| panic!("{told}"));
            let extract = extract.iter().map(|word| match word.as_str() {
                "<new" => "kept".to_string(),
                word => word.to_string(),
            });
            let extract = extract.filter(|word| word != "name>");
            run(hall, &extract.collect::<Vec<_>>());
            place(hall, &["kept", "--at", "0,512,0"]);
            assert_eq!([hall.alike(MAP), hall.alike(YARD)].concat(), ["current"; 2]);
            let kept = hall.read("prefabs/kept.prefab.map");
            assert_eq!(holds(&kept, None, ORIGIN), holds(&lamp(), None, ORIGIN));
        })
    };
    let git = || {
        from_git(LAMP, lamp()).asked(|hall| {
            assert_eq!([hall.alike(MAP), hall.alike(YARD)].concat(), ["current"; 2]);
        })
    };
    let first = refuses(&["place", MAP, "lamp", "--at", "0,512,0"]);
    let beside = refuses(&["place", YARD, "lamp", "--at", "0,512,0"]);
    let both = walk("its own map holds one", gone, beside, vec![git(), kept()]);
    let gone = walk("a file that is gone", gone, first, vec![git(), kept()]);
    vec![
        none,
        close.says("did you mean `lamp`"),
        gone.says("maps/yard.map"),
        both.says("maps/yard.map"),
    ]
}

fn unread_prefab() -> Walk {
    let broken = || {
        let hall = hall("valve");
        hall.write(LAMP, "<<<<<<< ours\n");
        hall
    };
    let placed = |hall: &Mod| assert_eq!(hall.alike(MAP), ["current"]);
    let git = from_git(LAMP, lamp()).asked(placed);
    walk("a broken file", broken, refuses(&PLACE), vec![git]).says("only the author can")
}

fn bad_name() -> Vec<Walk> {
    let names = ["Unnamed", "a b", "../new", "new.prefab", "é", ""].into_iter();
    let walks = names.map(|name| {
        let named = way(&[])
            .instead(&[&["extract"][..], &PLAIN].concat())
            .asked(|hall| assert_eq!(hall.alike(MAP), ["current"]));
        let first = anew("group#1", name, "32,32,0");
        walk(name, || pillar("valve"), first, vec![named])
    });
    walks.collect()
}

/// A lamp whose range the map edited, which its prefab does not hold.
fn edited() -> Mod {
    let hall = hall_with_lamp();
    let bulb = [MAP, "group#1/label:bulb", "_falloff_range=99"];
    done(&hall, "set", &bulb);
    hall
}

fn range(hall: &Mod, file: &str) -> Vec<String> {
    value(hall, file, "light", "_falloff_range")
}

fn name_taken() -> Walk {
    let other = way(&[])
        .instead(&[&["extract", MAP, "group#1"][..], &PLAIN[2..]].concat())
        .asked(|hall| {
            assert_eq!(range(hall, NEW), ["99"]);
            assert_eq!(range(hall, LAMP), ["256"]);
        });
    let over = way(&["extract"])
        .gap("<map>", MAP)
        .gap("<group>", "group#1")
        .done()
        .asked(|hall| {
            assert_eq!(range(hall, LAMP), ["99"]);
            assert_eq!(hall.alike(MAP), ["current"]);
        });
    let first = anew("group#1", "lamp", "0,0,0");
    walk("a name taken", edited, first, vec![over, other]).says("another `--name`")
}

/// The name of a prefab whose file is gone, for a group beside its instance
/// and for the instance.
fn name_held() -> Vec<Walk> {
    let gone = || {
        let hall = edited();
        let yard = pillar("valve");
        yard.write(LAMP, &lamp());
        hall.write(YARD, &hall.read(MAP));
        hall.write(MAP, &yard.read(MAP));
        std::fs::remove_file(hall.path(LAMP)).expect("removes");
        hall
    };
    let own = || {
        let hall = edited();
        std::fs::remove_file(hall.path(LAMP)).expect("removes");
        hall
    };
    let other = || {
        way(&[])
            .instead(&[&["extract", MAP, "group#1"][..], &PLAIN[2..]].concat())
            .asked(|hall| assert_eq!(hall.alike(MAP), ["current"]))
    };
    // The prefab is `lamp` again, and saving over it is `--overwrite`'s.
    let taken = from_git(LAMP, lamp()).done().asked(|hall| {
        assert_eq!(hall.alike(YARD), ["edited"]);
        place(hall, &["lamp", "--at", "0,512,0"]);
    });
    let saved = from_git(LAMP, lamp())
        .instead(&["extract", MAP, "group#1", "--overwrite"])
        .asked(|hall| assert_eq!(range(hall, LAMP), ["99"]));
    let first = || anew("group#1", "lamp", "0,0,0");
    vec![
        walk("a held name", gone, first(), vec![taken, other()]).says("maps/yard.map"),
        walk("its own name", own, first(), vec![saved, other()]).says("maps/hall.map"),
    ]
}

/// A map TrenchBroom saved over the door prefab.
fn door(fixture: &str) -> Mod {
    let hall = Mod::new();
    let format = fixture.rsplit('_').next().expect("a format");
    let prefab = saved(&format!("F_door.prefab_{format}"));
    hall.write(DOOR, &prefab);
    hall.write(MAP, &saved_at(fixture, &prefab));
    hall
}

fn off_axes() -> Vec<Walk> {
    let mut walks = vec![walk(
        "one alone at 45 degrees",
        || door("F_door-rot45_valve"),
        anew("group#3", "new", "0,0,0"),
        Vec::new(),
    )];
    for format in ["standard", "valve"] {
        let hall = move || door(&format!("F_door-linked-rot45-leaf-edited_{format}"));
        let whole = move |walked: &Mod, file: &str| {
            // The copy that stands square, in the frame of the prefab.
            let stood = holds(&hall().read(MAP), Some("door"), [256.0, 128.0, 32.0]);
            assert_eq!(holds(&walked.read(file), None, ORIGIN), stood);
            assert_eq!(walked.alike(MAP), ["current"; 2], "{format}");
            assert_eq!(drawn(walked, MAP), drawn(&hall(), MAP), "{format}");
        };
        let over = way(&["extract"])
            .done()
            .asked(move |hall| whole(hall, DOOR));
        let new = way(&["extract"])
            .gap("<x,y,z>", "256,128,32")
            .done()
            .asked(move |hall| whole(hall, NEW));
        let first = refuses(&["extract", MAP, "group#6", "--overwrite"]);
        walks.push(walk("a turned copy, saved over", hall, first, vec![over]));
        let first = anew("group#6", "new", "256,640,32");
        walks.push(walk("a turned copy, made new", hall, first, vec![new]));
    }
    walks
}

fn names_differ() -> Vec<Walk> {
    ["standard", "valve"]
        .into_iter()
        .flat_map(kept_apart)
        .collect()
}

fn kept_apart(format: &'static str) -> Vec<Walk> {
    let hall = move || door(&format!("F_door-linked-leaf-renamed_{format}"));
    let mut walks = Vec::new();
    // Each copy keeps the name it gives its leaf.
    for (group, leaf) in [("group#3", "leaf"), ("group#6", "left_leaf")] {
        let over = refuses(&["extract", MAP, group, "--overwrite"]);
        for (file, first) in [(DOOR, over), (NEW, anew(group, "new", "0,0,0"))] {
            let kept = way(&["unlink", "extract"])
                .gap("<x,y,z>", "0,0,0")
                .done()
                .asked(move |hall| {
                    assert_eq!(named(hall, file, leaf).len(), 1);
                    let states = hall.states(MAP);
                    assert!(states.iter().any(|(own, _)| own == "current"));
                    for leaf in ["leaf", "left_leaf"] {
                        assert_eq!(named(hall, MAP, leaf).len(), 1);
                    }
                });
            walks.push(walk(group, hall, first, vec![kept]).says("\"leaf\" in "));
        }
    }
    walks
}

fn reaches_out() -> Walk {
    let room = || {
        let hall = pillar("valve");
        let clone = [MAP, "group#1", "--by", "512,0,0", "--linked"];
        done(&hall, "clone", &clone);
        done(&hall, "group", &[MAP, "group#1", "--name", "room"]);
        hall
    };
    let parted = way(&["unlink"]).asked(move |hall| {
        assert_eq!(hall.alike(MAP), ["current"]);
        let stood = holds(&room().read(MAP), Some("room"), ORIGIN);
        assert_eq!(holds(&hall.read(NEW), None, ORIGIN), stood);
    });
    walk(
        "a room with one copy of two",
        room,
        anew("group#3", "new", "0,0,0"),
        vec![parted],
    )
}

fn no_instance() -> Walk {
    let made = way(&["extract"])
        .gap("<name>", "new")
        .gap("<x,y,z>", "32,32,0")
        .asked(|hall| assert_eq!(hall.alike(MAP), ["current"]));
    let first = refuses(&["extract", MAP, "group#1", "--overwrite"]);
    walk("a plain group", || pillar("valve"), first, vec![made])
}

fn changed_since() -> Vec<Walk> {
    let first = || refuses(&["extract", MAP, "group#1", "--overwrite"]);
    let anew = || {
        way(&["extract"])
            .gap("<new name>", "new")
            .gap("<x,y,z>", "0,0,0")
            .done()
            .asked(|hall| {
                assert_eq!(range(hall, NEW), ["99"]);
                assert_eq!(hall.alike(MAP), ["current"]);
            })
    };
    let since = || {
        let hall = edited();
        hall.write(LAMP, &lamp().replace("0 0 16", "0 0 32"));
        hall
    };
    let kept = anew().asked(move |hall| {
        assert_eq!(range(hall, NEW), ["99"]);
        assert_eq!(hall.alike(MAP), ["current"]);
        assert_eq!(hall.read(LAMP), since().read(LAMP));
    });
    let named = |hall: &Mod| {
        let text = hall.read(MAP);
        let (before, rest) = text.split_once("prefab:lamp@").expect("an instance");
        let (_, after) = rest.split_once('"').expect("its end");
        hall.write(MAP, &format!("{before}prefab:lamp\"{after}"));
    };
    let unread = move || {
        let hall = edited();
        named(&hall);
        hall
    };
    let copies = move || {
        let hall = edited();
        let clone = [MAP, "group#1", "--by", "0,512,0", "--linked"];
        done(&hall, "clone", &clone);
        named(&hall);
        hall
    };
    let other = way(&["extract"]).done().asked(|hall| {
        assert_eq!(range(hall, LAMP), ["99"]);
        assert_eq!(hall.alike(MAP), ["current"; 2]);
    });
    vec![
        walk("the prefab has changed", since, first(), vec![kept]),
        walk("a name with no version", unread, first(), vec![anew()]),
        walk("another copy has it", copies, first(), vec![other]),
    ]
}

fn keeps_old_name() -> Walk {
    let placed = || {
        let hall = hall("valve");
        done(&hall, "place", &[MAP, "door", "--at", "0,0,0"]);
        hall
    };
    let renamed = way(&["rename-texture"]).done().asked(|hall| {
        assert_eq!(hall.alike(MAP), ["current"]);
        for file in [MAP, DOOR] {
            assert!(!hall.read(file).contains("test/grid64"), "{file}");
        }
    });
    let first = refuses(&["rename-texture", "test/grid64", "test/stone", MAP]);
    walk("a prefab left behind", placed, first, vec![renamed])
}

fn stands() -> Walk {
    let twice = || {
        let hall = hall("valve");
        place(&hall, &["lamp", "--at", "8,16,24"]);
        hall
    };
    let bright = |hall: &Mod| {
        assert_eq!(value(hall, MAP, "light", "light"), ["450"]);
        assert_eq!(value(hall, MAP, "light", "origin"), ["8 16 40"]);
        assert_eq!(hall.alike(MAP), ["current"]);
    };
    let given = way(&["set"])
        .gap("<label>", "bulb")
        .gap("<key>", "light")
        .gap("<value>", "450")
        .done()
        .asked(bright);
    let anew = way(&["remove"]).asked(bright);
    let first = refuses(&["place", MAP, "lamp", "--at", "8,16,24", "bulb.light=450"]);
    walk("one there already", twice, first, vec![given, anew])
}

/// The case of `values_tests` whose `place` is refused with `reason`, by each
/// of the `count` ways the message has. Those hold parameters of a `place`
/// beside commands, so `run_all` runs them, and `values_tests` walks every
/// other kind of reference so.
fn holding(reason: &Reason, case: &'static str, count: usize) {
    let refused = || {
        let (hall, words) = unholdable(case);
        let before = files(&hall);
        let output = hall.run("place", &words);
        assert_eq!((output.code, files(&hall)), (1, before), "{output:?}");
        let message = reason.to_string();
        let mut says = message.split(FIELD);
        assert!(says.all(|says| output.stderr.contains(says)), "{output:?}");
        (hall, output.stderr)
    };
    let (_, told) = refused();
    assert_eq!(ways(&told).len(), count, "{told}");
    for way in 0..count {
        let (hall, told) = refused();
        run_all(&hall, &ways(&told)[way]);
        assert_eq!(hall.alike(MAP), ["current"], "{told}");
    }
}
