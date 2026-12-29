//! An instance whose own tag, a parameter, is what its switch goes by: the
//! prefab parts the two. `set` leaves no such pair, and `extract` saves none.
//!
//! See: context/lib/testing_guide.md

use super::super::values_tests::{doors, protects, run_all, second, twice, ways};
use super::*;
use crate::map::verbs::edit::refs_scope_tests::held;

const SAVE: [&str; 4] = ["extract", MAP, "group#2", "--overwrite"];
const PREFAB: &str = "prefabs/door.prefab.map";

/// Two doors, the second with a tag of its own that its switch names, though
/// only the door's is a parameter. `set` leaves no instance so.
fn renamed() -> Mod {
    let hall = twice(&doors(&[protects("_tags")], &[]));
    let (leaf, button) = (second("leaf"), second("button"));
    for words in [
        ["protect", MAP, &button, "target_tag"],
        ["set", MAP, &leaf, "_tags=east"],
        ["set", MAP, &button, "target_tag=east"],
        ["unprotect", MAP, &button, "target_tag"],
    ] {
        run(&hall, &owned(&words));
    }
    hall
}

/// The prefab after the save holds `own` on both sides, the instance its
/// `east`, and the first door is brought up to date.
fn whole(own: &'static str) -> impl Fn(&Mod) {
    move |hall| {
        let held = |file: &str, tag: &str| {
            let text = hall.read(file);
            let count = |key: &str| text.matches(&format!("\"{key}\" \"{tag}\"")).count();
            (count("_tags"), count("target_tag"))
        };
        assert_eq!(held(PREFAB, own), (1, 1));
        run(hall, &owned(&["update-prefabs", "door", MAP]));
        assert_eq!(hall.alike(MAP), ["current"; 2]);
        let east = if own == "east" { 2 } else { 1 };
        assert_eq!(held(MAP, "east"), (east, east));
    }
}

pub(super) fn severs() -> Vec<Walk> {
    let every = || way(&["unprotect", "extract"]).done().asked(whole("east"));
    let own = || way(&["protect", "extract"]).done().asked(whole("door"));
    let named = || twice(&doors(&[], &[protects("target_tag")]));
    let named = move || {
        let hall = named();
        let leaf = second("leaf");
        run(
            &hall,
            &owned(&["set", MAP, &leaf, "_tags=east", "--with-refs"]),
        );
        hall
    };
    // A second switch, whose key is free, goes by the same tag.
    let shared = || {
        let mut parts = doors(&[], &[protects("target_tag")]);
        let bell = [("target_tag", "door"), ("target_scope", "group")];
        parts.push(held("switch", "bell", "", 96.0, true, &bell));
        let hall = twice(&parts);
        let leaf = second("leaf");
        run(
            &hall,
            &owned(&["set", MAP, &leaf, "_tags=east", "--with-refs"]),
        );
        hall
    };
    let shared_own = || way(&["protect", "protect", "extract"]).done();
    let tag = walk(
        "a tag of the instance's own",
        renamed,
        refuses(&SAVE),
        vec![every(), own()],
    );
    let key = walk(
        "a key of its own that names a tag",
        named,
        refuses(&SAVE),
        vec![every(), own()],
    );
    let several = walk(
        "a tag that a free key names too",
        shared,
        refuses(&SAVE),
        vec![way(&["unprotect", "extract"]).done(), shared_own()],
    );
    vec![
        several.says("target_tag = door on"),
        tag.says("_tags = door on")
            .says("target_tag = east, which reaches"),
        key.says("target_tag = door on")
            .says("target_tag = east, which reaches"),
    ]
}

#[test]
fn a_prefab_that_keeps_each_side_is_saved() {
    let hall = renamed();
    // An edit beside it is no reason to hold the save back, nor is a tag
    // that reached nothing in the instance.
    run(
        &hall,
        &owned(&["set", MAP, &second("leaf"), "_tags=door", "--with-refs"]),
    );
    run(&hall, &owned(&["set", MAP, &second("lamp"), "_tags=lit"]));
    let before = hall.read(PREFAB);
    run(&hall, &owned(&SAVE));
    assert_ne!(hall.read(PREFAB), before);
}

// Regression: a tag its switch did not reach in the prefab went unjudged, so
// --with-refs gave the switch a tag that no other instance has.
#[test]
fn a_tag_and_the_key_that_names_it_change_together_or_not_at_all() {
    let (leaf, button) = (second("leaf"), second("button"));
    let told = |hall: &Mod, words: &[&str]| {
        let before = files(hall);
        let output = hall.run(words[0], &words[1..]);
        assert_eq!((output.code, files(hall)), (1, before), "{output:?}");
        output.stderr
    };
    let mod_ = || twice(&doors(&[protects("_tags")], &[]));
    let hall = mod_();
    let refused = told(&hall, &["set", MAP, &leaf, "_tags=east", "--with-refs"]);
    for says in ["cannot hold _tags = east", "target_tag = east would reach"] {
        assert!(refused.contains(says), "{refused}");
    }
    run_all(&hall, &ways(&refused)[1]);
    run(&hall, &owned(&SAVE));
    whole("door")(&hall);

    // By a line each, and with the old tag kept beside the new one.
    for tags in ["_tags=east", "\"_tags=door east\""] {
        let hall = mod_();
        hall.write(
            "maps/both.recipe",
            &format!("set {leaf} {tags}\nset {button} target_tag=east\n"),
        );
        let refused = told(&hall, &["apply", MAP, "maps/both.recipe"]);
        assert!(
            refused.contains("target_tag = east would reach"),
            "{refused}"
        );
    }

    // A tag for the rest of the map draws a switch nobody edited.
    let mut parts = doors(&[protects("_tags")], &[]);
    parts.push(held(
        "switch",
        "far",
        "",
        96.0,
        true,
        &[("target_tag", "gate")],
    ));
    let hall = twice(&parts);
    run(&hall, &owned(&["set", MAP, &leaf, "_tags=door gate"]));
    run(&hall, &owned(&["set", MAP, &second("lamp"), "_tags=lit"]));
    run(&hall, &owned(&SAVE));
}
