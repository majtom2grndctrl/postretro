//! The state each instance reads as, on a mod on disk: maps TrenchBroom
//! saved, with the version their prefab has written into their names, and
//! the prefab then changed, or the instance.
//!
//! See: context/lib/testing_guide.md

use super::test_mod::{Mod, saved_at};
use super::tests::{saved, version_of};

const PREFAB: &str = "prefabs/door.prefab.map";
const MAP: &str = "maps/hall.map";

/// The door prefab in `format`, the map saved as `map` with its instances at
/// the prefab's version, and the prefab then changed by `change`.
fn hall(format: &str, map: &str, change: impl Fn(&str) -> String) -> Mod {
    let prefab = saved(&format!("F_door.prefab_{format}"));
    let hall = Mod::new();
    hall.write(PREFAB, &change(&prefab));
    hall.write(MAP, &saved_at(&format!("{map}_{format}"), &prefab));
    hall
}

/// The prefab with its lamp brighter.
fn brighter(prefab: &str) -> String {
    swap(
        prefab,
        "\"label\" \"bulb\"\n\"light\" \"300\"",
        "\"label\" \"bulb\"\n\"light\" \"310\"",
    )
}

/// `text` with the first `out` replaced.
fn swap(text: &str, out: &str, put: &str) -> String {
    assert!(text.contains(out), "no `{out}`");
    text.replacen(out, put, 1)
}

fn same(prefab: &str) -> String {
    prefab.to_string()
}

#[test]
fn an_instance_is_outdated_once_its_prefab_changes() {
    for map in [
        "F_door-placed",
        "F_door-move16",
        "F_door-rot90",
        "F_door-mirror-x",
        "F_door-rot45",
        "F_door-rot45-at-5300",
        "F_door-separate-1-of-3",
    ] {
        for format in ["standard", "valve"] {
            let current = hall(format, map, same).alike(MAP);
            assert!(
                current.iter().all(|state| state == "current"),
                "{map} {format}: {current:?}"
            );
            // A Standard map loses its slopes' alignment at 45 degrees.
            let expected = match format {
                "standard" if map.contains("rot45") => "edited",
                _ => "outdated",
            };
            let changed = hall(format, map, brighter).alike(MAP);
            assert!(
                changed.iter().all(|state| state == expected),
                "{map} {format}: {changed:?}"
            );
        }
    }
}

#[test]
fn an_edited_outdated_instance_is_edited() {
    let hall = hall("valve", "F_door-placed", brighter);
    assert_eq!(hall.alike(MAP), ["outdated"]);
    hall.write(
        MAP,
        &swap(
            &hall.read(MAP),
            LAST_SPOT,
            "\"light\" \"299\"\n\"_falloff_range\" \"512\"\n\"mangle\"",
        ),
    );
    assert_eq!(hall.alike(MAP), ["edited"]);
}

const LAST_SPOT: &str = "\"light\" \"300\"\n\"_falloff_range\" \"512\"\n\"mangle\"";

#[test]
fn a_name_with_no_version_it_reads_is_current_or_edited() {
    let version = version_of(&saved("F_door.prefab_valve"));
    for other in ["prefab:door", "prefab:door@z00000000", "prefab:door@"] {
        for (change, expected) in [
            (same as fn(&str) -> String, "current"),
            (brighter, "edited"),
        ] {
            let hall = hall("valve", "F_door-rot90", change);
            let text = swap(&hall.read(MAP), &format!("prefab:door@{version}"), other);
            hall.write(MAP, &text);
            assert_eq!(hall.alike(MAP), [expected], "{other}");
        }
    }
}

#[test]
fn regrouping_the_prefab_makes_its_instances_outdated() {
    let renamed = |prefab: &str| swap(prefab, "\"leaf\"", "\"left_leaf\"");
    let moved_out = |prefab: &str| {
        let inside = "\"_falloff_range\" \"512\"\n\"_tb_group\" \"2\"";
        swap(prefab, inside, "\"_falloff_range\" \"512\"")
    };
    for change in [&renamed as &dyn Fn(&str) -> String, &moved_out] {
        assert_eq!(
            hall("valve", "F_door-placed", change).alike(MAP),
            ["outdated"]
        );
    }
    // Layers are the author's, and no content.
    let layered = |_: &str| saved("F_door.prefab-layered_valve");
    assert_eq!(
        hall("valve", "F_door-placed", layered).alike(MAP),
        ["current"]
    );
}

/// The map with its door as three copies on one link.
fn three(change: impl Fn(&str) -> String, edit: impl Fn(&str) -> String) -> Mod {
    let hall = hall("valve", "F_door-placed", change);
    let copied = hall.run(
        "clone",
        &[
            MAP, "group#3", "--linked", "--by", "0,512,0", "--count", "2",
        ],
    );
    assert_eq!(copied.code, 0, "{}", copied.stderr);
    hall.write(MAP, &edit(&hall.read(MAP)));
    hall
}

/// The text with the last instance's `out` replaced.
fn in_last(text: &str, out: &str, put: &str) -> String {
    let at = text.rfind("\"prefab:door@").expect("an instance");
    let at = text[..at].rfind('{').expect("its entity");
    format!("{}{}", &text[..at], swap(&text[at..], out, put))
}

#[test]
fn a_link_is_what_its_worst_copy_is() {
    let states = |hall: &Mod| hall.states(MAP);
    let all = |own: [&str; 3], link: &str| own.map(|own| (own.to_string(), link.to_string()));

    let untouched = three(same, same);
    assert_eq!(states(&untouched), all(["current"; 3], "current"));

    let lit = "\"label\" \"bulb\"\n\"light\" \"300\"";
    let edited = three(same, |text| {
        in_last(text, lit, "\"label\" \"bulb\"\n\"light\" \"9\"")
    });
    assert_eq!(
        states(&edited),
        all(["current", "current", "edited"], "edited")
    );

    let version = version_of(&saved("F_door.prefab_valve"));
    let name = format!("prefab:door@{version}");
    let renamed = three(same, |text| in_last(text, &name, "hall lamp"));
    assert_eq!(
        states(&renamed),
        all(["current", "current", "edited"], "edited")
    );
    let renamed = three(brighter, |text| in_last(text, &name, "hall lamp"));
    assert_eq!(
        states(&renamed),
        all(["outdated", "outdated", "edited"], "edited")
    );

    // Named for another prefab, one that is there or not.
    let other = three(same, |text| in_last(text, "prefab:door@", "prefab:gate@"));
    assert_eq!(
        states(&other),
        all(["current", "current", "edited"], "edited")
    );

    let gone = three(same, |text| {
        in_last(text, lit, "\"label\" \"bulb\"\n\"light\" \"9\"")
    });
    std::fs::remove_file(gone.path(PREFAB)).expect("removes");
    assert_eq!(
        states(&gone),
        all(["no usable prefab"; 3], "no usable prefab")
    );
}

/// What `check` says of the instances of the hall.
fn told(hall: &Mod) -> Vec<String> {
    let (_, report) = hall.json("check", &[MAP]);
    let findings = report["findings"].as_array().expect("findings");
    findings
        .iter()
        .filter(|finding| finding["rule"] == "instance")
        .map(|finding| finding["message"].as_str().expect("a message").to_string())
        .collect()
}

#[test]
fn a_prefab_no_instance_can_be_held_against_is_no_use() {
    let conflict = |text: &str| swap(text, "\"origin\"", "<<<<<<< HEAD\n\"origin\"");
    let standard = |_: &str| saved("F_door.prefab_standard");
    let unlabelled = |text: &str| {
        swap(
            text,
            "\"label\" \"spot\"",
            "\"_tb_protected_properties\" \"light\"",
        )
    };
    type Change<'c> = &'c dyn Fn(&str) -> String;
    let cases: [(Change<'_>, [&str; 2]); 3] = [
        (
            &conflict,
            ["door.prefab.map does not read as a map: line ", "git"],
        ),
        (
            &standard,
            [
                "is in format Standard and this map in Valve",
                "only the author can",
            ],
        ),
        (&unlabelled, ["no `label`", "label=<name>"]),
    ];
    for (change, words) in cases {
        let hall = hall("valve", "F_door-placed", change);
        assert_eq!(hall.alike(MAP), ["no usable prefab"]);
        let told = told(&hall);
        assert_eq!(told.len(), 1);
        for word in words {
            assert!(told[0].contains(word), "{word}: {}", told[0]);
        }
    }
}

/// The bulb prefab, one light and no brush, and its instance moved and turned
/// by TrenchBroom, with `edit` made in the instance.
fn bulb(edit: impl Fn(&str) -> String) -> Mod {
    let prefab = saved("F_bulb.prefab_valve");
    let hall = Mod::new();
    hall.write("prefabs/bulb.prefab.map", &prefab);
    hall.write(MAP, &edit(&saved_at("F_bulb-moved-rot45_valve", &prefab)));
    hall
}

#[test]
fn a_lost_place_is_told_from_an_edit() {
    let lost = "no longer says where it stands";
    let edited = |hall: &Mod, is_lost: bool, what: &str| {
        assert_eq!(hall.alike(MAP), ["edited"], "{what}");
        let told = told(hall);
        assert_eq!(told[0].contains(lost), is_lost, "{what}: {}", told[0]);
    };
    // As TrenchBroom leaves a group it unlinks on load, and once moved then.
    let placed = "1 0 0 256 0 1 0 128 0 0 1 32 0 0 0 1";
    let reset = "1 0 0 0 0 1 0 0 0 0 1 0 0 0 0 1";
    for change in [same as fn(&str) -> String, brighter] {
        let hall = hall("valve", "F_door-placed", change);
        hall.write(MAP, &swap(&hall.read(MAP), placed, reset));
        edited(&hall, true, "a door whose frame is reset");
        let moved = hall.run("move", &[MAP, "group#3", "64,-16,0"]);
        assert_eq!(moved.code, 0, "{}", moved.stderr);
        edited(&hall, true, "a door moved after that");
    }

    let recoloured = bulb(|text| {
        swap(
            text,
            "\"light\" \"300\"",
            "\"light\" \"300\"\n\"_color\" \"1 0 0\"",
        )
    });
    edited(&recoloured, false, "a colour");
    let moved = bulb(|text| swap(text, "219.799 159.397 48", "219.799 223.397 48"));
    edited(&moved, false, "a light moved by 64");
    let far = bulb(|text| {
        let turned = text
            .lines()
            .find(|line| line.contains("_tb_transformation"));
        swap(
            text,
            turned.expect("a frame"),
            "\"_tb_transformation\" \"1 0 0 0 0 1 0 0 0 0 1 0 0 0 0 1\"",
        )
    });
    edited(&far, true, "a light whose frame is reset");
    let broken = bulb(|text| {
        swap(
            text,
            "\"_tb_transformation\" \"",
            "\"_tb_transformation\" \"x",
        )
    });
    edited(&broken, true, "a frame that does not read");
}

#[test]
fn a_scaled_instance_is_edited_and_says_so() {
    let scaled = bulb(|text| {
        let turned = text
            .lines()
            .find(|line| line.contains("_tb_transformation"));
        swap(
            text,
            turned.expect("a frame"),
            "\"_tb_transformation\" \"2 0 0 219.799 0 1 0 159.397 0 0 1 32 0 0 0 1\"",
        )
    });
    assert_eq!(scaled.alike(MAP), ["edited"]);
    assert!(told(&scaled)[0].contains("is scaled or sheared"));
}

#[test]
fn a_turn_that_adds_a_facing_key_is_no_edit() {
    for format in ["standard", "valve"] {
        let hall = hall(format, "F_door-placed", same);
        assert!(!hall.read(MAP).contains("\"angles\""));
        for turn in ["90", "270"] {
            let turned = hall.run("rotate", &[MAP, "group#3", turn]);
            assert_eq!(turned.code, 0, "{}", turned.stderr);
            // The player's `angles`, and an `angle` on each waypoint.
            assert!(hall.read(MAP).contains("\"angles\""));
            assert_eq!(hall.alike(MAP), ["current"], "{format} {turn}");
        }
    }
    // Turned while outdated.
    let hall = hall("valve", "F_door-placed", brighter);
    hall.run("rotate", &[MAP, "group#3", "90"]);
    hall.run("mirror", &[MAP, "group#3", "y"]);
    assert_eq!(hall.alike(MAP), ["outdated"]);
}

#[test]
fn a_map_reads_its_prefabs_from_any_folder_it_is_named_from() {
    let hall = hall("valve", "F_door-placed", same);
    let (_, listed) = hall.json("ls", &["maps/../maps/hall.map"]);
    let groups = listed["files"][0]["groups"].as_array().expect("groups");
    assert_eq!(groups[0]["instance"]["state"], "current");
}

/// The editor finds no texture by some names the build does, and there a
/// motion wraps an offset by one texel; whole texels given by hand since are
/// an edit all the same, and so they are where nothing finds a file.
#[test]
fn a_texel_shows_on_a_texture_only_the_build_finds() {
    let size = ["test/grid64_e", "textures/test/grid64", "TEST\\grid64"];
    for texture in size.into_iter().chain(["test/absent_e"]) {
        let named = |text: &str| text.replace(" test/grid64 ", &format!(" {texture} "));
        let prefab = named(&saved("F_door.prefab_valve"));
        let hall = Mod::new();
        let file = hall.path("textures/test/grid64");
        std::fs::copy(
            file.with_extension("png"),
            hall.path("textures/test/grid64_e.png"),
        )
        .expect("copies");
        hall.write(PREFAB, &prefab);
        hall.write(MAP, EMPTY);
        let placed = hall.run("place", &[MAP, "door", "--at", "5,3,2"]);
        assert_eq!(placed.code, 0, "{}", placed.stderr);
        assert_eq!(hall.alike(MAP), ["current"], "{texture}");

        let map = hall.read(MAP);
        let face = map
            .lines()
            .find(|line| line.contains(texture))
            .expect("a face");
        let (before, offset) = face.split_once(texture).expect("it names it");
        let mut fields: Vec<&str> = offset.split(' ').collect();
        let slid = (fields[5].parse::<f64>().expect("an offset") + 7.0).to_string();
        fields[5] = &slid;
        let slid = format!("{before}{texture}{}", fields.join(" "));
        hall.write(MAP, &map.replacen(face, &slid, 1));
        assert_eq!(hall.alike(MAP), ["edited"], "{texture}: {face} {slid}");
        // Its own version's content neither, or an update would drop it.
        hall.write(PREFAB, &brighter(&prefab));
        assert_eq!(hall.alike(MAP), ["edited"], "{texture}, the prefab changed");
    }
}

/// Where a motion wraps an offset by one texel, an instance the verbs carry is
/// no edited one, however far its prefab's offset lies.
#[test]
fn no_verb_leaves_an_offset_that_reads_as_an_edit() {
    for format in ["standard", "valve"] {
        let prefab = saved(&format!("F_door.prefab_{format}"));
        let slid = match format {
            "valve" => prefab.replace("test/absent [ 0 -1 0 0 ]", "test/absent [ 0 -1 0 37 ]"),
            _ => prefab.replace("test/absent 0 0 ", "test/absent 37 0 "),
        };
        assert_ne!(slid, prefab, "{format}");
        let hall = Mod::new();
        hall.write(PREFAB, &slid);
        hall.write(MAP, &saved_at(&format!("F_door-placed_{format}"), &prefab));
        let remove = hall.run("remove", &[MAP, "group#3"]);
        assert_eq!(remove.code, 0, "{}", remove.stderr);
        let runs: [&[&str]; 6] = [
            &["place", MAP, "door", "--at", "0,0,0"],
            &["place", MAP, "door", "--at", "5,1024,2", "--rotate", "90"],
            &["clone", MAP, "group#1", "--by", "0,2048,0", "--linked"],
            &["move", MAP, "group#1", "3,0,0"],
            &["rotate", MAP, "group#4", "90"],
            &["mirror", MAP, "group#4", "x"],
        ];
        for run in runs {
            let ran = hall.run(run[0], &run[1..]);
            assert_eq!(ran.code, 0, "{run:?}: {}", ran.stderr);
            let states = hall.alike(MAP);
            let current = states.iter().all(|state| state == "current");
            assert!(current, "{format} {run:?}: {states:?}");
        }
        hall.write(PREFAB, &brighter(&slid));
        let states = hall.alike(MAP);
        let outdated = states.iter().all(|state| state == "outdated");
        assert!(outdated, "{format}: {states:?}");
    }
}

const EMPTY: &str = "{\n\"classname\" \"worldspawn\"\n\"mapversion\" \"220\"\n}\n";
