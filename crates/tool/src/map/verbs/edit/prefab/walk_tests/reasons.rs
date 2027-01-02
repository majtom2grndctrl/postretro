//! Every [`Reason`], over `place`, `extract` and what gives an instance a
//! protected value.
//!
//! See: context/lib/testing_guide.md

use super::super::extract_tests::{NEW, PLAIN, drawn, hall_with_lamp, named, pillar};
use super::super::place_tests::{DOOR, LAMP, MAP, done, hall, lamp, value};
use super::super::update_tests::{place, wider};
use super::super::update_ways_tests::{PLACEMENT, stated};
use super::super::values_tests::{commands, run_all, unholdable, ways};
use super::inside::{ORIGIN, from_prefab_file, in_prefab_file, inside_instance};
use super::*;
use crate::map::index::descriptor::shell_word;
use crate::map::prefab::Reason;
use crate::map::prefab::test_mod::{as_printed, saved_at};
use crate::map::prefab::tests::saved;

const YARD: &str = "maps/yard.map";
const PLACE: [&str; 5] = ["place", MAP, "lamp", "--at", "0,0,0"];

/// Every way each reason is worded, with a mod that reaches it.
fn walks(reason: &Reason) -> Vec<Walk> {
    match reason {
        Reason::InPrefabFile { .. } => vec![in_prefab_file()],
        Reason::NoPrefab { .. } => no_prefab(),
        Reason::UnreadPrefab { .. } => unread_prefab(),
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
        Reason::UnreadMap { .. } => unread_map(),
        Reason::OffAxes { .. } => off_axes(),
        Reason::NamesDiffer { .. } => names_differ(),
        Reason::ReachesOut { .. } => vec![reaches_out()],
        Reason::NoInstance { .. } => no_instance(),
        Reason::HasFile { .. } => vec![has_file()],
        Reason::Unadoptable { .. } => unadoptable(),
        Reason::NamedApart { .. } => vec![named_apart()],
        Reason::CopyMisplaced { .. } => copy_misplaced(),
        Reason::ChangedSince { .. } => changed_since(),
        Reason::Severs { .. } => super::severed::severs(),
        Reason::KeepsOldName { .. } => vec![keeps_old_name()],
        Reason::Stands { .. } => vec![stands()],
        // `adopt_tests` walks it over two, each with a label of its own to
        // choose.
        Reason::Unsettled { .. } => vec![unsettled()],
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

/// The one instance of `file`, which stands where its prefab does, as said to
/// be at `placement`.
fn standing(hall: &Mod, file: &str, placement: &str) {
    let text = hall.read(file);
    assert!(!text.contains("_tb_transformation"), "{text}");
    let id = "\"_tb_type\" \"_tb_group\"\n";
    let stated = format!("{id}\"_tb_transformation\" \"{placement}\"\n");
    hall.write(file, &text.replace(id, &stated));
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
    let git = |file| from_git(file, lamp());
    let none = vec![git("prefabs/post.prefab.map"), make()];
    let none = walk("no file", || pillar("valve"), post, none);

    let near = || {
        let hall = pillar("valve");
        hall.write(LAMP, &lamp());
        hall
    };
    let typed = refuses(&["place", MAP, "lapm", "--at", "0,512,0"]);
    let meant = way(&[])
        .instead(&PLACE)
        .asked(|hall| assert_eq!(hall.alike(MAP), ["current"]));
    let close = vec![meant, git("prefabs/lapm.prefab.map"), make()];
    let close = walk("a name like it", near, typed, close);

    // Another map holds the instance, and the file is made from that.
    let gone = || {
        let hall = hall_with_lamp();
        hall.write(YARD, &hall.read(MAP));
        hall.write(MAP, &self::hall("valve").read(MAP));
        std::fs::remove_file(hall.path(LAMP)).expect("removes");
        hall
    };
    let adopted = || {
        way(&["extract"]).asked(|hall| {
            assert_eq!([hall.alike(MAP), hall.alike(YARD)].concat(), ["current"; 2]);
            assert_eq!(
                holds(&hall.read(LAMP), None, ORIGIN),
                holds(&lamp(), None, ORIGIN)
            );
        })
    };
    // One `--adopt` takes nothing from, and `check` of it names the way.
    let stretched = move || {
        let hall = gone();
        standing(&hall, YARD, "2 0 0 0 0 1 0 0 0 0 1 0 0 0 0 1");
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
    let back = from_git(LAMP, lamp()).asked(|hall| assert_eq!(hall.alike(YARD), ["edited"]));
    let scaled = walk("one scaled", stretched, first.clone(), vec![back, kept()]);
    let both = walk(
        "its own map holds one",
        gone,
        beside,
        vec![git(), adopted()],
    );
    let gone = walk("a file that is gone", gone, first, vec![git(), adopted()]);
    vec![
        none,
        close.says("did you mean `lamp`"),
        scaled.says(as_printed(YARD)),
        gone.says(as_printed(YARD)),
        both.says(as_printed(YARD)),
    ]
}

/// A lamp a project's own hand made, whose light was moved and keyed anew.
fn unsettled() -> Walk {
    let moved = || {
        let hall = hall("valve");
        place(&hall, &["lamp", "--at", "0,0,0", "bulb.light=450"]);
        let text = hall.read(MAP);
        let text = text.replace("\"label\" \"bulb\"\n", "\"_color\" \"9 9 9\"\n");
        let text = text.replace("\"origin\" \"", "\"origin\" \"1");
        let (own, _) = text.split_once("prefab:lamp@").expect("an instance");
        let rest = &text[own.len() + "prefab:lamp@a00000000".len()..];
        hall.write(MAP, &format!("{own}prefab:lamp@3{rest}"));
        hall
    };
    let set = way(&["set"]).asked(|hall| {
        assert_eq!(value(hall, MAP, "light", "light"), ["450"]);
    });
    let first = leaves(&["lamp", MAP, "--overwrite"]);
    walk("a light moved and keyed anew", moved, first, vec![set]).says("`light=450`")
}

fn unread_prefab() -> Vec<Walk> {
    let broken = || {
        let hall = hall("valve");
        hall.write(LAMP, "<<<<<<< ours\n");
        hall
    };
    let placed = |hall: &Mod| assert_eq!(hall.alike(MAP), ["current"]);
    let git = from_git(LAMP, lamp()).asked(placed);
    let place = walk("a broken file", broken, refuses(&PLACE), vec![git]);

    // Over an instance, a rename would be undone once the file is back.
    let conflict = || {
        let hall = placed_door();
        hall.write(DOOR, &format!("<<<<<<< ours\n{}", hall.read(DOOR)));
        hall
    };
    let whole = placed_door().read(DOOR);
    let renamed = from_git(DOOR, whole)
        .instead(&["rename-texture", "test/grid64", "test/stone", MAP, DOOR])
        .asked(in_step);
    let first = refuses(&["rename-texture", "test/grid64", "test/stone", MAP]);
    let rename = walk(
        "a broken file of an instance",
        conflict,
        first,
        vec![renamed],
    );
    let walks = [place, rename].into_iter();
    walks.map(|walk| walk.says("only the author can")).collect()
}

/// A map with an instance of the door.
fn placed_door() -> Mod {
    let hall = hall("valve");
    done(&hall, "place", &[MAP, "door", "--at", "0,0,0"]);
    hall
}

/// Both files took the texture's new name, and the instance follows.
fn in_step(hall: &Mod) {
    assert_eq!(hall.alike(MAP), ["current"]);
    for file in [MAP, DOOR] {
        assert!(!hall.read(file).contains("test/grid64"), "{file}");
    }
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
    let adopted = |file: &'static str| {
        way(&["extract"]).done().asked(move |hall| {
            assert_eq!(hall.alike(file), ["current"]);
            assert_eq!(range(hall, LAMP), ["99"]);
        })
    };
    // No instance that `--adopt` takes.
    let stretched = move || {
        let hall = own();
        standing(&hall, MAP, "2 0 0 0 0 1 0 0 0 0 1 0 0 0 0 1");
        hall
    };
    let back = from_git(LAMP, lamp())
        .done()
        .asked(|hall| assert_eq!(hall.alike(MAP), ["edited"]));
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
        walk(
            "a held name",
            gone,
            first(),
            vec![taken, adopted(YARD), other()],
        )
        .says(as_printed(YARD)),
        walk(
            "its own name",
            own,
            first(),
            vec![saved, adopted(MAP), other()],
        )
        .says(as_printed(MAP)),
        walk(
            "its own name, scaled",
            stretched,
            first(),
            vec![back, other()],
        )
        .says(as_printed(MAP)),
    ]
}

/// A map of the mod that leads nowhere, as a link does once its target went.
#[cfg(unix)]
fn unread_map() -> Vec<Walk> {
    const ATTIC: &str = "old/attic.map";
    let hall = || {
        let hall = pillar("valve");
        std::fs::create_dir(hall.path("old")).expect("a folder");
        std::os::unix::fs::symlink(hall.path("gone.map"), hall.path(ATTIC)).expect("links");
        hall
    };
    let by_hand = |says, hand: Hand| Way {
        by_hand: Some((says, hand)),
        ..way(&[])
    };
    let current = |hall: &Mod| assert_eq!(hall.alike(MAP), ["current"]);
    let reads = Box::new(|hall: &Mod| hall.write("gone.map", &hall.read(MAP)));
    let out = Box::new(|hall: &Mod| std::fs::remove_file(hall.path(ATTIC)).expect("removes"));
    let ways = vec![
        by_hand("once that map reads", reads).asked(current),
        by_hand("out of the mod", out).asked(current),
    ];
    let first = anew("group#1", "new", "32,32,0");
    vec![walk("a map that does not read", hall, first, ways).says(ATTIC)]
}

#[cfg(not(unix))]
fn unread_map() -> Vec<Walk> {
    Vec::new()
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
        .chain([1, 2].map(kept_apart_in_rooms))
        .collect()
}

/// Two linked rooms with `each` doors on one link in each, the leaf of the
/// last renamed as TrenchBroom does, in that copy alone.
fn door_rooms(each: usize) -> Mod {
    let hall = hall("valve");
    place(&hall, &["door", "--at", "0,0,0"]);
    done(&hall, "group", &[MAP, "group#1", "--name", "room"]);
    let clone = [MAP, "group:room", "--by", "2048,0,0", "--linked"];
    done(&hall, "clone", &clone);
    let mut text = hall.read(MAP);
    if each == 2 {
        // On the link of the first, as TrenchBroom's linked duplicate is.
        let first = named(&hall, MAP, "prefab:door").remove(0);
        done(&hall, "clone", &[MAP, &first, "--by", "0,512,0"]);
        text = hall.read(MAP);
        let document = Document::parse(text.clone()).expect("a map");
        for inner in ["prefab:door", "leaf", "knob"] {
            let groups = View::of(&document).groups.into_iter();
            let named = groups.filter(|group| group.name.split('@').next() == Some(inner));
            let mut links = named.map(|group| group.link_id.expect("a link id"));
            let kept = links.next().expect("a group");
            for link in links {
                text = text.replace(&link, &kept);
            }
        }
    }
    let leaf = "\"_tb_name\" \"leaf\"";
    let last = text.rfind(leaf).expect("a leaf");
    text.replace_range(last..last + leaf.len(), "\"_tb_name\" \"left_leaf\"");
    hall.write(MAP, &text);
    hall
}

fn kept_apart_in_rooms(each: usize) -> Walk {
    let hall = door_rooms(each);
    let copy = named(&hall, MAP, "prefab:door").pop().expect("a door");
    let room = named(&hall, MAP, "room").pop().expect("a room");
    // The map's own word ends in a quote where its path needs quoting.
    let file = hall.path(MAP).display().to_string();
    let word = shell_word(&file);
    let end = &word[word.rfind(".map").expect("a map")..];
    // One run parts the room, and the copy from the other in it.
    let parted = match each {
        1 => format!("{end} '{room}'` first"),
        _ => format!("{end} '{copy}' '{room}'` first"),
    };
    let saved = way(&["unlink", "extract"]).done().asked(move |hall| {
        assert_eq!(named(hall, DOOR, "left_leaf").len(), 1);
        done(hall, "update-prefabs", &["door", "maps/"]);
        assert_eq!(hall.alike(MAP), vec!["current"; 2 * each]);
        assert_eq!(named(hall, MAP, "left_leaf").len(), 2 * each);
    });
    let first = refuses(&["extract", MAP, &copy, "--overwrite"]);
    let name = format!("{each} in each of two linked rooms");
    walk(name, move || door_rooms(each), first, vec![saved]).says(parted)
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

fn no_instance() -> Vec<Walk> {
    let made = || {
        way(&["extract"])
            .gap("<name>", "new")
            .gap("<x,y,z>", "32,32,0")
            .asked(|hall| assert_eq!(hall.alike(MAP), ["current"]))
    };
    // Saved over it is the same; `--adopt` has nothing more to make.
    let walks = [("--overwrite", made()), ("--adopt", made().done())].into_iter();
    let walks = walks.map(|(flag, made)| {
        let first = refuses(&["extract", MAP, "group#1", flag]);
        walk(flag, || pillar("valve"), first, vec![made])
    });
    walks.collect()
}

const ADOPT: [&str; 4] = ["extract", MAP, "group#1", "--adopt"];

fn has_file() -> Walk {
    let behind = || {
        let hall = hall_with_lamp();
        hall.write(LAMP, &wider());
        hall
    };
    let updated = way(&["update-prefabs"])
        .done()
        .asked(|hall| assert_eq!(hall.alike(MAP), ["current"]));
    walk("a file there is", behind, refuses(&ADOPT), vec![updated])
}

/// Each place no prefab can be made of an instance from, with and without
/// another that will do.
fn unadoptable() -> Vec<Walk> {
    let gone = |spoil: fn(&Mod)| {
        let hall = hall_with_lamp();
        spoil(&hall);
        std::fs::remove_file(hall.path(LAMP)).expect("removes");
        hall
    };
    let stretch: fn(&Mod) = |hall| standing(hall, MAP, "2 0 0 0 0 1 0 0 0 0 1 0 0 0 0 1");
    let lose: fn(&Mod) = |hall| standing(hall, MAP, "lost");
    let turn: fn(&Mod) = |hall| standing(hall, MAP, "0.6 -0.8 0 0 0.8 0.6 0 0 0 0 1 0 0 0 0 1");
    let enclose: fn(&Mod) = |hall| {
        let text = hall.read(MAP);
        hall.write(MAP, &self::hall("valve").read(MAP));
        place(hall, &["door", "--at", "0,0,512"]);
        let (_, lamp) = text.split_once("// entity 1\n").expect("the lamp");
        let id = "\"_tb_id\" \"1\"";
        let inside = "\"_tb_id\" \"90\"\n\"_tb_group\" \"1\"";
        let lamp = lamp.replace(id, inside);
        let lamp = lamp.replace("\"_tb_group\" \"1\"\n}", "\"_tb_group\" \"90\"\n}");
        hall.write(MAP, &(hall.read(MAP) + "// entity 90\n" + &lamp));
    };
    let spoilt = [
        ("is scaled or sheared", stretch, "group#1"),
        ("does not say where it stands", lose, "group#1"),
        ("is turned off the quarter turns", turn, "group#1"),
        ("is inside another prefab instance", enclose, "group#90"),
    ];
    let mut walks = Vec::new();
    for (says, spoil, group) in spoilt {
        let first = refuses(&["extract", MAP, group, "--adopt"]);
        let beside = move || {
            let hall = gone(spoil);
            hall.write(LAMP, &lamp());
            place(&hall, &["lamp", "--at", "0,2048,0"]);
            std::fs::remove_file(hall.path(LAMP)).expect("removes");
            hall
        };
        let other = way(&["extract"]).done().asked(|hall| {
            let states = hall.states(MAP);
            assert_eq!(states.last().expect("the other").0, "current");
            assert!(hall.path(LAMP).is_file());
        });
        walks.push(walk(says, beside, first.clone(), vec![other]).says(says));
        // Another map of the mod has it.
        let apart = move || {
            let hall = gone(spoil);
            let yard = hall_with_lamp();
            hall.write(YARD, &yard.read(MAP));
            hall
        };
        let other = way(&["extract"])
            .done()
            .asked(|hall| assert_eq!(hall.alike(YARD), ["current"]));
        walks.push(walk(says, apart, first.clone(), vec![other]).says(says));
        let ways = match says {
            "is inside another prefab instance" => continue,
            "is turned off the quarter turns" => Vec::new(),
            _ => {
                let kept = way(&["extract"])
                    .gap("<new name>", "new")
                    .gap("<x,y,z>", "0,0,0")
                    .done()
                    .asked(|hall| assert_eq!(hall.alike(MAP), ["current"]));
                vec![kept]
            }
        };
        walks.push(walk(says, move || gone(spoil), first, ways).says(says));
    }
    walks
}

/// A linked copy an author gave another name.
fn named_apart() -> Walk {
    let apart = || {
        let hall = hall_with_lamp();
        let clone = [MAP, "group#1", "--by", "0,512,0", "--linked"];
        done(&hall, "clone", &clone);
        stated(&hall, 1, "_tb_name", |_| "hall lamp".to_string());
        std::fs::remove_file(hall.path(LAMP)).expect("removes");
        hall
    };
    let parted = way(&["unlink", "extract"]).done().asked(|hall| {
        assert_eq!(hall.alike(MAP), ["current"]);
        assert_eq!(named(hall, MAP, "hall lamp").len(), 1);
    });
    walk("a copy renamed", apart, refuses(&ADOPT), vec![parted]).says("\"hall lamp\" in ")
}

/// A linked copy no prefab can be rebuilt in.
fn copy_misplaced() -> Vec<Walk> {
    // Its brush proves the copy, whatever the group says.
    fn lamps(how: &str) -> Mod {
        let hall = hall("valve");
        hall.write(LAMP, &lamp_on_a_post());
        place(&hall, &["lamp", "--at", "0,0,0"]);
        let clone = [MAP, "group#1", "--by", "0,512,0", "--linked"];
        done(&hall, "clone", &clone);
        stated(&hall, 0, PLACEMENT, |_| how.to_string());
        std::fs::remove_file(hall.path(LAMP)).expect("removes");
        hall
    }
    let parted = || {
        way(&["unlink", "extract"]).done().asked(|hall| {
            let states = hall.states(MAP);
            assert_eq!([&states[0].0, &states[1].0], ["current", "edited"]);
        })
    };
    let scaled = || lamps("2 0 0 0 0 1 0 512 0 0 1 0 0 0 0 1");
    let lost = || lamps("lost");
    let first = || refuses(&ADOPT);
    vec![
        walk("a copy scaled", scaled, first(), vec![parted()]).says("is scaled or sheared"),
        walk("a copy lost", lost, first(), vec![parted()]).says("does not say where it stands"),
    ]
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
    let renamed = way(&["rename-texture"]).done().asked(in_step);
    let first = refuses(&["rename-texture", "test/grid64", "test/stone", MAP]);
    walk("a prefab left behind", placed_door, first, vec![renamed])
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
