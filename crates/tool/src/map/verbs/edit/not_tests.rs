//! `not:` in the verbs: an edit spares what it leaves out, and says so where
//! it leaves out nothing.
//!
//! See: context/lib/testing_guide.md

use super::tests::{Bench, assert_refused_unchanged, changed_lines, json, light};
use crate::map::output::Output;
use crate::map::prefab::test_mod::Mod;
use crate::map::test_maps::{entity, map, plain, worldspawn};

const SPARE_PREFABS: &str = "not:members:prefab:*";

fn group(number: usize, id: &str, name: &str, keys: &[(&str, &str)], x: f64) -> String {
    let mut all = vec![
        ("classname", "func_group"),
        ("_tb_type", "_tb_group"),
        ("_tb_name", name),
        ("_tb_id", id),
    ];
    all.extend_from_slice(keys);
    entity(
        number,
        &all,
        &[plain([x, 0.0, 0.0], [x + 16.0, 16.0, 16.0])],
    )
}

fn region(number: usize, name: &str, x: f64) -> String {
    let keys = [("classname", "map_region"), ("name", name)];
    let solid = plain([x, -512.0, -512.0], [x + 1024.0, 512.0, 512.0]);
    entity(number, &keys, &[solid])
}

/// Loose lights at 0 and 2000, the first in region `hall`; two linked
/// instances of a prefab, one of them inside group `room`, which holds a
/// light of its own; `empty` holds nothing.
fn keep() -> String {
    let linked = ("_tb_linked_group_id", "lamps");
    let at = |x: &'static str| ("_tb_transformation", x);
    let first = at("1 0 0 3000 0 1 0 0 0 0 1 0 0 0 0 1");
    let second = at("1 0 0 4000 0 1 0 0 0 0 1 0 0 0 0 1");
    let bulb = |number, origin, id| light(number, origin, &[("light", "100"), ("_tb_group", id)]);
    let empty = [
        ("classname", "func_group"),
        ("_tb_type", "_tb_group"),
        ("_tb_name", "empty"),
        ("_tb_id", "20"),
    ];
    map(&[
        worldspawn(&[plain([8.0, 0.0, 64.0], [16.0, 16.0, 80.0])]),
        light(1, "0 0 128", &[("light", "100")]),
        light(2, "2000 0 128", &[("light", "200")]),
        region(3, "hall", -512.0),
        group(4, "10", "prefab:lamp@1", &[linked, first], 3000.0),
        bulb(5, "3008 8 32", "10"),
        group(6, "11", "room", &[], 4100.0),
        bulb(7, "4108 8 32", "11"),
        group(
            8,
            "12",
            "prefab:lamp@1",
            &[linked, second, ("_tb_group", "11")],
            4000.0,
        ),
        bulb(9, "4008 8 32", "12"),
        entity(10, &empty, &[]),
    ])
}

/// [`keep`] with no instance in it.
fn no_instance() -> String {
    map(&[
        worldspawn(&[plain([0.0; 3], [64.0; 3])]),
        light(1, "0 0 128", &[("light", "100")]),
    ])
}

fn ok(output: &Output) {
    assert_eq!(output.code, 0, "{output:?}");
}

fn strength(light: &str) -> String {
    format!("\"light\" \"{light}\"")
}

fn notes(output: &Output) -> Vec<String> {
    let report = json(output);
    let notes = report["notes"].as_array().expect("notes").iter();
    notes
        .map(|note| note.as_str().expect("a note").to_string())
        .collect()
}

/// The last light is the one in the room, which no prefab made.
fn dimmed() -> Vec<(String, String)> {
    [("100", "80"), ("200", "160"), ("100", "80")]
        .map(|(old, new)| (strength(old), strength(new)))
        .to_vec()
}

#[test]
fn set_changes_the_loose_lights_and_no_instance() {
    let before = keep();
    let bench = Bench::new(&before);
    let set = [
        "class:light",
        SPARE_PREFABS,
        "--all",
        "light*=0.8",
        "--json",
    ];
    let output = bench.run("set", &set);
    ok(&output);
    assert_eq!(notes(&output), [] as [&str; 0]);
    assert_eq!(changed_lines(&before, &bench.text()), dimmed());

    // So does a recipe's line.
    let bench = Bench::new(&before);
    ok(&bench.apply(
        "set class:light 'not:members:prefab:*' --all 'light*=0.8'\n",
        &[],
    ));
    assert_eq!(changed_lines(&before, &bench.text()), dimmed());
}

#[test]
fn a_moved_room_carries_the_instance_that_not_names() {
    let bench = Bench::new(&keep());
    let output = bench.run("move", &["group:room", SPARE_PREFABS, "0,64,0"]);
    ok(&output);
    let after = bench.text();
    for moved in ["\"4108 72 32\"", "\"4008 72 32\""] {
        assert!(after.contains(moved), "{moved}: {after}");
    }
    assert!(after.contains("\"3008 8 32\""), "{after}");
}

#[test]
fn a_mistyped_plain_name_refuses_every_verb_and_writes_nothing() {
    let before = keep();
    let bench = Bench::new(&before);
    let says =
        ["`not:in:hal` would leave nothing out: no region `hal` in the map; did you mean `hall`?"];
    let set = ["class:light", "not:in:hal", "--all", "light=1"];
    let output = bench.run("set", &set);
    assert_eq!(output.code, 1, "{output:?}");
    assert_refused_unchanged(&bench, &before, &output, &says);
    let output = bench.apply("set class:light not:in:hal --all light=1\n", &[]);
    assert_refused_unchanged(&bench, &before, &output, &says);
    for read in ["find", "show", "textures"] {
        let output = bench.run(read, &["class:light", "not:in:hal"]);
        assert_eq!(output.code, 1, "{output:?}");
        assert!(output.stderr.contains(says[0]), "{output:?}");
    }

    let says = ["`not:group#99/class:light` would leave nothing out: no group `group#99`"];
    let scoped = [
        "class:light",
        "not:group#99/class:light",
        "--all",
        "light=1",
    ];
    assert_refused_unchanged(&bench, &before, &bench.run("set", &scoped), &says);
    let says = ["`not:key:lihgt=1` would leave nothing out: no key `lihgt`"];
    let key = ["class:light", "not:key:lihgt=1", "--all", "light=1"];
    assert_refused_unchanged(&bench, &before, &bench.run("set", &key), &says);
}

#[test]
fn a_not_that_leaves_nothing_out_writes_and_says_so() {
    for (filter, says) in [
        (
            SPARE_PREFABS,
            "`not:members:prefab:*` leaves nothing out: `members:prefab:*` names nothing in the \
             map",
        ),
        (
            "not:key:light=900",
            "`not:key:light=900` leaves nothing out: `key:light=900` matches nothing in the map",
        ),
    ] {
        let bench = Bench::new(&no_instance());
        let set = ["class:light", filter, "--all", "light=150"];
        let output = bench.run("set", &set);
        ok(&output);
        assert!(
            output.stdout.contains(&format!("note: {says}")),
            "{output:?}"
        );
        assert!(bench.text().contains(&strength("150")));

        let bench = Bench::new(&no_instance());
        let output = bench.run("set", &[&set[..], &["--json"]].concat());
        ok(&output);
        assert_eq!(notes(&output), [says]);

        let recipe = format!("set class:light '{filter}' --all light=170\n");
        let output = bench.apply(&recipe, &[]);
        ok(&output);
        assert!(output.stdout.contains(says), "{output:?}");

        let output = bench.run("find", &["class:light", filter, "--json"]);
        ok(&output);
        assert_eq!(json(&output)["suggestions"][0], says, "{output:?}");
        let output = bench.run("find", &["class:light", filter]);
        assert!(output.stderr.contains(says), "{output:?}");
    }
}

#[test]
fn a_not_on_an_emptied_group_writes_without_a_word() {
    let bench = Bench::new(&keep());
    let set = ["light@0,0,128", "not:members:empty", "light=150", "--json"];
    let output = bench.run("set", &set);
    ok(&output);
    assert_eq!(notes(&output), [] as [&str; 0]);
    assert!(bench.text().contains(&strength("150")));
}

#[test]
fn a_malformed_not_is_a_bad_argument_on_the_command_line_and_in_a_recipe() {
    let before = keep();
    let bench = Bench::new(&before);
    for (terms, says) in [
        ("not:members:booth", "only leaves out"),
        ("class:light not:", "says nothing to leave out"),
        ("class:light not:label:lamp", "write not:key:label=lamp"),
        ("class:light not:not:in:hall", "says `not:` twice"),
    ] {
        let mut words: Vec<&str> = terms.split(' ').collect();
        words.extend(["--all", "light=1"]);
        let recipe = format!("set {}\n", words.join(" "));
        for output in [bench.run("set", &words), bench.apply(&recipe, &[])] {
            assert_eq!(output.code, 2, "{terms}: {output:?}");
            assert!(output.stderr.contains(says), "{terms}: {output:?}");
        }
        assert_eq!(bench.text(), before);
    }
}

#[test]
fn a_recipe_leaves_out_what_an_earlier_line_named() {
    let before = keep();
    let bench = Bench::new(&before);
    let recipe = "new = group light@0,0,128 --name pair\n\
                  set class:light not:@new/class:light 'not:members:prefab:*' --all light=7\n";
    let output = bench.apply(recipe, &[]);
    ok(&output);
    let after = bench.text();
    assert_eq!(after.matches(&strength("7")).count(), 2, "{after}");

    let bench = Bench::new(&before);
    let recipe = "new = group light@0,0,128 --name pair\n\
                  set class:light not:@new --all light=7\n";
    let output = bench.apply(recipe, &[]);
    assert_eq!(output.code, 2, "{output:?}");
    assert!(output.stderr.contains("`not:@new/<filter>`"), "{output:?}");
    assert_eq!(bench.text(), before);
}

#[test]
fn a_face_edit_spares_the_faces_of_what_not_names() {
    let before = keep();
    let bench = Bench::new(&before);
    let faces = ["kind:face", SPARE_PREFABS, "not:in:hall", "--all"];
    ok(&bench.run("retexture", &[&faces[..], &["test/other"]].concat()));
    let after = bench.text();
    let held = |id: &str| {
        let group = format!("\"_tb_id\" \"{id}\"");
        let body = after.split(&group).nth(1).expect("the group");
        let body = body.split("\n}\n}").next().expect("its brush");
        body.matches(" test/other ").count()
    };
    assert_eq!((held("10"), held("11"), held("12")), (0, 6, 0), "{after}");
    let world = after.split("// entity 1").next().expect("worldspawn");
    assert!(!world.contains("test/other"), "{after}");
}

#[test]
fn a_directory_refuses_a_name_only_when_no_map_has_it() {
    let bench = Bench::new(&keep());
    let folder = bench.folder();
    std::fs::write(folder.join("other.map"), no_instance()).expect("writes");
    let folder = folder.display().to_string();
    let find = |filter: &str| {
        let words = [folder.as_str(), "class:light", filter].map(str::to_string);
        bench.run_words("find", &words)
    };
    let output = find("not:in:hall");
    ok(&output);
    assert!(!output.stderr.contains("leaves nothing out"), "{output:?}");
    let output = find("not:in:hal");
    assert_eq!(output.code, 1, "{output:?}");
    assert!(
        output.stderr.contains("no region `hal` in the map"),
        "{output:?}"
    );
}

/// The lines as the brief's surface gives them, a revert between the two.
#[test]
fn the_surfaces_set_and_accept_lines_run_as_written() {
    let project = Mod::new();
    project.write("maps/keep.map", &keep());
    let set = [
        "maps/keep.map",
        "class:light",
        SPARE_PREFABS,
        "--all",
        "light*=0.8",
    ];
    ok(&project.run("set", &set));
    let after = project.read("maps/keep.map");
    assert_eq!(changed_lines(&keep(), &after), dimmed());
    project.write("maps/keep.map", &keep());
    let accepted = project.run("accept", &["maps/keep.map"]);
    ok(&accepted);
    assert!(accepted.stdout.contains("Accepted; "), "{accepted:?}");
}

/// A `not:` whose filter tests another kind of object than the selection
/// takes spares nothing, and the edit says so and what was meant.
#[test]
fn a_not_of_another_kind_writes_and_names_the_term_that_was_meant() {
    let before = keep();
    for (filter, says) in [
        (
            "not:group:prefab:*",
            "`not:group:prefab:*` leaves nothing out: `group:prefab:*` matches only groups, not \
             what they hold, and the selection takes only entities; to leave that out, write \
             'not:members:prefab:*'",
        ),
        (
            "not:link:lamps",
            "`not:link:lamps` leaves nothing out: `link:lamps` matches only groups, not what they \
             hold, and the selection takes only entities; to leave that out, write \
             not:members:prefab:lamp@1",
        ),
    ] {
        let bench = Bench::new(&before);
        let output = bench.run(
            "set",
            &["class:light", filter, "--all", "light=7", "--json"],
        );
        ok(&output);
        assert_eq!(notes(&output), [says]);
        assert_eq!(bench.text().matches(&strength("7")).count(), 5);
    }
    let bench = Bench::new(&before);
    let faces = ["kind:face", "not:class:func_wall", "not:class:light"];
    let refused = bench.run("retexture", &[&faces[..2], &["--all", "a/b"]].concat());
    assert_eq!(refused.code, 1, "the map has no such class: {refused:?}");
    let output = bench.run(
        "retexture",
        &["kind:face", faces[2], "--all", "a/b", "--json"],
    );
    ok(&output);
    let says = "`not:class:light` leaves nothing out: `class:light` matches only entities, not \
                their brushes, and the selection takes only faces";
    assert_eq!(notes(&output), [says]);
}

#[test]
fn every_read_verb_that_takes_a_selection_says_that_a_not_leaves_nothing_out() {
    let bench = Bench::new(&keep());
    let image = bench.folder().join("plan.svg").display().to_string();
    let says = "`not:kind:brush` leaves nothing out";
    let lamp = ["light@0,0,128", "not:kind:brush"];
    let view = ["--plan", "64", "-o", &image];
    for (verb, rest) in [
        ("find", &[][..]),
        ("textures", &[]),
        ("show", &[]),
        ("get", &["light"]),
        ("measure", &[]),
        ("measure", &["--", "light@2000,0,128"]),
        ("render", &view),
    ] {
        let words = [&lamp[..], rest].concat();
        let output = bench.run(verb, &words);
        ok(&output);
        assert!(output.stderr.contains(says), "{verb}: {output:?}");
        let second = words.iter().position(|word| *word == "--");
        let mut words = words.clone();
        words.insert(second.unwrap_or(words.len()), "--json");
        let output = bench.run(verb, &words);
        ok(&output);
        let told = json(&output)["suggestions"][0].to_string();
        assert!(told.contains(says), "{verb}: {output:?}");
    }
}

/// One map lacks the key the filter names, and the other only the value, in
/// either order of the files.
#[test]
fn a_not_that_misses_in_one_map_and_is_idle_in_another_notes_it() {
    let dark = map(&[
        worldspawn(&[plain([0.0; 3], [64.0; 3])]),
        light(1, "0 0 128", &[]),
    ]);
    for (first, second) in [(&dark, &no_instance()), (&no_instance(), &dark)] {
        let folder = tempfile::tempdir().expect("a temp dir");
        std::fs::write(folder.path().join("a.map"), first).expect("writes");
        std::fs::write(folder.path().join("b.map"), second).expect("writes");
        let folder = folder.path().display().to_string();
        let words = [folder.as_str(), "class:light", "not:key:light=900"];
        let output = Bench::new(first).run_words("find", &words.map(str::to_string));
        ok(&output);
        let says = "`key:light=900` matches nothing in the map";
        assert!(output.stderr.contains(says), "{output:?}");
    }
}
