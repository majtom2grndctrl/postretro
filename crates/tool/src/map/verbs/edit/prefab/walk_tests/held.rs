//! What holds an instance back from `update-prefabs` beside its own state:
//! the links and locks around it, by their [`Blocked`], a reference its
//! rebuild would break, and the file of a prefab.
//!
//! See: context/lib/testing_guide.md

use std::collections::BTreeSet;

use super::super::extract_tests::named;
use super::super::place_tests::{DOOR, LAMP, MAP, done, hall, links, value};
use super::super::update_tests::{place, rooms, vault, wider};
use super::*;
use crate::map::blocked::Blocked;
use crate::map::test_maps::{entity, map, worldspawn};

const LAMPS: [&str; 2] = ["lamp", MAP];

/// Every way each comes to hold back an update; empty for what none meets.
fn holds_back(blocked: &Blocked) -> Vec<Walk> {
    let unlink = || vec![way(&["unlink"])];
    match blocked {
        Blocked::NestedLink { .. } => {
            let every = |hall: &Mod| assert_eq!(hall.alike(MAP), ["current"; 8]);
            let unlinked = vec![way(&["unlink"]).asked(every)];
            vec![walk("a link in a link", nested, leaves(&LAMPS), unlinked)]
        }
        Blocked::UnprovedLink { .. } => {
            let first = leaves(&LAMPS);
            vec![walk("a room with no lamp", unlike, first, unlink())]
        }
        Blocked::InsideLock { .. } => {
            let forced = way(&[]).instead(&["update-prefabs", "lamp", MAP, "--force-lock"]);
            let current = |hall: &Mod| assert_eq!(hall.alike(MAP), ["current"; 2]);
            let first = leaves(&LAMPS);
            vec![walk("one in a vault", locked, first, vec![forced.asked(current)])]
        }
        // Rooms that hold as many copies of the instance are alike enough.
        Blocked::UnknownClass { .. }
        // An instance holds no locked region, and an update names none.
        | Blocked::LockedRegion { .. }
        | Blocked::IntoLockedRegion { .. }
        | Blocked::CopiesLockedRegion { .. }
        | Blocked::TakesLockedName { .. }
        // It writes every copy from the prefab: no edit is carried, and
        // nothing goes in or out of one.
        | Blocked::PartsLink { .. }
        | Blocked::RewritesOneCopy { .. }
        | Blocked::OffAxes { .. }
        | Blocked::InexactLink { .. }
        | Blocked::CopyNests { .. }
        | Blocked::LinkedCopyNests { .. }
        | Blocked::LinkedCopyInside { .. }
        | Blocked::LeavesInstance { .. }
        | Blocked::EntersInstance { .. }
        | Blocked::UnknownPlace { .. }
        | Blocked::UnknownFacing { .. }
        | Blocked::CutsBothCopies { .. }
        | Blocked::CutterIsCopy { .. }
        | Blocked::InsideInstance { .. }
        | Blocked::IntoInstance { .. } => Vec::new(),
    }
}

#[test]
fn every_link_and_lock_that_holds_back_an_update_names_its_way_out() {
    for blocked in Blocked::each(FIELD) {
        for walk in holds_back(&blocked) {
            walk.take(&blocked.to_string());
        }
    }
}

/// Linked rooms with two lamps on one link in each, as TrenchBroom's linked
/// duplicate leaves them.
fn nested() -> Mod {
    let hall = rooms();
    let lamp = named(&hall, MAP, "prefab:lamp").remove(0);
    done(&hall, "clone", &[MAP, &lamp, "--by", "0,0,64"]);
    let (instances, _) = links(&hall, MAP);
    let distinct: BTreeSet<&String> = instances.iter().collect();
    let distinct: Vec<&String> = distinct.into_iter().collect();
    hall.write(MAP, &hall.read(MAP).replace(distinct[1], distinct[0]));
    hall.write(LAMP, &wider());
    hall
}

/// Linked rooms, one of which lost its lamp in an editor.
fn unlike() -> Mod {
    let hall = rooms();
    let (_, tied) = links(&hall, MAP);
    let room = named(&hall, MAP, "room").remove(1);
    done(&hall, "unlink", &[MAP, &room]);
    let (_, alone) = links(&hall, MAP);
    let lamp = named(&hall, MAP, "prefab:lamp").remove(1);
    done(&hall, "remove", &[MAP, &lamp]);
    hall.write(MAP, &hall.read(MAP).replace(&alone[1], &tied[1]));
    hall.write(LAMP, &wider());
    hall
}

fn locked() -> Mod {
    let hall = hall("valve");
    place(&hall, &["lamp", "--at", "0,0,0"]);
    let clone = [MAP, "group#1", "--by", "0,512,0", "--linked"];
    done(&hall, "clone", &clone);
    let vault = vault([-64.0, 448.0, -64.0], [64.0, 576.0, 64.0]);
    hall.write(MAP, &(hall.read(MAP) + &vault));
    hall.write(LAMP, &wider());
    hall
}

/// A waypoint `name`, as a prefab of its own.
fn post(name: &str) -> String {
    let keys = [
        ("classname", "kinematic_waypoint"),
        ("origin", "0 0 16"),
        ("label", "way"),
        ("name", name),
    ];
    map(&[worldspawn(&[]), entity(1, &keys, &[])])
}

/// A map whose waypoint `from` names `next`, beside an instance of a prefab
/// whose own was `stop` and is now as `now` says.
fn beside(next: &str, now: &str) -> Mod {
    const POST: &str = "prefabs/post.prefab.map";
    let hall = hall("valve");
    hall.write(POST, &post("stop"));
    place(&hall, &["post", "--at", "0,0,0"]);
    for (label, at, keys) in [
        ("near", "64,0,0", ["name=halt", ""]),
        ("from", "0,0,256", ["", next]),
    ] {
        let named = format!("label={label}");
        let add = [MAP, "kinematic_waypoint", "--origin", at, &named];
        let keys = keys.into_iter().filter(|key| !key.is_empty());
        done(
            &hall,
            "add",
            &add.into_iter().chain(keys).collect::<Vec<_>>(),
        );
    }
    // In a group of its own, as the prefab's is.
    done(&hall, "group", &[MAP, "label:near", "--name", "side"]);
    hall.write(POST, now);
    hall
}

/// A rebuild that would take a name the map still says, or give one twice, is
/// refused as an edit's is, though an update takes no `--with-refs`.
#[test]
fn a_reference_a_rebuild_would_break_names_its_way_out() {
    let next = |hall: &Mod| {
        let held = value(hall, MAP, "kinematic_waypoint", "next").into_iter();
        held.filter(|next| next != "absent").collect::<String>()
    };
    let words = ["post", MAP];
    let renamed = || beside("next=stop", &post("gate"));
    let named = way(&["set"]).asked(move |hall| assert_eq!(next(hall), "gate"));
    let kept = Way {
        by_hand: Some((
            "keep the name in the prefab",
            Box::new(|hall| {
                let text = post("stop").replace("0 0 16", "0 0 32");
                hall.write("prefabs/post.prefab.map", &text);
            }),
        )),
        ..way(&[]).asked(move |hall| assert_eq!(next(hall), "stop"))
    };
    walk(
        "a name the prefab changed",
        renamed,
        leaves(&words),
        vec![kept, named],
    )
    .take("next = stop");

    let bare = || {
        beside(
            "next=stop",
            &post("stop").replace("\"name\" \"stop\"\n", ""),
        )
    };
    let unset = way(&["unset"]).asked(move |hall| assert_eq!(next(hall), ""));
    let walked = walk(
        "a name the prefab dropped",
        bare,
        leaves(&words),
        vec![unset],
    );
    walked.take("so that nothing names it");

    // The build refuses a mover with no path.
    let needed = move || {
        let hall = bare();
        done(&hall, "unset", &[MAP, "label:from", "next"]);
        for (id, x) in [("lift", "64"), ("end", "128")] {
            let origin = format!("{x},0,512");
            let label = format!("label={id}");
            let name = format!("name={id}");
            let words = [
                MAP,
                "kinematic_waypoint",
                "--origin",
                &origin,
                &label,
                &name,
            ];
            done(&hall, "add", &words);
        }
        hall.write(
            MAP,
            &hall.read(MAP).replace(
                "\"kinematic_waypoint\"\n\"origin\" \"64 0 512\"",
                "\"kinematic_mover\"\n\"path\" \"stop\"\n\"origin\" \"64 0 512\"",
            ),
        );
        hall
    };
    let path = |hall: &Mod| value(hall, MAP, "kinematic_mover", "path");
    let another = way(&["set"])
        .gap("<another>", "end")
        .asked(move |hall| assert_eq!(path(hall), ["end"]));
    let gone = way(&["remove"]).asked(move |hall| assert!(path(hall).is_empty()));
    let walked = walk(
        "a name the prefab dropped and a mover needs",
        needed,
        leaves(&words),
        vec![another, gone],
    );
    walked.take("`kinematic_mover` needs a `path`");

    let twice = || beside("next=halt", &post("halt"));
    let other = way(&["set"])
        .gap("<another>", "end")
        .asked(move |hall| assert_eq!(next(hall), "end"));
    let walked = walk("a name the prefab took", twice, leaves(&words), vec![other]);
    walked.take("takes map references from what they reached");
}

/// The file of a prefab holds no instance to update: `extract` and `place`
/// take what it holds as its own.
#[test]
fn an_instance_in_a_prefabs_file_is_to_be_ungrouped() {
    let inside = || {
        let hall = hall("valve");
        let map = hall.read(DOOR);
        place(&hall, &["lamp", "--at", "0,0,512"]);
        let text = hall.read(MAP);
        let (_, lamp) = text.split_once("// entity 1\n").expect("the lamp");
        let lamp = lamp
            .replace("\"1\"", "\"9\"")
            .replace("\"bulb\"", "\"glow\"");
        hall.write(DOOR, &(map + "// entity 90\n" + &lamp));
        hall.write(MAP, &self::hall("valve").read(MAP));
        hall
    };
    let whole = holds(&inside().read(DOOR), None, [0.0; 3]);
    let loose = way(&["ungroup"]).asked(move |hall| {
        let mut held = holds(&hall.read(DOOR), None, [0.0; 3]);
        held.push("group prefab:lamp".to_string());
        held.sort_unstable();
        assert_eq!(held, whole);
        place(hall, &["door", "--at", "0,0,0"]);
        assert_eq!(hall.alike(MAP), ["current"]);
    });
    let first = leaves(&["lamp", DOOR]);
    let walk = walk("in a prefab's file", inside, first, vec![loose]);
    walk.says("no prefab holds one").take("");
}
