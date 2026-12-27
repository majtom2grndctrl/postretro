//! `protect` and `unprotect`, on a prefab file and on linked copies.
//!
//! See: context/lib/testing_guide.md

use super::values_tests::commands;
use crate::map::prefab::test_mod::Mod;
use crate::map::test_maps::{entity, map, worldspawn};
use crate::map::verbs::edit::refs_scope_tests::held;

const PREFAB: &str = "prefabs/lamp.prefab.map";
const MAP: &str = "maps/hall.map";

fn light(keys: &[(&str, &str)]) -> String {
    let own = [
        ("classname", "light_spot"),
        ("origin", "0 0 16"),
        ("light", "300"),
        ("_falloff_range", "256"),
        ("mangle", "0 -30 0"),
    ];
    entity(1, &[&own[..], keys].concat(), &[])
}

/// A prefab of one light with `keys`.
fn lamp(keys: &[(&str, &str)]) -> Mod {
    let hall = Mod::new();
    hall.write(PREFAB, &map(&[worldspawn(&[]), light(keys)]));
    hall
}

fn done(hall: &Mod, verb: &str, words: &[&str]) -> String {
    let output = hall.run(verb, words);
    assert_eq!(output.code, 0, "{verb} {words:?}: {}", output.stderr);
    output.stdout
}

fn refused(hall: &Mod, verb: &str, words: &[&str], says: &[&str]) {
    let output = hall.run(verb, words);
    assert_eq!(output.code, 1, "{verb} {words:?}: {}", output.stdout);
    for word in says {
        assert!(output.stderr.contains(word), "{word}: {}", output.stderr);
    }
}

/// Each value of `key` in the file, in file order.
fn values(hall: &Mod, file: &str, key: &str) -> Vec<String> {
    let text = hall.read(file);
    let start = format!("\"{key}\" \"");
    text.lines()
        .filter_map(|line| line.strip_prefix(&start)?.strip_suffix('"'))
        .map(str::to_string)
        .collect()
}

const PROTECTED: &str = "_tb_protected_properties";

#[test]
fn protect_writes_and_reads_escaped_keys() {
    let hall = lamp(&[("label", "bulb"), ("a;b", "1"), ("c\\d", "2")]);
    let before = hall.read(PREFAB);
    for key in ["light", "a;b", "c\\d"] {
        done(&hall, "protect", &[PREFAB, "label:bulb", key]);
    }
    assert_eq!(values(&hall, PREFAB, PROTECTED), [r"light;a\;b;c\\d"]);
    let (_, listed) = hall.json("ls", &[PREFAB]);
    assert_eq!(
        listed["files"][0]["prefab"]["parameters"],
        serde_json::json!(["bulb.a;b=1", "bulb.c\\d=2", "bulb.light=300"])
    );
    let again = done(&hall, "protect", &[PREFAB, "label:bulb", "a;b"]);
    assert!(again.contains("protects `a;b` already"), "{again}");
    for key in ["a;b", "light", "c\\d"] {
        done(&hall, "unprotect", &[PREFAB, "label:bulb", key]);
    }
    assert_eq!(hall.read(PREFAB), before);
}

#[test]
fn protect_marks_what_place_could_take() {
    let hall = lamp(&[("label", "bulb")]);
    for key in ["origin", "label", "classname", "_tb_group"] {
        refused(
            &hall,
            "protect",
            &[PREFAB, "label:bulb", key],
            &["cannot protect"],
        );
    }
    refused(
        &hall,
        "protect",
        &[PREFAB, "label:bulb", "lihgt"],
        &["did you mean `light`", "--undeclared"],
    );
    done(
        &hall,
        "protect",
        &[PREFAB, "label:bulb", "lihgt", "--undeclared"],
    );
    // Declared and absent: the prefab gives it no value.
    done(&hall, "protect", &[PREFAB, "label:bulb", "_color"]);
    refused(
        &hall,
        "unprotect",
        &[PREFAB, "label:bulb", "_colour"],
        &["does not protect `_colour`", "`_color`"],
    );
    refused(
        &hall,
        "protect",
        &[PREFAB, "class:worldspawn", "light"],
        &["only an entity's own keys"],
    );
    assert_eq!(hall.run("protect", &[PREFAB, "light"]).code, 2);
}

#[test]
fn protect_wants_a_label_of_the_entitys_own() {
    let hall = lamp(&[]);
    let spot = "class:light_spot";
    refused(
        &hall,
        "protect",
        &[PREFAB, spot, "light"],
        &["no `label`", "label=<name>`"],
    );
    done(&hall, "set", &[PREFAB, spot, "label=bulb"]);
    done(&hall, "protect", &[PREFAB, spot, "light"]);

    // Two of the prefab share one, in groups on one link: a `set` in one
    // would reach the other.
    let hall = lamp(&[("label", "bulb")]);
    done(&hall, "group", &[PREFAB, spot, "--name", "arm"]);
    done(
        &hall,
        "clone",
        &[PREFAB, "group:arm", "--linked", "--by", "0,64,0"],
    );
    let words = [PREFAB, "light_spot@0,0,16", "light"];
    refused(
        &hall,
        "protect",
        &words,
        &["share the `label` `bulb`", "`unlink", "first, then"],
    );
    let (_, listed) = hall.json("ls", &[PREFAB]);
    let second = &listed["files"][0]["groups"][1]["descriptor"];
    let second = second.as_str().expect("a descriptor");
    done(&hall, "unlink", &[PREFAB, second]);
    done(&hall, "set", &[PREFAB, "light_spot@0,64,16", "label=other"]);
    done(&hall, "protect", &words);
}

/// Three linked copies of a group of the light, the third turned.
fn copies() -> Mod {
    let hall = Mod::new();
    let text = map(&[worldspawn(&[]), light(&[("label", "bulb")])]);
    hall.write(MAP, &text);
    done(&hall, "group", &[MAP, "class:light_spot", "--name", "arm"]);
    let by = ["--linked", "--by", "0,64,0", "--count", "2"];
    done(&hall, "clone", &[&[MAP, "group:arm"][..], &by].concat());
    let (_, listed) = hall.json("ls", &[MAP]);
    let groups = listed["files"][0]["groups"].as_array().expect("groups");
    let third = groups[2]["descriptor"].as_str().expect("a descriptor");
    done(&hall, "rotate", &[MAP, third, "90"]);
    assert_eq!(
        values(&hall, MAP, "mangle"),
        ["0 -30 0", "0 -30 0", "90 -30 0"]
    );
    hall
}

const FIRST: &str = "light_spot@0,0,16";
const THIRD: &str = "light_spot@0,128,16";

#[test]
fn protect_marks_one_copy() {
    let hall = copies();
    done(&hall, "protect", &[MAP, FIRST, "light"]);
    assert_eq!(values(&hall, MAP, PROTECTED), ["light"]);
    done(&hall, "set", &[MAP, FIRST, "light=450"]);
    assert_eq!(values(&hall, MAP, "light"), ["450", "300", "300"]);
}

#[test]
fn unprotect_takes_the_shared_value() {
    let hall = copies();
    for key in ["light", "mangle"] {
        done(&hall, "protect", &[MAP, THIRD, key]);
    }
    done(
        &hall,
        "set",
        &[MAP, THIRD, "light=450", "mangle=10 0 0", "--undeclared"],
    );
    done(&hall, "unprotect", &[MAP, THIRD, "light"]);
    assert_eq!(values(&hall, MAP, "light"), ["300"; 3]);
    let told = done(&hall, "unprotect", &[MAP, THIRD, "mangle"]);
    assert_eq!(
        values(&hall, MAP, "mangle"),
        ["0 -30 0", "0 -30 0", "90 -30 0"]
    );
    assert!(told.contains("was 10 0 0; it now holds 90 -30 0"), "{told}");
    assert!(values(&hall, MAP, PROTECTED).is_empty());
}

#[test]
fn unprotect_keeps_a_value_no_copy_shares() {
    let hall = copies();
    done(
        &hall,
        "protect",
        &[MAP, "class:light_spot", "light", "--all"],
    );
    done(&hall, "set", &[MAP, THIRD, "light=450"]);
    done(&hall, "unprotect", &[MAP, THIRD, "light"]);
    assert_eq!(values(&hall, MAP, "light"), ["300", "300", "450"]);

    let hall = lamp(&[("label", "bulb")]);
    done(&hall, "protect", &[PREFAB, "label:bulb", "light"]);
    done(&hall, "unprotect", &[PREFAB, "label:bulb", "light"]);
    assert_eq!(values(&hall, PREFAB, "light"), ["300"]);
}

#[test]
fn a_recipe_protects_as_single_runs_do() {
    let (single, recipe) = (copies(), copies());
    let lines = [
        ["protect", THIRD, "light"],
        ["set", THIRD, "light=450"],
        ["protect", FIRST, "light"],
        ["unprotect", THIRD, "light"],
    ];
    for [verb, term, last] in lines {
        done(&single, verb, &[MAP, term, last]);
    }
    let text: Vec<String> = lines.iter().map(|line| line.join(" ")).collect();
    recipe.write("maps/hall.recipe", &text.join("\n"));
    done(&recipe, "apply", &[MAP, "maps/hall.recipe"]);
    // The second copy holds it unprotected still.
    assert_eq!(values(&recipe, MAP, "light"), ["300"; 3]);
    assert_eq!(recipe.read(MAP), single.read(MAP));
}

// Regression: the refusal offered --with-refs, which `unprotect` does not take.
#[test]
fn unprotect_of_a_name_others_go_by_names_a_set_that_works() {
    let hall = Mod::new();
    let point = |label: &str, x, name: &str| {
        held("kinematic_waypoint", label, "", x, false, &[("name", name)])
    };
    let leaf = held(
        "kinematic_mover",
        "leaf",
        "",
        0.0,
        true,
        &[("path", "shut")],
    );
    hall.write(
        MAP,
        &map(&[worldspawn(&[]), leaf, point("shut", 64.0, "shut")]),
    );
    done(
        &hall,
        "group",
        &[MAP, "label:leaf", "label:shut", "--name", "door"],
    );
    let by = ["--linked", "--by", "0,256,0"];
    done(&hall, "clone", &[&[MAP, "group:door"][..], &by].concat());
    let (leaf, shut) = ("group#2/label:leaf", "group#2/label:shut");
    done(&hall, "protect", &[MAP, leaf, "path"]);
    done(&hall, "protect", &[MAP, shut, "name"]);
    done(&hall, "set", &[MAP, shut, "name=ajar", "--with-refs"]);
    assert_eq!(values(&hall, MAP, "path"), ["shut", "ajar"]);

    let words = [MAP, shut, "name"];
    let says = ["path = ajar", "first `set ", "which rewrites them"];
    refused(&hall, "unprotect", &words, &says);
    let told = hall.run("unprotect", &words).stderr;
    assert!(!told.contains("pass --with-refs"), "{told}");
    let way = commands(&told).into_iter().find(|way| way[0] == "set");
    let mut way = way.expect("a way out");
    way.insert(1, MAP.to_string());
    let way: Vec<&str> = way[1..].iter().map(String::as_str).collect();
    done(&hall, "set", &way);
    done(&hall, "unprotect", &words);
    done(&hall, "unprotect", &[MAP, leaf, "path"]);
    assert_eq!(values(&hall, MAP, "path"), ["shut", "shut"]);
}
