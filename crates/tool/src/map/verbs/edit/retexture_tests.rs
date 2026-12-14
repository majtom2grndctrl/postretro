//! `retexture` and the face selection it shares with the face verbs, as a
//! caller sees them: which face lines change and how, the report's counts
//! per old name, and the refusals.
//!
//! See: context/lib/testing_guide.md

use super::tests::{Bench, changed_lines, json};
use crate::map::output::Output;
use crate::map::test_maps::{cuboid, entity, map, plain, worldspawn};

fn ok(output: &Output) {
    assert_eq!(output.code, 0, "{output:?}");
}

fn refuses(bench: &Bench, args: &[&str], says: &[&str]) {
    let before = bench.text();
    let output = bench.run("retexture", args);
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

/// `cuboid`'s face lines with alignment text TrenchBroom would print
/// otherwise (`16.50`, `-0`, `0.0`, `2.00`), so a reprinted line shows.
fn hand_written(lines: String) -> String {
    lines
        .replace(" 0 ] [", " 16.50 ] [")
        .replace(" 0 ] 0 1 1", " -0 ] 0.0 2.00 2")
}

/// The report's per-old-name counts, as `(name, faces)`.
fn counts_from(report: &serde_json::Value) -> Vec<(String, u64)> {
    report["retextured"]["from"]
        .as_array()
        .expect("from")
        .iter()
        .map(|row| {
            (
                row["texture"].as_str().expect("a name").to_string(),
                row["faces"].as_u64().expect("a count"),
            )
        })
        .collect()
}

fn named(rows: &[(&str, u64)]) -> Vec<(String, u64)> {
    rows.iter()
        .map(|&(name, faces)| (name.to_string(), faces))
        .collect()
}

/// Every face of the brush takes the name and nothing else
/// of its line changes; the report counts the faces per old name, in text
/// and `--json`, under `--dry-run` as after the write.
#[test]
fn retexture_on_a_brush_changes_only_texture_names() {
    let before = map(&[worldspawn(&[hand_written(cuboid(
        [0.0; 3],
        [64.0; 3],
        ["wall", "wall", "floor", "trim/cap", "wall", "wall"],
    ))])]);
    let bench = Bench::new(&before);

    let dry = bench.run(
        "retexture",
        &["brush[0,0,0..64,64,64]", "stone/b", "--dry-run"],
    );
    ok(&dry);
    assert_eq!(bench.text(), before, "a dry run writes nothing");
    for line in [
        "retextured 6 faces to stone/b:",
        "     1  floor",
        "     1  trim/cap",
        "     4  wall",
    ] {
        assert!(dry.stdout.contains(line), "`{line}` in {}", dry.stdout);
    }

    let output = bench.run(
        "retexture",
        &["brush[0,0,0..64,64,64]", "stone/b", "--json"],
    );
    ok(&output);
    let report = json(&output);
    assert_eq!(report["written"], true, "{report}");
    assert_eq!(report["retextured"]["texture"], "stone/b", "{report}");
    assert_eq!(report["retextured"]["faces"], 6, "{report}");
    assert_eq!(
        counts_from(&report),
        named(&[("floor", 1), ("trim/cap", 1), ("wall", 4)])
    );

    let changed = changed_lines(&before, &bench.text());
    assert_eq!(changed.len(), 6, "{changed:?}");
    for (old, new) in &changed {
        let texture = ["wall", "floor", "trim/cap"]
            .into_iter()
            .find(|name| old.contains(&format!(" {name} ")))
            .expect("a known name");
        assert_eq!(
            *new,
            old.replacen(&format!(" {texture} "), " stone/b ", 1),
            "only the name changes"
        );
        assert!(new.contains("16.50 ] [") && new.ends_with("-0 ] 0.0 2.00 2"));
    }

    // A name TrenchBroom quotes, and a second run that finds every face
    // holding the name already.
    ok(&bench.run("retexture", &["brush[0,0,0..64,64,64]", "my wall"]));
    assert_eq!(bench.text().matches(" \"my wall\" [").count(), 6);
    let again = bench.run(
        "retexture",
        &["brush[0,0,0..64,64,64]", "my wall", "--json"],
    );
    ok(&again);
    let report = json(&again);
    assert_eq!(report["written"], false, "{report}");
    assert_eq!(report["retextured"]["faces"], 0, "{report}");
    assert!(
        report["notes"][0]
            .as_str()
            .is_some_and(|note| note.contains("6 faces already hold `my wall`")),
        "{report}"
    );
}

/// With `kind:face` the texture term picks faces; alone it
/// picks brushes, which stand for every face they hold.
#[test]
fn retexture_kind_face_texture_glob_changes_only_matching_faces() {
    let before = map(&[worldspawn(&[
        cuboid(
            [0.0; 3],
            [64.0; 3],
            ["a/one", "other", "a/one", "other", "a/one", "other"],
        ),
        cuboid([128.0; 3], [192.0; 3], ["other"; 6]),
        cuboid([256.0; 3], [320.0; 3], ["a/two"; 6]),
    ])]);

    let faces = Bench::new(&before);
    let output = faces.run(
        "retexture",
        &["kind:face", "texture:a/*", "--all", "stone/b", "--json"],
    );
    ok(&output);
    assert_eq!(
        counts_from(&json(&output)),
        named(&[("a/one", 3), ("a/two", 6)])
    );
    let changed = changed_lines(&before, &faces.text());
    assert_eq!(changed.len(), 9, "{changed:?}");
    assert!(
        changed
            .iter()
            .all(|(old, new)| old.contains(" a/") && new.contains(" stone/b ")),
        "{changed:?}"
    );
    assert_eq!(faces.text().matches(" other ").count(), 9);

    let brushes = Bench::new(&before);
    refuses(&brushes, &["texture:a/*", "stone/b"], &["--all"]);
    let output = brushes.run("retexture", &["texture:a/*", "--all", "stone/b", "--json"]);
    ok(&output);
    assert_eq!(
        counts_from(&json(&output)),
        named(&[("a/one", 3), ("a/two", 6), ("other", 3)])
    );
    let text = brushes.text();
    assert_eq!(text.matches(" stone/b ").count(), 12);
    assert_eq!(
        text.matches(" other ").count(),
        6,
        "the third brush keeps its faces"
    );
}

/// A region `hall` around one world brush and a light; another brush lies
/// outside it.
fn hall() -> String {
    map(&[
        worldspawn(&[plain([0.0; 3], [64.0; 3]), plain([512.0; 3], [576.0; 3])]),
        entity(
            1,
            &[("classname", "map_region"), ("name", "hall")],
            &[cuboid([-32.0; 3], [256.0; 3], ["region"; 6])],
        ),
        entity(
            2,
            &[
                ("classname", "light"),
                ("origin", "128 128 128"),
                ("_falloff_range", "256"),
            ],
            &[],
        ),
    ])
}

/// `in:` takes the faces of the region's members, never the
/// region brush's own, and passes over a point entity among them.
#[test]
fn retexture_in_region_skips_the_region_brush() {
    let before = hall();
    let bench = Bench::new(&before);
    let output = bench.run("retexture", &["in:hall", "--all", "stone/b", "--json"]);
    ok(&output);
    assert_eq!(counts_from(&json(&output)), named(&[("wall", 6)]));
    let text = bench.text();
    assert_eq!(
        text.matches(" region ").count(),
        6,
        "the region brush keeps its faces"
    );
    assert_eq!(text.matches(" stone/b ").count(), 6);
    assert_eq!(
        text.matches(" wall ").count(),
        6,
        "the brush outside keeps its faces"
    );
}

/// `region:` names the region's own entities in `move` and
/// `remove`, so in a face verb it refuses and names the `in:` term.
#[test]
fn face_verbs_refuse_region_and_name_in() {
    let bench = Bench::new(&hall());
    refuses(
        &bench,
        &["region:hall", "stone/b"],
        &["region:hall names the region itself", "select in:hall"],
    );
    refuses(
        &bench,
        &["region:hall", "kind:brush", "--all", "stone/b"],
        &["in:hall"],
    );

    // A `face copy` source of `region:` refuses with that problem alone, as
    // the selection writes it.
    let before = bench.text();
    let output = bench.run_face("copy", &["region:hall", "brush[0,0,0..64,64,64]:+z"]);
    assert_eq!(output.code, 1, "{output:?}");
    assert_eq!(bench.text(), before);
    assert!(
        output.stderr.contains(
            "refused; nothing written\n  region:hall names the region itself, whose own \
             entities move and remove take; to edit the faces of what lies in it, select in:hall\n"
        ),
        "{}",
        output.stderr
    );
    assert_eq!(
        output.stderr.matches("refused").count(),
        1,
        "{}",
        output.stderr
    );
    assert!(
        !output.stderr.contains("selects 0 faces"),
        "{}",
        output.stderr
    );
}

/// A run with several problems names every one: a texture name a face line
/// cannot hold beside a selection that fails, and a `face copy` source and
/// target selection that both fail.
#[test]
fn face_verbs_report_every_problem() {
    let bench = Bench::new(&hall());
    for (terms, says) in [
        (
            "light@128,128,128",
            "the selection reaches no face: light@128,128,128 holds none",
        ),
        ("label:nothing", "nothing matches `label:nothing`"),
    ] {
        let output = bench.run("retexture", &[terms, "stone/b"]);
        assert_eq!(output.code, 1, "{output:?}");
        assert!(output.stderr.contains(says), "`{says}`: {}", output.stderr);
        assert_eq!(
            output.stderr.matches("refused").count(),
            1,
            "{}",
            output.stderr
        );
    }

    let output = bench.run_face("copy", &["label:nothing", "light@128,128,128"]);
    assert_eq!(output.code, 1, "{output:?}");
    for text in [
        "the source label:nothing selects 0 faces",
        "the selection reaches no face: light@128,128,128 holds none",
    ] {
        assert!(output.stderr.contains(text), "`{text}`: {}", output.stderr);
    }
}

/// A selection that reaches no face refuses, as one that matches nothing
/// does; a selection with no name after it is a bad argument.
#[test]
fn retexture_refuses_a_selection_without_faces() {
    let bench = Bench::new(&hall());
    refuses(
        &bench,
        &["light@128,128,128", "stone/b"],
        &["the selection reaches no face: light@128,128,128 holds none"],
    );
    refuses(&bench, &["label:nothing", "stone/b"], &["label:nothing"]);
    let output = bench.run("retexture", &["stone/b"]);
    assert_eq!(output.code, 2, "{output:?}");
}

/// A texture name a face line cannot hold is a bad argument, as an entity
/// value that holds the same characters is.
#[test]
fn retexture_name_a_face_line_cannot_hold_is_a_bad_argument() {
    let bench = Bench::new(&hall());
    let before = bench.text();
    for name in ["bad\"name", "bad\nname", "bad\\", ""] {
        let output = bench.run("retexture", &["brush[0,0,0..64,64,64]", name]);
        assert_eq!(output.code, 2, "{name:?}: {output:?}");
        assert_eq!(bench.text(), before, "{name:?} wrote");
    }
}

/// A texture name holding whitespace other than a space or a tab is a bad
/// argument: written unquoted, the map's next read would split it. Spaces
/// and tabs are written quoted, as TrenchBroom writes them.
#[test]
fn retexture_name_with_other_whitespace_is_a_bad_argument() {
    let bench = Bench::new(&hall());
    let before = bench.text();
    for name in [
        "stone/a\u{a0}b",
        "stone/a\u{3000}b",
        "stone/a\u{b}b",
        "stone/a\u{c}b",
        "stone/a\u{85}b",
    ] {
        let output = bench.run("retexture", &["brush[0,0,0..64,64,64]", name]);
        assert_eq!(output.code, 2, "{name:?}: {output:?}");
        assert!(
            output
                .stderr
                .contains("spaces and tabs, no other whitespace"),
            "{name:?}: {}",
            output.stderr
        );
        assert_eq!(bench.text(), before, "{name:?} wrote");
    }
    ok(&bench.run("retexture", &["brush[0,0,0..64,64,64]", "stone/a b\tc"]));
    assert!(
        bench.text().contains(" \"stone/a b\tc\" "),
        "{}",
        bench.text()
    );
}

/// A name `diff`'s texture rule does not find warns, with
/// close matches, and is written; a found one does not warn.
#[test]
fn retexture_unfound_texture_warns_and_writes() {
    let root = tempfile::tempdir().expect("a temp dir");
    let texture = root.path().join("textures/stone/kit_b_wall.png");
    std::fs::create_dir_all(texture.parent().expect("a folder")).expect("textures");
    std::fs::write(&texture, b"").expect("a texture");
    let path = root.path().join("maps/test.map");
    std::fs::create_dir_all(path.parent().expect("maps")).expect("maps");
    let before = map(&[worldspawn(&[plain([0.0; 3], [64.0; 3])])]);
    std::fs::write(&path, &before).expect("the map writes");
    let mut bench = Bench::new(&before);
    bench.path = path.display().to_string();

    let output = bench.run(
        "retexture",
        &["brush[0,0,0..64,64,64]", "stone/kit_b_wal", "--json"],
    );
    ok(&output);
    let warning = "texture `stone/kit_b_wal` is not under the map's textures folder; \
                   did you mean `stone/kit_b_wall`?; written as typed";
    assert!(output.stderr.contains(warning), "{}", output.stderr);
    assert!(
        json(&output)["warnings"]
            .as_array()
            .expect("warnings")
            .iter()
            .any(|held| held == warning),
        "{}",
        output.stdout
    );
    assert_eq!(bench.text().matches(" stone/kit_b_wal ").count(), 6);

    let output = bench.run("retexture", &["brush[0,0,0..64,64,64]", "STONE/Kit_B_Wall"]);
    ok(&output);
    assert!(
        !output.stderr.contains("textures folder"),
        "{}",
        output.stderr
    );
}

/// A locked region `vault` around one world brush.
fn vault() -> String {
    map(&[
        worldspawn(&[plain([0.0; 3], [64.0; 3])]),
        entity(
            1,
            &[
                ("classname", "map_region"),
                ("name", "vault"),
                ("locked", "1"),
            ],
            &[cuboid([-32.0; 3], [128.0; 3], ["region"; 6])],
        ),
    ])
}

/// A face edit inside a locked region refuses; with
/// `--force-lock` it lands and is flagged. A face that keeps its name
/// changes nothing, so it takes no lock test.
#[test]
fn face_edit_lock_and_force_lock() {
    let bench = Bench::new(&vault());
    refuses(
        &bench,
        &["brush[0,0,0..64,64,64]", "stone/b"],
        &["locked region `vault`", "--force-lock"],
    );
    ok(&bench.run("retexture", &["brush[0,0,0..64,64,64]", "wall"]));

    let output = bench.run(
        "retexture",
        &[
            "brush[0,0,0..64,64,64]",
            "stone/b",
            "--force-lock",
            "--json",
        ],
    );
    ok(&output);
    let report = json(&output);
    assert_eq!(report["retextured"]["faces"], 6, "{report}");
    assert!(
        report["notes"]
            .as_array()
            .expect("notes")
            .iter()
            .any(|note| note
                .as_str()
                .is_some_and(|note| note.contains("inside locked region `vault` (--force-lock)"))),
        "{report}"
    );
    refuses(
        &bench,
        &[
            "kind:face",
            "texture:region",
            "--all",
            "stone/b",
            "--force-lock",
        ],
        &["belongs to locked region `vault`"],
    );
}

/// A selection holding a brush entity and its brush
/// reaches each face once, and the report counts it once.
#[test]
fn face_ops_apply_once_per_face() {
    let before = map(&[
        worldspawn(&[plain([512.0; 3], [576.0; 3])]),
        entity(
            1,
            &[("classname", "kinematic_mover"), ("label", "lift")],
            &[plain([0.0; 3], [64.0; 3])],
        ),
    ]);
    let bench = Bench::new(&before);
    let found = bench.run("find", &["bounds:-8,-8,-8..72,72,72", "--json"]);
    ok(&found);
    assert_eq!(
        json(&found)["objects"].as_array().map(Vec::len),
        Some(2),
        "the selection holds the entity and its brush: {}",
        found.stdout
    );

    let output = bench.run(
        "retexture",
        &["bounds:-8,-8,-8..72,72,72", "--all", "stone/b", "--json"],
    );
    ok(&output);
    let report = json(&output);
    assert_eq!(report["retextured"]["faces"], 6, "{report}");
    assert_eq!(counts_from(&report), named(&[("wall", 6)]));
    assert_eq!(changed_lines(&before, &bench.text()).len(), 6);
}

/// Two instances of link `room`, and a group whose link id no other group
/// holds, each with one brush.
fn linked() -> String {
    let group = |number: usize, id: &str, link: &str, min: f64| {
        entity(
            number,
            &[
                ("classname", "func_group"),
                ("_tb_type", "_tb_group"),
                ("_tb_name", "room"),
                ("_tb_id", id),
                ("_tb_linked_group_id", link),
            ],
            &[plain([min, 0.0, 0.0], [min + 64.0, 64.0, 64.0])],
        )
    };
    map(&[
        worldspawn(&[]),
        group(1, "1", "room", 0.0),
        group(2, "2", "room", 256.0),
        group(3, "3", "alone", 512.0),
    ])
}

/// A face inside an instance of a link lands in every instance, here a
/// translated copy; a group whose link id only it holds links nothing.
#[test]
fn retexture_in_a_translated_linked_instance_lands_in_both() {
    let before = linked();
    let bench = Bench::new(&before);
    let output = bench.run(
        "retexture",
        &["brush[0,0,0..64,64,64]:+z", "stone/b", "--json"],
    );
    ok(&output);
    assert_eq!(json(&output)["retextured"]["faces"], 2, "{}", output.stdout);
    assert_eq!(bench.text().matches(" stone/b ").count(), 2);
    ok(&bench.run("retexture", &["group#3", "stone/b"]));
    assert_eq!(bench.text().matches(" stone/b ").count(), 8);
}
