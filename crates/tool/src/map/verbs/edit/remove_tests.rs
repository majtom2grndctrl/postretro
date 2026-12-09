//! `remove`, `add` and `--resolve` as a caller sees them.
//!
//! See: context/lib/testing_guide.md

use super::tests::{Bench, json};
use crate::map::output::Output;
use crate::map::test_maps::{entity, map, plain, worldspawn};

fn light(number: usize, origin: &str, extra: &[(&str, &str)]) -> String {
    let mut keys = vec![
        ("classname", "light"),
        ("origin", origin),
        ("_falloff_range", "256"),
    ];
    keys.extend_from_slice(extra);
    entity(number, &keys, &[])
}

fn group(number: usize, id: &str, name: &str, extra: &[(&str, &str)]) -> String {
    let mut keys = vec![
        ("classname", "func_group"),
        ("_tb_type", "_tb_group"),
        ("_tb_name", name),
        ("_tb_id", id),
    ];
    keys.extend_from_slice(extra);
    entity(number, &keys, &[])
}

fn layer(number: usize, id: &str, name: &str) -> String {
    entity(
        number,
        &[
            ("classname", "func_group"),
            ("_tb_type", "_tb_layer"),
            ("_tb_name", name),
            ("_tb_id", id),
            ("_tb_layer_sort_index", "0"),
        ],
        &[],
    )
}

fn mover(number: usize, label: &str, brushes: &[String]) -> String {
    entity(
        number,
        &[("classname", "kinematic_mover"), ("label", label)],
        brushes,
    )
}

fn note(number: usize, label: &str, origin: &str) -> String {
    entity(
        number,
        &[
            ("classname", "map_note"),
            ("origin", origin),
            ("label", label),
            ("text", "fix this"),
        ],
        &[],
    )
}

fn ok(output: &Output) {
    assert_eq!(output.code, 0, "{output:?}");
}

fn refuses(bench: &Bench, verb: &str, args: &[&str], says: &[&str]) {
    let before = bench.text();
    let output = bench.run(verb, args);
    assert_eq!(output.code, 1, "{args:?}: {output:?}");
    assert_eq!(bench.text(), before, "{args:?} wrote");
    for text in says {
        assert!(
            output.stderr.contains(text),
            "`{text}` for {args:?}: {}",
            output.stderr
        );
    }
}

fn descriptors(report: &serde_json::Value, list: &str, side: &str) -> Vec<String> {
    report[list]
        .as_array()
        .expect("a list")
        .iter()
        .map(|entry| entry[side].as_str().expect("a descriptor").to_string())
        .collect()
}

#[test]
fn remove_tilde_two_removes_second_in_file_order() {
    let before = map(&[
        worldspawn(&[]),
        light(1, "0 0 64", &[("light", "100")]),
        light(2, "0 0 64", &[("light", "200")]),
    ]);
    let bench = Bench::new(&before);
    ok(&bench.run("remove", &["light@0,0,64~2"]));
    let after = bench.text();
    assert!(after.contains("\"light\" \"100\""), "{after}");
    assert!(!after.contains("\"light\" \"200\""), "{after}");
}

#[test]
fn remove_renumbers_exact_entity_sequence_only() {
    let numbered = map(&[
        worldspawn(&[]),
        light(1, "0 0 64", &[]),
        light(2, "64 0 64", &[]),
        light(3, "128 0 64", &[]),
    ]);
    let bench = Bench::new(&numbered);
    ok(&bench.run("remove", &["light@64,0,64"]));
    let after = bench.text();
    assert!(
        after.contains("// entity 2\n{\n\"classname\" \"light\"\n\"origin\" \"128 0 64\""),
        "{after}"
    );
    assert!(!after.contains("// entity 3"), "{after}");

    let gapped = numbered.replace("// entity 3", "// entity 7");
    let bench = Bench::new(&gapped);
    ok(&bench.run("remove", &["light@64,0,64"]));
    let after = bench.text();
    assert!(after.contains("// entity 7"), "left alone: {after}");
    assert!(after.contains("// entity 1\n"), "{after}");
}

#[test]
fn add_into_group_lands_after_last_child_and_into_layer_carries_layer_key() {
    let before = map(&[
        worldspawn(&[]),
        group(1, "1", "lamps", &[]),
        light(2, "0 0 64", &[("_tb_group", "1")]),
        light(3, "512 0 64", &[]),
        layer(4, "2", "extra"),
        light(5, "0 512 64", &[("_tb_layer", "2")]),
    ]);
    let bench = Bench::new(&before);
    let output = bench.run(
        "add",
        &[
            "light",
            "--origin",
            "64,0,64",
            "_falloff_range=256",
            "--into",
            "group#1",
        ],
    );
    ok(&output);
    let after = bench.text();
    let added = after.find("\"origin\" \"64 0 64\"").expect("added");
    let member = after.find("\"origin\" \"0 0 64\"").expect("member");
    let outside = after.find("\"origin\" \"512 0 64\"").expect("outside");
    assert!(member < added && added < outside, "{after}");
    assert!(
        after.contains("\"origin\" \"64 0 64\"\n\"_falloff_range\" \"256\"\n\"_tb_group\" \"1\""),
        "{after}"
    );
    assert!(
        after.contains("// entity 3\n{\n\"classname\" \"light\"\n\"origin\" \"64 0 64\""),
        "{after}"
    );

    let output = bench.run(
        "add",
        &[
            "light",
            "--origin",
            "64,512,64",
            "_falloff_range=256",
            "--into",
            "layer#2",
        ],
    );
    ok(&output);
    let after = bench.text();
    assert!(
        after.ends_with(
            "\"origin\" \"64 512 64\"\n\"_falloff_range\" \"256\"\n\"_tb_layer\" \"2\"\n}\n"
        ),
        "{after}"
    );
}

#[test]
fn add_refuses_class_shape_mismatch() {
    let before = map(&[worldspawn(&[plain([0.0; 3], [64.0; 3])])]);
    let bench = Bench::new(&before);
    refuses(
        &bench,
        "add",
        &["light", "--all", "kind:brush", "_falloff_range=256"],
        &["point class"],
    );
    refuses(
        &bench,
        "add",
        &["light", "_falloff_range=256"],
        &["--origin"],
    );
    refuses(
        &bench,
        "add",
        &["kinematic_mover", "--origin", "0,0,0"],
        &["brush class"],
    );
    refuses(&bench, "add", &["kinematic_mover"], &["brush class"]);
    refuses(
        &bench,
        "add",
        &["light", "--origin", "0,0,0", "locked=1"],
        &["cannot set `locked`"],
    );
}

#[test]
fn add_brush_entity_keeps_face_lines_byte_identical() {
    let faces = plain([0.0; 3], [64.0; 3]).replace("wall 0", "wall   0");
    let before = map(&[worldspawn(&[faces.clone(), plain([128.0; 3], [192.0; 3])])]);
    let bench = Bench::new(&before);
    let output = bench.run(
        "add",
        &["kinematic_mover", "brush[0,0,0..64,64,64]", "label=lift"],
    );
    ok(&output);
    let after = bench.text();
    let start = after.find("\"label\" \"lift\"").expect("added");
    assert!(after[start..].contains(&faces), "{after}");
    assert_eq!(after.matches(&faces).count(), 1, "{after}");
}

#[test]
fn remove_refusals_and_group_members() {
    let before = map(&[
        worldspawn(&[plain([0.0; 3], [64.0; 3])]),
        mover(1, "lift", &[plain([128.0; 3], [192.0; 3])]),
        group(2, "1", "lamps", &[]),
        light(3, "0 0 64", &[("_tb_group", "1")]),
        group(4, "2", "inner", &[("_tb_group", "1")]),
        light(5, "64 0 64", &[("_tb_group", "2")]),
        layer(6, "3", "extra"),
        light(7, "512 0 64", &[]),
    ]);
    let bench = Bench::new(&before);
    refuses(&bench, "remove", &["worldspawn"], &["worldspawn"]);
    refuses(&bench, "remove", &["layer#3"], &["layer"]);
    refuses(
        &bench,
        "remove",
        &["brush[128,128,128..192,192,192]"],
        &["remove the entity"],
    );
    refuses(
        &bench,
        "add",
        &["kinematic_mover", "brush[128,128,128..192,192,192]"],
        &["leaves it with none"],
    );

    let output = bench.run("remove", &["group#1", "--json"]);
    ok(&output);
    let after = bench.text();
    assert!(!after.contains("_tb_group"), "{after}");
    assert!(!after.contains("\"origin\" \"0 0 64\""), "{after}");
    assert!(!after.contains("\"origin\" \"64 0 64\""), "{after}");
    assert!(after.contains("\"origin\" \"512 0 64\""), "{after}");
    let removed = descriptors(&json(&output), "removed", "old");
    assert_eq!(removed.len(), 4, "{removed:?}");
}

#[test]
fn move_and_remove_take_each_object_once() {
    let before = map(&[
        worldspawn(&[]),
        group(1, "1", "lamps", &[]),
        light(2, "0 0 64", &[("_tb_group", "1")]),
        mover(
            3,
            "lift",
            &[plain([128.0; 3], [192.0; 3]), plain([256.0; 3], [320.0; 3])],
        ),
    ]);
    // A brush entity and its brushes, in one selection.
    let bench = Bench::new(&before);
    let output = bench.run(
        "remove",
        &["--all", "bounds:100,100,100..400,400,400", "--json"],
    );
    ok(&output);
    let removed = descriptors(&json(&output), "removed", "old");
    let mut unique = removed.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), removed.len(), "{removed:?}");
    assert!(removed.contains(&"label:lift".to_string()), "{removed:?}");
    assert!(!bench.text().contains("kinematic_mover"));

    // A group and its member: the group's removal takes the member.
    let document = crate::map::test_maps::parse(&before);
    let index = crate::map::index::Index::build(&document);
    let group = crate::map::view::ObjectId::Group(0);
    let member = crate::map::view::ObjectId::Entity(0);
    assert_eq!(super::remove::outermost(&index, &[member, group]), [group]);
}

#[test]
fn remove_reports_tilde_readdressing() {
    let before = map(&[
        worldspawn(&[]),
        light(1, "0 0 64", &[("light", "1")]),
        light(2, "0 0 64", &[("light", "2")]),
        light(3, "0 0 64", &[("light", "3")]),
    ]);
    let bench = Bench::new(&before);
    let output = bench.run("remove", &["light@0,0,64~1", "--json"]);
    ok(&output);
    let report = json(&output);
    let changed: Vec<(String, String)> = report["changed"]
        .as_array()
        .expect("changed")
        .iter()
        .map(|entry| {
            (
                entry["old"].as_str().expect("old").to_string(),
                entry["new"].as_str().expect("new").to_string(),
            )
        })
        .collect();
    assert_eq!(
        changed,
        [
            ("light@0,0,64~2".to_string(), "light@0,0,64~1".to_string()),
            ("light@0,0,64~3".to_string(), "light@0,0,64~2".to_string()),
        ]
    );
}

#[test]
fn add_reports_tilde_readdressing() {
    let before = map(&[
        worldspawn(&[]),
        layer(1, "2", "extra"),
        light(2, "0 0 64", &[("_tb_layer", "2")]),
    ]);
    let bench = Bench::new(&before);
    let output = bench.run(
        "add",
        &[
            "light",
            "--origin",
            "0,0,64",
            "_falloff_range=256",
            "--json",
        ],
    );
    ok(&output);
    let report = json(&output);
    assert_eq!(descriptors(&report, "added", "new"), ["light@0,0,64~1"]);
    assert_eq!(descriptors(&report, "changed", "old"), ["light@0,0,64"]);
    assert_eq!(descriptors(&report, "changed", "new"), ["light@0,0,64~2"]);
}

#[test]
fn resolve_removes_note_in_same_write() {
    let before = map(&[
        worldspawn(&[]),
        light(1, "0 0 64", &[("light", "100")]),
        note(2, "fix_light", "0 0 96"),
    ]);
    let bench = Bench::new(&before);
    let output = bench.run(
        "set",
        &[
            "light@0,0,64",
            "light=200",
            "--resolve",
            "label:fix_light",
            "--json",
        ],
    );
    ok(&output);
    let after = bench.text();
    assert!(after.contains("\"light\" \"200\""));
    assert!(!after.contains("map_note"), "{after}");
    let report = json(&output);
    assert_eq!(descriptors(&report, "removed", "old"), ["label:fix_light"]);
}

#[test]
fn resolve_removes_a_note_the_main_operation_also_changes_once() {
    let before = map(&[worldspawn(&[]), note(1, "fix_me", "0 0 96")]);
    for (verb, args) in [
        (
            "move",
            &[
                "label:fix_me",
                "0,0,8",
                "--resolve",
                "label:fix_me",
                "--json",
            ][..],
        ),
        (
            "set",
            &[
                "label:fix_me",
                "text=done",
                "--resolve",
                "label:fix_me",
                "--json",
            ][..],
        ),
    ] {
        let bench = Bench::new(&before);
        let output = bench.run(verb, args);
        ok(&output);
        let report = json(&output);
        assert_eq!(
            descriptors(&report, "removed", "old"),
            ["label:fix_me"],
            "{verb}: {report}"
        );
        assert!(
            !bench.text().contains("map_note"),
            "{verb}: the note is gone"
        );
        assert_eq!(report["changed"], serde_json::json!([]), "{verb}: {report}");
    }
}

#[test]
fn resolve_dedupes_and_refuses_non_notes() {
    let before = map(&[
        worldspawn(&[]),
        group(1, "1", "lamps", &[]),
        light(2, "0 0 64", &[("_tb_group", "1")]),
        note(3, "fix_lamps", "0 0 96"),
    ]);
    let with_note_in_group = before.replace(
        "\"text\" \"fix this\"\n",
        "\"text\" \"fix this\"\n\"_tb_group\" \"1\"\n",
    );
    let bench = Bench::new(&with_note_in_group);
    let output = bench.run(
        "remove",
        &["group#1", "--resolve", "label:fix_lamps", "--json"],
    );
    ok(&output);
    let removed = descriptors(&json(&output), "removed", "old");
    assert_eq!(
        removed.iter().filter(|d| *d == "label:fix_lamps").count(),
        1,
        "{removed:?}"
    );

    let bench = Bench::new(&before);
    let output = bench.run(
        "remove",
        &["label:fix_lamps", "--resolve", "label:fix_lamps", "--json"],
    );
    ok(&output);
    assert_eq!(
        descriptors(&json(&output), "removed", "old"),
        ["label:fix_lamps"]
    );

    let bench = Bench::new(&before);
    refuses(
        &bench,
        "set",
        &["light@0,0,64", "light=5", "--resolve", "light@0,0,64"],
        &["not one"],
    );
    refuses(
        &bench,
        "set",
        &["light@0,0,64", "light=5", "--resolve", "label:nothing"],
        &["nothing matches"],
    );
}

#[test]
fn resolve_note_in_locked_region_refuses_and_force_flags() {
    let before = map(&[
        worldspawn(&[]),
        entity(
            1,
            &[
                ("classname", "map_region"),
                ("name", "vault"),
                ("locked", "1"),
            ],
            &[plain([-64.0; 3], [64.0; 3])],
        ),
        light(2, "512 0 64", &[("light", "100")]),
        note(3, "inside", "0 0 0"),
    ]);
    let bench = Bench::new(&before);
    refuses(
        &bench,
        "set",
        &["light@512,0,64", "light=5", "--resolve", "label:inside"],
        &["vault"],
    );
    let output = bench.run(
        "set",
        &[
            "light@512,0,64",
            "light=5",
            "--resolve",
            "label:inside",
            "--force-lock",
        ],
    );
    ok(&output);
    assert!(!bench.text().contains("map_note"));
    assert!(output.stdout.contains("--force-lock"), "{}", output.stdout);
}

/// A note the run edits and `--resolve` removes is lock-tested once: one
/// `--force-lock` flag when forced, one refusal line when not.
#[test]
fn resolve_lock_tests_a_note_the_run_also_edits_once() {
    let before = map(&[
        worldspawn(&[]),
        entity(
            1,
            &[
                ("classname", "map_region"),
                ("name", "vault"),
                ("locked", "1"),
            ],
            &[plain([-64.0; 3], [64.0; 3])],
        ),
        note(2, "inside", "0 0 0"),
    ]);
    for (verb, edit) in [("set", "text=done"), ("move", "0,0,8")] {
        let bench = Bench::new(&before);
        let output = bench.run(
            verb,
            &[
                "label:inside",
                edit,
                "--resolve",
                "label:inside",
                "--force-lock",
                "--json",
            ],
        );
        ok(&output);
        assert!(!bench.text().contains("map_note"), "{verb}");
        let report = json(&output);
        let flagged = report["notes"]
            .as_array()
            .expect("notes")
            .iter()
            .filter_map(|note| note.as_str())
            .filter(|note| note.contains("changed inside"))
            .count();
        assert_eq!(flagged, 1, "{verb}: {report}");

        let bench = Bench::new(&before);
        let output = bench.run(verb, &["label:inside", edit, "--resolve", "label:inside"]);
        assert_eq!(output.code, 1, "{verb}: {output:?}");
        assert_eq!(bench.text(), before, "{verb} wrote");
        assert_eq!(
            output.stderr.matches("label:inside is in").count(),
            1,
            "{verb}: {}",
            output.stderr
        );
    }
}

#[test]
fn refs_guard_remove_and_other_carrier() {
    let door = |number: usize, label: &str| {
        mover(number, label, &[plain([0.0; 3], [64.0; 3])])
            .replace("\"label\"", "\"name\" \"door\"\n\"label\"")
    };
    let trigger = entity(
        3,
        &[
            ("classname", "mod_trigger"),
            ("origin", "256 0 0"),
            ("label", "t"),
            ("target", "door"),
        ],
        &[],
    );
    let before = map(&[worldspawn(&[]), door(1, "first"), trigger.clone()]);
    let bench = Bench::new(&before);
    refuses(&bench, "remove", &["label:first"], &["target = door"]);
    // Removing the trigger alone drops no name.
    ok(&bench.run("remove", &["key:target=door"]));

    let before = map(&[
        worldspawn(&[]),
        door(1, "first"),
        door(2, "second"),
        trigger,
    ]);
    let bench = Bench::new(&before);
    let output = bench.run("remove", &["label:first"]);
    ok(&output);
    assert!(
        output.stdout.contains("still carried by"),
        "{}",
        output.stdout
    );
}

#[test]
fn refs_removing_every_tag_carrier_refuses() {
    let tagged = |number: usize, label: &str| {
        mover(number, label, &[plain([0.0; 3], [64.0; 3])])
            .replace("\"label\"", "\"_tags\" \"arena\"\n\"label\"")
    };
    let before = map(&[
        worldspawn(&[]),
        tagged(1, "a"),
        tagged(2, "b"),
        entity(
            3,
            &[
                ("classname", "mod_trigger"),
                ("origin", "256 0 0"),
                ("target", "arena"),
            ],
            &[],
        ),
    ]);
    let bench = Bench::new(&before);
    ok(&bench.run("remove", &["label:a"]));
    let bench = Bench::new(&before);
    refuses(
        &bench,
        "remove",
        &["--all", "class:kinematic_mover"],
        &["target = arena"],
    );
}

#[test]
fn remove_door_and_trigger_together() {
    let before = map(&[
        worldspawn(&[]),
        mover(1, "door", &[plain([0.0; 3], [64.0; 3])])
            .replace("\"label\"", "\"name\" \"door\"\n\"label\""),
        entity(
            2,
            &[
                ("classname", "mod_trigger"),
                ("origin", "256 0 0"),
                ("label", "t"),
                ("target", "door"),
            ],
            &[],
        ),
    ]);
    let bench = Bench::new(&before);
    refuses(&bench, "remove", &["key:name=door"], &["target = door"]);
    let output = bench.run("remove", &["--all", "bounds:-1,-1,-1..300,100,100"]);
    ok(&output);
    assert!(!bench.text().contains("mod_trigger"));
}

#[test]
fn lock_add_and_remove_rows() {
    let before = map(&[
        worldspawn(&[plain([200.0; 3], [232.0; 3])]),
        entity(
            1,
            &[
                ("classname", "map_region"),
                ("name", "vault"),
                ("locked", "1"),
            ],
            &[plain([0.0; 3], [128.0; 3])],
        ),
        light(2, "64 64 64", &[("label", "inside")]),
        group(3, "1", "lamps", &[]),
        light(4, "96 96 96", &[("_tb_group", "1")]),
    ]);
    let bench = Bench::new(&before);
    refuses(
        &bench,
        "remove",
        &["label:inside"],
        &["locked region `vault`"],
    );
    refuses(
        &bench,
        "add",
        &["light", "--origin", "32,32,32", "_falloff_range=256"],
        &["vault"],
    );
    refuses(&bench, "remove", &["group#1"], &["vault"]);
    refuses(
        &bench,
        "remove",
        &["brush[0,0,0..128,128,128]"],
        &["belongs to locked region"],
    );
    refuses(
        &bench,
        "remove",
        &["region:vault"],
        &["belongs to locked region"],
    );
    refuses(
        &bench,
        "add",
        &["kinematic_mover", "brush[0,0,0..128,128,128]"],
        &["belongs to locked region"],
    );
    refuses(
        &bench,
        "add",
        &[
            "map_region",
            "--all",
            "brush[200,200,200..232,232,232]",
            "name=vault",
        ],
        &["names a locked region"],
    );
    let output = bench.run("remove", &["label:inside", "--force-lock"]);
    ok(&output);
    let output = bench.run("remove", &["region:vault", "--force-lock"]);
    assert_eq!(output.code, 1, "{output:?}");
}

#[test]
fn light_check_add_without_falloff_range_refuses() {
    let bench = Bench::new(&map(&[worldspawn(&[])]));
    refuses(
        &bench,
        "add",
        &["light", "--origin", "0,0,0", "light=200"],
        &["compiler refuses", "_falloff_range"],
    );
    ok(&bench.run(
        "add",
        &[
            "light",
            "--origin",
            "0,0,0",
            "light=200",
            "_falloff_range=256",
        ],
    ));
}
