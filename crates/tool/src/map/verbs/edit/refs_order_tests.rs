//! Renames that pass a name along, and edits that cut a reference off,
//! through recipes in every order of their lines: each reference follows what
//! it reached in the map as read, and one map gets one verdict.
//!
//! See: context/lib/testing_guide.md

use super::clone_tests::ok;
use super::refs_recipe_tests::{orders, redirects};
use super::refs_scope_tests::{bench, group, held};
use super::tests::{Bench, assert_refused_unchanged};

fn waypoint(label: &str, id: &str, x: f64, name: &str, next: &str) -> String {
    let named = [("name", name), ("next", next)];
    let keys = if next.is_empty() {
        &named[..1]
    } else {
        &named[..]
    };
    held("kinematic_waypoint", label, id, x, false, keys)
}

fn mover(label: &str, id: &str, x: f64, keys: &[(&str, &str)]) -> String {
    held("kinematic_mover", label, id, x, true, keys)
}

fn switch(label: &str, id: &str, x: f64, tag: &str, scoped: bool) -> String {
    let keys = [("target_tag", tag), ("target_scope", "group")];
    let keys = if scoped { &keys[..] } else { &keys[..1] };
    held("switch", label, id, x, true, keys)
}

/// Run `lines` in every order: each leaves the map it did in the first, and
/// says nothing of a reference that turned.
#[track_caller]
fn one_map(entities: &[String], lines: &[&str]) -> String {
    let mut texts = Vec::new();
    for order in orders(lines) {
        let bench = bench(entities);
        let output = bench.apply(&order.join("\n"), &[]);
        ok(&output);
        assert_eq!(redirects(&output), [""; 0], "{order:?}");
        texts.push((order, bench.text()));
    }
    let (_, first) = &texts[0];
    for (order, text) in &texts {
        assert_eq!(text, first, "{order:?}");
    }
    first.clone()
}

/// Run `lines` in every order: each refuses and says each of `says`.
#[track_caller]
fn all_refuse(bench: &Bench, lines: &[&str], says: &[&str]) {
    let before = bench.text();
    for order in orders(lines) {
        let output = bench.apply(&order.join("\n"), &[]);
        assert_refused_unchanged(bench, &before, &output, says);
    }
}

// Regression: --with-refs rewrote by what a name found between two lines, so
// renames that pass a name along left a path in a loop.
#[test]
fn renames_that_pass_a_name_along_end_alike_in_any_order() {
    let path = [
        mover("lift", "", 0.0, &[("path", "s1")]),
        waypoint("w1", "", 32.0, "s1", "s2"),
        waypoint("w2", "", 64.0, "s2", "s3"),
        waypoint("w3", "", 96.0, "s3", ""),
    ];
    let after = one_map(
        &path,
        &[
            "set label:w1 name=s2 --with-refs",
            "set label:w2 name=s3 --with-refs",
            "set label:w3 name=s4 --with-refs",
        ],
    );
    for kept in [
        "\"path\" \"s2\"",
        "\"name\" \"s2\"\n\"next\" \"s3\"",
        "\"name\" \"s3\"\n\"next\" \"s4\"",
    ] {
        assert!(after.contains(kept), "{kept}: {after}");
    }

    let doors = [
        mover("d1", "", 0.0, &[("_tags", "t1")]),
        mover("d2", "", 32.0, &[("_tags", "t2 lit")]),
        mover("d3", "", 64.0, &[("_tags", "t3")]),
        switch("s1", "", 96.0, "t1", false),
        switch("s2", "", 128.0, "t2", false),
        switch("s3", "", 160.0, "t3", false),
    ];
    let after = one_map(
        &doors,
        &[
            "set label:d1 _tags=t2 --with-refs",
            "set label:d2 _tags=\"t3 lit\" --with-refs",
            "set label:d3 _tags=t4 --with-refs",
        ],
    );
    for (label, tag) in [("s1", "t2"), ("s2", "t3"), ("s3", "t4")] {
        let holds = format!("\"label\" \"{label}\"\n\"target_tag\" \"{tag}\"");
        assert!(after.contains(&holds), "{holds}: {after}");
    }

    let ends = |label: &str, x: f64, name: &str| {
        let named = [("name", name)];
        held("teleport_destination", label, "", x, false, &named)
    };
    let gate = |label: &str, x: f64, target: &str| {
        held(
            "trigger_teleport",
            label,
            "",
            x,
            true,
            &[("target", target)],
        )
    };
    let after = one_map(
        &[
            ends("east", 0.0, "a"),
            ends("west", 32.0, "b"),
            gate("to_east", 64.0, "a"),
            gate("to_west", 96.0, "b"),
        ],
        &[
            "set label:east name=b --with-refs",
            "set label:west name=a --with-refs",
        ],
    );
    assert!(after.contains("\"label\" \"to_east\"\n\"target\" \"b\""));
    assert!(after.contains("\"label\" \"to_west\"\n\"target\" \"a\""));
}

// Regression: one that dangled was taken along by a target that bore its name
// between two lines alone.
#[test]
fn a_name_borne_in_passing_draws_no_reference() {
    let entities = [
        mover("lift", "", 0.0, &[("path", "c")]),
        mover("ride", "", 32.0, &[("path", "a")]),
        waypoint("w1", "", 64.0, "a", ""),
        switch("s", "", 96.0, "c", false),
        mover("door", "", 128.0, &[("_tags", "a"), ("path", "a")]),
    ];
    let lines = [
        "set label:w1 name=c --with-refs",
        "set label:w1 name=b --with-refs",
        "set label:door _tags=c --with-refs",
        "set label:door _tags=b --with-refs",
    ];
    let bench = bench(&entities);
    let output = bench.apply(&lines.join("\n"), &[]);
    ok(&output);
    let after = bench.text();
    for held in [
        "\"label\" \"lift\"\n\"path\" \"c\"",
        "\"label\" \"ride\"\n\"path\" \"b\"",
        "\"label\" \"s\"\n\"target_tag\" \"c\"",
    ] {
        assert!(after.contains(held), "{held}: {after}");
    }
}

#[test]
fn a_tag_whose_carriers_part_leaves_no_one_tag_to_follow() {
    let doors = |more: &[String]| {
        let mut all = vec![
            mover("d1", "", 0.0, &[("_tags", "t")]),
            mover("d2", "", 32.0, &[("_tags", "t")]),
            switch("s", "", 64.0, "t", false),
        ];
        all.extend_from_slice(more);
        all
    };
    let split = [
        "set label:d1 _tags=a --with-refs",
        "set label:d2 _tags=b --with-refs",
    ];
    all_refuse(
        &bench(&doors(&[])),
        &split,
        &[
            "label:s: target_tag = t",
            "give label:d1, label:d2 one tag in one run",
        ],
    );
    // The way out it names.
    let both = [
        "set label:d1 _tags=a --with-refs",
        "set label:d2 _tags=\"a b\"",
        "set label:s target_tag=a",
    ];
    assert!(one_map(&doors(&[]), &both).contains("\"target_tag\" \"a\""));
    // Of one that drops two tags for one, nothing tells which that was.
    let drops = [
        mover("d1", "", 0.0, &[("_tags", "t u")]),
        mover("d2", "", 32.0, &[("_tags", "t")]),
        switch("s", "", 64.0, "t", false),
    ];
    let drop = [
        "set label:d1 _tags=v --with-refs",
        "set label:d2 _tags=v --with-refs",
    ];
    all_refuse(&bench(&drops), &drop, &["label:s: target_tag = t"]);
    // Where each takes the one, a line each will do.
    let same = ["set label:d1 _tags=a", "set label:d2 _tags=a --with-refs"];
    let bench = bench(&doors(&[]));
    ok(&bench.apply(&same.join("\n"), &[]));
    assert!(bench.text().contains("\"target_tag\" \"a\""));
}

/// A door and its switch in no group, a scope that then reaches the map.
fn loose_door() -> Vec<String> {
    vec![
        mover("leaf", "", 0.0, &[("_tags", "door")]),
        switch("switch", "", 64.0, "door", true),
        held(
            "light",
            "lamp",
            "",
            128.0,
            false,
            &[("_falloff_range", "64")],
        ),
    ]
}

// Regression: a scoped switch that a line cut off from its door was forgotten
// once a later line took the door's tag, and written without a word.
#[test]
fn a_switch_cut_off_from_a_door_that_loses_its_tag_refuses_in_any_order() {
    let grouped = "g = group label:switch label:lamp --name ctl";
    let says = ["label:switch: target_tag = door"];
    all_refuse(
        &bench(&loose_door()),
        &[grouped, "remove label:leaf"],
        &[says[0], "label:leaf no longer carries `door`"],
    );
    all_refuse(
        &bench(&loose_door()),
        &[grouped, "set label:leaf _tags=gate"],
        &[says[0], "renaming `door` to `gate` on label:leaf"],
    );
    // With --with-refs the switch follows its door, whose tag its scope
    // hides: written with the warning that `group` alone gives.
    for order in orders(&[grouped, "set label:leaf _tags=gate --with-refs"]) {
        let bench = bench(&loose_door());
        let output = bench.apply(&order.join("\n"), &[]);
        ok(&output);
        let warned = "label:switch: target_tag = gate, `door` before --with-refs, now reaches \
                      nothing";
        assert!(output.stderr.contains(warned), "{}", output.stderr);
        assert!(bench.text().contains("\"target_tag\" \"gate\""));
    }
}

// Regression: one that found two in the map as read held back a rename of
// the one that a line before had left it.
#[test]
fn a_reference_that_found_two_as_read_guards_neither() {
    let entities = [
        mover("lift", "", 0.0, &[("path", "a")]),
        waypoint("w1", "", 32.0, "a", ""),
        waypoint("w2", "", 64.0, "a", ""),
    ];
    for order in orders(&["set label:w1 name=b", "remove label:w2"]) {
        let bench = bench(&entities);
        let output = bench.apply(&order.join("\n"), &[]);
        ok(&output);
        let said = "label:lift: path = a now reaches nothing; it found 2 equally close before";
        assert!(output.stderr.contains(said), "{order:?}: {}", output.stderr);
    }
}

// Regression: the way out renamed the other of the two with --with-refs,
// which takes along nothing that finds both.
#[test]
fn ungrouping_two_doors_names_commands_that_part_them_again() {
    let door = |id: &str, x: f64| {
        let label = |what: &str| format!("{what}{id}");
        vec![
            group(id, "door"),
            mover(&label("leaf"), id, x, &[("path", "open")]),
            waypoint(&label("open"), id, x + 32.0, "open", "shut"),
            waypoint(&label("shut"), id, x + 64.0, "shut", ""),
        ]
    };
    let bench = bench(&[door("1", 0.0), door("2", 256.0)].concat());
    let output = bench.run("ungroup", &["group#1", "group#2"]);
    ok(&output);
    let mut commands = Vec::new();
    for warning in redirects(&output) {
        assert!(warning.contains("now finds 2 equally close"), "{warning}");
        let named = warning.split('`').filter(|part| part.starts_with("set "));
        // One name for each waypoint, whoever asks for it.
        commands.extend(named.map(|line| {
            let (_, was) = warning.split_once("it reached label:").expect("a target");
            let was = was.split(' ').next().expect("a label");
            line.replace("<another>", &format!("own_{was}"))
        }));
    }
    assert_eq!(commands.len(), 8, "{commands:?}");
    for line in &commands {
        let words = line.strip_prefix("set ").expect("a set");
        ok(&bench.run("set", &words.split(' ').collect::<Vec<_>>()));
    }
    let after = bench.text();
    for id in ["1", "2"] {
        for held in [
            format!("\"label\" \"leaf{id}\"\n\"path\" \"own_open{id}\""),
            format!("\"name\" \"own_open{id}\"\n\"next\" \"own_shut{id}\""),
            format!("\"name\" \"own_shut{id}\""),
        ] {
            assert!(after.contains(&held), "{held}: {after}");
        }
    }
}
