//! Face edits carried into linked groups, as a caller sees them: the edit
//! lands in every instance with its texture projected as the edited face's,
//! the instances stay copies, and the report counts and flags each copy.
//! `retexture` drives most cases; `face set` and `face align` join the
//! cases of [`face_edits_carry_into_turned_and_mirrored_instances`] and the
//! relative and whole-face carries.
//!
//! See: context/lib/testing_guide.md

use std::path::Path;

use glam::DVec3;

use super::linked_tests::proves;
use super::moves_tests::write_png;
use super::tests::{Bench, changed_lines, json};
use crate::map::document::{Document, Face, SurfaceField};
use crate::map::geometry::{Hull, Plane};
use crate::map::output::Output;
use crate::map::test_maps::{
    cuboid, entity, host_path, map, parse, placed_cuboid, plain, worldspawn,
};

/// The textures every case's content tree holds, each 64 texels square.
const TEXTURES: [&str; 4] = ["stone/a", "stone/mark", "stone/b", "stone/c"];
const SIZE: f64 = 64.0;

/// A quarter turn about z, then 512 along x.
const TURNED: &str = "0 -1 0 512 1 0 0 0 0 0 1 0 0 0 0 1";
/// Mirrored across x, then -512 along x.
const MIRRORED: &str = "-1 0 0 -512 0 1 0 0 0 0 1 0 0 0 0 1";

fn turned(p: DVec3) -> DVec3 {
    DVec3::new(512.0 - p.y, p.x, p.z)
}

fn mirrored(p: DVec3) -> DVec3 {
    DVec3::new(-512.0 - p.x, p.y, p.z)
}

/// The source instance's marked face, and each copy's, as `(lowest corner
/// of its brush, outward normal)`.
const SOURCE: (DVec3, DVec3) = (DVec3::ZERO, DVec3::Y);
const IN_TURNED: (DVec3, DVec3) = (DVec3::new(480.0, 0.0, 0.0), DVec3::NEG_X);
const IN_MIRRORED: (DVec3, DVec3) = (DVec3::new(-576.0, 0.0, 0.0), DVec3::Y);
const SOURCE_FACE: &str = "brush[0,0,0..64,32,16]:+y";
const TURNED_FACE: &str = "brush[480,0,0..512,64,16]:-x";
const MIRRORED_FACE: &str = "brush[-576,0,0..-512,32,16]:+y";

/// One instance of link `room`: a group holding one brush.
fn instance(number: usize, id: &str, placement: Option<&str>, brush: String) -> String {
    let mut keys = vec![
        ("classname", "func_group"),
        ("_tb_type", "_tb_group"),
        ("_tb_name", "room"),
        ("_tb_id", id),
        ("_tb_linked_group_id", "room"),
    ];
    if let Some(placement) = placement {
        keys.push(("_tb_transformation", placement));
    }
    entity(number, &keys, &[brush])
}

/// The source instance's brush: a 64 x 32 x 16 box at the origin, its +y
/// face `stone/mark` at offsets 8.5, 4 and scales 0.5, 2, every other face
/// `stone/a`.
fn source_brush() -> String {
    cuboid(
        [0.0; 3],
        [64.0, 32.0, 16.0],
        [
            "stone/a",
            "stone/a",
            "stone/a",
            "stone/a",
            "stone/mark",
            "stone/a",
        ],
    )
    .replace(
        "stone/mark [ -1 0 0 0 ] [ 0 0 -1 0 ] 0 1 1",
        "stone/mark [ -1 0 0 8.5 ] [ 0 0 -1 4 ] 0 0.5 2",
    )
}

/// Link `room` in three instances, as Valve 220 with exact axes: the source
/// at the origin; a quarter turn about z moved to x 512, whose -x face is
/// the marked one; and mirrored across x to x -512. The copies hold
/// TrenchBroom's default alignment for each face, not the source's carried,
/// so a carry replaces their marked faces whole.
fn rooms() -> String {
    let mut marked = ["stone/a"; 6];
    marked[0] = "stone/mark";
    let mut mirrored_marks = ["stone/a"; 6];
    mirrored_marks[4] = "stone/mark";
    map(&[
        worldspawn(&[]),
        instance(1, "1", None, source_brush()),
        instance(
            2,
            "2",
            Some(TURNED),
            cuboid([480.0, 0.0, 0.0], [512.0, 64.0, 16.0], marked),
        ),
        instance(
            3,
            "3",
            Some(MIRRORED),
            cuboid([-576.0, 0.0, 0.0], [-512.0, 32.0, 16.0], mirrored_marks),
        ),
    ])
}

/// `text` as the map of a mod whose `textures/` holds `textures`, 64 texels
/// square, so `diff`'s texture rule sizes them. The folder lives as long as
/// the bench.
pub(super) fn in_mod(text: &str, textures: &[&str]) -> (tempfile::TempDir, Bench) {
    let root = tempfile::tempdir().expect("a temp dir");
    for texture in textures {
        write_png(&root.path().join(format!("textures/{texture}.png")), 64, 64);
    }
    let path = root.path().join("maps/test.map");
    std::fs::create_dir_all(path.parent().expect("maps")).expect("maps");
    std::fs::write(&path, text).expect("the map writes");
    let mut bench = Bench::new(text);
    bench.path = path.display().to_string();
    (root, bench)
}

fn ok(output: &Output) {
    assert_eq!(output.code, 0, "{output:?}");
}

fn refuses(bench: &Bench, args: &[&str], says: &[&str]) -> Output {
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
    output
}

fn notes(output: &Output) -> Vec<String> {
    strings(&json(output)["notes"])
}

fn warnings(output: &Output) -> Vec<String> {
    strings(&json(output)["warnings"])
}

fn strings(list: &serde_json::Value) -> Vec<String> {
    list.as_array()
        .expect("a list")
        .iter()
        .map(|held| held.as_str().expect("a string").to_string())
        .collect()
}

/// The report's per-old-name counts, as `(name, faces)`.
fn counts(output: &Output) -> Vec<(String, u64)> {
    json(output)["retextured"]["from"]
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

/// The face of the brush whose lowest corner is `at.0` with outward normal
/// `at.1`, and its polygon.
fn face_at(document: &Document, at: (DVec3, DVec3)) -> (Face, Vec<DVec3>) {
    let (corner, normal) = at;
    for brush in document.entities.iter().flat_map(|entity| &entity.brushes) {
        let planes: Vec<Option<Plane>> = brush
            .faces
            .iter()
            .map(|face| Plane::from_points(&face.points))
            .collect();
        let Some(hull) = Hull::of(&planes) else {
            continue;
        };
        let lowest = hull
            .faces
            .iter()
            .flat_map(|face| &face.polygon)
            .fold(DVec3::splat(f64::INFINITY), |low, &point| low.min(point));
        if lowest.distance(corner) > 1e-6 {
            continue;
        }
        if let Some(face) = hull
            .faces
            .iter()
            .find(|face| face.plane.normal.distance(normal) < 1e-6)
        {
            return (brush.faces[face.line].clone(), face.polygon.clone());
        }
    }
    panic!("no face at {corner} facing {normal}");
}

fn number(face: &Face, at: usize) -> f64 {
    match &face.surface.fields[at] {
        SurfaceField::Number(value) => *value,
        other => panic!("field {at} is {other:?}"),
    }
}

/// A Valve 220 face's texture coordinate at `point`, offsets included, as
/// TrenchBroom computes it: along each axis over its scale, plus its
/// offset.
fn texture_coordinate(face: &Face, point: DVec3) -> [f64; 2] {
    let axis = |at: usize| DVec3::new(number(face, at), number(face, at + 1), number(face, at + 2));
    [
        point.dot(axis(1)) / number(face, 13) + number(face, 4),
        point.dot(axis(7)) / number(face, 14) + number(face, 10),
    ]
}

/// A face's two offsets.
fn offsets(text: &str, at: (DVec3, DVec3)) -> [f64; 2] {
    let (face, _) = face_at(&parse(text), at);
    [number(&face, 4), number(&face, 10)]
}

/// Every vertex of the source face, carried by `motion`, is a vertex of
/// the copy's face, where it has the same texture coordinate modulo the
/// texture's size, within the precision the face line is written at
/// (offsets in `f32`, those within 0.001 of 0 snapped to it), and both
/// faces hold `texture`.
fn assert_projection_carried(
    text: &str,
    texture: &str,
    copy: (DVec3, DVec3),
    motion: impl Fn(DVec3) -> DVec3,
) {
    let document = parse(text);
    let (source, polygon) = face_at(&document, SOURCE);
    let (carried, copy_polygon) = face_at(&document, copy);
    assert_eq!(source.surface.texture, texture);
    assert_eq!(carried.surface.texture, texture);
    for vertex in polygon {
        let moved = motion(vertex);
        assert!(
            copy_polygon
                .iter()
                .any(|corner| corner.distance(moved) < 1e-6),
            "{moved} is no vertex of the copy's face {copy_polygon:?}"
        );
        let want = texture_coordinate(&source, vertex);
        let got = texture_coordinate(&carried, moved);
        for axis in 0..2 {
            let gap = got[axis] - want[axis];
            let off = gap - SIZE * (gap / SIZE).round();
            assert!(
                off.abs() < 2e-3,
                "axis {axis} at {vertex}: {} against {} ({off})",
                got[axis],
                want[axis]
            );
        }
    }
}

/// One face verb's run on [`SOURCE_FACE`], the texture the face holds after
/// it, and the offsets every instance's face holds where the run writes
/// them exactly. A Valve 220 rotation turns the axes by an `f32` angle a
/// hair off a quarter, so the copies' offsets land a hair off too, and only
/// the projection is checked.
struct Case {
    verb: &'static str,
    run: fn(&Bench) -> Output,
    texture: &'static str,
    offsets: Option<[f64; 2]>,
}

/// An edit to one face of the source instance lands in
/// the quarter-turned and the mirrored instance too. Every vertex of each
/// copy's face has the texture coordinate of the matching vertex of the
/// edited face, modulo texture size, and the instances still prove copies.
#[test]
fn face_edits_carry_into_turned_and_mirrored_instances() {
    let cases = [
        Case {
            verb: "retexture",
            run: |bench| bench.run("retexture", &[SOURCE_FACE, "stone/b", "--json"]),
            texture: "stone/b",
            offsets: Some([8.5, 4.0]),
        },
        Case {
            verb: "face set offset scale",
            run: |bench| {
                bench.run_face("set", &[SOURCE_FACE, "offset+=16,0", "scale=2,1", "--json"])
            },
            texture: "stone/mark",
            offsets: Some([24.5, 4.0]),
        },
        Case {
            verb: "face set rotation",
            run: |bench| bench.run_face("set", &[SOURCE_FACE, "rotation+=90", "--json"]),
            texture: "stone/mark",
            offsets: None,
        },
        Case {
            verb: "face align reset",
            run: |bench| bench.run_face("align", &[SOURCE_FACE, "reset", "--json"]),
            texture: "stone/mark",
            offsets: Some([0.0, 0.0]),
        },
        Case {
            verb: "face align fit",
            run: |bench| bench.run_face("align", &[SOURCE_FACE, "fit", "2,1", "--json"]),
            texture: "stone/mark",
            offsets: Some([8.5, 4.0]),
        },
    ];
    for Case {
        verb,
        run,
        texture,
        offsets: written,
    } in cases
    {
        let (_root, bench) = in_mod(&rooms(), &TEXTURES);
        let output = run(&bench);
        ok(&output);
        let after = bench.text();
        assert!(proves(&after), "{verb}: {after}");
        assert_projection_carried(&after, texture, IN_TURNED, turned);
        assert_projection_carried(&after, texture, IN_MIRRORED, mirrored);
        // The offsets the carry writes, by hand: the turned copy's axes are
        // the source's turned, and the face centre's texel stays.
        if let Some(written) = written {
            for at in [SOURCE, IN_TURNED, IN_MIRRORED] {
                assert_eq!(offsets(&after, at), written, "{verb}");
            }
        }
        // Each copy held TrenchBroom's default alignment, not the source's
        // carried, so it takes the whole carried face and the report says
        // so.
        let flagged = notes(&output);
        for copy in [TURNED_FACE, MIRRORED_FACE] {
            assert!(
                flagged.iter().any(|note| note.contains(copy)
                    && note.contains("drew its texture differently from")
                    && note.contains(SOURCE_FACE)),
                "{verb}: {flagged:?}"
            );
        }
    }
}

/// A selection reaching the same faces in
/// two instances edits each once, in the first instance in file order, and
/// carries it into every instance; the report counts each face once.
#[test]
fn relative_face_op_applies_once_across_instances() {
    let before = rooms();
    let (_root, bench) = in_mod(&before, &TEXTURES);
    // The source and the turned instance's brushes, not the mirrored one's.
    let output = bench.run(
        "retexture",
        &[
            "kind:brush",
            "bounds:-8,-8,-8..520,72,24",
            "--all",
            "stone/b",
            "--json",
        ],
    );
    ok(&output);
    assert_eq!(
        json(&output)["retextured"]["faces"],
        18,
        "{}",
        output.stdout
    );
    assert_eq!(
        counts(&output),
        vec![("stone/a".to_string(), 15), ("stone/mark".to_string(), 3)]
    );
    let after = bench.text();
    assert_eq!(changed_lines(&before, &after).len(), 18);
    // The source is the first instance in file order, though the turned
    // copy was selected too: its line keeps every byte but the name, and
    // only the copies are flagged.
    assert!(
        after.contains("stone/b [ -1 0 0 8.5 ] [ 0 0 -1 4 ] 0 0.5 2"),
        "{after}"
    );
    for note in notes(&output) {
        let (copy, _) = note.split_once(": ").expect("a descriptor");
        assert!(!copy.contains("0,0,0..64,32,16"), "{note}");
    }
    assert_projection_carried(&after, "stone/b", IN_TURNED, turned);

    // `face set offset+=16,0` on the marked face of the same two instances:
    // the source shifts by 16 once, and every instance takes its result.
    let (_root, bench) = in_mod(&before, &TEXTURES);
    let output = bench.run_face(
        "set",
        &[
            "kind:face",
            "texture:stone/mark",
            "bounds:-8,-8,-8..520,72,24",
            "--all",
            "offset+=16,0",
            "--json",
        ],
    );
    ok(&output);
    assert_eq!(json(&output)["realigned"]["faces"], 3, "{}", output.stdout);
    let after = bench.text();
    for at in [SOURCE, IN_TURNED, IN_MIRRORED] {
        assert_eq!(offsets(&after, at), [24.5, 4.0], "{at:?}");
    }
    assert_projection_carried(&after, "stone/mark", IN_TURNED, turned);
}

/// The face line in `text` starting with `points` and naming `texture`.
fn line_starting(text: &str, points: &str, texture: &str) -> String {
    text.lines()
        .find(|line| line.starts_with(points) && line.contains(&format!(" {texture} ")))
        .unwrap_or_else(|| panic!("no {texture} line at {points}: {text}"))
        .to_string()
}

/// `line` with its u offset, the 21st word, replaced by `offset`.
fn with_u_offset(line: &str, offset: &str) -> String {
    let mut words: Vec<&str> = line.split(' ').collect();
    words[20] = offset;
    words.join(" ")
}

/// A copy that holds the source's
/// face carried keeps its own text and changes only in the name, its
/// numbers compared within one `f32` step; a copy that drew its texture
/// differently takes the whole carried face and is flagged; one that drew it
/// the same from other numbers takes it unflagged.
#[test]
fn carry_replaces_a_differing_copy_and_flags_it() {
    let (_root, bench) = in_mod(&rooms(), &TEXTURES);
    ok(&bench.run("retexture", &[SOURCE_FACE, "stone/b"]));
    let carried = bench.text();

    // Both copies now hold the carried face: a second edit changes only
    // the name on each, and flags none.
    let output = bench.run("retexture", &[SOURCE_FACE, "stone/c", "--json"]);
    ok(&output);
    assert!(notes(&output).is_empty(), "{:?}", notes(&output));
    let again = bench.text();
    let changed = changed_lines(&carried, &again);
    assert_eq!(changed.len(), 3, "{changed:?}");
    for (old, new) in &changed {
        assert_eq!(*new, old.replacen(" stone/b ", " stone/c ", 1));
    }

    // The turned copy's u offset, written 8.5000001: within one `f32` step
    // of the carried 8.5, so it agrees and keeps that text. The mirrored
    // copy's moved a texel: it differed, and takes the carried face.
    let turned_line = line_starting(&again, "( 480 0 0 )", "stone/c");
    let mirrored_line = line_starting(&again, "( -512 32 16 )", "stone/c");
    let respelled = with_u_offset(&turned_line, "8.5000001");
    let shifted = with_u_offset(&mirrored_line, "9.5");
    bench.replace(
        &again
            .replace(&turned_line, &respelled)
            .replace(&mirrored_line, &shifted),
    );
    let output = bench.run("retexture", &[SOURCE_FACE, "stone/b", "--json"]);
    ok(&output);
    let after = bench.text();
    assert!(
        after.contains(&respelled.replacen(" stone/c ", " stone/b ", 1)),
        "{after}"
    );
    assert!(
        after.contains(&mirrored_line.replacen(" stone/c ", " stone/b ", 1)),
        "the mirrored copy takes the carried face: {after}"
    );
    let flagged = notes(&output);
    assert_eq!(flagged.len(), 1, "{flagged:?}");
    assert!(flagged[0].contains(MIRRORED_FACE), "{flagged:?}");
    assert!(proves(&after));

    // `face set scale=2,2` where the turned copy's rotation field differed
    // from the carried source's, its axes the same: a Valve 220 face draws
    // nothing from the field, so that copy takes the whole carried face
    // unflagged; the agreeing mirrored copy changes only in its scales.
    let turned_line = line_starting(&after, "( 480 0 0 )", "stone/b");
    let mut words: Vec<&str> = turned_line.split(' ').collect();
    words[28] = "180";
    bench.replace(&after.replace(&turned_line, &words.join(" ")));
    let mirrored_line = line_starting(&after, "( -512 32 16 )", "stone/b");
    let output = bench.run_face("set", &[SOURCE_FACE, "scale=2,2", "--json"]);
    ok(&output);
    let scaled = bench.text();
    let mut words: Vec<&str> = mirrored_line.split(' ').collect();
    assert_eq!(words[29..], ["0.5", "2"], "{mirrored_line}");
    words.splice(29.., ["2", "2"]);
    assert!(scaled.contains(&words.join(" ")), "{scaled}");
    assert!(notes(&output).is_empty(), "{:?}", notes(&output));
    let turned_now = line_starting(&scaled, "( 480 0 0 )", "stone/b");
    assert_eq!(
        turned_now.split(' ').nth(28),
        turned_line.split(' ').nth(28)
    );
    assert_projection_carried(&scaled, "stone/b", IN_TURNED, turned);
    assert!(proves(&scaled));
}

/// A copy holding its rotation a turn away from the carried one, `-90`
/// where the carry writes `270`, draws the same: it agrees, keeps its
/// rotation text, and is not flagged.
#[test]
fn carry_compares_rotations_modulo_a_turn() {
    let (_root, bench) = in_mod(&rooms(), &TEXTURES);
    ok(&bench.run("retexture", &[SOURCE_FACE, "stone/b"]));
    let carried = bench.text();
    let turned_line = line_starting(&carried, "( 480 0 0 )", "stone/b");
    let mut words: Vec<&str> = turned_line.split(' ').collect();
    let rotation: f64 = words[28].parse().expect("a rotation");
    let a_turn_away = format!("{}", rotation - 360.0);
    words[28] = &a_turn_away;
    let respelled = words.join(" ");
    bench.replace(&carried.replace(&turned_line, &respelled));

    let output = bench.run_face("set", &[SOURCE_FACE, "scale=2,2", "--json"]);
    ok(&output);
    assert!(notes(&output).is_empty(), "{:?}", notes(&output));
    let scaled = bench.text();
    let turned_now = line_starting(&scaled, "( 480 0 0 )", "stone/b");
    assert_eq!(turned_now.split(' ').nth(28), Some(a_turn_away.as_str()));
    assert!(proves(&scaled));
}

/// A face edit that leaves the selected face as it is still carries it into
/// copies that differed, and its note says the copies were synced; once
/// they hold it, the same edit changes nothing and says only that the
/// face was left.
#[test]
fn unchanged_source_notes_its_synced_copies() {
    let (_root, bench) = in_mod(&rooms(), &TEXTURES);
    let output = bench.run_face("set", &[SOURCE_FACE, "offset=8.5,4", "--json"]);
    ok(&output);
    let held = "1 selected face already holds that alignment; left as it is";
    assert!(
        notes(&output).contains(&format!("{held}; its linked copies were synced")),
        "{:?}",
        notes(&output)
    );
    let synced = bench.text();
    assert!(proves(&synced));

    let output = bench.run_face("set", &[SOURCE_FACE, "offset=8.5,4", "--json"]);
    ok(&output);
    assert_eq!(notes(&output), vec![held.to_string()]);
    assert_eq!(bench.text(), synced);
}

/// A face edit in a link whose instances are not proved
/// copies refuses and names the link; so does one in a nested link.
#[test]
fn face_edit_unproved_link_refuses() {
    // The mirrored instance's brush is taller: no motion carries it onto
    // the source's.
    let unproved = rooms().replace("( -512 32 16 )", "( -512 32 24 )");
    let (_root, bench) = in_mod(&unproved, &TEXTURES);
    refuses(
        &bench,
        &[SOURCE_FACE, "stone/b"],
        &["`link:room` are not proved copies"],
    );

    let group = |number: usize, id: &str, link: &str, parent: Option<&str>, min: f64| {
        let mut keys = vec![
            ("classname", "func_group"),
            ("_tb_type", "_tb_group"),
            ("_tb_name", link),
            ("_tb_id", id),
            ("_tb_linked_group_id", link),
        ];
        if let Some(parent) = parent {
            keys.push(("_tb_group", parent));
        }
        entity(
            number,
            &keys,
            &[plain([min, 0.0, 0.0], [min + 32.0, 32.0, 32.0])],
        )
    };
    let nested = map(&[
        worldspawn(&[]),
        group(1, "1", "outer", None, 0.0),
        group(2, "2", "inner", Some("1"), 64.0),
        group(3, "3", "outer", None, 256.0),
        group(4, "4", "inner", Some("3"), 320.0),
    ]);
    let (_root, bench) = in_mod(&nested, &TEXTURES);
    refuses(
        &bench,
        &["brush[64,0,0..96,32,32]:+z", "stone/b"],
        &["`link:inner` nests"],
    );
}

/// An edit in an unlocked instance whose
/// copy lies in a locked region refuses, naming the copy and the region;
/// with `--force-lock` it lands in every instance and flags the copy.
#[test]
fn face_edit_copy_in_locked_region() {
    let gate = entity(
        4,
        &[
            ("classname", "map_region"),
            ("name", "gate"),
            ("locked", "1"),
        ],
        &[plain([400.0, -10.0, -10.0], [600.0, 100.0, 100.0])],
    );
    let (_root, bench) = in_mod(&format!("{}{gate}", rooms()), &TEXTURES);
    refuses(
        &bench,
        &[SOURCE_FACE, "stone/b"],
        &["brush[480,0,0..512,64,16]", "locked region `gate`"],
    );

    let output = bench.run(
        "retexture",
        &[SOURCE_FACE, "stone/b", "--force-lock", "--json"],
    );
    ok(&output);
    assert_eq!(json(&output)["retextured"]["faces"], 3, "{}", output.stdout);
    assert!(
        notes(&output)
            .iter()
            .any(|note| note.contains("brush[480,0,0..512,64,16]")
                && note.contains("changed inside locked region `gate` (--force-lock)")),
        "{:?}",
        notes(&output)
    );
    assert_eq!(bench.text().matches(" stone/b ").count(), 3);
}

/// A dry run of one face in a
/// three-instance link counts three faces under its old name.
#[test]
fn retexture_dry_run_counts_carried_faces() {
    let before = rooms();
    let (_root, bench) = in_mod(&before, &TEXTURES);
    let output = bench.run("retexture", &[SOURCE_FACE, "stone/b", "--dry-run"]);
    ok(&output);
    assert_eq!(bench.text(), before);
    for line in ["retextured 3 faces to stone/b:", "     3  stone/mark"] {
        assert!(
            output.stdout.contains(line),
            "`{line}` in {}",
            output.stdout
        );
    }
}

/// Turned 30° about z, then 512 along x.
fn thirty_degrees(p: DVec3) -> DVec3 {
    let (sin, cos) = 30f64.to_radians().sin_cos();
    DVec3::new(p.x * cos - p.y * sin + 512.0, p.x * sin + p.y * cos, p.z)
}

/// The Valve half: a face edit carried
/// into an instance turned 30° about the vertical keeps the projection.
#[test]
fn valve_carry_at_30_degrees_keeps_uvs() {
    let copy = placed_cuboid(
        [0.0; 3],
        [64.0, 32.0, 16.0],
        [
            "stone/a",
            "stone/a",
            "stone/a",
            "stone/a",
            "stone/mark",
            "stone/a",
        ],
        thirty_degrees,
    );
    let text = map(&[
        worldspawn(&[]),
        instance(1, "1", None, source_brush()),
        instance(2, "2", None, copy),
    ]);
    let (_root, bench) = in_mod(&text, &TEXTURES);
    let output = bench.run("retexture", &[SOURCE_FACE, "stone/b", "--json"]);
    ok(&output);
    assert_eq!(json(&output)["retextured"]["faces"], 2, "{}", output.stdout);
    let after = bench.text();
    assert!(proves(&after), "{after}");
    let corner = [
        DVec3::ZERO,
        DVec3::new(64.0, 0.0, 0.0),
        DVec3::new(0.0, 32.0, 0.0),
        DVec3::new(64.0, 32.0, 0.0),
    ]
    .map(thirty_degrees)
    .into_iter()
    .fold(DVec3::splat(f64::INFINITY), DVec3::min);
    let normal = thirty_degrees(DVec3::Y) - thirty_degrees(DVec3::ZERO);
    assert_projection_carried(&after, "stone/b", (corner, normal), thirty_degrees);
}

/// A carry by a texture not found warns, naming the
/// texture, and wraps the copies' offsets by 1 where a 64-texel texture
/// keeps 8.5 and 4; `move` of a face whose texture is not found warns the
/// same way and writes what shipped `move` writes.
#[test]
fn unfound_texture_carry_and_move_warn() {
    let (_root, bench) = in_mod(&rooms(), &TEXTURES);
    let output = bench.run("retexture", &[SOURCE_FACE, "stone/missing", "--json"]);
    ok(&output);
    let warning = "texture `stone/missing` is not found under the map's textures folder, so its offsets \
         wrap by 1";
    assert!(
        warnings(&output).iter().any(|held| held == warning),
        "{output:?}"
    );
    assert_eq!(
        output.stderr.matches(warning).count(),
        1,
        "{}",
        output.stderr
    );
    let after = bench.text();
    assert_eq!(offsets(&after, IN_TURNED), [0.5, 0.0]);
    assert_eq!(offsets(&after, IN_MIRRORED), [0.5, 0.0]);

    // `move` by 8.5 along x: the +z face's u offset shifts by -8.5, wrapped
    // by one texel to -0.5 as shipped `move` wrote it, and by 64 to -8.5.
    let floor = map(&[worldspawn(&[plain([0.0; 3], [64.0; 3])])]);
    let moved_top = |offset: &str| format!("wall [ 1 0 0 {offset} ] [ 0 -1 0 0 ] 270 1 1");
    let (_root, bench) = in_mod(&floor, &[]);
    let output = bench.run("move", &["brush[0,0,0..64,64,64]", "8.5,0,0", "--json"]);
    ok(&output);
    let warning =
        "texture `wall` is not found under the map's textures folder, so its offsets wrap by 1";
    assert_eq!(warnings(&output), vec![warning.to_string()]);
    assert!(
        bench.text().contains(&moved_top("-0.5")),
        "{}",
        bench.text()
    );

    let (_root, bench) = in_mod(&floor, &["wall"]);
    let output = bench.run("move", &["brush[0,0,0..64,64,64]", "8.5,0,0", "--json"]);
    ok(&output);
    assert!(warnings(&output).is_empty(), "{output:?}");
    assert!(
        bench.text().contains(&moved_top("-8.5")),
        "{}",
        bench.text()
    );
}

/// A carry by a texture whose PNG is found
/// but cannot be read warns, naming the file, and wraps by 1; `show` on
/// the face says the PNG cannot be read, names it, and prints no texel
/// numbers.
#[test]
fn unreadable_png_show_and_carry() {
    let (root, bench) = in_mod(&rooms(), &TEXTURES);
    let torn = host_path(root.path(), "textures/stone/torn.png");
    std::fs::write(&torn, b"\x89PNG\r\n\x1a\n torn after the signature").expect("a file");
    let output = bench.run("retexture", &[SOURCE_FACE, "stone/torn", "--json"]);
    ok(&output);
    let warning = format!(
        "texture `stone/torn`: {} cannot be read as a PNG, so its offsets wrap by 1",
        torn.display()
    );
    assert!(warnings(&output).contains(&warning), "{output:?}");
    // Found, so no "not under the textures folder" warning for the name.
    assert!(!output.stderr.contains("is not under"), "{}", output.stderr);
    let after = bench.text();
    assert_eq!(offsets(&after, IN_TURNED), [0.5, 0.0]);
    assert_eq!(offsets(&after, IN_MIRRORED), [0.5, 0.0]);

    let shown = bench.run("show", &[SOURCE_FACE, "--json"]);
    ok(&shown);
    let alignment = &json(&shown)["objects"][0]["alignment"];
    assert_eq!(alignment["texture"], "unreadable", "{alignment}");
    assert_eq!(alignment["png"], torn.display().to_string(), "{alignment}");
    for field in ["size", "texels_per_unit", "repeats"] {
        assert!(alignment[field].is_null(), "{field}: {alignment}");
    }
    let text = bench.run("show", &[SOURCE_FACE]).stdout;
    assert!(
        text.contains(&format!(
            "  texture: unreadable\n  png: {}\n  size: none\n",
            torn.display()
        )) && text.contains("  texels_per_unit: none\n  repeats: none\n"),
        "{text}"
    );
}

/// A copy that holds a face carried from another instance agrees with that
/// face carried back, though a Valve 220 offset is computed at the
/// magnitude of the texture coordinates, far above the offset's own: after
/// a carry into an instance turned 30°, an edit to that instance's face
/// changes only the name on the first instance's face, and flags nothing.
#[test]
fn carry_back_from_a_30_degree_copy_agrees() {
    let source = source_brush().replace(
        "stone/mark [ -1 0 0 8.5 ] [ 0 0 -1 4 ] 0 0.5 2",
        "stone/mark [ -1 0 0 8.3 ] [ 0 0 -1 4.1 ] 0 0.3 0.7",
    );
    let copy = placed_cuboid(
        [0.0; 3],
        [64.0, 32.0, 16.0],
        [
            "stone/a",
            "stone/a",
            "stone/a",
            "stone/a",
            "stone/mark",
            "stone/a",
        ],
        thirty_degrees,
    );
    let text = map(&[
        worldspawn(&[]),
        instance(1, "1", None, source),
        instance(2, "2", None, copy),
    ]);
    let (_root, bench) = in_mod(&text, &TEXTURES);
    ok(&bench.run("retexture", &[SOURCE_FACE, "stone/b"]));
    let carried = bench.text();

    let in_copy = "bounds:300,-200,-100..800,400,200";
    let output = bench.run(
        "retexture",
        &["kind:face", "texture:stone/b", in_copy, "stone/c", "--json"],
    );
    ok(&output);
    assert_eq!(json(&output)["retextured"]["faces"], 2, "{}", output.stdout);
    assert!(notes(&output).is_empty(), "{:?}", notes(&output));
    let after = bench.text();
    let changed = changed_lines(&carried, &after);
    assert_eq!(changed.len(), 2, "{changed:?}");
    for (old, new) in &changed {
        assert_eq!(*new, old.replacen(" stone/b ", " stone/c ", 1));
    }
    assert!(proves(&after), "{after}");

    // The copy's u offset a hundredth of a texel off what the carry writes:
    // more than a step of the offset, under one of the texture coordinates
    // at the copy's centre, about 1600 texels from 0. It agrees, and keeps
    // that text.
    let copy_line = line_starting(&after, "( 551.4256258422041 ", "stone/c");
    let offset: f64 = copy_line
        .split(' ')
        .nth(20)
        .expect("a u offset")
        .parse()
        .expect("a number");
    let nudged = with_u_offset(&copy_line, &format!("{}", offset + 1e-4));
    bench.replace(&after.replace(&copy_line, &nudged));
    let output = bench.run("retexture", &[SOURCE_FACE, "stone/b", "--json"]);
    ok(&output);
    assert!(notes(&output).is_empty(), "{:?}", notes(&output));
    assert!(
        bench
            .text()
            .contains(&nudged.replacen(" stone/c ", " stone/b ", 1)),
        "{}",
        bench.text()
    );
}

/// Turned `degrees` about z, then 512 along x per 30°.
fn turned_by(degrees: f64, p: DVec3) -> DVec3 {
    let (sin, cos) = degrees.to_radians().sin_cos();
    DVec3::new(
        p.x * cos - p.y * sin + 512.0 * degrees / 30.0,
        p.x * sin + p.y * cos,
        p.z,
    )
}

/// Link `room`, instances turned 0°, 30° and 60°, each a 64 x 32 x 16 box
/// whose +y face is `stone/mark` at TrenchBroom's default alignment.
fn rooms_by_thirty() -> String {
    let marked = [
        "stone/a",
        "stone/a",
        "stone/a",
        "stone/a",
        "stone/mark",
        "stone/a",
    ];
    let room = |number: usize, degrees: f64| {
        let brush = placed_cuboid([0.0; 3], [64.0, 32.0, 16.0], marked, |p| {
            turned_by(degrees, p)
        });
        instance(number, &number.to_string(), None, brush)
    };
    map(&[worldspawn(&[]), room(1, 0.0), room(2, 30.0), room(3, 60.0)])
}

/// Sync [`rooms_by_thirty`]'s marked face from the third instance, with
/// `face set`.
fn synced_from_the_third(bench: &Bench) {
    ok(&bench.run_face(
        "set",
        &[
            "kind:face",
            "texture:stone/mark",
            "bounds:900,-200,-100..1200,400,200",
            "offset=3,5",
            "rotation=10",
            "scale=0.5,2",
        ],
    ));
}

/// An offset edit to the first instance's marked face.
fn offset_on_the_first(bench: &Bench) -> Output {
    let output = bench.run_face(
        "set",
        &[
            "kind:face",
            "texture:stone/mark",
            "bounds:-100,-100,-100..100,100,100",
            "offset=7,9",
            "--json",
        ],
    );
    ok(&output);
    output
}

/// The marked face of instance `entity`, its brush's one face not named
/// `stone/a`, whatever a retexture named it, and its centre.
fn mark(document: &Document, entity: usize) -> (Face, DVec3) {
    let faces = &document.entities[entity].brushes[0].faces;
    let line = faces
        .iter()
        .position(|face| face.surface.texture != "stone/a")
        .expect("a marked face");
    (
        faces[line].clone(),
        crate::map::edit::translate::centres(faces)[line],
    )
}

/// Instance `from`'s marked face, turned `from_degrees` against the
/// first, carried by texture lock into the instance turned `to_degrees`,
/// as TrenchBroom's sync writes it.
fn carried_between(
    document: &Document,
    bench: &Bench,
    (from, from_degrees): (usize, f64),
    to_degrees: f64,
) -> Vec<SurfaceField> {
    let (face, centre) = mark(document, from);
    let placement = |degrees: f64| {
        (
            glam::DMat3::from_rotation_z(degrees.to_radians()),
            DVec3::new(512.0 * degrees / 30.0, 0.0, 0.0),
        )
    };
    let (from_turn, from_shift) = placement(from_degrees);
    let (to_turn, to_shift) = placement(to_degrees);
    // Back to the first instance's frame, then out to the other's.
    let back = from_turn.transpose();
    let motion = crate::map::merge::linked::Motion {
        rotation: to_turn * back,
        translation: to_shift - to_turn * (back * from_shift),
    };
    let sizes = crate::map::query::diff::textures::TextureSizes::for_map(Path::new(&bench.path));
    let size = sizes.size(&face.surface.texture);
    crate::map::edit::uv::transform(&face, centre, &motion, size).fields
}

/// Whether two Standard lines' numbers agree within `1e-4`, relative.
fn close(a: &[SurfaceField], b: &[SurfaceField]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|pair| match pair {
            (SurfaceField::Number(a), SurfaceField::Number(b)) => {
                (a - b).abs() <= 1e-4 * a.abs().max(b.abs()).max(1.0)
            }
            (a, b) => a == b,
        })
}

/// A Standard link turned 0°, 30° and 60°, last synced from the third
/// instance. A Standard carry off a quarter turn depends on its path, so
/// the second instance draws its texture differently from the first's face
/// carried. An offset edit to the first gives the second the whole carried
/// face, as TrenchBroom's sync from the first writes it, rather than its own
/// rotation and scale beside the carry's offsets, and notes the copy, whose
/// texture visibly turns.
#[test]
fn a_standard_copy_synced_by_another_path_takes_the_carry_and_is_flagged() {
    let text = super::moves_tests::standard(&rooms_by_thirty());
    let (_root, bench) = in_mod(&text, &TEXTURES);
    synced_from_the_third(&bench);
    let synced = parse(&bench.text());
    let in_second = mark(&synced, 2).0;
    assert!(
        !close(
            &in_second.surface.fields,
            &carried_between(&synced, &bench, (1, 0.0), 30.0)
        ),
        "{:?}",
        in_second.surface.fields
    );

    let output = offset_on_the_first(&bench);
    // The second instance stands at x 512, the third at 1024.
    assert!(
        notes(&output).iter().any(|note| {
            note.starts_with("'brush[496")
                && note.contains("linked copy drew its texture differently")
        }),
        "{:?}",
        notes(&output)
    );
    let after = parse(&bench.text());
    let in_second = mark(&after, 2).0;
    let expected = carried_between(&after, &bench, (1, 0.0), 30.0);
    assert!(
        close(&in_second.surface.fields, &expected),
        "{:?} against {expected:?}",
        in_second.surface.fields
    );
    assert!(proves(&bench.text()), "{}", bench.text());
}

/// The same link in Valve 220, where every carry turns the rotation field
/// by the angle from `u` to `v`: synced from the third instance, the first
/// and second hold its face carried, and neither holds the rotation the
/// other's carried would. The second draws as the first's carried face, so
/// it takes that face whole, unnoted.
#[test]
fn a_valve_copy_synced_by_another_path_takes_the_carry_unflagged() {
    let (_root, bench) = in_mod(&rooms_by_thirty(), &TEXTURES);
    synced_from_the_third(&bench);
    let synced = parse(&bench.text());
    let rotation = |document: &Document, entity: usize| number(&mark(document, entity).0, 12);
    let turned = |a: f64, b: f64| (a - b).rem_euclid(360.0);
    // Synced from the third, the first and second hold one rotation; each
    // carried into the other's frame turns it on.
    assert_eq!(rotation(&synced, 1), rotation(&synced, 2));
    let first_carried = carried_between(&synced, &bench, (1, 0.0), 30.0);
    let SurfaceField::Number(carried_rotation) = first_carried[12] else {
        panic!("{first_carried:?}");
    };
    assert_ne!(turned(carried_rotation, rotation(&synced, 2)), 0.0);

    let output = offset_on_the_first(&bench);
    assert!(notes(&output).is_empty(), "{:?}", notes(&output));
    let after = parse(&bench.text());
    let expected = carried_between(&after, &bench, (1, 0.0), 30.0);
    let in_second = mark(&after, 2).0;
    assert!(
        close(&in_second.surface.fields, &expected),
        "{:?} against {expected:?}",
        in_second.surface.fields
    );
    assert!(proves(&bench.text()), "{}", bench.text());
}

/// [`rooms_by_thirty`] synced from the third instance, so the second draws
/// as the first's face carried. A retexture of the first's marked face to a
/// texture 8 texels square, not 64, wraps the carried offsets anew: the
/// second takes the whole face carried at the new size, as TrenchBroom's
/// sync writes it, not its own offsets wrapped by the old, and nothing is
/// noted.
#[test]
fn a_retexture_to_another_size_rewraps_a_copy_that_draws_alike() {
    let (root, bench) = in_mod(&rooms_by_thirty(), &TEXTURES);
    write_png(&root.path().join("textures/stone/small.png"), 8, 8);
    synced_from_the_third(&bench);
    let synced = parse(&bench.text());
    let carried_at_64 = carried_between(&synced, &bench, (1, 0.0), 30.0);

    let output = bench.run(
        "retexture",
        &[
            "kind:face",
            "texture:stone/mark",
            "bounds:-100,-100,-100..100,100,100",
            "stone/small",
            "--json",
        ],
    );
    ok(&output);
    assert!(notes(&output).is_empty(), "{:?}", notes(&output));
    let after = parse(&bench.text());
    let in_second = mark(&after, 2).0;
    assert_eq!(in_second.surface.texture, "stone/small");
    let expected = carried_between(&after, &bench, (1, 0.0), 30.0);
    assert!(
        close(&in_second.surface.fields, &expected),
        "{:?} against {expected:?}",
        in_second.surface.fields
    );
    // Wrapped by 8, not by the 64 the old texture's carry wrapped by.
    let offsets = |fields: &[SurfaceField]| match (&fields[4], &fields[10]) {
        (SurfaceField::Number(u), SurfaceField::Number(v)) => [*u, *v],
        other => panic!("{other:?}"),
    };
    assert_ne!(offsets(&in_second.surface.fields), offsets(&carried_at_64));
    for offset in offsets(&in_second.surface.fields) {
        assert!(offset.abs() < 8.0, "{offset}");
    }
    assert!(proves(&bench.text()), "{}", bench.text());
}

/// A copy whose offset sits a whole texture from the carried one draws the
/// same: a rename to a texture of its size leaves its alignment text and
/// flags nothing. Half a texture away it draws differently, and is flagged.
/// So is a whole texture away when the size is not known.
#[test]
fn a_whole_texture_offset_draws_alike() {
    let (_root, bench) = in_mod(&rooms(), &TEXTURES);
    ok(&bench.run("retexture", &[SOURCE_FACE, "stone/b"]));
    let carried = bench.text();
    let line = line_starting(&carried, "( 480 0 0 )", "stone/b");
    for (offset, flags) in [("72.5", false), ("40.5", true)] {
        let moved = with_u_offset(&line, offset);
        bench.replace(&carried.replace(&line, &moved));
        let output = bench.run("retexture", &[SOURCE_FACE, "stone/c", "--json"]);
        ok(&output);
        assert_eq!(!notes(&output).is_empty(), flags, "{:?}", notes(&output));
        let kept = if flags { &line } else { &moved };
        let expected = kept.replacen(" stone/b ", " stone/c ", 1);
        assert!(bench.text().contains(&expected), "{}", bench.text());
    }

    let (_root, bench) = in_mod(&carried, &[]);
    ok(&bench.run("retexture", &[SOURCE_FACE, "stone/unfound"]));
    let unfound = bench.text();
    let line = line_starting(&unfound, "( 480 0 0 )", "stone/unfound");
    let offset: f64 = line
        .split(' ')
        .nth(20)
        .expect("an offset")
        .parse()
        .expect("a number");
    let moved = with_u_offset(&line, &format!("{}", offset + 64.0));
    bench.replace(&unfound.replace(&line, &moved));
    let output = bench.run_face("set", &[SOURCE_FACE, "scale=2,2", "--json"]);
    ok(&output);
    let flagged = notes(&output);
    assert_eq!(flagged.len(), 1, "{flagged:?}");
    assert!(
        flagged[0].contains(TURNED_FACE) && flagged[0].contains("drew its texture differently"),
        "{flagged:?}"
    );
}

/// A Standard carry takes its rotation from an `f32` arc cosine, coarsest
/// near 0 and 180: an edit from a copy that holds such a rotation does not
/// flag the instance it came from.
#[test]
fn a_standard_rotation_carried_back_draws_alike() {
    let (_root, bench) = in_mod(&super::moves_tests::standard(&rooms()), &TEXTURES);
    for rotation in ["3", "3.25", "10.1", "45", "176.75", "177"] {
        ok(&bench.run_face("set", &[SOURCE_FACE, &format!("rotation={rotation}")]));
        let output = bench.run_face("set", &[TURNED_FACE, "offset+=1,0", "--json"]);
        ok(&output);
        assert!(
            notes(&output).is_empty(),
            "{rotation}: {:?}",
            notes(&output)
        );
    }
}

/// A copy that draws the same but holds flags after its scales takes the
/// source's, none, and the note says so.
#[test]
fn a_copy_that_loses_its_flags_is_flagged() {
    let (_root, bench) = in_mod(&rooms(), &TEXTURES);
    ok(&bench.run("retexture", &[SOURCE_FACE, "stone/b"]));
    let carried = bench.text();
    let line = line_starting(&carried, "( 480 0 0 )", "stone/b");
    bench.replace(&carried.replace(&line, &format!("{line} 1 2 3")));
    let output = bench.run_face("set", &[SOURCE_FACE, "scale=2,2", "--json"]);
    ok(&output);
    let flagged = notes(&output);
    assert_eq!(flagged.len(), 1, "{flagged:?}");
    assert!(
        flagged[0].contains(TURNED_FACE) && flagged[0].contains("held other surface flags than"),
        "{flagged:?}"
    );
}

/// Where `face` draws its texture at `point`, offsets included, its axes
/// taken from its own points, as TrenchBroom reads the saved line.
fn drawn_at(face: &Face, point: DVec3) -> [f64; 2] {
    use crate::map::edit::uv;
    let axes = uv::texture_axes(face).expect("axes");
    let attributes = uv::Alignment::read(&face.surface)
        .expect("numbers")
        .attributes;
    [0, 1].map(|at| {
        point.dot(axes[at]) / f64::from(attributes.scale[at]) + f64::from(attributes.offset[at])
    })
}

/// A Standard wall turned 45° lies as near one base plane as the next, and
/// the last bits of its points decide which one TrenchBroom projects along.
/// A carry writes the copy's line for the base its own points give, so every
/// vertex keeps its texture coordinate wherever the instance stands, and an
/// edit that follows, from either instance, finds the two alike.
#[test]
fn a_standard_carry_at_45_degrees_projects_along_the_copys_own_base() {
    let sizes = [64.0, 32.0, 16.0];
    let half = std::f64::consts::FRAC_1_SQRT_2;
    let turn =
        |shift: DVec3, p: DVec3| DVec3::new((p.x - p.y) * half, (p.x + p.y) * half, p.z) + shift;
    for (x, y) in [
        (512.0, 0.0),
        (-592.0, -896.0),
        (640.0, 336.0),
        (-1024.0, 208.0),
        (776.0, -424.0),
        (912.0, 1040.0),
        (-368.0, 640.0),
        (1200.0, -80.0),
    ] {
        let shift = DVec3::new(x, y, 0.0);
        let copy = placed_cuboid([0.0; 3], sizes, ["stone/a"; 6], |p| turn(shift, p));
        let text = super::moves_tests::standard(&map(&[
            worldspawn(&[]),
            instance(1, "1", None, plain_box(sizes)),
            instance(2, "2", None, copy),
        ]));
        let (_root, bench) = in_mod(&text, &TEXTURES);
        ok(&bench.run_face("set", &["brush[0,0,0..64,32,16]", "offset=5,3"]));
        let after = parse(&bench.text());
        let faces = |entity: usize| &after.entities[entity].brushes[0].faces;
        for source in faces(1) {
            let normal = Plane::from_points(&source.points).expect("a plane").normal;
            let landed = turn(DVec3::ZERO, normal);
            let held = faces(2)
                .iter()
                .find(|face| {
                    let plane = Plane::from_points(&face.points).expect("a plane");
                    plane.normal.distance(landed) < 1e-6
                })
                .expect("the copy's face");
            for point in source.points {
                let want = drawn_at(source, point);
                let got = drawn_at(held, turn(shift, point));
                for axis in 0..2 {
                    let gap = got[axis] - want[axis];
                    let off = gap - SIZE * (gap / SIZE).round();
                    assert!(
                        off.abs() < 5e-3,
                        "shift {shift}, normal {normal}, axis {axis}: {got:?} against {want:?}"
                    );
                }
            }
        }
        // A quiet edit from the copy's side reaches the source and notes
        // nothing.
        let near_copy = format!(
            "bounds:{},{},-8..{},{},24",
            x - 40.0,
            y - 8.0,
            x + 56.0,
            y + 80.0
        );
        let output = bench.run(
            "retexture",
            &["kind:face", &near_copy, "stone/b", "--all", "--json"],
        );
        ok(&output);
        assert!(notes(&output).is_empty(), "{shift}: {:?}", notes(&output));
    }
}

/// A box at the origin, `stone/a` on every face.
fn plain_box(sizes: [f64; 3]) -> String {
    cuboid([0.0; 3], sizes, ["stone/a"; 6])
}
