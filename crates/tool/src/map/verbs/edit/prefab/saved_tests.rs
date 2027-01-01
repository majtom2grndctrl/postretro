//! What a prefab holds after `extract`: `--resolve` in the same run, the link
//! ids of the groups inside, and the prefab's own value for each parameter.
//!
//! See: context/lib/testing_guide.md

use super::extract_tests::{NEW, PILLAR, PLAIN, hall_with_lamp, named, pillar, then_change};
use super::place_tests::{LAMP, MAP, done, hall, lamp, links, refused, value};
use super::values_tests::commands;
use crate::map::index::descriptor::shell_word;
use crate::map::prefab::test_mod::Mod;
use crate::map::test_maps::entity;

const NOTE: &str = "map_note@0,0,64";

fn notes(mod_: &Mod, file: &str) -> usize {
    mod_.read(file).matches("\"map_note\"").count()
}

/// The text of the one note of the run that holds `word`.
#[track_caller]
fn told_of<'t>(told: &'t str, word: &str) -> &'t str {
    let line = told.lines().find(|line| line.contains(word));
    line.unwrap_or_else(|| panic!("nothing of {word}: {told}"))
}

#[test]
fn a_note_resolved_with_the_extract_is_in_no_prefab() {
    let hall = pillar("valve");
    let note = ["map_note", "--origin", "0,0,64", "text=make a prefab"];
    done(
        &hall,
        "add",
        &[&[MAP], &note[..], &["--into", "group#1"]].concat(),
    );
    done(
        &hall,
        "clone",
        &[MAP, "group#1", "--by", "512,0,0", "--linked"],
    );
    let words = [&PLAIN[..], &["--resolve", NOTE]].concat();
    let (_, planned) = hall.json("extract", &[&words[..], &["--dry-run"]].concat());
    let (code, ran) = hall.json("extract", &words);
    assert_eq!(code, 0, "{ran}");
    assert_eq!(planned["changed"], ran["changed"]);
    assert_eq!((notes(&hall, MAP), notes(&hall, NEW)), (0, 0));
    assert_eq!(hall.alike(MAP), ["current"; 2]);
    done(&hall, "place", &[MAP, "new", "--at", "0,1024,0"]);
    assert_eq!(notes(&hall, MAP), 0);
    assert_eq!(hall.alike(MAP), ["current"; 3]);
}

#[test]
fn a_note_resolved_with_the_save_leaves_the_prefab_too() {
    // Beside another edit, and as the only change to a current instance.
    for edited in [true, false] {
        let hall = hall_with_note();
        done(
            &hall,
            "clone",
            &[MAP, "group#1", "--by", "512,0,0", "--linked"],
        );
        if edited {
            done(&hall, "set", &[MAP, "light@0,0,16", "_falloff_range=99"]);
        }
        let words = [MAP, "group#1", "--overwrite", "--resolve", NOTE];
        let told = done(&hall, "extract", &words);
        assert!(!told.contains("nothing to save"), "{told}");
        assert_eq!((notes(&hall, MAP), notes(&hall, LAMP)), (0, 0));
        assert_eq!(hall.alike(MAP), ["current"; 2], "{told}");
        let range = if edited { "99" } else { "256" };
        assert_eq!(value(&hall, LAMP, "light", "_falloff_range"), [range]);
    }
}

/// [`hall`] with a note in the lamp's prefab, and an instance.
fn hall_with_note() -> Mod {
    let hall = hall("valve");
    let note = [
        ("classname", "map_note"),
        ("origin", "0 0 64"),
        ("text", "x"),
    ];
    hall.write(LAMP, &(lamp() + &entity(2, &note, &[])));
    done(&hall, "place", &[MAP, "lamp", "--at", "0,0,0"]);
    hall
}

#[test]
fn a_map_write_that_fails_goes_by_the_map_on_disk() {
    // There the note still stands: the instance is outdated, not edited.
    let hall = hall_with_note();
    then_change(&hall);
    let words = [MAP, "group#1", "--overwrite", "--resolve", NOTE];
    let output = hall.run("extract", &words);
    assert_eq!(output.code, 1, "{output:?}");
    assert_eq!((notes(&hall, MAP), notes(&hall, LAMP)), (1, 0));
    assert_eq!(hall.alike(MAP), ["outdated"]);
    let told = &output.stderr;
    assert!(!told.contains("--overwrite`"), "{told}");
    // The run it names finishes the map, the note gone with the rest.
    run_the_update(&hall, told);
    assert_eq!((notes(&hall, MAP), notes(&hall, LAMP)), (0, 0));
    assert_eq!(hall.alike(MAP), ["current"]);
}

/// Run the one `update-prefabs` that `told` names.
#[track_caller]
pub(super) fn run_the_update(hall: &Mod, told: &str) {
    let commands = commands(told).into_iter();
    let mut updates = commands.filter(|words| words[0] == "update-prefabs");
    let update = updates
        .next()
        .unwrap_or_else(|| panic!("no update: {told}"));
    let words: Vec<&str> = update[1..].iter().map(String::as_str).collect();
    done(hall, "update-prefabs", &words);
}

#[test]
fn a_note_elsewhere_is_resolved_with_the_extract() {
    let hall = hall_with_lamp();
    let note = ["map_note", "--origin", "0,0,64", "text=done?"];
    done(&hall, "add", &[&[MAP], &note[..]].concat());
    let prefab = hall.read(LAMP);
    let words = [MAP, "group#1", "--overwrite", "--resolve", NOTE];
    let told = done(&hall, "extract", &words);
    assert!(told.contains("nothing to save"), "{told}");
    assert_eq!((notes(&hall, MAP), hall.read(LAMP)), (0, prefab));
    // One that names nothing refuses beside the extract's own reasons.
    let hall = pillar("valve");
    let words = [&PLAIN[..], &["--resolve", NOTE]].concat();
    refused(&hall, "extract", &words, 1, &["--resolve: nothing matches"]);
    hall.write(NEW, &lamp());
    let says = [
        "--resolve: nothing matches",
        "there is a prefab `new` already",
    ];
    refused(&hall, "extract", &words, 1, &says);
}

/// The prefab of a pillar with its lamp in a group `leaf`, and an instance.
fn leaves() -> (Mod, String) {
    let hall = pillar("valve");
    done(&hall, "group", &[MAP, "label:bulb", "--name", "leaf"]);
    done(&hall, "extract", &PLAIN);
    let instance = named(&hall, MAP, "prefab:new")[0].clone();
    (hall, instance)
}

#[test]
fn a_save_ties_no_two_groups_the_map_does_not() {
    let (hall, instance) = leaves();
    let (_, before) = links(&hall, NEW);
    let leaf = named(&hall, MAP, "leaf")[0].clone();
    done(&hall, "clone", &[MAP, &leaf, "--by", "64,0,0", "--linked"]);
    let first = named(&hall, MAP, "leaf")[0].clone();
    done(&hall, "unlink", &[MAP, &first]);
    done(&hall, "set", &[MAP, "light@32,96,64", "_falloff_range=99"]);
    let (_, inside) = links(&hall, MAP);
    assert_ne!(inside[0], inside[1]);
    done(&hall, "extract", &[MAP, &instance, "--overwrite"]);
    let (_, inside) = links(&hall, NEW);
    assert_eq!(inside.len(), 2);
    assert_ne!(inside[0], inside[1]);
    // The leaf the prefab had keeps the link it had there.
    assert!(inside.contains(&before[0]), "{before:?} {inside:?}");
    assert_eq!(hall.alike(MAP), ["current"]);
}

#[test]
fn a_relabelled_entity_keeps_the_prefabs_value() {
    let hall = hall_with_lamp();
    let bulb = "light@0,0,16";
    done(&hall, "set", &[MAP, bulb, "light=450"]);
    done(&hall, "set", &[MAP, bulb, "label=lamp"]);
    let told = done(&hall, "extract", &[MAP, "group#1", "--overwrite"]);
    assert!(told.contains("`place` takes lamp.light=300"), "{told}");
    assert_eq!(value(&hall, LAMP, "light", "light"), ["300"]);
    assert_eq!(value(&hall, LAMP, "light", "label"), ["lamp"]);
    assert_eq!(value(&hall, MAP, "light", "light"), ["450"]);
    assert_eq!(hall.alike(MAP), ["current"]);
}

/// [`hall`] with a prefab of two lamps, `one` and `two`, and an instance.
fn pair() -> Mod {
    let hall = hall("valve");
    let own = lamp();
    let second = [
        ("classname", "light"),
        ("origin", "0 128 16"),
        ("label", "two"),
        ("light", "500"),
        ("_falloff_range", "256"),
        ("_tb_protected_properties", "light"),
    ];
    let two = own.replace("\"bulb\"", "\"one\"") + &entity(2, &second, &[]);
    hall.write(LAMP, &two);
    done(&hall, "place", &[MAP, "lamp", "--at", "0,0,0"]);
    hall
}

#[test]
fn each_of_two_relabelled_entities_keeps_its_own_value() {
    let hall = pair();
    // In the other order than the file's, and one moved.
    let (one, two) = ("light@0,0,16", "light@0,128,16");
    done(&hall, "set", &[MAP, two, "label=b", "light=9"]);
    done(&hall, "set", &[MAP, one, "label=a"]);
    done(&hall, "extract", &[MAP, "group#1", "--overwrite"]);
    assert_eq!(value(&hall, LAMP, "light", "label"), ["a", "b"]);
    assert_eq!(value(&hall, LAMP, "light", "light"), ["300", "500"]);
    assert_eq!(hall.alike(MAP), ["current"]);
}

#[test]
fn a_relabelled_entity_nothing_tells_apart_keeps_no_value() {
    let hall = pair();
    // Each moved off its place: either may be either.
    for (at, label) in [("light@0,0,16", "a"), ("light@0,128,16", "b")] {
        done(&hall, "set", &[MAP, at, &format!("label={label}")]);
        done(&hall, "move", &[MAP, at, "64,0,0"]);
    }
    let told = done(&hall, "extract", &[MAP, "group#1", "--overwrite"]);
    assert_eq!(value(&hall, LAMP, "light", "light"), ["absent"; 2]);
    assert_eq!(value(&hall, MAP, "light", "light"), ["300", "500"]);
    assert_eq!(hall.alike(MAP), ["current"]);
    // The steps it names give each a value again.
    for label in ["a", "b"] {
        let line = told_of(&told, &format!("label:{label} has another label"));
        let commands = commands(line);
        let set = commands.iter().find(|words| words[0] == "set");
        let words = set.expect("a `set`")[1..].iter();
        let words: Vec<String> = words.map(|word| word.replace("<value>", "200")).collect();
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        done(&hall, "set", &words);
    }
    assert_eq!(value(&hall, LAMP, "light", "light"), ["200"; 2]);
}

#[test]
fn a_link_with_a_scaled_copy_is_not_saved() {
    let hall = hall("valve");
    done(&hall, "place", &[MAP, "lamp", "--at", "0,0,0"]);
    done(
        &hall,
        "clone",
        &[MAP, "group#1", "--by", "512,0,0", "--linked"],
    );
    done(&hall, "set", &[MAP, "light@0,0,16", "_falloff_range=99"]);
    // As TrenchBroom scales the second along x about its own place.
    let text = hall.read(MAP);
    let scaled = text.replace("\"1 0 0 512", "\"2 0 0 512");
    assert_ne!(text, scaled);
    hall.write(MAP, &scaled);
    let copies = named(&hall, MAP, "prefab:lamp");
    let prefab = hall.read(LAMP);
    let file = hall.path(MAP).display().to_string();
    let unlink = format!("`unlink {} '{}'`", shell_word(&file), copies[1]);
    for copy in &copies {
        let says = ["scaled or sheared", &unlink];
        refused(&hall, "extract", &[MAP, copy, "--overwrite"], 1, &says);
    }
    assert_eq!(hall.read(LAMP), prefab);
    // The way out it names frees the other.
    done(&hall, "unlink", &[MAP, &copies[1]]);
    done(&hall, "extract", &[MAP, &copies[0], "--overwrite"]);
    assert_eq!(value(&hall, LAMP, "light", "_falloff_range"), ["99"]);
}

#[test]
fn an_outdated_instance_has_nothing_to_save() {
    let hall = hall_with_lamp();
    hall.write(LAMP, &lamp().replace("\"256\"", "\"512\""));
    assert_eq!(hall.alike(MAP), ["outdated"]);
    let prefab = hall.read(LAMP);
    let says = ["outdated", "`update-prefabs lamp "];
    refused(&hall, "extract", &[MAP, "group#1", "--overwrite"], 1, &says);
    assert_eq!(hall.read(LAMP), prefab);
}

#[test]
fn no_line_of_a_recipe_extracts() {
    let hall = pillar("valve");
    let lines = format!("move {PILLAR} 0,0,8\nextract group#1 --name new --pivot 0,0,0\n");
    hall.write("maps/hall.recipe", &lines);
    let says = ["line 2", "`extract` is no line of a recipe", "run it alone"];
    refused(&hall, "apply", &[MAP, "maps/hall.recipe"], 1, &says);
    assert!(!hall.path(NEW).exists());
}
