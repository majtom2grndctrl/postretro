//! What `update-prefabs` leaves and `check` finds of an instance itself: a
//! prefab of no use, by its [`Unusable`], and an instance that is not
//! current, by its [`State`] and its [`Edit`].
//!
//! See: context/lib/testing_guide.md

use super::super::extract_tests::{hall_with_lamp, named, pillar};
use super::super::place_tests::{DOOR, LAMP, MAP, done, hall, lamp, value};
use super::super::update_tests::{place, rooms, update, wider};
use super::super::update_ways_tests::{PLACEMENT, scaled, stated};
use super::inside::ORIGIN;
use super::*;
use crate::map::dialect::Dialect;
use crate::map::merge_brushes::linked::Motion;
use crate::map::prefab::test_mod::saved_at;
use crate::map::prefab::{Edit, State, Unusable, version_of};
use glam::DVec3;

/// Every kind a run of `after` leads through from `first`: each arm there
/// names the next, so a new kind does not compile until it has a place.
fn every<T: Clone>(first: T, after: fn(&T) -> Option<T>) -> impl Iterator<Item = T> {
    std::iter::successors(Some(first), after)
}

/// The same link as `check` and as `update-prefabs` with `words` tell it.
fn told(
    name: &str,
    hall: fn() -> Mod,
    words: &[&str],
    ways: impl Fn() -> Vec<Way>,
    says: &str,
) -> Vec<Walk> {
    let of = |first| walk(name, hall, first, ways()).says(says);
    vec![of(First::Finds), of(leaves(words))]
}

const LAMPS: [&str; 2] = ["lamp", MAP];
const NEW_NAME: (&str, &str) = ("<new name>", "kept");

fn current(hall: &Mod) {
    assert!(hall.alike(MAP).iter().all(|state| state == "current"));
}

/// The map's instances are current, and it holds what it did in `before`.
fn as_before(before: fn() -> Mod) -> impl Fn(&Mod) {
    move |hall| {
        current(hall);
        let held = |hall: &Mod| holds(&hall.read(MAP), None, ORIGIN);
        let plain = |held: Vec<String>| -> Vec<String> {
            let groups = held.into_iter().filter(|held| !held.starts_with("group "));
            groups.collect()
        };
        assert_eq!(plain(held(hall)), plain(held(&before())));
    }
}

#[test]
fn every_state_and_prefab_of_no_use_names_ways_out_that_work() {
    let after = |state: &State| match state {
        State::NoUsablePrefab => Some(State::Current),
        State::Current => Some(State::Outdated),
        State::Outdated => Some(State::Edited),
        State::Edited => None,
    };
    for state in every(State::NoUsablePrefab, after) {
        let walks = match state {
            State::NoUsablePrefab => unusables(),
            State::Current => {
                assert_eq!(found(&hall_with_lamp()), Vec::<String>::new());
                Vec::new()
            }
            State::Outdated => outdated(),
            State::Edited => edits(),
        };
        walks.iter().for_each(|walk| walk.take(""));
    }
}

fn unusables() -> Vec<Walk> {
    let after = |unusable: &Unusable| match unusable {
        Unusable::Missing => Some(Unusable::BadName),
        Unusable::BadName => Some(Unusable::Unread(String::new())),
        Unusable::Unread(_) => Some(Unusable::OtherFormat {
            prefab: Dialect::Valve,
            map: Dialect::Standard,
        }),
        Unusable::OtherFormat { .. } => Some(Unusable::Refused(String::new())),
        Unusable::Refused(_) => None,
    };
    let walks = |unusable| match unusable {
        Unusable::Missing => missing(),
        Unusable::BadName => bad_name(),
        Unusable::Unread(_) => {
            let broken = || {
                let hall = hall_with_lamp();
                hall.write(LAMP, "<<<<<<< ours\n");
                hall
            };
            let ways = || vec![from_git(LAMP, lamp())];
            told("a broken file", broken, &LAMPS, ways, "only the author can")
        }
        Unusable::OtherFormat { .. } => {
            let other = || {
                let hall = hall("standard");
                place(&hall, &["lamp", "--at", "0,0,0"]);
                hall.write(LAMP, &lamp());
                hall
            };
            told("the other format", other, &LAMPS, Vec::new, "in format")
        }
        // `unfit` walks each thing a prefab may not hold.
        Unusable::Refused(_) => Vec::new(),
    };
    every(Unusable::Missing, after).flat_map(walks).collect()
}

fn missing() -> Vec<Walk> {
    const GONE: &str = "back from git";
    let git = || from_git(LAMP, lamp());
    // Alone, then with another of its own turn and value beside it.
    fn alone() -> Mod {
        let hall = hall("valve");
        place(&hall, &["lamp", "--at", "64,0,0", "--rotate", "90"]);
        std::fs::remove_file(hall.path(LAMP)).expect("removes");
        hall
    }
    let two: fn() -> Mod = || {
        let hall = hall_with_lamp();
        let turned = ["lamp", "--at", "0,512,0", "--rotate", "90"];
        place(&hall, &[&turned[..], &["bulb.light=450"]].concat());
        std::fs::remove_file(hall.path(LAMP)).expect("removes");
        hall
    };
    let adopted = move |before| way(&["extract"]).asked(as_before(before));
    let made = move || vec![git(), adopted(alone)];
    let mut walks = told("no file", alone, &LAMPS, made, GONE);
    let made = move || vec![git(), adopted(two)];
    walks.extend(told("no file, for two", two, &LAMPS, made, GONE));

    // As a project's own hand leaves it, with no label.
    let own: fn() -> Mod = || {
        let hall = alone();
        let text = hall.read(MAP).replace("\"label\" \"bulb\"\n", "");
        hall.write(MAP, &text);
        stated(&hall, 0, "_tb_name", |_| "prefab:lamp@1".to_string());
        hall
    };
    // What the file then makes of the instance has ways out of its own.
    let back = |state: &'static str| {
        git().done().asked(move |hall| {
            assert_eq!(hall.alike(MAP), [state]);
        })
    };
    let labelled = move || {
        let labelled = way(&["set", "extract"]).gap("<name>", "bulb");
        vec![back("outdated"), labelled.asked(as_before(alone))]
    };
    walks.extend(told("no file, no label", own, &LAMPS, labelled, GONE));

    // One `--adopt` takes nothing from.
    let stretched: fn() -> Mod = || {
        let hall = alone();
        stated(&hall, 0, PLACEMENT, scaled);
        hall
    };
    let kept = move || {
        let kept = way(&["extract"]).gap(NEW_NAME.0, NEW_NAME.1).done();
        vec![back("edited"), kept.asked(as_before(stretched))]
    };
    walks.extend(told("no file, scaled", stretched, &LAMPS, kept, GONE));

    let turned: fn() -> Mod = || {
        let hall = door("F_door-rot45_valve");
        std::fs::remove_file(hall.path(DOOR)).expect("removes");
        hall
    };
    let git = || {
        let prefab = crate::map::prefab::tests::saved("F_door.prefab_valve");
        vec![from_git(DOOR, prefab)]
    };
    let only = "only the author can make a prefab";
    walks.extend(told("no file, off axes", turned, &["door", MAP], git, only));
    walks
}

/// A map TrenchBroom saved over the door prefab.
fn door(fixture: &str) -> Mod {
    let format = fixture.rsplit('_').next().expect("a format");
    let hall = hall(format);
    let prefab = hall.read(DOOR);
    hall.write(MAP, &saved_at(fixture, &prefab));
    hall
}

fn bad_name() -> Vec<Walk> {
    let misnamed: fn() -> Mod = || {
        let hall = hall_with_lamp();
        hall.write("prefabs/hall lamp.prefab.map", &lamp());
        let text = hall.read(MAP);
        hall.write(MAP, &text.replace("prefab:lamp@", "prefab:hall lamp@"));
        hall
    };
    let two: fn() -> Mod = || {
        let hall = hall_with_lamp();
        let turned = ["lamp", "--at", "0,512,0", "--rotate", "90"];
        place(&hall, &[&turned[..], &["bulb.light=450"]].concat());
        let text = hall.read(MAP);
        hall.write(MAP, &text.replace("prefab:lamp@", "prefab:hall lamp@"));
        hall
    };
    let made = move || {
        let made = way(&["extract"]).gap(NEW_NAME.0, NEW_NAME.1).done();
        vec![made.asked(as_before(misnamed))]
    };
    const ALL: [&str; 2] = ["--all", MAP];
    let says = "`hall lamp` names no prefab";
    let mut walks = told("a name none may have", misnamed, &ALL, made, says);

    let steps = |hall: &Mod, verb: &str, run: &dyn Fn(&[&str])| match verb {
        "place" => {
            let turned = ["--at", "0,512,0", "--rotate", "90", "bulb.light=450"];
            run(&[&[MAP, NEW_NAME.1][..], &turned].concat());
        }
        _ => run(&[MAP, &named(hall, MAP, "prefab:hall lamp")[0]]),
    };
    let each = way(&["extract", "place…", "remove…"])
        .gap(NEW_NAME.0, NEW_NAME.1)
        .described(steps)
        .done()
        .asked(as_before(two));
    walks.push(walk("two of it", two, First::Finds, vec![each]));
    // The run's second row goes on from the prefab its first has made.
    let first = way(&["extract"]).done().asked(move |hall| {
        let told = &left(&two(), &ALL)[1];
        let mut steps = commands(told);
        steps.retain(|words| printed(words));
        let verbs: Vec<&str> = steps.iter().map(|words| words[0].as_str()).collect();
        assert_eq!(verbs, ["place", "remove"], "{told}");
        steps.iter().for_each(|words| run(hall, &here(words)));
        as_before(two)(hall);
    });
    walks.push(walk("two of it", two, leaves(&ALL), vec![first]));
    walks
}

/// `update-prefabs` leaves none: it is what `check` and a save name.
fn outdated() -> Vec<Walk> {
    let behind = || {
        let hall = hall_with_lamp();
        hall.write(LAMP, &wider());
        hall
    };
    let saved = refuses(&["extract", MAP, "group#1", "--overwrite"]);
    let walks = [First::Finds, saved].into_iter().map(|first| {
        let updated = way(&["update-prefabs"]).asked(current);
        walk("outdated", behind, first, vec![updated]).says("outdated: ")
    });
    walks.collect()
}

fn edits() -> Vec<Walk> {
    let after = |edit: &Edit| match edit {
        Edit::Content {
            off_axes: false, ..
        } => Some(Edit::Content {
            off_axes: true,
            no_file: false,
            look: Vec::new(),
        }),
        Edit::Content { off_axes: true, .. } => Some(Edit::Renamed(String::new())),
        Edit::Renamed(_) => Some(Edit::OtherPrefab(String::new())),
        Edit::OtherPrefab(_) => Some(Edit::Scaled),
        Edit::Scaled => Some(Edit::PlaceLost(None)),
        Edit::PlaceLost(None) => Some(Edit::PlaceLost(Some(Motion::shift(DVec3::ZERO)))),
        Edit::PlaceLost(Some(_)) => None,
    };
    let walks = |edit| match edit {
        Edit::Content {
            off_axes: false, ..
        } => content(),
        Edit::Content { off_axes: true, .. } => maybe_rounding(),
        Edit::Renamed(_) => renamed(),
        Edit::OtherPrefab(_) => other_prefab(),
        Edit::Scaled => scaled_apart(),
        Edit::PlaceLost(None) => place_lost(),
        Edit::PlaceLost(Some(_)) => place_found(),
    };
    every(
        Edit::Content {
            off_axes: false,
            no_file: false,
            look: Vec::new(),
        },
        after,
    )
    .flat_map(walks)
    .collect()
}

fn range(hall: &Mod, file: &str) -> Vec<String> {
    value(hall, file, "light", "_falloff_range")
}

fn content() -> Vec<Walk> {
    let edited: fn() -> Mod = || {
        let hall = hall_with_lamp();
        let bulb = [MAP, "group#1/label:bulb", "_falloff_range=99"];
        done(&hall, "set", &bulb);
        hall
    };
    let since: fn() -> Mod = || {
        let hall = hall_with_lamp();
        let bulb = [MAP, "group#1/label:bulb", "_falloff_range=99"];
        done(&hall, "set", &bulb);
        hall.write(LAMP, &lamp().replace("0 0 16", "0 0 32"));
        hall
    };
    // One that no `extract` takes: an edit at 45 degrees.
    let turned: fn() -> Mod = || {
        let hall = door("F_door-rot45_valve");
        done(&hall, "set", &[MAP, "label:bulb", "_falloff_range=99"]);
        hall
    };
    let saved = || {
        way(&["extract"]).asked(|hall| {
            assert_eq!(range(hall, LAMP), ["99"]);
            assert_eq!(range(hall, MAP), ["99"]);
        })
    };
    let dropped = || way(&["update-prefabs"]).asked(|hall| assert_eq!(range(hall, MAP), ["256"]));
    let anew = move || {
        let anew = way(&["extract"]).gap(NEW_NAME.0, NEW_NAME.1).done();
        anew.asked(as_before(since))
    };
    let gone = || {
        way(&["update-prefabs"]).asked(|hall| {
            assert_ne!(range(hall, MAP), ["99"]);
        })
    };
    [
        told(
            "an edit",
            edited,
            &LAMPS,
            || vec![saved(), dropped()],
            "saves the edit",
        ),
        told(
            "an edit, the prefab changed since",
            since,
            &LAMPS,
            || vec![anew(), dropped()],
            "The prefab has changed since",
        ),
        told(
            "an edit off the axes",
            turned,
            &["door", MAP],
            || vec![gone()],
            "Only the author can save the edit",
        ),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// One at 45 degrees whose slopes a Standard map cannot state aligned.
fn maybe_rounding() -> Vec<Walk> {
    let turned: fn() -> Mod = || {
        let hall = door("F_door-rot45_standard");
        done(&hall, "set", &[DOOR, "label:bulb", "_falloff_range=99"]);
        hall
    };
    let ways = || vec![way(&["update-prefabs"]).asked(current)];
    let says = "Off the quarter turns a Standard map";
    told("perhaps rounding", turned, &["door", MAP], ways, says)
}

/// Two lamps on a link, each turned and with a light of its own value, the
/// second changed by `change`.
fn two(change: fn(&Mod)) -> Mod {
    let hall = hall("valve");
    let turned = ["lamp", "--at", "64,0,0", "--rotate", "90", "bulb.light=450"];
    place(&hall, &turned);
    let clone = [MAP, "group#1", "--by", "0,512,0", "--linked"];
    done(&hall, "clone", &clone);
    change(&hall);
    hall
}

fn renamed() -> Vec<Walk> {
    let renamed: fn() -> Mod =
        || two(|hall| stated(hall, 1, "_tb_name", |_| "hall lamp".to_string()));
    let names = |hall: &Mod| named(hall, MAP, "hall lamp").len();
    let ways = move || {
        let own = way(&["unlink"]).asked(move |hall| assert_eq!(names(hall), 1));
        let back = way(&["update-prefabs"]).asked(move |hall| {
            assert_eq!((names(hall), hall.alike(MAP).len()), (0, 2));
        });
        vec![own, back]
    };
    let says = "which names no prefab";
    told("a copy renamed", renamed, &LAMPS, ways, says)
}

fn other_prefab() -> Vec<Walk> {
    let other: fn() -> Mod = || {
        two(|hall| {
            let version = version_of(&hall.read(DOOR));
            stated(hall, 1, "_tb_name", |_| format!("prefab:door@{version}"));
        })
    };
    let ways = || {
        // It is an instance of `door` that does not hold what that does.
        vec![way(&["unlink"]).done().asked(|hall| {
            let states: Vec<String> = hall.states(MAP).into_iter().map(|held| held.0).collect();
            assert_eq!(states, ["current", "edited"]);
            update(hall, &["door", MAP, "--overwrite"]);
            current(hall);
        })]
    };
    let says = "is named for prefab `door`";
    told("a copy of another prefab", other, &LAMPS, ways, says)
}

/// The two ways for an instance alone that no rebuild keeps: what it holds
/// under a new name, or a sound one in its stead.
fn replaced(hall: fn() -> Mod) -> Vec<Way> {
    let kept = way(&["extract"])
        .gap(NEW_NAME.0, NEW_NAME.1)
        .gap("<x,y,z>", "0,0,0")
        .done()
        .asked(as_before(hall));
    let sound = way(&["place", "remove"])
        .gap("<x,y,z>", "64,0,0")
        .done()
        .asked(move |walked| {
            current(walked);
            for key in ["light", "origin"] {
                let held = |hall: &Mod| value(hall, MAP, "light", key);
                assert_eq!(held(walked), held(&hall()));
            }
        });
    vec![kept, sound]
}

/// After its `unlink`, `check` and `update-prefabs` find that copy alone.
fn parted() -> Way {
    way(&["unlink"]).done().asked(|hall| {
        hall.write(LAMP, &wider());
        update(hall, &LAMPS);
        let states: Vec<String> = hall.states(MAP).into_iter().map(|held| held.0).collect();
        assert_eq!(states, ["current", "edited"]);
    })
}

fn scaled_apart() -> Vec<Walk> {
    let alone: fn() -> Mod = || {
        let hall = hall("valve");
        let turned = ["lamp", "--at", "64,0,0", "--rotate", "90", "bulb.light=450"];
        place(&hall, &turned);
        stated(&hall, 0, PLACEMENT, scaled);
        hall
    };
    // A brush, and a pivot between the grid's points.
    let between: fn() -> Mod = || {
        let hall = pillar("valve");
        let words = [MAP, "group#1", "--name", "lamp", "--pivot", "16,0,0"];
        done(&hall, "extract", &words);
        done(&hall, "remove", &[MAP, "group#1"]);
        let half = ["lamp", "--at", "16.5,0,0", "--grid", "none"];
        place(&hall, &half);
        stated(&hall, 0, PLACEMENT, scaled);
        hall
    };
    let one: fn() -> Mod = || two(|hall| stated(hall, 1, PLACEMENT, scaled));
    let in_rooms: fn() -> Mod = || {
        let hall = rooms();
        let text = hall.read(MAP);
        let (before, first) = text.split_once("\"_tb_group\" \"2\"").expect("a lamp");
        let still = "\"_tb_transformation\" \"1 0 0 0 0 1 0 0 0 0 1 0 0 0 0 1\"\n";
        hall.write(MAP, &format!("{before}{still}\"_tb_group\" \"2\"{first}"));
        // Each room's own placement comes before its lamp's, bar the first.
        for at in [0, 2, 4, 6] {
            stated(&hall, at, PLACEMENT, scaled);
        }
        hall
    };
    let turned: fn() -> Mod = || {
        let hall = door("F_door-rot45_valve");
        stated(&hall, 0, PLACEMENT, scaled);
        hall
    };
    let says = "is scaled or sheared";
    let of_link = || {
        let mut ways = vec![parted()];
        for rest in [&["extract"][..], &["place", "remove"]] {
            let whole = way(&[&["unlink"], rest].concat())
                .gap(NEW_NAME.0, NEW_NAME.1)
                .done()
                .asked(current);
            ways.push(whole);
        }
        ways
    };
    let every_room = move || {
        let kept = way(&["extract"]).gap(NEW_NAME.0, NEW_NAME.1).done();
        vec![kept.asked(move |hall| {
            as_before(in_rooms)(hall);
            // The rooms stay linked.
            let room = &named(hall, MAP, "room")[0];
            done(hall, "move", &[MAP, room, "0,0,8"]);
            let bulb = format!("{room}/label:bulb");
            done(hall, "set", &[MAP, &bulb, "_falloff_range=99"]);
            assert_eq!(range(hall, MAP), ["99"; 4]);
        })]
    };
    let author = "only the author can replace it";
    [
        told(
            "one scaled",
            alone,
            &LAMPS,
            || replaced(alone),
            "--rotate 90",
        ),
        told(
            "between grid points",
            between,
            &LAMPS,
            || replaced(between),
            says,
        ),
        told("one scaled of two", one, &LAMPS, of_link, says),
        told("scaled in every room", in_rooms, &LAMPS, every_room, says),
        told(
            "scaled off the axes",
            turned,
            &["door", MAP],
            Vec::new,
            author,
        ),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// A lamp on a post at the map's origin, and one of a project `to` there,
/// which its own script gave no place, label nor mark.
fn unplaced(to: &[&str]) -> Mod {
    let hall = hall("valve");
    hall.write(LAMP, &lamp_on_a_post());
    place(&hall, &["lamp", "--at", "0,0,0"]);
    place(&hall, &[&["lamp"], to, &["bulb.light=450"]].concat());
    let text = hall.read(MAP);
    let at = text.rfind("prefab:lamp@").expect("the second");
    let (before, own) = text.split_at(at);
    let (_, own) = own.split_once('"').expect("the end of its name");
    let lines = own.split_inclusive('\n').filter(|line| {
        let keys = ["_tb_transformation", "_tb_protected_properties", "label"];
        !keys
            .iter()
            .any(|key| line.starts_with(&format!("\"{key}\"")))
    });
    let own: String = lines.collect();
    hall.write(MAP, &format!("{before}prefab:lamp@1\"{own}"));
    hall
}

fn place_found() -> Vec<Walk> {
    type Hall = fn() -> Mod;
    fn near() -> Mod {
        unplaced(&["--at", "0,64,0"])
    }
    let far: Hall = || unplaced(&["--at", "640,1024,8", "--rotate", "90"]);
    // Another value for a key that is no parameter.
    let keyed: Hall = || {
        let hall = near();
        let bulb = [MAP, "group#2/class:light", "_falloff_range=99"];
        done(&hall, "set", &bulb);
        hall
    };
    let sound = |hall: fn() -> Mod| {
        let sound = way(&["place", "remove"]).done().asked(move |walked| {
            current(walked);
            for key in ["light", "origin"] {
                let held = |hall: &Mod| value(hall, MAP, "light", key);
                assert_eq!(held(walked), held(&hall()));
            }
        });
        let kept = way(&["extract"]).gap(NEW_NAME.0, NEW_NAME.1).done();
        vec![kept.asked(as_before(hall)), sound]
    };
    let at = |at: &str| format!("where `place` puts the prefab with `{at}`; `extract");
    let (beside, turned) = (at("--at 0,64,0"), at("--at 640,1024,8 --rotate 90"));
    let lost = "but for `_falloff_range=99` of ";
    let walks: [(&str, Hall, &str); 3] = [
        ("no place, near", near, &beside[..]),
        ("no place, far and turned", far, &turned),
        ("no place, and edited", keyed, lost),
    ];
    let walks = walks.into_iter();
    walks
        .flat_map(|(name, hall, says)| told(name, hall, &LAMPS, || sound(hall), says))
        .collect()
}

fn place_lost() -> Vec<Walk> {
    let alone: fn() -> Mod = || {
        let hall = hall("valve");
        place(&hall, &["lamp", "--at", "64,0,0", "bulb.light=450"]);
        stated(&hall, 0, PLACEMENT, |_| "lost".to_string());
        hall
    };
    let stands = "It spans 64,0,16..64,0,16; its pivot and turn are not known";
    let one: fn() -> Mod = || two(|hall| stated(hall, 1, PLACEMENT, |_| "lost".to_string()));
    let of_link = || {
        let kept = way(&["unlink", "extract"])
            .gap(NEW_NAME.0, NEW_NAME.1)
            .gap("<x,y,z>", "64,512,0");
        let sound = way(&["unlink", "place", "remove"]).gap("<x,y,z>", "64,512,0");
        vec![
            parted(),
            kept.done().asked(current),
            sound.done().asked(current),
        ]
    };
    let says = "; its pivot and turn are not known";
    [
        told("a lost place", alone, &LAMPS, || replaced(alone), stands),
        told("a lost place of two", one, &LAMPS, of_link, says),
    ]
    .into_iter()
    .flatten()
    .collect()
}
