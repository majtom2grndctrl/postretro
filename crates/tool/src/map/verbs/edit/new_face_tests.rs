//! The new-face rule and the manifest read as a caller of the edit verbs
//! sees them: the alignment new faces are written with, the source the
//! report names for each field, and a refused manifest stopping every
//! edit verb.
//!
//! See: context/lib/testing_guide.md

use std::ffi::OsString;
use std::path::PathBuf;

use super::Seams;
use super::tests::{Bench, Fixed, json};
use crate::map::document::Document;
use crate::map::edit::uv;
use crate::map::editor::Detection;
use crate::map::output::Output;
use crate::map::test_maps::{map, parse, plain, worldspawn};

/// A box whose faces all take `texture` at `scale`, in Valve 220, from
/// `min` to `min + 64` on each axis.
pub(super) fn faces_at(texture: &str, scale: &str, min: f64) -> String {
    plain([min; 3], [min + 64.0; 3])
        .replace(" wall ", &format!(" {texture} "))
        .replace("] 0 1 1", &format!("] 0 {scale}"))
}

/// Make the bench's folder a project whose manifest ends with `table`;
/// the manifest's path as the walk from the map finds it.
pub(super) fn project(bench: &Bench, table: &str) -> PathBuf {
    let manifest = bench.folder().join("postretro.toml");
    std::fs::write(
        &manifest,
        format!("[package]\nname = \"game\"\nmod = \"base\"\n{table}"),
    )
    .expect("the manifest writes");
    std::fs::canonicalize(&manifest).expect("the manifest is there")
}

fn ok(output: &Output) {
    assert_eq!(output.code, 0, "{output:?}");
}

/// The face lines of worldspawn's last brush, as written.
fn last_brush_lines(text: &str) -> Vec<String> {
    let document: Document = parse(text);
    let brush = document.entities[0]
        .brushes
        .last()
        .expect("worldspawn holds a brush");
    document
        .brush_text(brush)
        .lines()
        .filter(|line| line.trim_start().starts_with('('))
        .map(str::to_string)
        .collect()
}

/// Every new face of a `brush box` ends with `tail` after its axes.
fn assert_new_box_ends(bench: &Bench, tail: &str) {
    let lines = last_brush_lines(&bench.text());
    assert_eq!(lines.len(), 6, "{lines:?}");
    for line in &lines {
        assert!(line.ends_with(tail), "`{tail}` ends {line}");
    }
}

/// The report's one `new_faces` entry.
fn new_face_report(output: &Output) -> serde_json::Value {
    let report = json(output);
    let entries = report["new_faces"].as_array().expect("new_faces");
    assert_eq!(entries.len(), 1, "{report}");
    entries[0].clone()
}

/// The map's own scale for a texture it holds, the
/// project's for one it does not.
#[test]
fn new_face_scale_from_map_then_project() {
    let bench = Bench::new(&map(&[worldspawn(&[
        faces_at("stone/a", "2 2", 0.0),
        faces_at("stone/a", "2 2", 64.0),
        faces_at("stone/a", "1 1", 128.0),
    ])]));
    let manifest = project(&bench, "[trenchbroom.face_defaults]\nscale = [4, 4]\n");

    let output = bench.run_brush(
        "box",
        &["0,0,256..64,64,320", "--texture", "stone/a", "--json"],
    );
    ok(&output);
    assert_new_box_ends(&bench, "] 0 2 2");
    let entry = new_face_report(&output);
    assert_eq!(entry["texture"], "stone/a");
    assert_eq!(
        entry["scale"],
        serde_json::json!({"value": [2, 2], "source": "map", "faces": 12, "of": 18})
    );

    let output = bench.run_brush(
        "box",
        &["0,0,384..64,64,448", "--texture", "metal/b", "--json"],
    );
    ok(&output);
    assert_new_box_ends(&bench, "] 0 4 4");
    assert_eq!(
        new_face_report(&output)["scale"],
        serde_json::json!({
            "value": [4, 4],
            "source": "project",
            "file": manifest.display().to_string(),
        })
    );
}

/// A texture held at two scales equally takes the
/// project's.
#[test]
fn new_face_scale_tie_takes_project() {
    let bench = Bench::new(&map(&[worldspawn(&[
        faces_at("stone/a", "2 2", 0.0),
        faces_at("stone/a", "1 1", 64.0),
    ])]));
    project(&bench, "[trenchbroom.face_defaults]\nscale = [4, 4]\n");
    let output = bench.run_brush(
        "box",
        &["0,0,256..64,64,320", "--texture", "stone/a", "--json"],
    );
    ok(&output);
    assert_new_box_ends(&bench, "] 0 4 4");
    assert_eq!(new_face_report(&output)["scale"]["source"], "project");
}

/// Names compare case aside and scales
/// by value, and the scale is written as TrenchBroom prints it.
#[test]
fn new_face_scale_case_aside_by_value() {
    let bench = Bench::new(&map(&[worldspawn(&[
        faces_at("STONE/A", "2.0 2.0", 0.0),
        faces_at("stone/a", "2 2", 64.0),
    ])]));
    let output = bench.run_brush(
        "box",
        &["0,0,256..64,64,320", "--texture", "stone/a", "--json"],
    );
    ok(&output);
    assert_new_box_ends(&bench, "] 0 2 2");
    assert_eq!(
        new_face_report(&output)["scale"],
        serde_json::json!({"value": [2, 2], "source": "map", "faces": 12, "of": 12})
    );
}

/// Every edit verb with arguments it accepts, so a run reaches the map.
const EVERY_EDIT_VERB: &[(&str, &[&str])] = &[
    ("set", &["worldspawn", "message=hi"]),
    ("unset", &["worldspawn", "message"]),
    ("add", &["info_null", "--origin", "0,0,0"]),
    ("remove", &["brush[0,0,0..64,64,64]"]),
    ("move", &["brush[0,0,0..64,64,64]", "8,0,0"]),
    (
        "brush",
        &["box", "0,0,128..64,64,192", "--texture", "stone/a"],
    ),
    ("face", &["set", "brush[0,0,0..64,64,64]", "scale=2,2"]),
    ("face", &["align", "brush[0,0,0..64,64,64]", "reset"]),
    (
        "face",
        &[
            "copy",
            "brush[0,0,0..64,64,64]:+z",
            "brush[0,0,0..64,64,64]:-z",
        ],
    ),
    ("retexture", &["brush[0,0,0..64,64,64]", "stone/a"]),
    // The old and new names; the map follows them.
    ("rename-texture", &["wall", "stone/a"]),
    // The map follows the option.
    ("update-prefabs", &["--all"]),
    ("push", &["brush[0,0,0..64,64,64]:+z", "8"]),
    ("clip", &["brush[0,0,0..64,64,64]", "z=32"]),
    ("carve", &["brush[0,0,0..64,64,64]", "0,0,0..8,8,8"]),
    ("intersect", &["brush[0,0,0..64,64,64]", "0,0,0..8,8,8"]),
];

fn run_verb(bench: &Bench, verb: &str, rest: &[&str]) -> Output {
    let mut rest = rest.to_vec();
    rest.push("--json");
    match verb {
        "brush" => bench.run_brush(rest[0], &rest[1..]),
        "face" => bench.run_face(rest[0], &rest[1..]),
        "rename-texture" | "update-prefabs" => {
            let mut args: Vec<OsString> = rest.iter().map(OsString::from).collect();
            args.insert(rest.len() - 1, OsString::from(&bench.path));
            let detector = Fixed(Detection::NotRunning);
            let seams = Seams {
                cache: None,
                detector: &detector,
                prl_build: None,
                stops: Default::default(),
            };
            crate::map::verbs::execute_with(verb, args, &seams)
        }
        _ => bench.run(verb, &rest),
    }
}

/// Outside a project, and in one that sets no
/// defaults, new faces take the built-ins; a manifest the shared reader
/// refuses stops every edit verb with its message, exit 1, writing
/// nothing, while a read verb runs.
#[test]
fn manifest_read_by_every_edit_verb() {
    let before = map(&[worldspawn(&[faces_at("wall", "1 1", 0.0)])]);
    for table in [None, Some("")] {
        let bench = Bench::new(&before);
        if let Some(table) = table {
            project(&bench, table);
        }
        let output = bench.run_brush(
            "box",
            &["0,0,128..64,64,192", "--texture", "stone/a", "--json"],
        );
        ok(&output);
        assert_new_box_ends(&bench, "] 0 1 1");
        let entry = new_face_report(&output);
        for field in ["scale", "offset", "rotation"] {
            assert_eq!(
                entry[field]["source"], "built-in",
                "{table:?} {field}: {entry}"
            );
        }
    }

    for (table, names) in [
        (
            "[trenchbroom.face_default]\nscale = [2, 2]\n",
            "face_default",
        ),
        ("[trenchbroom.face_defaults]\nscael = [2, 2]\n", "scael"),
        ("[trenchbroom.face_defaults]\nscale = [0, 2]\n", "scale"),
    ] {
        let bench = Bench::new(&before);
        project(&bench, table);
        for (verb, rest) in EVERY_EDIT_VERB {
            let output = run_verb(&bench, verb, rest);
            assert_eq!(output.code, 1, "{verb} under {table}: {output:?}");
            assert_eq!(bench.text(), before, "{verb} under {table} wrote");
            let report = json(&output);
            assert_eq!(report["error"]["kind"], "refused", "{verb}: {report}");
            let message = report["error"]["message"].as_str().expect("a message");
            assert!(
                message.contains(names) && message.contains("postretro.toml"),
                "{verb} under {table}: {message}"
            );
            // A run over many maps keeps its own shape: no map read before
            // this one, and the refusal names it.
            if ["rename-texture", "update-prefabs"].contains(verb) {
                assert_eq!(report["files"], serde_json::json!([]), "{report}");
                assert_eq!(
                    report["error"]["files"],
                    serde_json::json!([bench.path]),
                    "{report}"
                );
            }
        }
        let output = bench.run("set", &["worldspawn", "message=hi"]);
        assert_eq!(output.code, 1, "{output:?}");
        assert!(output.stderr.contains(names), "{}", output.stderr);
        ok(&bench.run("show", &["worldspawn"]));
    }
}

/// A face a cut exposes takes the rule by the texture
/// it chose: `--texture`'s, else the one covering most of the brush.
#[test]
fn exposed_face_takes_new_face_rule() {
    let before = map(&[worldspawn(&[
        faces_at("stone/a", "2 2", 0.0),
        faces_at("metal/b", "4 4", 128.0),
    ])]);
    for (texture, scale) in [(Some("metal/b"), [4.0, 4.0]), (None, [2.0, 2.0])] {
        let bench = Bench::new(&before);
        let mut args = vec!["brush[0,0,0..64,64,64]", "z=32"];
        args.extend(texture.iter().flat_map(|name| ["--texture", name]));
        ok(&bench.run("clip", &args));
        let document = parse(&bench.text());
        let exposed: Vec<[f32; 2]> = document.entities[0]
            .brushes
            .iter()
            .flat_map(|brush| &brush.faces)
            .filter(|face| face.points.iter().all(|point| point.z == 32.0))
            .map(|face| uv::scale(&face.surface).expect("a readable scale"))
            .collect();
        assert!(!exposed.is_empty(), "{}", bench.text());
        assert!(
            exposed.iter().all(|held| *held == scale),
            "{texture:?}: {exposed:?}"
        );
    }
}

/// Each field resolves on its own, and
/// the report names each source in text and `--json`; `--dry-run` reports
/// the same and writes nothing.
#[test]
fn new_face_report_names_each_field_source() {
    let before = map(&[worldspawn(&[faces_at("stone/a", "2 2", 0.0)])]);
    let bench = Bench::new(&before);
    let manifest = project(&bench, "[trenchbroom.face_defaults]\noffset = [16, 0]\n");
    let args = ["0,0,128..64,64,192", "--texture", "stone/a"];

    let dry = bench.run_brush("box", &[&args[..], &["--dry-run"]].concat());
    ok(&dry);
    assert_eq!(bench.text(), before, "a dry run writes nothing");
    let line = format!(
        "  stone/a: scale 2 2 from the map (6 of 6 faces); offset 16 0 from {}; rotation 0 \
         built in\n",
        manifest.display()
    );
    assert!(
        dry.stdout.contains(&format!("new faces:\n{line}")),
        "{}",
        dry.stdout
    );

    let output = bench.run_brush("box", &[&args[..], &["--json"]].concat());
    ok(&output);
    assert_eq!(
        new_face_report(&output),
        serde_json::json!({
            "texture": "stone/a",
            "scale": {"value": [2, 2], "source": "map", "faces": 6, "of": 6},
            "offset": {
                "value": [16, 0],
                "source": "project",
                "file": manifest.display().to_string(),
            },
            "rotation": {"value": 0, "source": "built-in"},
        })
    );
    for line in last_brush_lines(&bench.text()) {
        let (_, axes) = line.split_once(" stone/a ").expect("a new face");
        let numbers: Vec<&str> = axes.split(' ').collect();
        // `[ ux uy uz 16 ] [ vx vy vz 0 ] 0 2 2`
        assert_eq!(
            (numbers[4], numbers[10], &numbers[12..]),
            ("16", "0", &["0", "2", "2"][..]),
            "{line}"
        );
    }
}

/// A project face default a new face would take refuses the edit, exit 1,
/// naming the manifest and the key, writing nothing, when TrenchBroom would
/// draw or hold it otherwise: a scale within 0.001 of 0, drawn as 1; one
/// that narrows to 0 in the `f32` TrenchBroom holds; a rotation so far below
/// 0 that TrenchBroom never turns it; an offset past the largest `f32`. A
/// value no new face takes, a scale the map's own faces settle, refuses
/// nothing. `face align reset`, which rewrites a face rather than making
/// one, refuses alike.
#[test]
fn project_defaults_trenchbroom_draws_otherwise_refuse() {
    let before = map(&[worldspawn(&[faces_at("stone/a", "2 2", 0.0)])]);
    for (table, says) in [
        ("scale = [0.0005, 1]", "scale 0.0005 lies within 0.001 of 0"),
        ("scale = [1e-50, 1]", "scale 1e-50 lies within 0.001 of 0"),
        (
            "rotation = -1e10",
            "rotation -10000000000 lies so far below 0 that TrenchBroom never brings it",
        ),
        (
            "offset = [1e50, 0]",
            "offset 1e+50 lies past the largest number TrenchBroom can hold",
        ),
    ] {
        let bench = Bench::new(&before);
        let manifest = project(&bench, &format!("[trenchbroom.face_defaults]\n{table}\n"));
        let output = bench.run_brush(
            "box",
            &["0,0,256..64,64,320", "--texture", "metal/b", "--json"],
        );
        assert_eq!(output.code, 1, "{table}: {output:?}");
        let expected = format!("{}: [trenchbroom.face_defaults] {says}", manifest.display());
        assert!(
            output.stderr.contains(&expected),
            "{table}: `{expected}` in {}",
            output.stderr
        );
        assert!(
            output
                .stderr
                .contains("; a face this run writes would take it"),
            "{table}: {}",
            output.stderr
        );
        assert_eq!(bench.text(), before, "{table} wrote");
    }

    let bench = Bench::new(&before);
    let manifest = project(
        &bench,
        "[trenchbroom.face_defaults]
offset = [1e50, 0]
",
    );
    let output = bench.run_face("align", &["kind:face", "texture:stone/a", "reset", "--all"]);
    assert_eq!(output.code, 1, "{output:?}");
    let expected = format!(
        "{}: [trenchbroom.face_defaults] offset 1e+50 lies past the largest number TrenchBroom \
         can hold; a face this run writes would take it",
        manifest.display()
    );
    assert!(
        output.stderr.contains(&expected),
        "`{expected}` in {}",
        output.stderr
    );
    assert_eq!(bench.text(), before);

    // The map's own scale for `stone/a` settles it; the project's goes
    // unused.
    let bench = Bench::new(&before);
    project(&bench, "[trenchbroom.face_defaults]\nscale = [0.0005, 1]\n");
    let output = bench.run_brush(
        "box",
        &["0,0,256..64,64,320", "--texture", "stone/a", "--json"],
    );
    ok(&output);
    assert_new_box_ends(&bench, "] 0 2 2");
}
