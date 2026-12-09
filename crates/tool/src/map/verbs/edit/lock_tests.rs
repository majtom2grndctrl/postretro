//! The lock test through the edit verbs.
//!
//! See: context/lib/testing_guide.md

use super::tests::{Bench, json};
use crate::map::test_maps::{entity, map, plain, worldspawn};

/// `plain` without its last (+x) face line: not a closed solid. Its face
/// points' bounds reach one unit past `max` on y and z.
fn open_box(min: [f64; 3], max: [f64; 3]) -> String {
    let text = plain(min, max);
    let mut kept: Vec<&str> = text.lines().collect();
    kept.pop();
    kept.iter().map(|line| format!("{line}\n")).collect()
}

fn region(number: usize, name: &str, locked: bool, brushes: &[String]) -> String {
    let mut keys = vec![("classname", "map_region"), ("name", name)];
    if locked {
        keys.push(("locked", "1"));
    }
    entity(number, &keys, brushes)
}

fn light(number: usize, label: &str, origin: &str) -> String {
    entity(
        number,
        &[
            ("classname", "light"),
            ("origin", origin),
            ("label", label),
            ("light", "100"),
        ],
        &[],
    )
}

fn mover(number: usize, label: &str, brush: String) -> String {
    entity(
        number,
        &[("classname", "kinematic_mover"), ("label", label)],
        &[brush],
    )
}

/// `vault` spans 0..128 on every axis; a second, open brush of it spans
/// 300..364 on x. Lights and movers sit inside, on a face, and outside.
fn vault(locked: bool) -> String {
    map(&[
        worldspawn(&[]),
        region(
            1,
            "vault",
            locked,
            &[
                plain([0.0; 3], [128.0; 3]),
                open_box([300.0, 0.0, 0.0], [364.0, 64.0, 64.0]),
            ],
        ),
        light(2, "inside", "64 64 64"),
        light(3, "on_face", "128 64 64"),
        light(4, "outside", "129 64 64"),
        light(5, "in_open", "330 32 32"),
        mover(6, "overlaps", plain([100.0, 0.0, 0.0], [164.0, 64.0, 64.0])),
        mover(7, "touches", plain([128.0, 0.0, 0.0], [192.0, 64.0, 64.0])),
        mover(
            8,
            "open_overlaps",
            open_box([100.0, 0.0, 0.0], [164.0, 64.0, 64.0]),
        ),
        mover(
            9,
            "open_touches",
            open_box([128.0, 0.0, 0.0], [192.0, 64.0, 64.0]),
        ),
        region(10, "hall", false, &[plain([512.0; 3], [640.0; 3])]),
    ])
}

fn refuses(bench: &Bench, args: &[&str], says: &[&str]) {
    verb_refuses(bench, "set", args, says);
}

fn verb_refuses(bench: &Bench, verb: &str, args: &[&str], says: &[&str]) {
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

fn writes(bench: &Bench, args: &[&str]) -> crate::map::output::Output {
    let output = bench.run("set", args);
    assert_eq!(output.code, 0, "{args:?}: {output:?}");
    output
}

#[test]
fn lock_edit_overlapping_a_locked_region_refuses() {
    let bench = Bench::new(&vault(true));
    refuses(
        &bench,
        &["label:inside", "light=200"],
        &["locked region `vault`"],
    );
    refuses(
        &bench,
        &["label:overlaps", "name=m"],
        &["locked region `vault`"],
    );
    let output = bench.run("unset", &["label:inside", "light"]);
    assert_eq!(output.code, 1, "{output:?}");
}

#[test]
fn lock_face_contact_and_one_unit_outside_are_free() {
    let bench = Bench::new(&vault(true));
    writes(&bench, &["label:touches", "name=m"]);
    writes(&bench, &["label:outside", "light=200"]);
}

#[test]
fn lock_point_entity_on_a_locked_face_refuses() {
    let bench = Bench::new(&vault(true));
    refuses(
        &bench,
        &["label:on_face", "light=200"],
        &["locked region `vault`"],
    );
}

#[test]
fn lock_open_brush_counts_by_face_point_bounds() {
    let bench = Bench::new(&vault(true));
    refuses(
        &bench,
        &["label:open_overlaps", "name=m"],
        &["locked region `vault`"],
    );
    writes(&bench, &["label:open_touches", "name=m"]);
}

#[test]
fn lock_region_own_keys_refuse_and_unlocked_region_edits() {
    let bench = Bench::new(&vault(true));
    refuses(
        &bench,
        &["region:vault", "label=v"],
        &["belongs to locked region"],
    );
    refuses(
        &bench,
        &["region:vault", "label=v", "--force-lock"],
        &["no flag"],
    );
    let output = bench.run("unset", &["region:vault", "name", "--force-lock"]);
    assert_eq!(output.code, 1, "{output:?}");

    verb_refuses(
        &bench,
        "remove",
        &["region:vault"],
        &["belongs to locked region"],
    );

    let bench = Bench::new(&vault(false));
    writes(&bench, &["region:vault", "label=v"]);
    let output = bench.run("remove", &["region:vault"]);
    assert_eq!(output.code, 0, "{output:?}");
    assert!(
        !bench.text().contains("\"name\" \"vault\""),
        "{}",
        bench.text()
    );
}

#[test]
fn lock_locked_name_is_out_of_reach() {
    let bench = Bench::new(&vault(true));
    refuses(
        &bench,
        &["region:hall", "name=vault"],
        &["names a locked region"],
    );
    refuses(
        &bench,
        &["region:hall", "name=vault", "--force-lock"],
        &["names a locked region"],
    );
    let bench = Bench::new(&vault(false));
    writes(&bench, &["region:hall", "name=vault"]);
}

#[test]
fn lock_open_region_brush_is_named_in_the_report() {
    let bench = Bench::new(&vault(true));
    refuses(
        &bench,
        &["label:in_open", "light=200"],
        &["not a closed solid"],
    );

    // A locked region whose only brush is open.
    let text = map(&[
        worldspawn(&[]),
        region(1, "crate", true, &[open_box([0.0; 3], [64.0; 3])]),
        light(2, "inside", "32 32 32"),
    ]);
    let bench = Bench::new(&text);
    refuses(
        &bench,
        &["label:inside", "light=200"],
        &["locked region `crate`", "not a closed solid"],
    );
}

#[test]
fn lock_region_of_several_entities_is_locked_by_any() {
    let text = map(&[
        worldspawn(&[]),
        region(1, "vault", true, &[plain([0.0; 3], [64.0; 3])]),
        region(2, "vault", false, &[plain([256.0; 3], [320.0; 3])]),
        entity(
            3,
            &[
                ("classname", "map_region"),
                ("name", "vault"),
                ("label", "second"),
            ],
            &[plain([512.0; 3], [576.0; 3])],
        ),
    ]);
    let bench = Bench::new(&text);
    refuses(
        &bench,
        &["label:second", "label=x"],
        &["belongs to locked region `vault`"],
    );
}

#[test]
fn lock_force_edits_inside_and_flags_each_object() {
    let bench = Bench::new(&vault(true));
    let output = writes(
        &bench,
        &[
            "class:light",
            "--all",
            "light=200",
            "--force-lock",
            "--json",
        ],
    );
    let report = json(&output);
    let notes: Vec<String> = report["notes"]
        .as_array()
        .expect("notes")
        .iter()
        .map(|note| note.as_str().expect("text").to_string())
        .collect();
    for label in ["inside", "on_face", "in_open"] {
        assert!(
            notes
                .iter()
                .any(|note| note.contains(&format!("label:{label}"))
                    && note.contains("--force-lock")),
            "{label} flagged: {notes:?}"
        );
    }
    assert!(
        !notes.iter().any(|note| note.contains("label:outside")),
        "{notes:?}"
    );
    assert!(!bench.text().contains("\"locked\" \"0\""));
}

#[test]
fn lock_open_brush_moves_on_face_contact_and_its_entity_removes_the_same_way() {
    let bench = Bench::new(&vault(true));
    verb_refuses(
        &bench,
        "move",
        &["label:open_overlaps", "0,8,0"],
        &["locked region `vault`"],
    );
    verb_refuses(
        &bench,
        "remove",
        &["label:open_overlaps"],
        &["locked region `vault`"],
    );
    let output = bench.run("move", &["label:open_touches", "0,8,0"]);
    assert_eq!(output.code, 0, "{output:?}");
    let output = bench.run("remove", &["label:open_touches"]);
    assert_eq!(output.code, 0, "{output:?}");
    assert!(
        !bench.text().contains("\"label\" \"open_touches\""),
        "{}",
        bench.text()
    );
}

#[test]
fn lock_add_region_named_like_a_region_refuses_only_while_it_is_locked() {
    let text = |locked: bool| {
        map(&[
            worldspawn(&[plain([200.0; 3], [232.0; 3]), plain([300.0; 3], [332.0; 3])]),
            region(1, "vault", locked, &[plain([0.0; 3], [128.0; 3])]),
        ])
    };
    let args = [
        "map_region",
        "--all",
        "brush[200,200,200..232,232,232]",
        "name=vault",
    ];
    let bench = Bench::new(&text(true));
    verb_refuses(&bench, "add", &args, &["names a locked region"]);

    let bench = Bench::new(&text(false));
    let output = bench.run("add", &args);
    assert_eq!(output.code, 0, "{output:?}");
    assert_eq!(
        bench.text().matches("\"name\" \"vault\"").count(),
        2,
        "{}",
        bench.text()
    );
}

#[test]
fn lock_force_writes_an_add_inside_and_still_refuses_the_region_itself() {
    let bench = Bench::new(&vault(true));
    let output = bench.run(
        "add",
        &[
            "light",
            "--origin",
            "32,32,32",
            "_falloff_range=256",
            "--force-lock",
            "--json",
        ],
    );
    assert_eq!(output.code, 0, "{output:?}");
    assert!(bench.text().contains("\"origin\" \"32 32 32\""));
    let report = json(&output);
    let notes: Vec<&str> = report["notes"]
        .as_array()
        .expect("notes")
        .iter()
        .map(|note| note.as_str().expect("text"))
        .collect();
    assert!(
        notes
            .iter()
            .any(|note| note.contains("locked region `vault`") && note.contains("--force-lock")),
        "flagged: {notes:?}"
    );

    // The region's own brush, addressed as a brush, stays the author's.
    let own = "brush[0,0,0..128,128,128]";
    for (verb, args) in [
        ("move", &[own, "512,0,0", "--force-lock"][..]),
        ("remove", &[own, "--force-lock"][..]),
        ("add", &["kinematic_mover", own, "--force-lock"][..]),
    ] {
        verb_refuses(&bench, verb, args, &["belongs to locked region `vault`"]);
    }
    // So does an `add` given a `locked` key.
    verb_refuses(
        &bench,
        "add",
        &[
            "light",
            "--origin",
            "1024,0,0",
            "_falloff_range=256",
            "locked=1",
            "--force-lock",
        ],
        &["cannot set `locked`"],
    );
    let after = bench.text();
    assert_eq!(after.matches("\"locked\"").count(), 1, "{after}");
}
