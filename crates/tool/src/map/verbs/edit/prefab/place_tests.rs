//! `place`: what the instance holds and how it reads back, its link, its
//! values. `walk_tests` has its refusals.
//!
//! See: context/lib/testing_guide.md

use std::collections::BTreeSet;

use super::values_tests::commands;
use crate::map::document::Document;
use crate::map::prefab::test_mod::Mod;
use crate::map::prefab::tests::saved;
use crate::map::test_maps::{entity, map, plain, worldspawn};
use crate::map::view::View;

pub(in crate::map::verbs::edit) const DOOR: &str = "prefabs/door.prefab.map";
pub(in crate::map::verbs::edit) const LAMP: &str = "prefabs/lamp.prefab.map";
pub(in crate::map::verbs::edit) const MAP: &str = "maps/hall.map";

pub(in crate::map::verbs::edit) fn done(hall: &Mod, verb: &str, words: &[&str]) -> String {
    let output = hall.run(verb, words);
    assert_eq!(output.code, 0, "{verb} {words:?}: {}", output.stderr);
    output.stdout + &output.stderr
}

/// The run refuses with `code`, says each of `says` and writes nothing.
pub(super) fn refused(hall: &Mod, verb: &str, words: &[&str], code: i32, says: &[&str]) {
    let before = hall.read(words[0]);
    let output = hall.run(verb, words);
    assert_eq!(output.code, code, "{verb} {words:?}: {output:?}");
    for word in says {
        assert!(output.stderr.contains(word), "{word}: {}", output.stderr);
    }
    assert_eq!(hall.read(words[0]), before, "{verb} {words:?} wrote");
}

/// A light at the pivot, with its brightness a parameter.
pub(super) fn lamp() -> String {
    map(&[
        worldspawn(&[]),
        entity(
            1,
            &[
                ("classname", "light"),
                ("origin", "0 0 16"),
                ("label", "bulb"),
                ("light", "300"),
                ("_falloff_range", "256"),
                ("_tb_protected_properties", "light"),
            ],
            &[],
        ),
    ])
}

/// A mod with both prefabs and an empty map, in `format`.
pub(in crate::map::verbs::edit) fn hall(format: &str) -> Mod {
    let hall = Mod::new();
    hall.write(DOOR, &saved(&format!("F_door.prefab_{format}")));
    let named = |text: String| match format {
        "standard" => text.replace("Format: Valve", "Format: Standard"),
        _ => text,
    };
    hall.write(LAMP, &named(lamp()));
    hall.write(MAP, &named(map(&[worldspawn(&[])])));
    hall
}

/// Every link id in the map, in file order, those of `prefab:` groups apart
/// from the rest.
pub(super) fn links(hall: &Mod, file: &str) -> (Vec<String>, Vec<String>) {
    let document = Document::parse(hall.read(file)).expect("a map");
    let view = View::of(&document);
    let link = |group: &crate::map::view::Group| group.link_id.clone().expect("a link id");
    let (instances, others): (Vec<_>, Vec<_>) = view
        .groups
        .iter()
        .partition(|group| group.name.starts_with("prefab:"));
    (
        instances.into_iter().map(link).collect(),
        others.into_iter().map(link).collect(),
    )
}

fn different(ids: &[String]) -> bool {
    ids.iter().collect::<BTreeSet<_>>().len() == ids.len()
}

pub(in crate::map::verbs::edit) fn value(
    hall: &Mod,
    file: &str,
    classname: &str,
    key: &str,
) -> Vec<String> {
    let document = Document::parse(hall.read(file)).expect("a map");
    let entities = document.entities.iter();
    entities
        .filter(|entity| entity.classname() == classname)
        .map(|entity| entity.property(key).unwrap_or("absent").to_string())
        .collect()
}

#[test]
fn a_placed_instance_reads_as_current() {
    for format in ["standard", "valve"] {
        let hall = hall(format);
        for (at, turn) in [
            ("0,0,0", "0"),
            ("512,64,-32", "90"),
            ("-1024,5312,0", "180"),
            ("0,20480,128", "270"),
        ] {
            done(&hall, "place", &[MAP, "door", "--at", at, "--rotate", turn]);
        }
        assert_eq!(hall.alike(MAP), ["current"; 4], "{format}");
        // What the author does next is read as on any other.
        done(&hall, "mirror", &[MAP, "group#4", "x"]);
        assert_eq!(hall.alike(MAP), ["current"; 4], "{format}");
    }
}

#[test]
fn place_stands_alone_on_its_link() {
    let hall = hall("valve");
    done(&hall, "place", &[MAP, "lamp", "--at", "0,0,0"]);
    hall.write(LAMP, &lamp().replace("\"256\"", "\"512\""));
    // The others' state is no matter, and the report names what mends them.
    let told = done(&hall, "place", &[MAP, "lamp", "--at", "0,64,0"]);
    assert!(told.contains("`update-prefabs lamp "), "{told}");
    assert_eq!(hall.alike(MAP), ["outdated", "current"]);
    let (instances, _) = links(&hall, MAP);
    assert!(different(&instances), "{instances:?}");

    // A room that holds one can be linked while another stands outside it.
    for prefab in ["lamp", "door"] {
        let hall = self::hall("valve");
        done(&hall, "place", &[MAP, prefab, "--at", "0,0,0"]);
        done(&hall, "place", &[MAP, prefab, "--at", "0,1024,0"]);
        done(&hall, "group", &[MAP, "group#1", "--name", "room"]);
        let (_, listed) = hall.json("ls", &[MAP]);
        let groups = listed["files"][0]["groups"].as_array().expect("groups");
        let room = groups.iter().find(|group| group["name"] == "room");
        let room = room.expect("the room")["descriptor"].as_str().expect("one");
        done(&hall, "clone", &[MAP, room, "--linked", "--by", "2048,0,0"]);
        assert_eq!(hall.alike(MAP), ["current"; 3], "{prefab}");
    }
}

#[test]
fn place_puts_another_turn_or_prefab_where_one_stands() {
    let hall = hall("valve");
    let place = |more: &[&'static str]| [&[MAP, "lamp", "--at", "8,16,24"][..], more].concat();
    done(&hall, "place", &place(&[]));
    done(&hall, "place", &place(&["--rotate", "90"]));
    done(&hall, "place", &[MAP, "door", "--at", "8,16,24"]);
    assert_eq!(hall.alike(MAP), ["current"; 3]);
}

#[test]
fn link_ids_differ_across_branches() {
    let base = || hall("valve");
    let branch = |prefab: &'static str, at: &'static str| {
        let hall = base();
        let words = [MAP, prefab, "--at", at];
        // A dry run states what the run writes.
        let (_, planned) = hall.json("place", &[&words[..], &["--dry-run"]].concat());
        let (_, ran) = hall.json("place", &words);
        assert_eq!(planned["added"], ran["added"]);
        let (mut all, others) = links(&hall, MAP);
        all.extend(others);
        all
    };
    let ids = [
        branch("lamp", "0,0,0"),
        branch("lamp", "0,64,0"),
        branch("door", "0,64,0"),
        branch("door", "0,128,0"),
    ]
    .concat();
    assert_eq!(ids.len(), 8);
    assert!(different(&ids), "{ids:?}");
}

#[test]
fn place_sets_only_protected_keys() {
    let hall = hall("valve");
    let at = ["--at", "0,0,0"];
    let words = |given: &'static str| [&[MAP, "lamp", given][..], &at].concat();
    for (given, says) in [
        ("bulb._falloff_range=64", "`protect "),
        ("blub.light=64", "did you mean `bulb.light`"),
        ("glow.colour=64", "it takes bulb.light=300"),
        ("bulb.light=bright", "`bulb.light` cannot be"),
    ] {
        refused(&hall, "place", &words(given), 1, &[says]);
    }
    for bad in ["light=64", "bulb.light", "bulb.light=a\"b"] {
        refused(&hall, "place", &words(bad), 2, &[]);
    }
    done(&hall, "place", &words("bulb.light=450"));
    assert_eq!(value(&hall, MAP, "light", "light"), ["450"]);
    assert_eq!(value(&hall, LAMP, "light", "light"), ["300"]);
    assert_eq!(hall.alike(MAP), ["current"]);
}

#[test]
fn a_word_no_parameter_has_names_what_would_be_one() {
    let hall = hall("valve");
    done(&hall, "set", &[LAMP, "label:bulb", "hum=7", "--undeclared"]);
    let told = |given: &str| {
        let output = hall.run("place", &[MAP, "lamp", given, "--at", "0,0,0"]);
        assert_eq!(output.code, 1, "{given}: {output:?}");
        output.stderr
    };
    // `protect` refuses these.
    for given in [
        "bulb.origin=0 0 0",
        "bulb.label=glow",
        "bulb._tb_group=2",
        "bulb.locked=1",
    ] {
        let told = told(given);
        assert!(!told.contains("`protect "), "{given}: {told}");
        assert!(told.contains("bulb.light=300"), "{given}: {told}");
    }
    for (given, close) in [
        (
            "bulb._falloff_rnge=64",
            "did you mean `bulb._falloff_range`?",
        ),
        ("bulb.lihgt=64", "did you mean `bulb.light`"),
    ] {
        let told = told(given);
        assert!(told.contains(close), "{given}: {told}");
        assert!(!told.contains("`protect "), "{given}: {told}");
    }
    // Where a `protect` is named, it runs, and the word is then taken.
    for given in ["bulb._falloff_range=64", "bulb.hum=8", "bulb.wattage=9"] {
        let told = told(given);
        let commands = commands(&told);
        let protect = commands.iter().find(|words| words[0] == "protect");
        let protect = protect.unwrap_or_else(|| panic!("{given}: {told}"));
        let words: Vec<&str> = protect[1..].iter().map(String::as_str).collect();
        done(&hall, "protect", &words);
        done(&hall, "place", &[MAP, "lamp", given, "--at", "0,0,0"]);
        done(&hall, "remove", &[MAP, "group:prefab*", "--all"]);
    }
}

#[test]
fn place_takes_no_selection() {
    let hall = hall("valve");
    let words = [MAP, "lamp", "--at", "0,0,0", "--all"];
    refused(
        &hall,
        "place",
        &words,
        2,
        &["unknown place option \"--all\""],
    );
    let help = hall.run("place", &["--help"]).stdout;
    for left in ["SELECTION", "--all", "--with-refs"] {
        assert!(!help.contains(left), "{left}: {help}");
    }
    let help = help.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(help.contains("ai_attack_pool"), "{help}");
}

#[test]
fn extract_takes_one_group_and_no_all() {
    let hall = hall("valve");
    done(&hall, "place", &[MAP, "lamp", "--at", "0,0,0"]);
    done(&hall, "place", &[MAP, "lamp", "--at", "256,0,0"]);
    let before = hall.read(MAP);
    let words = [MAP, "group#1", "--overwrite", "--all"];
    refused(
        &hall,
        "extract",
        &words,
        2,
        &["unknown extract option \"--all\""],
    );
    // What names several is told to name one, never of a flag it lacks.
    for several in [&["group:prefab*"][..], &["group#1", "group#2"]] {
        let words = [&[MAP][..], several, &["--overwrite"]].concat();
        let output = hall.run("extract", &words);
        assert_eq!(output.code, 1, "{output:?}");
        assert!(
            output.stderr.contains("matches 2 objects; name one"),
            "{output:?}"
        );
        assert!(!output.stderr.contains("--all"), "{output:?}");
    }
    assert_eq!(hall.read(MAP), before);
    let help = hall.run("extract", &["--help"]).stdout;
    assert!(help.contains("SELECTION"), "{help}");
    assert!(!help.contains("--all"), "{help}");
}

#[test]
fn protect_wants_a_label_of_its_own_in_the_instance() {
    let hall = hall("valve");
    for at in ["0,0,0", "0,512,0"] {
        done(&hall, "place", &[MAP, "lamp", "--at", at]);
    }
    done(
        &hall,
        "group",
        &[MAP, "group:prefab*", "--all", "--name", "room"],
    );
    done(&hall, "protect", &[MAP, "light@0,0,16", "_falloff_range"]);
    // One loose in the room has none of theirs.
    let light = ["label=bulb", "light=300", "_falloff_range=256"];
    let add = [
        &[MAP, "light", "--origin", "0,256,0", "--into", "group:room"][..],
        &light,
    ]
    .concat();
    done(&hall, "add", &add);
    done(&hall, "protect", &[MAP, "light@0,256,0", "light"]);
}

#[test]
fn a_protected_mangle_turns_with_its_instance() {
    let hall = hall("valve");
    done(&hall, "protect", &[DOOR, "label:spot", "mangle"]);
    let place = |at: &'static str, more: &[&'static str]| {
        let words = [MAP, "door", "--at", at, "--rotate", "90"];
        done(&hall, "place", &[&words[..], more].concat());
    };
    place("0,0,0", &[]);
    place("0,1024,0", &["spot.mangle=0 -45 0"]);
    let turned = value(&hall, MAP, "light_spot", "mangle");
    let turned: Vec<String> = turned.iter().map(|text| text.replace("-0", "0")).collect();
    assert_eq!(turned, ["120 -45 0", "90 -45 0"]);
    assert_eq!(hall.alike(MAP), ["current"; 2]);
}

#[test]
fn groups_inside_follow_only_their_counterparts() {
    let hall = hall("valve");
    // The knob on the leaf's own link.
    let door = hall.read(DOOR).replace(
        "fd705625-009f-44dd-bd1e-decd0e13201c",
        "92d27570-f174-4615-9c00-38bf6f07e1fd",
    );
    let outer = "\"_tb_id\" \"1\"\n\"_tb_linked_group_id\" \"92d27570-f174-4615-9c00-38bf6f07e1fd\"\n\"_tb_group\" \"2\"";
    assert!(door.contains(outer));
    hall.write(
        DOOR,
        &door.replace(outer, &outer.replace("\n\"_tb_group\" \"2\"", "")),
    );
    for at in ["0,1024,0", "0,2048,0"] {
        let told = done(&hall, "place", &[MAP, "door", "--at", at]);
        let cut = "`link:92d27570-f174-4615-9c00-38bf6f07e1fd` was cut";
        assert!(told.contains(cut), "{told}");
        assert!(told.contains("\"leaf\" and \"knob\""), "{told}");
    }
    let (_, inner) = links(&hall, MAP);
    assert_eq!(inner.len(), 4);
    assert!(different(&inner), "{inner:?}");
    assert_eq!(hall.alike(MAP), ["current"; 2]);
    let document = Document::parse(hall.read(MAP)).expect("a map");
    let placed = document.entities.iter().filter(|entity| {
        entity.property("_tb_linked_group_id").is_some()
            && entity.property("_tb_transformation").is_some()
    });
    assert_eq!(placed.count(), 6);
    // An edit in one leaf stays there.
    let leaf = "light@32,1040,80";
    done(&hall, "set", &[MAP, leaf, "_falloff_range=99"]);
    assert_eq!(value(&hall, MAP, "light", "_falloff_range"), ["99", "512"]);
    assert_eq!(hall.alike(MAP), ["edited", "current"]);
}

/// A door outside that names a waypoint in an instance finds two once a second
/// stands beside it. The instances' own keep to their own, so nothing is said.
#[test]
fn a_second_place_warns_where_an_outside_door_finds_two() {
    let hall = hall("valve");
    let point = |at: usize, name: &str, next: &str| {
        let origin = format!("0 0 {}", at * 64);
        let keys = [
            ("classname", "kinematic_waypoint"),
            ("origin", &origin),
            ("label", name),
            ("name", name),
            ("next", next),
        ];
        entity(at, &keys, &[])
    };
    let track = map(&[
        worldspawn(&[]),
        point(1, "shut", "open"),
        point(2, "open", ""),
    ]);
    hall.write("prefabs/track.prefab.map", &track);
    let place = |x: &str| done(&hall, "place", &[MAP, "track", "--at", x]);
    assert!(!place("0,0,0").contains("now finds"));
    assert!(!place("512,0,0").contains("now finds"));
    done(&hall, "remove", &[MAP, "group#2"]);

    let leaf = [MAP, "0,64,0..64,80,96", "--texture", "wall"];
    done(&hall, "brush", &[&["box"][..], &leaf].concat());
    let keys = ["path=shut", "label=leaf"];
    let mover = [MAP, "kinematic_mover", "brush[0,64,0..64,80,96]"];
    done(&hall, "add", &[&mover[..], &keys].concat());
    let told = place("512,0,0");
    let warned = "warning: label:leaf: path = shut now finds 2 equally close";
    assert!(told.contains(warned), "{told}");
}

#[test]
fn place_into_a_locked_region_refuses() {
    let hall = hall("valve");
    let region = entity(
        1,
        &[
            ("classname", "map_region"),
            ("name", "vault"),
            ("locked", "1"),
        ],
        &[plain([0.0; 3], [256.0; 3])],
    );
    hall.write(MAP, &map(&[worldspawn(&[]), region]));
    let words = [MAP, "door", "--at", "64,64,0"];
    refused(
        &hall,
        "place",
        &words,
        1,
        &["the new instance of `door` would land into locked region `vault`"],
    );
    let told = done(&hall, "place", &[&words[..], &["--force-lock"]].concat());
    assert_eq!(
        told.matches("into locked region `vault`").count(),
        1,
        "{told}"
    );
    done(&hall, "place", &[MAP, "door", "--at", "1024,64,0"]);
}

#[test]
fn place_tests_the_grid_and_the_farthest_coordinate() {
    let hall = hall("valve");
    let words = [MAP, "door", "--at", "0.5,0,0"];
    refused(&hall, "place", &words, 1, &["off grid 1", "--grid none"]);
    done(&hall, "place", &[&words[..], &["--grid", "0.5"]].concat());
    refused(
        &hall,
        "place",
        &[MAP, "door", "--at", "100000000,0,0"],
        1,
        &["the new instance of `door` would land past"],
    );
    refused(
        &hall,
        "place",
        &[MAP, "door", "--at", "0,0,0", "--rotate", "45"],
        2,
        &["90, 180 or 270"],
    );
    refused(&hall, "place", &[MAP, "door"], 2, &["--at"]);
    refused(
        &hall,
        "place",
        &[MAP, DOOR, "--at", "0,0,0"],
        2,
        &["no prefab's name"],
    );
}

#[test]
fn an_instance_ends_its_lines_as_its_map_does() {
    let hall = hall("valve");
    hall.write(MAP, &hall.read(MAP).replace('\n', "\r\n"));
    done(&hall, "place", &[MAP, "door", "--at", "0,0,0"]);
    let text = hall.read(MAP);
    assert_eq!(text.matches('\n').count(), text.matches("\r\n").count());
    assert_eq!(hall.alike(MAP), ["current"]);
}

#[test]
fn a_recipe_places_and_protects_as_single_runs_do() {
    let (single, recipe) = (hall("valve"), hall("valve"));
    let lines = [
        &["place", "lamp", "--at", "0,0,0"][..],
        &["move", "group#1", "0,64,0"],
        &["place", "lamp", "--at", "0,0,0", "bulb.light=450"],
        &["protect", "light@0,64,16", "_falloff_range"],
        &["set", "light@0,64,16", "_falloff_range=512"],
        &["unprotect", "light@0,64,16", "_falloff_range"],
        &["place", "door", "--at", "512,0,0", "--rotate", "180"],
    ];
    for line in lines {
        done(&single, line[0], &[&[MAP], &line[1..]].concat());
    }
    let text =
        |lines: &[&[&str]]| -> String { lines.iter().map(|line| line.join(" ") + "\n").collect() };
    recipe.write("maps/hall.recipe", &text(&lines));
    done(&recipe, "apply", &[MAP, "maps/hall.recipe"]);
    assert_eq!(recipe.read(MAP), single.read(MAP));

    // A name binds the instance.
    let bound = "lamp = place lamp --at 0,0,0\nmove @lamp 0,64,0\nset @lamp/label:bulb light=9\n";
    let hall = self::hall("valve");
    hall.write("maps/hall.recipe", bound);
    done(&hall, "apply", &[MAP, "maps/hall.recipe"]);
    assert_eq!(value(&hall, MAP, "light", "origin"), ["0 64 16"]);

    // Without the move the second has no place.
    let hall = self::hall("valve");
    hall.write("maps/hall.recipe", &text(&[lines[0], lines[2]]));
    refused(
        &hall,
        "apply",
        &[MAP, "maps/hall.recipe"],
        1,
        &["that pivot and turn already"],
    );
}
