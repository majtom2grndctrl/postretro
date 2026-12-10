//! The rename and drop guard through `set`, `unset` and `remove`.
//!
//! See: context/lib/testing_guide.md

use super::tests::Bench;
use crate::map::output::Output;
use crate::map::test_maps::{entity, map, plain, worldspawn};

fn mover(number: usize, keys: &[(&str, &str)]) -> String {
    let mut all = vec![("classname", "kinematic_mover")];
    all.extend_from_slice(keys);
    entity(number, &all, &[plain([0.0; 3], [64.0; 3])])
}

fn trigger(number: usize, target: &str) -> String {
    entity(
        number,
        &[
            ("classname", "mod_trigger"),
            ("origin", "256 0 0"),
            ("label", &format!("trigger_{number}")),
            ("target", target),
        ],
        &[],
    )
}

fn ok(output: &Output) {
    assert_eq!(output.code, 0, "{output:?}");
}

fn refused(bench: &Bench, before: &str, output: &Output, says: &[&str]) {
    assert_eq!(output.code, 1, "{output:?}");
    assert_eq!(bench.text(), before, "a refusal writes nothing");
    for text in says {
        assert!(
            output.stderr.contains(text),
            "`{text}` in {}",
            output.stderr
        );
    }
}

#[test]
fn refs_guard_rename_and_tag_drop() {
    let before = map(&[
        worldspawn(&[]),
        mover(
            1,
            &[
                ("name", "door"),
                ("label", "the_door"),
                ("_tags", "arena start"),
            ],
        ),
        trigger(2, "door"),
        trigger(3, "start"),
    ]);
    let bench = Bench::new(&before);
    let output = bench.run("set", &["label:the_door", "name=gate"]);
    refused(&bench, &before, &output, &["target = door", "--with-refs"]);

    let output = bench.run("set", &["label:the_door", "name=gate", "--with-refs"]);
    ok(&output);
    let after = bench.text();
    assert!(after.contains("\"target\" \"gate\""), "{after}");
    assert!(after.contains("\"name\" \"gate\""), "{after}");
    assert!(
        output.stdout.contains("label:trigger_2"),
        "{}",
        output.stdout
    );

    // Dropping a tag a reference names refuses while nothing else carries it.
    let before = bench.text();
    let output = bench.run("set", &["label:the_door", "_tags=arena"]);
    refused(&bench, &before, &output, &["`start`", "target = start"]);
}

#[test]
fn refs_tag_drop_passes_while_another_entity_carries_it() {
    let before = map(&[
        worldspawn(&[]),
        mover(1, &[("label", "a"), ("_tags", "arena start")]),
        mover(2, &[("label", "b"), ("_tags", "start")]),
        trigger(3, "start"),
    ]);
    let bench = Bench::new(&before);
    let output = bench.run("set", &["label:a", "_tags=arena"]);
    ok(&output);
    assert!(
        output.stdout.contains("still carried by"),
        "{}",
        output.stdout
    );
    assert!(bench.text().contains("\"target\" \"start\""));
}

#[test]
fn refs_guard_other_carrier_and_unreferenced_rename() {
    let before = map(&[
        worldspawn(&[]),
        mover(1, &[("name", "door"), ("label", "first")]),
        mover(2, &[("name", "door"), ("label", "second")]),
        mover(3, &[("name", "lonely"), ("label", "third")]),
        trigger(4, "door"),
    ]);
    for flags in [&[][..], &["--with-refs"][..]] {
        let bench = Bench::new(&before);
        let mut args = vec!["label:first", "name=gate"];
        args.extend_from_slice(flags);
        let output = bench.run("set", &args);
        ok(&output);
        assert!(
            bench.text().contains("\"target\" \"door\""),
            "left as written"
        );
        assert!(
            output.stdout.contains("still carried by label:second"),
            "{}",
            output.stdout
        );
    }
    let bench = Bench::new(&before);
    ok(&bench.run("set", &["label:third", "name=alone"]));
}

#[test]
fn refs_ignore_classname_tags() {
    let light = |number: usize, origin: &str| {
        entity(
            number,
            &[
                ("classname", "light"),
                ("origin", origin),
                ("_tags", "light"),
            ],
            &[],
        )
    };
    let before = map(&[worldspawn(&[]), light(1, "0 0 0"), light(2, "64 0 0")]);
    let bench = Bench::new(&before);
    let output = bench.run(
        "set",
        &["class:light", "--all", "_tags=lamp", "--with-refs"],
    );
    ok(&output);
    let after = bench.text();
    assert_eq!(
        after.matches("\"classname\" \"light\"").count(),
        2,
        "{after}"
    );
    assert_eq!(after.matches("\"_tags\" \"lamp\"").count(), 2, "{after}");

    let bench = Bench::new(&before);
    ok(&bench.run("unset", &["class:light", "--all", "_tags"]));
}

#[test]
fn refs_with_refs_on_unset_or_remove_refuses() {
    let before = map(&[
        worldspawn(&[]),
        mover(1, &[("name", "door"), ("label", "the_door")]),
        trigger(2, "door"),
    ]);
    let bench = Bench::new(&before);
    let output = bench.run("unset", &["label:the_door", "name", "--with-refs"]);
    refused(&bench, &before, &output, &["never a drop"]);
    let output = bench.run("unset", &["label:the_door", "name"]);
    refused(&bench, &before, &output, &["target = door"]);
    let output = bench.run("remove", &["label:the_door", "--with-refs"]);
    refused(&bench, &before, &output, &["target = door", "never a drop"]);
}

#[test]
fn refs_script_matches_warn_and_stay() {
    let before = map(&[
        entity(
            0,
            &[("classname", "worldspawn"), ("data_script", "level.ts")],
            &[],
        ),
        mover(1, &[("name", "door"), ("label", "the_door")]),
    ]);
    let script = "// opens the door\nconst door = world.find(\"door\");\n";
    for flags in [&[][..], &["--with-refs"][..]] {
        let bench = Bench::new(&before);
        let path = bench.folder().join("level.ts");
        std::fs::write(&path, script).expect("the script writes");
        let mut args = vec!["label:the_door", "name=gate"];
        args.extend_from_slice(flags);
        let output = bench.run("set", &args);
        ok(&output);
        assert!(output.stderr.contains("level.ts:1:"), "{}", output.stderr);
        assert!(output.stderr.contains("level.ts:2:"), "{}", output.stderr);
        assert_eq!(std::fs::read_to_string(&path).expect("reads"), script);
    }
}

#[test]
fn refs_removed_name_only_a_script_comment_mentions_warns_and_stays() {
    let before = map(&[
        entity(
            0,
            &[("classname", "worldspawn"), ("data_script", "level.ts")],
            &[],
        ),
        mover(1, &[("name", "door"), ("label", "the_door")]),
    ]);
    let script = "// opens the door\nconst gate = world.find(\"gate\");\n";
    for flags in [&[][..], &["--with-refs"][..]] {
        let bench = Bench::new(&before);
        let path = bench.folder().join("level.ts");
        std::fs::write(&path, script).expect("the script writes");
        let mut args = vec!["label:the_door"];
        args.extend_from_slice(flags);
        let output = bench.run("remove", &args);
        ok(&output);
        assert!(
            !bench.text().contains("kinematic_mover"),
            "{flags:?}: removed"
        );
        assert!(output.stderr.contains("level.ts:1:"), "{}", output.stderr);
        assert!(!output.stderr.contains("level.ts:2:"), "{}", output.stderr);
        assert_eq!(std::fs::read_to_string(&path).expect("reads"), script);
    }
}

#[test]
fn refs_with_refs_leaves_and_lists_non_references() {
    let before = map(&[
        worldspawn(&[]),
        mover(1, &[("name", "door"), ("label", "the_door")]),
        mover(2, &[("name", "door"), ("label", "door")]),
        entity(
            3,
            &[
                ("classname", "func_group"),
                ("_tb_type", "_tb_group"),
                ("_tb_name", "door"),
                ("_tb_id", "7"),
            ],
            &[],
        ),
        entity(
            4,
            &[
                ("classname", "map_note"),
                ("origin", "0 0 0"),
                ("text", "fix the door"),
            ],
            &[],
        ),
    ]);
    let bench = Bench::new(&before);
    let output = bench.run("set", &["label:the_door", "name=gate", "--with-refs"]);
    ok(&output);
    let after = bench.text();
    for kept in [
        "\"_tb_name\" \"door\"",
        "\"label\" \"door\"",
        "\"text\" \"fix the door\"",
    ] {
        assert!(after.contains(kept), "{kept} kept: {after}");
    }
    assert_eq!(after.matches("\"name\" \"door\"").count(), 1, "{after}");
    for listed in [
        "_tb_name = door",
        "label = door",
        "text = fix the door",
        "name = door",
    ] {
        assert!(
            output.stdout.contains(listed),
            "{listed} listed: {}",
            output.stdout
        );
    }
}

#[test]
fn refs_rewrite_in_locked_region_refuses() {
    let before = map(&[
        worldspawn(&[]),
        entity(
            1,
            &[
                ("classname", "map_region"),
                ("name", "vault"),
                ("locked", "1"),
            ],
            &[plain([200.0, -64.0, -64.0], [320.0, 64.0, 64.0])],
        ),
        mover(2, &[("name", "door"), ("label", "the_door")]),
        trigger(3, "door"),
    ]);
    let bench = Bench::new(&before);
    let output = bench.run("set", &["label:the_door", "name=gate", "--with-refs"]);
    refused(
        &bench,
        &before,
        &output,
        &["label:trigger_3", "locked region `vault`"],
    );
}

#[test]
fn refs_with_refs_rewrites_two_lost_tokens_in_one_value() {
    let before = map(&[
        worldspawn(&[]),
        mover(1, &[("label", "a"), ("_tags", "a")]),
        mover(2, &[("label", "b"), ("_tags", "b")]),
        entity(
            3,
            &[
                ("classname", "mod_trigger"),
                ("origin", "256 0 0"),
                ("label", "link"),
                ("ghost_tags", "a b"),
            ],
            &[],
        ),
    ]);
    let bench = Bench::new(&before);
    let output = bench.run(
        "set",
        &["--all", "class:kinematic_mover", "_tags=c", "--with-refs"],
    );
    ok(&output);
    let after = bench.text();
    assert!(after.contains("\"ghost_tags\" \"c c\""), "{after}");
}
