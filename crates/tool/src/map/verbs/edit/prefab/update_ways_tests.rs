//! `update-prefabs`: that the ways out it names for a link it leaves work as
//! printed, over a whole run.
//!
//! See: context/lib/testing_guide.md

use super::place_tests::{LAMP, MAP, done, hall, lamp, refused, value};
use super::update_tests::{named, place, rows, update, wider};
use super::values_tests::commands;
use crate::map::prefab::test_mod::{Mod, saved_at};
use crate::map::prefab::tests::{saved, version_of};
use crate::map::test_maps::{entity, map, worldspawn};

const YARD: &str = "maps/yard.map";

/// The commands of `told` that `verbs` lists, with the gaps filled in.
fn named_ways(told: &str, verbs: &[&str]) -> Vec<Vec<String>> {
    let told = told.replace("<new name>", "kept");
    let mut ways = commands(&told.replace("<x,y,z>", "0,0,0"));
    ways.retain(|way| way.len() > 1 && verbs.contains(&way[0].as_str()));
    ways
}

fn run(hall: &Mod, way: &[String]) -> String {
    let words: Vec<&str> = way[1..].iter().map(String::as_str).collect();
    done(hall, &way[0], &words)
}

/// The map with the `nth` line that states `key` stating `value`.
pub(super) fn stated(hall: &Mod, nth: usize, key: &str, value: impl Fn(&str) -> String) {
    let text = hall.read(MAP);
    let start = format!("\"{key}\" \"");
    let mut seen = 0;
    let lines = text.lines().map(|line| {
        let Some(held) = line.strip_prefix(&start) else {
            return line.to_string();
        };
        seen += 1;
        match seen - 1 == nth {
            true => format!("{start}{}\"", value(held.trim_end_matches('"'))),
            false => line.to_string(),
        }
    });
    let lines: Vec<String> = lines.collect();
    assert!(seen > nth, "{text}");
    hall.write(MAP, &(lines.join("\n") + "\n"));
}

pub(super) const PLACEMENT: &str = "_tb_transformation";

/// `matrix` with the instance's own y axis twice as long.
pub(super) fn scaled(matrix: &str) -> String {
    let mut parts: Vec<f64> = matrix
        .split(' ')
        .map(|part| part.parse().expect("a number"))
        .collect();
    for row in 0..3 {
        parts[row * 4 + 1] *= 2.0;
    }
    let parts: Vec<String> = parts.iter().map(f64::to_string).collect();
    parts.join(" ")
}

/// A link of four lamps, each turned and with a light of its own value.
fn four() -> Mod {
    let hall = hall("valve");
    let words = ["lamp", "--at", "64,0,0", "--rotate", "90", "bulb.light=450"];
    place(&hall, &words);
    let copies = ["--by", "0,512,0", "--count", "3", "--linked"];
    done(&hall, "clone", &[&[MAP, "group#1"][..], &copies].concat());
    hall
}

/// What spoils one copy, and what the report says of it.
type Spoilt<'s> = (&'s dyn Fn(&Mod), &'s str);

#[test]
fn a_bad_copy_holds_its_link_and_names_its_way_out() {
    let door = |hall: &Mod| {
        let version = version_of(&hall.read(super::place_tests::DOOR));
        stated(hall, 1, "_tb_name", |_| format!("prefab:door@{version}"));
    };
    let scale = |hall: &Mod| stated(hall, 1, PLACEMENT, scaled);
    let lose = |hall: &Mod| stated(hall, 1, PLACEMENT, |_| "lost".to_string());
    let cases: [Spoilt<'_>; 3] = [
        (&scale, "scaled or sheared"),
        (&lose, "no longer says"),
        (&door, "named for prefab `door`"),
    ];
    for (spoil, says) in cases {
        let hall = four();
        spoil(&hall);
        hall.write(LAMP, &wider());
        let before = hall.read(MAP);
        for prefab in ["lamp", "--all"] {
            let ran = rows(&hall, &[prefab, MAP, "--overwrite"]);
            assert_eq!((ran.len(), ran[0].1.as_str()), (1, "left"), "{ran:?}");
            assert!(ran[0].2.contains(says), "{ran:?}");
        }
        assert_eq!(hall.read(MAP), before);
        refused(
            &hall,
            "extract",
            &[MAP, "group#1", "--overwrite"],
            1,
            &[says],
        );

        let told = rows(&hall, &["lamp", MAP]).remove(0).2;
        let ways = named_ways(&told, &["unlink", "extract", "place", "remove"]);
        assert_eq!(ways[0][0], "unlink", "{told}");
        run(&hall, &ways[0]);
        update(&hall, &["lamp", MAP]);
        let states: Vec<String> = hall.states(MAP).into_iter().map(|held| held.0).collect();
        assert_eq!(
            states,
            ["current", "edited", "current", "current"],
            "{says}"
        );
        if says.contains("door") {
            update(&hall, &["door", MAP, "--overwrite"]);
            assert_eq!(hall.alike(MAP), ["current"; 4]);
        }
    }
}

#[test]
fn a_prefab_no_file_can_be_of_is_made_anew_once_for_the_run() {
    // A spot whose aim is a parameter, so a turned instance's values have to
    // be turned into the new prefab's frame.
    let spot = map(&[
        worldspawn(&[]),
        entity(
            1,
            &[
                ("classname", "light_spot"),
                ("origin", "0 0 16"),
                ("label", "bulb"),
                ("light", "300"),
                ("_falloff_range", "256"),
                ("mangle", "0 -45 0"),
                ("_tb_protected_properties", "light;mangle"),
            ],
            &[],
        ),
    ]);
    let hall = hall("valve");
    hall.write("prefabs/spot.prefab.map", &spot);
    // One name that only a prefab file has, and one only an instance does.
    hall.write("prefabs/my_spot_2.prefab.map", &lamp());
    place(&hall, &["spot", "--at", "0,0,0", "--rotate", "90"]);
    place(&hall, &["spot", "--at", "0,512,0", "bulb.light=450"]);
    let text = hall.read(MAP);
    hall.write(YARD, &text.replace("prefab:spot@", "prefab:my_spot_3@"));
    hall.write(MAP, &text.replace("prefab:spot@", "prefab:my spot@"));
    let ls = |hall: &Mod| {
        let files = [MAP, YARD].into_iter();
        let held = files.flat_map(|file| {
            let keys = ["origin", "mangle", "light"].into_iter();
            keys.map(move |key| (file, key))
        });
        held.map(|(file, key)| value(hall, file, "light_spot", key))
            .collect::<Vec<_>>()
    };
    let mut before = ls(&hall);

    let ran = rows(&hall, &["my spot", "maps/"]);
    assert_eq!(ran.len(), 2, "{ran:?}");
    let told: Vec<String> = ran.into_iter().map(|row| row.2).collect();
    let verbs = ["extract", "place", "remove"];
    let ways = [0, 1].map(|at| named_ways(&told[at], &verbs));
    let named =
        |ways: &[Vec<String>]| -> Vec<String> { ways.iter().map(|way| way[0].clone()).collect() };
    assert_eq!(named(&ways[0]), ["extract"], "{told:?}");
    assert_eq!(named(&ways[1]), ["place", "remove"], "{told:?}");
    assert!(ways[0][0].contains(&"my_spot_4".to_string()), "{told:?}");
    for way in ways.iter().flatten() {
        run(&hall, way);
    }
    assert_eq!(hall.alike(MAP), ["current"; 2]);
    let mut after = ls(&hall);
    for values in before.iter_mut().chain(&mut after) {
        values.sort_unstable();
    }
    assert_eq!(after, before);
}

#[test]
fn an_edited_link_is_told_how_many_edits_overwrite_drops() {
    let hall = hall("valve");
    place(&hall, &["lamp", "--at", "0,0,0"]);
    place(&hall, &["lamp", "--at", "0,512,0"]);
    done(
        &hall,
        "set",
        &[MAP, "group#1/label:bulb", "_falloff_range=64"],
    );
    let told = rows(&hall, &["lamp", "maps/"]).remove(0).2;
    assert!(told.contains("the only one of `lamp` there"), "{told}");
    let edited = format!("{}/label:bulb", named(&hall, "prefab:lamp")[1]);
    done(&hall, "set", &[MAP, &edited, "_falloff_range=96"]);

    // The command goes by the prefab's name, whatever mod its map is in.
    let other = super::extract_tests::hall_with_lamp();
    let bulb = "group#1/label:bulb";
    done(&other, "set", &[MAP, bulb, "_falloff_range=64"]);
    let theirs = other.path(MAP).display().to_string();
    for (_, _, told) in rows(&hall, &["lamp", MAP, &theirs]) {
        assert!(told.contains("of `lamp` there, 3"), "{told}");
    }

    hall.write(YARD, &hall.read(MAP));
    let ran = rows(&hall, &["--all", "maps/hall.map", "maps/yard.map"]);
    assert_eq!(ran.len(), 4, "{ran:?}");
    for (_, _, told) in &ran {
        assert!(
            told.contains("every edited link of `lamp` there, 4"),
            "{told}"
        );
        assert!(
            told.find("extract") < told.find("--overwrite` drops"),
            "{told}"
        );
    }
    // The first saves its edit, and then the command it names drops the rest.
    run(&hall, &named_ways(&ran[0].2, &["extract"])[0]);
    run(&hall, &named_ways(&ran[0].2, &["update-prefabs"])[0]);
    for file in [MAP, YARD] {
        assert_eq!(hall.alike(file), ["current"; 2]);
        assert_eq!(value(&hall, file, "light", "_falloff_range"), ["64"; 2]);
    }
}

/// A mod reached by a link on the way to it is the same mod.
#[cfg(unix)]
#[test]
fn a_mod_reached_two_ways_is_one() {
    let hall = hall("valve");
    place(&hall, &["lamp", "--at", "0,0,0"]);
    hall.write(YARD, &hall.read(MAP));
    std::fs::remove_file(hall.path(LAMP)).expect("removes");
    let link = hall.path("again");
    std::os::unix::fs::symlink(hall.path("."), &link).expect("a link");
    let yard = link.join(YARD).display().to_string();
    let ran = rows(&hall, &["lamp", MAP, &yard]);
    assert!(ran[0].2.contains("makes it from this instance"), "{ran:?}");
    assert!(
        ran[1].2.contains("makes it from another instance"),
        "{ran:?}"
    );
    for file in [MAP, YARD] {
        let text = hall.read(file);
        hall.write(file, &text.replace("prefab:lamp@", "prefab:a lamp@"));
    }
    let ran = rows(&hall, &["a lamp", MAP, &yard]);
    let made = |row: &&(String, String, String)| row.2.contains("makes a prefab of this instance");
    assert_eq!(ran.iter().filter(made).count(), 1, "{ran:?}");
    assert!(ran[1].2.contains("has made prefab `a_lamp_2`"), "{ran:?}");
}

#[test]
fn a_map_in_the_other_format_is_left() {
    let hall = hall("valve");
    place(&hall, &["lamp", "--at", "0,0,0"]);
    let standard = super::place_tests::hall("standard");
    place(&standard, &["lamp", "--at", "0,0,0"]);
    hall.write(YARD, &standard.read(MAP));
    hall.write(LAMP, &wider());
    let ran = rows(&hall, &["--all", "maps/"]);
    let done: Vec<&str> = ran.iter().map(|row| row.1.as_str()).collect();
    assert_eq!(done, ["rebuilt", "left"], "{ran:?}");
    assert!(ran[1].2.contains("only the author can"), "{ran:?}");
}

#[test]
fn a_name_that_gives_no_known_version_is_judged_by_its_contents() {
    for version in ["", "@z1234567"] {
        let hall = hall("valve");
        place(&hall, &["lamp", "--at", "0,0,0"]);
        let whole = hall.read(MAP);
        stated(&hall, 0, "_tb_name", |_| format!("prefab:lamp{version}"));
        assert_eq!(hall.alike(MAP), ["current"]);
        update(&hall, &["lamp", MAP]);
        assert_eq!(hall.read(MAP), whole);

        // A light alone, changed where it stands, is not taken for lost.
        stated(&hall, 0, "_tb_name", |_| format!("prefab:lamp{version}"));
        done(&hall, "set", &[MAP, "group#1/label:bulb", "_color=255 0 0"]);
        assert_eq!(hall.alike(MAP), ["edited"]);
        assert_eq!(rows(&hall, &["lamp", MAP])[0].1, "left");
        update(&hall, &["lamp", MAP, "--overwrite"]);
        assert_eq!(hall.read(MAP), whole);
    }
}

#[test]
fn nothing_is_written_over_what_trenchbroom_moved() {
    for format in ["standard", "valve"] {
        for name in [
            "move16",
            "rot90",
            "mirror-x",
            "rot45",
            "rot45-at-5300",
            "separate-1-of-3",
        ] {
            let hall = hall(format);
            let prefab = hall.read(super::place_tests::DOOR);
            hall.write(MAP, &saved_at(&format!("F_door-{name}_{format}"), &prefab));
            let before = hall.read(MAP);
            let told = update(&hall, &["door", MAP]);
            assert_eq!(hall.read(MAP), before, "{name} {format}: {told}");
        }
        let hall = hall(format);
        let prefab = saved(&format!("F_bulb.prefab_{format}"));
        hall.write("prefabs/bulb.prefab.map", &prefab);
        let bulb = saved_at(&format!("F_bulb-moved-rot45_{format}"), &prefab);
        hall.write(MAP, &bulb);
        let told = update(&hall, &["bulb", MAP]);
        assert!(told.contains("nothing to do"), "{told}");
        assert_eq!(hall.read(MAP), bulb, "{format}: {told}");
    }
}

/// `extract --overwrite` makes every copy an instance of what it saves, so
/// a value one holds is judged as an update would.
#[test]
fn a_value_that_cuts_a_reference_holds_back_an_overwrite() {
    let hall = super::values_tests::saved_with("door_east");
    let bulb = super::values_tests::second("lamp");
    done(&hall, "set", &[MAP, &bulb, "_falloff_range=99"]);
    let instance = named(&hall, "prefab:door").remove(1);
    let prefab = hall.read(super::values_tests::PREFAB);
    let words = [MAP, instance.as_str(), "--overwrite"];
    refused(&hall, "extract", &words, 1, &["target_tag", "_tags"]);
    assert_eq!(hall.read(super::values_tests::PREFAB), prefab);

    let told = hall.run("extract", &words).stderr;
    super::values_tests::run_all(&hall, &super::values_tests::ways(&told)[0]);
    done(&hall, "extract", &words);
    let states: Vec<String> = hall.states(MAP).into_iter().map(|held| held.0).collect();
    assert_eq!(states, ["outdated", "current"]);
}

#[test]
fn an_overwrite_warns_of_a_renamed_copy_and_gives_its_bounds() {
    let hall = four();
    hall.write("maps/hall.luau", "getMapGroups(\"hall lamp\")\n");
    let script = [MAP, "worldspawn", "data_script=hall.luau", "--undeclared"];
    done(&hall, "set", &script);
    stated(&hall, 2, "_tb_name", |_| "hall lamp".to_string());
    let told = update(&hall, &["lamp", MAP]);
    assert!(!told.contains("hall.luau:1"), "{told}");
    let told = update(&hall, &["lamp", MAP, "--overwrite"]);
    assert_eq!(told.matches("hall.luau:1").count(), 1, "{told}");
    assert!(told.contains("64,1024,16..64,1024,16"), "{told}");
    assert_eq!(hall.alike(MAP), ["current"; 4]);
}

/// Two branches that each update another prefab's instance merge into a map
/// where the groups held before keep their ids, and none shares a link id.
#[test]
fn updates_on_two_branches_part_no_group_from_its_id() {
    let door = super::place_tests::DOOR;
    let hall = hall("valve");
    place(&hall, &["lamp", "--at", "0,0,0"]);
    place(&hall, &["door", "--at", "0,1024,0"]);
    for prefab in [LAMP, door] {
        let light = ["light", "--origin", "0,0,8", "label=glow", "light=9"];
        let words = [&[prefab][..], &light, &["_falloff_range=9"]].concat();
        done(&hall, "add", &words);
        done(&hall, "group", &[prefab, "label:glow", "--name", "glow"]);
    }
    let base = hall.read(MAP);
    let ids = |key: &str| {
        let start = format!("\"{key}\" ");
        let text = hall.read(MAP);
        let held = text.lines().filter(|line| line.starts_with(&start));
        held.map(str::to_string).collect::<Vec<_>>()
    };
    for key in ["_tb_id", "_tb_linked_group_id"] {
        hall.write(MAP, &base);
        let read = ids(key);
        let mut made = Vec::new();
        for prefab in ["lamp", "door"] {
            hall.write(MAP, &base);
            update(&hall, &[prefab, MAP]);
            let now = ids(key);
            assert!(read.iter().all(|id| now.contains(id)), "{read:?} {now:?}");
            made.extend(now.into_iter().filter(|id| !read.contains(id)));
        }
        assert_eq!(made.len(), 2, "{made:?}");
        // A new group's `_tb_id` is the map's next, as TrenchBroom gives it.
        assert!(key == "_tb_id" || made[0] != made[1], "{made:?}");
    }
    // Two that both update one prefab write one name for its instance.
    let names = [&["lamp"][..], &["door", "lamp"]].map(|prefabs| {
        hall.write(MAP, &base);
        for prefab in prefabs {
            update(&hall, &[prefab, MAP]);
        }
        let mut names = ids("_tb_name");
        names.retain(|name| name.contains("prefab:lamp@"));
        names
    });
    assert_eq!(names[0].len(), 1);
    assert_eq!(names[0], names[1]);
    assert!(!base.contains(&names[0][0]));
}

/// An instance at 45 degrees, where a facing is rounded: the note names the
/// facing, and only it, in a map that is no Standard one.
#[test]
fn a_rebuild_off_the_quarter_turns_names_the_facing_it_rounds() {
    let hall = hall("valve");
    let class = "\"classname\" \"light\"\n";
    let aimed = |yaw: &str, range: &str| {
        let spot = format!("\"classname\" \"light_spot\"\n\"angles\" \"0 {yaw} 0\"\n");
        let lamp = lamp().replace(class, &spot);
        lamp.replace("\"256\"", &format!("\"{range}\""))
    };
    let placed = "1 0 0 64 0 1 0 0 0 0 1 0 0 0 0 1";
    let turned = "0.7071067811865476 -0.7071067811865475 0 64 0.7071067811865475 \
                  0.7071067811865476 0 0 0 0 1 0 0 0 0 1";
    for (yaw, held, named) in [("87.3", "0 132 0", true), ("87", "0 132 0", false)] {
        hall.write(MAP, &map(&[worldspawn(&[])]));
        hall.write(LAMP, &aimed(yaw, "256"));
        place(&hall, &["lamp", "--at", "64,0,0"]);
        let text = hall.read(MAP);
        assert!(text.contains(placed), "{text}");
        let text = text.replace(&format!("0 {yaw} 0"), held);
        hall.write(MAP, &text.replace(placed, turned));
        assert_eq!(hall.alike(MAP), ["current"], "{yaw}");
        hall.write(LAMP, &aimed(yaw, "512"));
        assert_eq!(hall.alike(MAP), ["outdated"], "{yaw}");
        let told = update(&hall, &["lamp", "maps/"]);
        assert!(!told.contains("Standard"), "{told}");
        assert!(!told.contains("alignment"), "{told}");
        assert_eq!(told.contains("rounded to whole degrees"), named, "{told}");
        assert_eq!(told.contains("`angles` of "), named, "{told}");
        // As the note says, only another facing in the prefab makes an edit
        // of it.
        hall.write(LAMP, &aimed(yaw, "256"));
        assert_eq!(hall.alike(MAP), ["outdated"], "{yaw}");
        hall.write(LAMP, &aimed("40", "512"));
        let parted = if named { "edited" } else { "outdated" };
        assert_eq!(hall.alike(MAP), [parted], "{yaw}");
    }
}

/// Off the quarter turns only a map in the Standard format may lose a texture
/// alignment, so no command speaks of one over a Valve map, whether its
/// instance is outdated or edited.
#[test]
fn a_valve_map_is_told_nothing_of_a_standard_one() {
    let door = super::place_tests::DOOR;
    for (format, edit, state) in [
        ("valve", false, "outdated"),
        ("valve", true, "edited"),
        ("standard", false, "edited"),
    ] {
        let hall = hall(format);
        let turned = saved_at(&format!("F_door-rot45_{format}"), &hall.read(door));
        hall.write(MAP, &turned);
        if edit {
            done(&hall, "set", &[MAP, "group#3/label:bulb", "light=77"]);
        }
        done(&hall, "set", &[door, "label:bulb", "_falloff_range=99"]);
        assert_eq!(hall.alike(MAP), [state], "{format}");

        let commands: [(&str, &[&str]); 6] = [
            ("ls", &[MAP]),
            ("check", &[MAP]),
            ("update-prefabs", &["door", MAP, "--dry-run"]),
            ("extract", &[MAP, "group#3", "--overwrite", "--dry-run"]),
            ("update-prefabs", &["door", MAP, "--overwrite"]),
            ("check", &[MAP]),
        ];
        let told = commands.map(|(verb, words)| {
            let output = hall.run(verb, words);
            output.stdout + &output.stderr
        });
        assert!(told[1].contains(&format!("'group#3': {state}")), "{told:?}");
        assert!(told[4].contains("rebuilt"), "{told:?}");
        let speaks = told.iter().any(|told| told.contains("Standard map"));
        assert_eq!(speaks, format == "standard", "{told:#?}");
    }
}
