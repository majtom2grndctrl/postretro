//! How instances that hold an aimed entity read, once turned and mirrored by
//! the tool, or aimed again by hand.
//!
//! See: context/lib/testing_guide.md

use super::test_mod::Mod;

const PREFAB: &str = "prefabs/lamp.prefab.map";
const MAP: &str = "maps/hall.map";
const EMPTY: &str = "{\n\"classname\" \"worldspawn\"\n\"mapversion\" \"220\"\n}\n";

/// A prefab of one entity of `class`, with `keys` as a map states them.
fn prefab(class: &str, keys: &str, light: u32) -> String {
    format!(
        "{EMPTY}{{\n\"classname\" \"{class}\"\n\"origin\" \"0 0 0\"\n\"light\" \"{light}\"\n\
         \"_falloff_range\" \"512\"\n{keys}}}\n"
    )
}

fn stated(keys: &[(&str, &str)]) -> String {
    let line = |(key, value): &(&str, &str)| format!("\"{key}\" \"{value}\"\n");
    keys.iter().map(line).collect()
}

/// An instance of a prefab of one `class` with `keys`, after `motions`.
fn moved(class: &str, keys: &[(&str, &str)], motions: &[&str]) -> Mod {
    let hall = Mod::new();
    hall.write(PREFAB, &prefab(class, &stated(keys), 300));
    hall.write(MAP, EMPTY);
    let placed = hall.run("place", &[MAP, "lamp", "--at", "64,32,16"]);
    assert_eq!(placed.code, 0, "{}", placed.stderr);
    for motion in motions {
        let verb = if "xyz".contains(motion) {
            "mirror"
        } else {
            "rotate"
        };
        let turned = hall.run(verb, &[MAP, "group:prefab*", motion]);
        assert_eq!(turned.code, 0, "{class} {motion}: {}", turned.stderr);
    }
    hall
}

/// What the instance reads as beside its prefab, and once that changes.
fn read(hall: &Mod, class: &str, keys: &[(&str, &str)]) -> [String; 2] {
    let state = || hall.alike(MAP).remove(0);
    let now = state();
    hall.write(PREFAB, &prefab(class, &stated(keys), 310));
    let then = state();
    hall.write(PREFAB, &prefab(class, &stated(keys), 300));
    [now, then]
}

/// The value the entity in the instance holds for `key`.
fn held(hall: &Mod, key: &str) -> String {
    let map = hall.read(MAP);
    let start = format!("\"{key}\" \"");
    let from = map.rfind(&start).expect("the key") + start.len();
    let value = map[from..].split('"').next();
    value.expect("a value").to_string()
}

#[rustfmt::skip]
const AIMED: &[(&str, &str, &str)] = &[
    ("light_spot", "angles", "-90 0 0"),
    ("light_spot", "angles", "90 0 0"),
    ("light_spot", "angles", "-90 0 30"),
    ("light_spot", "angles", "-90 22.5 0"),
    ("light_spot", "angles", "0 -90 0"),
    ("light_spot", "angles", "-45 -30 0"),
    ("light_spot", "angles", "0 22.5 0"),
    ("light_spot", "angles", "-22.5 67.5 10"),
    ("light_spot", "angles", "-10.5 10.3 0"),
    ("light_spot", "angles", "0 87.3 0"),
    ("light_spot", "angles", "-33.25 359.9 12.7"),
    ("light_spot", "mangle", "87.3 -12.6 0.4"),
    ("light_spot", "angle", "87.3"),
    ("player_spawn", "angle", "87.3"),
    ("light_spot", "mangle", "0 -90 0"),
    ("light_spot", "mangle", "-30 45 0"),
    ("light_spot", "mangle", "22.5 -45 0"),
    ("light_spot", "angle", "-45"),
    ("light_spot", "angle", "22.5"),
    ("light_sun", "angles", "-60 -30 0"),
    ("player_spawn", "angles", "0 -90 0"),
    ("player_spawn", "angle", "22.5"),
    ("player_spawn", "angle", "-1"),
    ("projectile_trap", "angle", "-2"),
];

const MOTIONS: &[&[&str]] = &[
    &[],
    &["90"],
    &["90", "90"],
    &["270", "270"],
    &["180", "180"],
    &["90", "270"],
    &["90", "90", "90", "90"],
    &["x"],
    &["y", "90"],
    &["z"],
    &["x", "x"],
    &["90", "x", "270", "z"],
    &["z", "180", "y", "180", "z"],
];

// Regression: a facing has several spellings, and one reached by several
// turns was held against the spelling a single turn writes.
#[test]
fn an_instance_the_tool_only_turned_reads_as_it_did() {
    let mut wrong = Vec::new();
    for &(class, key, value) in AIMED {
        for motions in MOTIONS {
            let keys = [(key, value)];
            let hall = moved(class, &keys, motions);
            let found = read(&hall, class, &keys);
            if found != ["current", "outdated"] {
                let held = held(&hall, key);
                wrong.push(format!(
                    "{class} {key} {value:?} {motions:?} {held:?}: {found:?}"
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}\n{}", wrong.len(), wrong.join("\n"));
}

/// Each entity, the motions it is taken through, and what it is then given by
/// hand: another value for the key, or other keys whole.
#[rustfmt::skip]
const AIMED_AGAIN: &[(&str, &str, &str, &[&str], &str)] = &[
    ("light_spot", "angles", "-90 0 0", &[], "-89 0 0"),
    ("light_spot", "angles", "-90 0 0", &["90", "90"], "-90 0 179"),
    ("light_spot", "angles", "-90 0 0", &["90", "90"], "-89 0 180"),
    ("light_spot", "angles", "0 -90 0", &["180", "180"], "0 271 0"),
    ("light_spot", "angles", "0 -90 0", &["90"], "1 0 0"),
    ("light_spot", "angles", "-45 -30 0", &["180", "180"], "-45 331 0"),
    ("light_spot", "angles", "0 22.5 0", &["90", "270"], "0 24 0"),
    ("light_spot", "angles", "0 22.5 0", &["90", "270"], "0 21 0"),
    ("light_spot", "angles", "0 22.5 0", &["90"], "0 114 0"),
    ("light_spot", "mangle", "-30 45 0", &["x"], "210 44 0"),
    ("light_spot", "angle", "-45", &["90", "270"], "316"),
    ("player_spawn", "angle", "22.5", &["180"], "204"),
    ("player_spawn", "angle", "-1", &["90"], "0"),
    ("player_spawn", "angles", "0 90 0", &["270"], "0 0"),
    ("player_spawn", "angles", "0 90 0", &["270"], ""),
];

#[test]
fn a_facing_changed_by_a_degree_after_a_turn_is_edited() {
    let mut wrong = Vec::new();
    for &(class, key, value, motions, given) in AIMED_AGAIN {
        let keys = [(key, value)];
        let hall = moved(class, &keys, motions);
        let was = held(&hall, key);
        let map = hall.read(MAP);
        let line = format!("\"{key}\" \"{was}\"");
        assert!(map.contains(&line));
        hall.write(MAP, &map.replace(&line, &format!("\"{key}\" \"{given}\"")));
        let found = read(&hall, class, &keys);
        if found != ["edited", "edited"] {
            wrong.push(format!(
                "{class} {value:?} {motions:?} {was:?} {given:?}: {found:?}"
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The entity `class` with the first keys in the prefab and the second in the
/// instance, and whether the two are alike.
type Keys = &'static [(&'static str, &'static str)];

#[rustfmt::skip]
const NO_TURN: &[(&str, Keys, Keys, bool)] = &[
    // With no `angles` it shines straight down, with this one level.
    ("light_sun", &[], &[("angles", "0 0 0")], false),
    ("light_sun", &[("angles", "0 0 0")], &[], false),
    ("light_sun", &[], &[("mangle", "0 0 0")], false),
    // `angles` and `mangle` hide an `angle` from the compiler.
    ("player_spawn", &[("angle", "90")], &[("angle", "90"), ("angles", "0 0 0")], false),
    ("player_spawn", &[("angle", "90")], &[("angle", "90"), ("mangle", "0 0 0")], false),
    ("player_spawn", &[("angle", "90"), ("angles", "0 0 0")], &[("angle", "90")], false),
    ("teleport_destination", &[("angle", "90")], &[("angle", "90"), ("angles", "0 0 0")], false),
    // No turn gives a light a key it lacks.
    ("light_spot", &[], &[("angles", "0 0 0")], false),
    ("light_dynamic_spot", &[("angles", "0 0 0")], &[], false),
    // A turn and one back leave these.
    ("player_spawn", &[], &[("angles", "0 0 0")], true),
    ("player_spawn", &[("angles", "0 0 0")], &[], true),
    ("kinematic_waypoint", &[], &[("angle", "0")], true),
    ("kinematic_waypoint", &[], &[("angle", "360")], true),
    // Any at all: the class reads none, and a turn adds to what is there.
    ("kinematic_waypoint", &[], &[("angle", "1")], true),
    ("kinematic_waypoint", &[("angle", "90")], &[("angle", "91")], false),
];

// Regression: a facing key that says no turn was taken for no key wherever it
// stood, and a sun made level by hand read as current.
#[test]
fn a_facing_of_no_turn_is_no_key_only_where_a_turn_adds_it() {
    let mut wrong = Vec::new();
    for &(class, keys, given, alike) in NO_TURN {
        let hall = moved(class, keys, &[]);
        let map = hall.read(MAP);
        let end = "\"_falloff_range\" \"512\"\n";
        let was = format!("{end}{}", stated(keys));
        assert!(map.contains(&was), "{map}");
        hall.write(MAP, &map.replace(&was, &format!("{end}{}", stated(given))));
        let expected = if alike {
            ["current", "outdated"]
        } else {
            ["edited", "edited"]
        };
        let found = read(&hall, class, keys);
        if found != expected {
            wrong.push(format!("{class} {keys:?} {given:?}: {found:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_prefab_of_many_lamps_reads_as_outdated_once_turned() {
    let lamps = |light: u32| {
        let lamp = |at: usize| {
            let aim = ["-90 0 0", "0 22.5 0", "-45 67.5 0"][at % 3];
            let one = prefab("light_spot", &stated(&[("angles", aim)]), light);
            let one = one.strip_prefix(EMPTY).expect("the header");
            one.replace("\"0 0 0\"", &format!("\"{} 0 0\"", 64 * at))
        };
        format!("{EMPTY}{}", (0..40).map(lamp).collect::<String>())
    };
    let hall = moved("light_spot", &[], &[]);
    hall.write(PREFAB, &lamps(300));
    hall.write(MAP, EMPTY);
    for (verb, words) in [
        ("place", [MAP, "lamp", "--at", "64,32,16"].as_slice()),
        ("rotate", [MAP, "group:prefab*", "90"].as_slice()),
        ("mirror", [MAP, "group:prefab*", "x"].as_slice()),
    ] {
        let ran = hall.run(verb, words);
        assert_eq!(ran.code, 0, "{}", ran.stderr);
    }
    assert_eq!(hall.alike(MAP), ["current"]);
    hall.write(PREFAB, &lamps(310));
    assert_eq!(hall.alike(MAP), ["outdated"]);
}

/// An entity in an instance TrenchBroom turned by 45 degrees: its keys in the
/// prefab, those it holds, and whether a turn would have written them.
#[rustfmt::skip]
const TURNED_BY_45: &[(&str, Keys, Keys, bool)] = &[
    ("light_spot", &[("angles", "-30 90 0")], &[("angles", "-30 135 0")], true),
    ("light_spot", &[("angles", "-30 90 0")], &[("angles", "-30 136 0")], false),
    ("light_spot", &[("angles", "-30 90 0")], &[("angles", "-29 135 0")], false),
    ("light_spot", &[("angles", "0 22.5 0")], &[("angles", "0 67 0")], true),
    ("light_spot", &[("angles", "0 22.5 0")], &[("angles", "0 68 0")], true),
    ("light_spot", &[("angles", "0 22.5 0")], &[("angles", "0 69 0")], false),
    // The compiler reads the legacy key where the class declares `angles`.
    ("player_spawn", &[("angle", "90")], &[("angle", "135")], true),
    ("player_spawn", &[("angle", "90")], &[("angle", "180")], false),
    // Any `angle` on a class that declares no facing key may be a turn's.
    ("kinematic_waypoint", &[], &[("angle", "45")], true),
    ("kinematic_waypoint", &[], &[("angle", "46")], true),
];

#[test]
fn off_the_quarter_turns_an_aim_by_hand_shows_by_a_degree() {
    let mut wrong = Vec::new();
    for &(class, keys, given, alike) in TURNED_BY_45 {
        let hall = moved(class, keys, &[]);
        let map = hall.read(MAP);
        let end = "\"_falloff_range\" \"512\"\n";
        let was = format!("{end}{}", stated(keys));
        let placed = "1 0 0 64 0 1 0 32 0 0 1 16 0 0 0 1";
        assert!(map.contains(&was) && map.contains(placed), "{map}");
        let turned = "0.7071067811865476 -0.7071067811865475 0 64 0.7071067811865475 \
                      0.7071067811865476 0 32 0 0 1 16 0 0 0 1";
        let map = map.replace(&was, &format!("{end}{}", stated(given)));
        hall.write(MAP, &map.replace(placed, turned));
        let expected = if alike {
            ["current", "outdated"]
        } else {
            ["edited", "edited"]
        };
        let found = read(&hall, class, keys);
        if found != expected {
            wrong.push(format!("{class} {keys:?} {given:?}: {found:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// An entity TrenchBroom turned with its instance: its key, what the prefab
/// holds, the turn, and what TrenchBroom rounded it to.
#[rustfmt::skip]
const ROUNDED: &[(&str, &str, &str, &[&str], &str)] = &[
    ("light_spot", "angles", "0 87.3 0", &["90"], "0 177 0"),
    ("light_spot", "angles", "0 87.3 0", &[], "0 87 0"),
    ("light_spot", "angles", "0 87.6 0", &["270"], "0 358 0"),
    ("light_spot", "angles", "-12.6 87.3 4.4", &["180"], "-13 267 4"),
    ("light_spot", "mangle", "87.3 -12.6 0", &["90"], "177 -13 0"),
    ("player_spawn", "angle", "87.3", &["x"], "93"),
];

// Regression: an instance TrenchBroom turned read as edited once its prefab
// changed, where a facing in it stood between whole degrees.
#[test]
fn a_facing_trenchbroom_rounded_reads_by_the_prefabs_own() {
    let mut wrong = Vec::new();
    for &(class, key, value, motions, rounded) in ROUNDED {
        let keys = [(key, value)];
        let hall = moved(class, &keys, motions);
        let give = |given: &str| {
            let line = |value: &str| format!("\"{key}\" \"{value}\"");
            let was = line(&held(&hall, key));
            hall.write(MAP, &hall.read(MAP).replace(&was, &line(given)));
        };
        give(rounded);
        let found = read(&hall, class, &keys);
        // The prefab turns another way: the version that held the fraction
        // cannot be told from the whole degree.
        let first = value.split(' ').next().expect("a number");
        let other = value.replacen(first, "33.3", 1);
        hall.write(PREFAB, &prefab(class, &stated(&[(key, &other)]), 300));
        let turned = hall.alike(MAP).remove(0);
        // By a degree from what TrenchBroom wrote.
        let first = rounded.split(' ').next().expect("a number");
        let first: i32 = first.parse().expect("whole");
        let aimed = [-1, 1].map(|by| {
            let (_, rest) = rounded.split_at(first.to_string().len());
            give(&format!("{}{rest}", first + by));
            read(&hall, class, &keys)
        });
        let found = (found, turned.as_str(), aimed);
        let expected = (
            ["current", "outdated"].map(str::to_string),
            "edited",
            [["edited", "edited"]; 2].map(|states| states.map(str::to_string)),
        );
        if found != expected {
            wrong.push(format!(
                "{class} {value:?} {motions:?} {rounded:?}: {found:?}"
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

// Each lamp has one way to read, so their number does not matter.
#[test]
fn many_rounded_facings_read_by_the_prefabs_own() {
    let yaw = |at: u32| f64::from(at * 73 + 2) / 10.0;
    let lamps = |light: u32| {
        let lamp = |at: u32| {
            let yaw = yaw(at);
            let one = prefab(
                "light_spot",
                &stated(&[("angles", &format!("0 {yaw} 0"))]),
                light,
            );
            let one = one.strip_prefix(EMPTY).expect("the header");
            one.replace("\"0 0 0\"", &format!("\"{} 0 0\"", 64 * at))
        };
        (0..40).map(lamp).collect::<String>()
    };
    let hall = moved("light_spot", &[], &[]);
    hall.write(PREFAB, &format!("{EMPTY}{}", lamps(300)));
    hall.write(MAP, EMPTY);
    for (verb, words) in [
        ("place", [MAP, "lamp", "--at", "64,32,16"].as_slice()),
        ("rotate", [MAP, "group:prefab*", "90"].as_slice()),
    ] {
        assert_eq!(hall.run(verb, words).code, 0);
    }
    let mut map = hall.read(MAP);
    for at in 0..40 {
        let yaw = f64::from((at * 73 + 902) % 3600) / 10.0;
        let exact = format!("\"0 {yaw} 0\"");
        assert!(map.contains(&exact), "{exact}");
        map = map.replace(&exact, &format!("\"0 {} 0\"", yaw.round()));
    }
    hall.write(MAP, &map);
    assert_eq!(hall.alike(MAP), ["current"]);
    hall.write(PREFAB, &format!("{EMPTY}{}", lamps(310)));
    assert_eq!(hall.alike(MAP), ["outdated"]);
}

// Regression: an `angle` was tried with each pitch and roll, which it says
// nothing of, so four of them passed the most forms a version is told by.
#[test]
fn any_number_of_plain_angles_are_told_apart() {
    for (class, angle) in [
        ("player_spawn", Some("87.3")),
        ("player_spawn", Some("45")),
        ("light_spot", Some("87.3")),
        ("kinematic_waypoint", None),
    ] {
        let held: Vec<(&str, &str)> = angle.map(|angle| ("angle", angle)).into_iter().collect();
        let row = |light: u32| {
            let one = |at: u32| {
                let one = prefab(class, &stated(&held), light);
                let one = one.strip_prefix(EMPTY).expect("the header");
                one.replace("\"0 0 0\"", &format!("\"{} 0 0\"", 64 * at))
            };
            format!("{EMPTY}{}", (0..12).map(one).collect::<String>())
        };
        let hall = moved(class, &[], &[]);
        hall.write(PREFAB, &row(300));
        hall.write(MAP, EMPTY);
        for turn in ["0", "90"] {
            let at = format!("{},0,0", if turn == "0" { 0 } else { 2048 });
            let placed = hall.run("place", &[MAP, "lamp", "--at", &at, "--rotate", turn]);
            assert_eq!(placed.code, 0, "{placed:?}");
        }
        assert!(!hall.read(MAP).contains("@a00000000"), "{class}");
        hall.write(PREFAB, &row(310));
        assert_eq!(hall.alike(MAP), ["outdated"; 2], "{class} {angle:?}");
    }
}

/// As the tool that SDK 0.5.0 ships writes them, in the names of instances.
#[test]
fn a_prefab_of_facings_keeps_its_version_from_one_release_to_the_next() {
    for (class, angle, pinned) in [
        ("player_spawn", Some("87.3"), "a270c631c"),
        ("player_spawn", Some("45"), "afa290a32"),
        ("player_spawn", None, "a6cf96d83"),
        ("kinematic_waypoint", None, "ae03c5012"),
        ("kinematic_waypoint", Some("90"), "a5adfc150"),
        ("projectile_trap", Some("-1"), "a444ef759"),
        ("projectile_trap", Some("271.4"), "afc4f689a"),
    ] {
        let angle = angle.map(|angle| ("angle", angle));
        let held = stated(&angle.into_iter().collect::<Vec<_>>());
        let one =
            |x: &str| format!("{{\n\"classname\" \"{class}\"\n\"origin\" \"{x} 0 0\"\n{held}}}\n");
        let text = format!("// Format: Valve\n{EMPTY}{}{}", one("0"), one("64"));
        assert_eq!(super::tests::version_of(&text), pinned, "{class} {held}");
    }
}

/// Two that face a degree apart from one place, and round to one facing.
#[test]
fn two_rounded_facings_at_one_place_are_told_apart() {
    let lamps = |light: u32| {
        let lamp = |yaw: &str| {
            let one = prefab("light_spot", &stated(&[("angles", yaw)]), light);
            one.strip_prefix(EMPTY).expect("the header").to_string()
        };
        format!("{EMPTY}{}{}", lamp("0 87.3 0"), lamp("0 86.8 0"))
    };
    let hall = moved("light_spot", &[], &[]);
    hall.write(PREFAB, &lamps(300));
    hall.write(MAP, EMPTY);
    let placed = hall.run(
        "place",
        &[MAP, "lamp", "--at", "64,32,16", "--rotate", "90"],
    );
    assert_eq!(placed.code, 0, "{placed:?}");
    let map = hall.read(MAP).replace("0 177.3 0", "0 177 0");
    hall.write(MAP, &map.replace("0 176.8 0", "0 177 0"));
    hall.write(PREFAB, &lamps(310));
    assert_eq!(hall.alike(MAP), ["outdated"]);
}
