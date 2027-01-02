//! `move` as a caller sees it.
//!
//! See: context/lib/testing_guide.md

use std::ffi::OsString;
use std::path::Path;
use std::rc::Rc;

use glam::DVec3;

use super::Seams;
use super::linked::Links;
use super::rigid::{Work, once_each};
use super::tests::{Bench, Fixed, json};
use crate::map::editor::Detection;
use crate::map::fgd::Definitions;
use crate::map::index::Index;
use crate::map::merge_brushes::linked::Motion;
use crate::map::output::Output;
use crate::map::test_maps::{cuboid, entity, map, parse, plain, worldspawn};
use crate::map::view::{ObjectId, Owner};

fn light(number: usize, origin: &str, extra: &[(&str, &str)]) -> String {
    let mut keys = vec![
        ("classname", "light"),
        ("origin", origin),
        ("_falloff_range", "256"),
    ];
    keys.extend_from_slice(extra);
    entity(number, &keys, &[])
}

fn group(number: usize, id: &str, extra: &[(&str, &str)]) -> String {
    let mut keys = vec![
        ("classname", "func_group"),
        ("_tb_type", "_tb_group"),
        ("_tb_name", "lamps"),
        ("_tb_id", id),
    ];
    keys.extend_from_slice(extra);
    entity(number, &keys, &[])
}

fn mover(number: usize, label: &str, brushes: &[String]) -> String {
    entity(
        number,
        &[("classname", "kinematic_mover"), ("label", label)],
        brushes,
    )
}

fn region(number: usize, name: &str, brushes: &[String]) -> String {
    entity(
        number,
        &[("classname", "map_region"), ("name", name), ("locked", "1")],
        brushes,
    )
}

fn ok(output: &Output) {
    assert_eq!(output.code, 0, "{output:?}");
}

fn refuses(bench: &Bench, args: &[&str], says: &[&str]) {
    let before = bench.text();
    let output = bench.run("move", args);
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

/// The map's text in Standard format: the header says so and every face
/// carries offsets, rotation and scale in place of Valve axes.
pub(super) fn standard(valve: &str) -> String {
    valve
        .replace("// Format: Valve", "// Format: Standard")
        .lines()
        .map(|line| match line.find(" [ ") {
            Some(at) if line.starts_with('(') => format!("{} 0 0 0 1 1\n", &line[..at]),
            _ => format!("{line}\n"),
        })
        .collect()
}

fn diff(old: &Path, new: &Path) -> serde_json::Value {
    let detector = Fixed(Detection::NotRunning);
    let seams = Seams {
        cache: None,
        detector: &detector,
        prl_build: None,
        stops: Default::default(),
    };
    let args = [old.as_os_str(), new.as_os_str(), "--json".as_ref()]
        .map(OsString::from)
        .to_vec();
    let output = crate::map::verbs::execute_with("diff", args, &seams);
    ok(&output);
    json(&output)
}

pub(crate) fn write_png(path: &Path, width: u32, height: u32) {
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
    let file = std::fs::File::create(path).expect("a png");
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("a header");
    writer
        .write_image_data(&vec![0; (width * height) as usize])
        .expect("pixels");
}

#[test]
fn move_point_entity_brush_entity_and_brush() {
    let before = map(&[
        worldspawn(&[plain([0.0; 3], [64.0; 3])]),
        light(1, "1824 2256 440", &[("light", "100")]),
        mover(2, "lift", &[plain([128.0; 3], [192.0; 3])]),
    ]);
    let bench = Bench::new(&before);
    ok(&bench.run("move", &["light@1824,2256,440", "-64,0,0.5"]));
    let after = bench.text();
    assert!(
        after.contains("\"classname\" \"light\"\n\"origin\" \"1760 2256 440.5\"\n"),
        "{after}"
    );

    ok(&bench.run("move", &["label:lift", "0,0,16"]));
    let after = bench.text();
    assert!(after.contains("( 128 128 144 )"), "{after}");
    assert!(!after.contains("( 128 128 128 )"), "{after}");
    assert!(
        after.contains("\"classname\" \"kinematic_mover\"\n\"label\" \"lift\"\n// brush 0"),
        "a brush entity gets no origin: {after}"
    );

    ok(&bench.run("move", &["brush[0,0,0..64,64,64]", "8,0,0"]));
    let after = bench.text();
    assert!(after.contains("( 8 0 0 )"), "{after}");
    assert!(after.contains("( 72 64 64 )"), "{after}");
}

#[test]
fn move_leaves_untouched_nodes_byte_identical() {
    let before = "// Game: Generic\r\n// Format: Valve\r\n// entity 0\r\n{\r\n\"classname\" \"worldspawn\"\r\n}\r\n\
        // entity 1\r\n{\r\n\"classname\" \"light\"\r\n\"origin\" \"0 0 64.000\"\r\n\"_falloff_range\" \"0256\"\r\n}\r\n\
        // entity 2\r\n{\r\n\"classname\" \"light\"\r\n\"origin\" \"64 0 64\"\r\n\"_falloff_range\" \"256\"\r\n}\r\n";
    let bench = Bench::new(before);
    ok(&bench.run("move", &["light@64,0,64", "0,0,8"]));
    let expected = before.replace("\"64 0 64\"", "\"64 0 72\"");
    assert_eq!(bench.text(), expected);
}

#[test]
fn move_sorts_faces_snaps_points_and_turns_valve_rotation() {
    let before = map(&[worldspawn(&[plain([0.0; 3], [64.0; 3])])]);
    let bench = Bench::new(&before);
    ok(&bench.run("move", &["brush[0,0,0..64,64,64]", "0.0004,0,0"]));
    // Within 0.001 of a whole number: the point snaps back, as
    // TrenchBroom's `correct` does.
    let after = bench.text();
    assert!(after.contains("( 0 0 0 )"), "{after}");
    assert!(!after.contains("0.0004"), "{after}");

    let bench = Bench::new(&before);
    ok(&bench.run("move", &["brush[0,0,0..64,64,64]", "16,0,0"]));
    let faces: Vec<String> = bench
        .text()
        .lines()
        .filter(|line| line.starts_with('('))
        .map(str::to_string)
        .collect();
    assert_eq!(faces.len(), 6, "{faces:?}");
    // Faces sort by normal x, y, z: -x first, +x last.
    assert!(
        faces[0].starts_with("( 16 0 0 ) ( 16 1 0 ) ( 16 0 1 )"),
        "{faces:?}"
    );
    assert!(faces[5].starts_with("( 80 64 64 )"), "{faces:?}");
    // The texture-locked Valve rotation of a pure translation.
    for face in &faces {
        assert!(face.ends_with(" 270 1 1"), "{face}");
    }
}

#[test]
fn diff_reports_moved_brush_as_moved_with_found_and_missing_texture() {
    let textures = [
        "metal/crate",
        "missing/wall",
        "metal/crate",
        "metal/crate",
        "missing/wall",
        "metal/crate",
    ];
    let valve = map(&[worldspawn(&[cuboid([0.0; 3], [64.0; 3], textures)])]);
    for (format, text) in [("valve", valve.clone()), ("standard", standard(&valve))] {
        let root = tempfile::tempdir().expect("a temp dir");
        write_png(&root.path().join("textures/metal/crate.png"), 64, 32);
        let path = root.path().join("maps/test.map");
        std::fs::create_dir_all(path.parent().expect("maps")).expect("maps");
        std::fs::write(&path, &text).expect("the map writes");
        let old = root.path().join("maps/old.map");
        std::fs::write(&old, &text).expect("the map writes");

        let mut bench = Bench::new(&text);
        bench.path = path.display().to_string();
        ok(&bench.run("move", &["brush[0,0,0..64,64,64]", "16,-8,4"]));
        let after = bench.text();
        assert_ne!(after, text, "{format}");

        let report = diff(&old, &path);
        let changed = report["changed"].as_array().expect("changed");
        assert_eq!(changed.len(), 1, "{format}: {report}");
        let entry = changed[0].as_object().expect("an entry");
        let mut keys: Vec<&str> = entry.keys().map(String::as_str).collect();
        keys.sort();
        assert_eq!(keys, ["kind", "moved", "new", "old"], "{format}: {report}");
        assert_eq!(entry["new"], "brush[16,-8,4..80,56,68]", "{format}");
    }
}

#[test]
fn move_group_composes_tb_transformation_at_every_depth() {
    let before = map(&[
        worldspawn(&[]),
        group(1, "1", &[]),
        group(
            2,
            "2",
            &[
                ("_tb_group", "1"),
                ("_tb_transformation", "0 -1 0 32 1 0 0 0 0 0 1 0 0 0 0 1"),
            ],
        ),
        light(3, "0 0 64", &[("_tb_group", "2")]),
        entity(
            4,
            &[("classname", "func_detail"), ("_tb_group", "1")],
            &[plain([128.0; 3], [192.0; 3])],
        ),
    ]);
    let bench = Bench::new(&before);
    ok(&bench.run("move", &["group#1", "8,0,-4"]));
    let after = bench.text();
    assert!(
        after.contains(
            "\"_tb_id\" \"1\"\n\"_tb_transformation\" \"1 0 0 8 0 1 0 0 0 0 1 -4 0 0 0 1\""
        ),
        "{after}"
    );
    assert!(
        after.contains("\"_tb_transformation\" \"0 -1 0 40 1 0 0 0 0 0 1 -4 0 0 0 1\""),
        "{after}"
    );
    assert!(after.contains("\"origin\" \"8 0 60\""), "{after}");
    assert!(after.contains("( 136 128 124 )"), "{after}");

    // Back to identity: the key goes, as TrenchBroom drops it.
    ok(&bench.run("move", &["group#1", "-8,0,4"]));
    let after = bench.text();
    assert!(
        after.contains("\"_tb_id\" \"1\"\n}"),
        "identity drops the key: {after}"
    );
    assert!(
        after.contains("\"0 -1 0 32 1 0 0 0 0 0 1 0 0 0 0 1\""),
        "{after}"
    );
}

#[test]
fn move_reports_tilde_readdressing() {
    let before = map(&[
        worldspawn(&[]),
        light(1, "0 0 64", &[("light", "1")]),
        light(2, "0 0 64", &[("light", "2")]),
        light(3, "0 0 64", &[("light", "3")]),
    ]);
    let bench = Bench::new(&before);
    let output = bench.run("move", &["light@0,0,64~1", "64,0,0", "--json"]);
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
            ("light@0,0,64~1".to_string(), "light@64,0,64".to_string()),
            ("light@0,0,64~2".to_string(), "light@0,0,64~1".to_string()),
            ("light@0,0,64~3".to_string(), "light@0,0,64~2".to_string()),
        ]
    );
}

#[test]
fn move_takes_each_object_once() {
    let before = map(&[
        worldspawn(&[]),
        mover(
            1,
            "lift",
            &[plain([128.0; 3], [192.0; 3]), plain([256.0; 3], [320.0; 3])],
        ),
    ]);
    // The brush entity and both its brushes match; each brush moves once.
    let bench = Bench::new(&before);
    ok(&bench.run(
        "move",
        &["--all", "bounds:100,100,100..400,400,400", "0,0,16"],
    ));
    let after = bench.text();
    assert!(after.contains("( 128 128 144 )"), "{after}");
    assert!(after.contains("( 256 256 272 )"), "{after}");
    assert!(!after.contains("( 128 128 160 )"), "moved twice: {after}");
}

/// O1 through a mirror: a brush whose brush entity moves, the entity
/// selected or mirrored, takes the entity's move only. In a three-instance
/// link of doors, the work holds the second door and its copies, and the
/// first door's brush and its copies; each door's brush moves once, with
/// its door. No selection holds a brush without its entity today, since
/// every term that matches a brush matches its entity, so the work is
/// built as `move` would build it.
#[test]
fn move_once_each_drops_a_brush_whose_entity_moves() {
    let door = |number: usize, group: &str, min: [f64; 3], max: [f64; 3]| {
        entity(
            number,
            &[("classname", "kinematic_mover"), ("_tb_group", group)],
            &[plain(min, max)],
        )
    };
    let linked = [("_tb_linked_group_id", "doors")];
    let text = map(&[
        worldspawn(&[plain([1024.0; 3], [1088.0; 3])]),
        group(1, "1", &linked),
        door(2, "1", [0.0; 3], [64.0; 3]),
        group(3, "2", &linked),
        door(4, "2", [256.0, 0.0, 0.0], [320.0, 64.0, 64.0]),
        group(5, "3", &linked),
        door(6, "3", [512.0, 0.0, 0.0], [576.0, 64.0, 64.0]),
    ]);
    let document = parse(&text);
    let index = Index::build(&document);
    let links = Links::of(&index.view, &Rc::new(Definitions::of(None)), |_| {
        String::new()
    });
    let view = &index.view;
    let doors: Vec<usize> = (0..view.entities.len())
        .filter(|&entity| view.entity(entity).classname() == "kinematic_mover")
        .collect();
    assert_eq!(doors.len(), 3);
    let brush_of = |door: usize| ObjectId::Brush(view.entities[door].brushes.start);
    let world = (0..view.brushes.len())
        .find(|&brush| view.brushes[brush].owner == Owner::World)
        .map(ObjectId::Brush)
        .expect("a world brush");
    let work = [
        ObjectId::Entity(doors[1]),
        ObjectId::Entity(doors[0]),
        ObjectId::Entity(doors[2]),
        brush_of(doors[0]),
        brush_of(doors[1]),
        brush_of(doors[2]),
        world,
    ]
    .map(|object| Work {
        object,
        motion: Motion::shift(DVec3::new(0.0, 8.0, 0.0)),
        copy: None,
    });
    let kept: Vec<ObjectId> = once_each(&index, &links, work.to_vec())
        .into_iter()
        .map(|held| held.object)
        .collect();
    assert_eq!(
        kept,
        [
            ObjectId::Entity(doors[1]),
            ObjectId::Entity(doors[0]),
            ObjectId::Entity(doors[2]),
            world,
        ]
    );
}

/// O1: `members:outer` selects the inner group and the light inside it; the
/// group's move takes the light, which moves once.
#[test]
fn move_group_with_its_member_selected_moves_the_member_once() {
    let before = map(&[
        worldspawn(&[]),
        entity(
            1,
            &[
                ("classname", "func_group"),
                ("_tb_type", "_tb_group"),
                ("_tb_name", "outer"),
                ("_tb_id", "1"),
            ],
            &[],
        ),
        group(2, "2", &[("_tb_group", "1")]),
        light(3, "0 0 64", &[("_tb_group", "2")]),
        light(4, "64 0 64", &[("_tb_group", "1")]),
    ]);
    let bench = Bench::new(&before);
    let output = bench.run("move", &["--all", "members:outer", "0,0,16", "--json"]);
    ok(&output);
    let after = bench.text();
    assert!(after.contains("\"origin\" \"0 0 80\""), "{after}");
    assert!(
        !after.contains("\"origin\" \"0 0 96\""),
        "moved twice: {after}"
    );
    assert!(after.contains("\"origin\" \"64 0 80\""), "{after}");
    // The inner group moved; the unselected outer one did not.
    assert_eq!(
        after
            .matches("\"_tb_transformation\" \"1 0 0 0 0 1 0 0 0 0 1 16 0 0 0 1\"")
            .count(),
        1,
        "{after}"
    );
    let report = json(&output);
    let mut olds: Vec<&str> = report["changed"]
        .as_array()
        .expect("changed")
        .iter()
        .map(|entry| entry["old"].as_str().expect("old"))
        .collect();
    let count = olds.len();
    olds.sort_unstable();
    olds.dedup();
    assert_eq!(olds.len(), count, "each object once: {report}");
}

/// O12: the lock test reaches a member inside a nested group.
#[test]
fn lock_group_with_a_member_at_depth_in_a_locked_region_refuses() {
    let before = map(&[
        worldspawn(&[]),
        region(1, "vault", &[plain([0.0; 3], [128.0; 3])]),
        group(2, "1", &[]),
        group(3, "2", &[("_tb_group", "1")]),
        light(4, "64 64 64", &[("_tb_group", "2")]),
        light(5, "512 0 64", &[("_tb_group", "1")]),
    ]);
    let bench = Bench::new(&before);
    refuses(&bench, &["group#1", "0,0,512"], &["locked region `vault`"]);
    let output = bench.run("remove", &["group#1"]);
    assert_eq!(output.code, 1, "{output:?}");
    assert_eq!(bench.text(), before, "remove wrote");
    assert!(
        output.stderr.contains("locked region `vault`"),
        "{}",
        output.stderr
    );

    // Forced, the member at depth is written and flagged.
    let output = bench.run("move", &["group#1", "0,0,512", "--force-lock"]);
    ok(&output);
    assert!(bench.text().contains("\"origin\" \"64 64 576\""));
    assert!(output.stdout.contains("vault"), "{output:?}");
    assert!(output.stdout.contains("--force-lock"), "{output:?}");
}

#[test]
fn move_refusals() {
    let before = map(&[
        worldspawn(&[plain([0.0; 3], [64.0; 3])]),
        light(1, "0 0 64", &[]),
    ]);
    let bench = Bench::new(&before);
    refuses(&bench, &["worldspawn", "8,0,0"], &["cannot move"]);
    let output = bench.run("move", &["light@0,0,64", "8,0"]);
    assert_eq!(output.code, 2, "{output:?}");
    let output = bench.run("move", &["0,0,8"]);
    assert_eq!(output.code, 2, "{output:?}");
    assert_eq!(bench.text(), before);
}

#[test]
fn lock_move_rows() {
    let before = map(&[
        worldspawn(&[plain([200.0; 3], [232.0; 3])]),
        region(1, "vault", &[plain([0.0; 3], [128.0; 3])]),
        light(2, "64 64 64", &[("label", "inside")]),
        light(3, "200 64 64", &[("label", "outside")]),
        group(4, "1", &[]),
        light(5, "96 96 96", &[("_tb_group", "1")]),
        mover(6, "hall", &[plain([128.0, 0.0, 0.0], [192.0, 64.0, 64.0])]),
    ]);
    let bench = Bench::new(&before);
    // Into and out of a locked region.
    refuses(
        &bench,
        &["label:outside", "-100,0,0"],
        &["locked region `vault`"],
    );
    refuses(
        &bench,
        &["label:inside", "100,0,0"],
        &["locked region `vault`"],
    );
    // Onto its face.
    refuses(&bench, &["label:outside", "-72,0,0"], &["vault"]);
    // A group holding a member inside.
    refuses(&bench, &["group#1", "512,0,0"], &["vault"]);
    // Its own brush, addressed as a brush, and its entity.
    refuses(
        &bench,
        &["brush[0,0,0..128,128,128]", "512,0,0"],
        &["belongs to locked region"],
    );
    refuses(
        &bench,
        &["region:vault", "512,0,0"],
        &["belongs to locked region"],
    );
    // Face contact and one unit outside move.
    ok(&bench.run("move", &["label:hall", "0,8,0"]));
    ok(&bench.run("move", &["label:outside", "-71,0,0"]));

    // `--force-lock` writes an inside edit and flags it; the region's own
    // objects still refuse.
    let output = bench.run("move", &["label:inside", "100,0,0", "--force-lock"]);
    ok(&output);
    assert!(output.stdout.contains("vault"), "{output:?}");
    let output = bench.run("move", &["region:vault", "8,0,0", "--force-lock"]);
    assert_eq!(output.code, 1, "{output:?}");
}

#[test]
fn move_refuses_a_vector_that_is_not_finite() {
    let before = map(&[worldspawn(&[]), light(1, "0 0 64", &[])]);
    let bench = Bench::new(&before);
    for vector in ["nan,0,0", "0,inf,0", "0,0,1e999"] {
        let output = bench.run("move", &["light@0,0,64", vector]);
        assert_eq!(output.code, 2, "{vector}: {output:?}");
        assert!(
            output.stderr.contains("finite"),
            "{vector}: {}",
            output.stderr
        );
        assert_eq!(bench.text(), before, "{vector} wrote");
    }
    let output = bench.run(
        "add",
        &["light", "--origin", "nan,0,0", "_falloff_range=256"],
    );
    assert_eq!(output.code, 2, "{output:?}");
    assert!(output.stderr.contains("finite"), "{}", output.stderr);
    assert_eq!(bench.text(), before);
}

#[test]
fn move_by_zero_writes_nothing_new() {
    // Text a reprint would change: a face's spacing, a `.0` in the
    // transformation and the origin.
    let faces = plain([0.0; 3], [64.0; 3]).replace("wall [", "wall  [");
    let before = map(&[
        worldspawn(&[faces]),
        group(
            1,
            "1",
            &[("_tb_transformation", "1 0 0 8.0 0 1 0 0 0 0 1 0 0 0 0 1")],
        ),
        light(2, "0 0 64.0", &[("_tb_group", "1")]),
    ]);
    let bench = Bench::new(&before);
    for selection in ["brush[0,0,0..64,64,64]", "group#1", "light@0,0,64"] {
        ok(&bench.run("move", &[selection, "0,0,0"]));
        assert_eq!(bench.text(), before, "{selection}");
    }
}

#[test]
fn move_back_to_identity_within_float_residue_drops_tb_transformation() {
    // 0.1 + 0.2 as a double, then a move by -0.3, leaves 5.55e-17.
    let before = map(&[
        worldspawn(&[]),
        group(
            1,
            "1",
            &[(
                "_tb_transformation",
                "1 0 0 0.30000000000000004 0 1 0 0 0 0 1 0 0 0 0 1",
            )],
        ),
        light(2, "0 0 64", &[("_tb_group", "1")]),
    ]);
    let bench = Bench::new(&before);
    ok(&bench.run("move", &["group#1", "-0.3,0,0"]));
    let after = bench.text();
    assert!(!after.contains("_tb_transformation"), "{after}");
}

#[test]
fn move_writes_tb_transformation_as_shortest_round_trip_numbers() {
    let before = map(&[
        worldspawn(&[]),
        group(1, "1", &[]),
        light(2, "0 0 64", &[("_tb_group", "1")]),
    ]);
    let bench = Bench::new(&before);
    ok(&bench.run("move", &["group#1", "0.1234567,0,0.00001"]));
    let after = bench.text();
    let written = "\"_tb_transformation\" \"1 0 0 0.1234567 0 1 0 0 0 0 1 1e-05 0 0 0 1\"";
    assert!(after.contains(written), "{after}");
}

#[test]
fn diff_absorbs_the_valve_rotation_turn_of_each_locked_move() {
    let text = map(&[worldspawn(&[plain([0.0; 3], [64.0; 3])])]);
    let root = tempfile::tempdir().expect("a temp dir");
    let path = root.path().join("maps/test.map");
    std::fs::create_dir_all(path.parent().expect("maps")).expect("maps");
    std::fs::write(&path, &text).expect("the map writes");
    let old = root.path().join("maps/old.map");
    std::fs::write(&old, &text).expect("the map writes");
    let mut bench = Bench::new(&text);
    bench.path = path.display().to_string();
    // Two moves: every Valve face's rotation turns twice.
    ok(&bench.run("move", &["brush[0,0,0..64,64,64]", "16,0,0"]));
    ok(&bench.run("move", &["brush[16,0,0..80,64,64]", "0,8,0"]));

    let report = diff(&old, &path);
    let changed = report["changed"].as_array().expect("changed");
    assert_eq!(changed.len(), 1, "{report}");
    let entry = changed[0].as_object().expect("an entry");
    let mut keys: Vec<&str> = entry.keys().map(String::as_str).collect();
    keys.sort();
    assert_eq!(keys, ["kind", "moved", "new", "old"], "{report}");
    assert_eq!(entry["new"], "brush[16,8,0..80,72,64]");
}

/// The box's +z face holding rotation `rotation`.
fn held_rotation(rotation: &str) -> String {
    map(&[worldspawn(&[cuboid([0.0; 3], [64.0; 3], ["wall"; 6])])]).replace(
        "wall [ 1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1",
        &format!("wall [ 1 0 0 0 ] [ 0 -1 0 0 ] {rotation} 1 1"),
    )
}

/// A Valve 220 face holding a rotation so far below 0 that TrenchBroom's
/// `normalize_degrees` never brings it into `[0, 360)`, so the editor's
/// texture lock would never return: `move` refuses, exit 1, naming the
/// face and how to clear it.
#[test]
fn move_refuses_a_rotation_trenchbroom_never_turns() {
    let before = held_rotation("-1e10");
    assert!(before.contains("-1e10"), "{before}");
    let bench = Bench::new(&before);
    refuses(
        &bench,
        &["brush[0,0,0..64,64,64]", "16,0,0"],
        &[
            "'brush[0,0,0..64,64,64]:+z': its rotation -10000000000 lies so far below 0 that \
             TrenchBroom never brings it into [0, 360)",
            "face set rotation=<angle>",
        ],
    );
}

/// A held rotation past the largest `f32`, `1e39`, which TrenchBroom
/// holds as `inf`: `move` refuses, exit 1, naming the face, saying the
/// rotation lies past the largest number, not below 0, and pointing at
/// `face align reset`, since `face set` would turn the axes by `inf`. The
/// face is found as read though the move re-sorts the brush's lines.
#[test]
fn move_refuses_a_rotation_past_the_largest_number() {
    let before = held_rotation("1e39");
    let bench = Bench::new(&before);
    refuses(
        &bench,
        &["brush[0,0,0..64,64,64]", "16,0,0"],
        &[
            "'brush[0,0,0..64,64,64]:+z': its rotation lies past the largest number \
             TrenchBroom can hold; give it one with face align reset first",
        ],
    );
    let output = bench.run("move", &["brush[0,0,0..64,64,64]", "16,0,0"]);
    assert!(!output.stderr.contains("below 0"), "{}", output.stderr);
    ok(&bench.run_face("align", &["brush[0,0,0..64,64,64]:+z", "reset"]));
    ok(&bench.run("move", &["brush[0,0,0..64,64,64]", "16,0,0"]));
}

/// The faces of a brush written out of TrenchBroom's plane order, so a
/// move re-sorts them: a face the move cannot write is still named as
/// read, with its own held rotation, not the face that held its line.
#[test]
fn move_names_an_unwritable_face_as_read_after_re_sorting() {
    let text = held_rotation("-1e10");
    let mut lines: Vec<&str> = text.lines().collect();
    let first = lines
        .iter()
        .position(|line| line.starts_with('('))
        .expect("a face line");
    lines[first..first + 6].reverse();
    let before = format!("{}\n", lines.join("\n"));
    // The +z face sits on line 2 as read; the move sorts it to line 3.
    let held = parse(&before).entities[0].brushes[0]
        .faces
        .iter()
        .position(|face| {
            face.source
                .text
                .as_deref()
                .is_some_and(|line| line.contains("-1e10"))
        });
    assert_eq!(held, Some(2), "{before}");
    let bench = Bench::new(&before);
    refuses(
        &bench,
        &["brush[0,0,0..64,64,64]", "16,0,0"],
        &["'brush[0,0,0..64,64,64]:+z': its rotation -10000000000 lies so far below 0"],
    );
}

// Regression: an unwritable face was found as the first read face within
// the normal tolerance, so a creased roof's second face was named as the
// first, and read the first's held rotation.
/// A box whose roof creases at x 32: flat, then a face tilted 1/64 over 32
/// units, its normal some 4.9e-4 radians off the flat one's, a pair the
/// solid test accepts. The tilted face holds a rotation past the largest
/// `f32`; a move refuses naming it, with its own advice, not the flat face
/// written before it. The move along x keeps the flat face's plane, so the
/// tilted face matches no read plane and is found by its closest normal.
#[test]
fn move_names_the_closest_of_two_near_parallel_faces() {
    let tilted = "( 32 0 64 ) ( 32 64 64 ) ( 64 0 63.984375 ) wall [ 1 0 0 0 ] [ 0 -1 0 0 ] \
                  1e39 1 1\n";
    let brush = format!("{}{tilted}", cuboid([0.0; 3], [64.0; 3], ["wall"; 6]));
    let before = map(&[worldspawn(&[brush])]);
    let flat = before
        .find("( 64 64 64 ) ( 64 65 64 )")
        .expect("the flat roof");
    assert!(
        flat < before.find(tilted).expect("the tilted roof"),
        "{before}"
    );
    let bench = Bench::new(&before);
    let output = bench.run("move", &["brush[0,0,0..64,64,64]", "16,0,0"]);
    assert_eq!(output.code, 1, "{output:?}");
    assert_eq!(bench.text(), before);
    assert!(
        output.stderr.contains(
            "'brush[0,0,0..64,64,64]:(0.0005,0,1)': its rotation lies past the largest \
                       number TrenchBroom can hold; give it one with face align reset first"
        ),
        "{}",
        output.stderr
    );
    assert!(!output.stderr.contains(":+z'"), "{}", output.stderr);
}
