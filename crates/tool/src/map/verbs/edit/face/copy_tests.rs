//! `face copy` as a caller sees it: the texture running on across the edge
//! a floor and a slope share, under both wrap styles; a Standard face
//! taking the source's fields; the source refusals; the source keeping its
//! line; copies into linked instances; the dry run, the report and the
//! unfound-texture warnings.
//!
//! See: context/lib/testing_guide.md

use glam::DVec3;

use super::super::face_carry_tests::in_mod;
use super::super::linked_tests::proves;
use super::super::moves_tests::standard;
use super::super::tests::{changed_lines, json};
use crate::map::document::{Document, Face, SurfaceField};
use crate::map::geometry::{Hull, Plane};
use crate::map::output::Output;
use crate::map::test_maps::{cuboid, entity, map, parse, worldspawn};

/// Every case's textures, 64 texels square.
const TEXTURES: [&str; 2] = ["stone/a", "stone/b"];
const SIZE: f64 = 64.0;

const FLOOR: &str = "brush[0,-128,-16..128,0,0]";
const FLOOR_TOP: &str = "brush[0,-128,-16..128,0,0]:+z";
const SLOPE: &str = "brush[0,0,0..128,64,48]:(0,-0.6,0.8)";
/// The floor's top as read: a turned texture, offsets and scales off 1.
const FLOOR_TOP_SURFACE: &str = "stone/a [ 0.8 0.6 0 8.5 ] [ 0.6 -0.8 0 4 ] 30 0.5 2";

/// `(lowest corner of the brush, outward normal)` of the faces the cases
/// read.
const AT_FLOOR_TOP: (DVec3, DVec3) = (DVec3::new(0.0, -128.0, -16.0), DVec3::Z);
const AT_SLOPE: (DVec3, DVec3) = (DVec3::ZERO, DVec3::new(0.0, -0.6, 0.8));

/// The edge the floor's top and the slope share: `y = 0`, `z = 0`.
const EDGE: [DVec3; 3] = [
    DVec3::ZERO,
    DVec3::new(64.0, 0.0, 0.0),
    DVec3::new(128.0, 0.0, 0.0),
];

/// A floor slab, its top [`FLOOR_TOP_SURFACE`], and a ramp rising from the
/// floor's far edge: its slope (normal `(0, -0.6, 0.8)`) meets the floor's
/// top along [`EDGE`]. Every other face `stone/b`, as TrenchBroom aligns a
/// new face.
fn floor_and_ramp() -> String {
    let floor = cuboid([0.0, -128.0, -16.0], [128.0, 0.0, 0.0], ["stone/b"; 6]).replacen(
        "stone/b [ 1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1",
        FLOOR_TOP_SURFACE,
        1,
    );
    let ramp = "\
( 0 0 0 ) ( 0 64 48 ) ( 128 0 0 ) stone/b [ 1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1
( 0 0 0 ) ( 128 0 0 ) ( 0 64 0 ) stone/b [ 1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1
( 0 64 0 ) ( 128 64 0 ) ( 0 64 48 ) stone/b [ 1 0 0 0 ] [ 0 0 -1 0 ] 0 1 1
( 0 0 0 ) ( 0 64 0 ) ( 0 0 48 ) stone/b [ 0 1 0 0 ] [ 0 0 -1 0 ] 0 1 1
( 128 0 0 ) ( 128 0 48 ) ( 128 64 0 ) stone/b [ 0 1 0 0 ] [ 0 0 -1 0 ] 0 1 1
"
    .to_string();
    map(&[worldspawn(&[floor, ramp])])
}

fn ok(output: &Output) {
    assert_eq!(output.code, 0, "{output:?}");
}

fn strings(list: &serde_json::Value) -> Vec<String> {
    list.as_array()
        .expect("a list")
        .iter()
        .map(|held| held.as_str().expect("a string").to_string())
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

fn axes(face: &Face) -> [DVec3; 2] {
    let axis = |at: usize| DVec3::new(number(face, at), number(face, at + 1), number(face, at + 2));
    [axis(1), axis(7)]
}

/// A Valve 220 face's texture coordinate at `point`, offsets included, as
/// TrenchBroom computes it.
fn coordinate(face: &Face, point: DVec3) -> [f64; 2] {
    let [u, v] = axes(face);
    [
        point.dot(u) / number(face, 13) + number(face, 4),
        point.dot(v) / number(face, 14) + number(face, 10),
    ]
}

/// The two coordinates are the same texel, modulo the texture's size,
/// within the precision a face line holds.
fn same_texel(a: [f64; 2], b: [f64; 2]) -> bool {
    (0..2).all(|axis| {
        let gap = a[axis] - b[axis];
        (gap - SIZE * (gap / SIZE).round()).abs() < 2e-3
    })
}

/// The slope after a copy from the floor's top keeps, at every point of
/// the edge they share, the texel the floor's top has there.
fn assert_edge_continues(text: &str) -> Face {
    let document = parse(text);
    let (floor, _) = face_at(&document, AT_FLOOR_TOP);
    let (slope, polygon) = face_at(&document, AT_SLOPE);
    assert_eq!(slope.surface.texture, "stone/a");
    for point in EDGE {
        if point.x != 64.0 {
            assert!(
                polygon.iter().any(|corner| corner.distance(point) < 1e-9),
                "{point} is a vertex of the slope"
            );
        }
        let (want, got) = (coordinate(&floor, point), coordinate(&slope, point));
        assert!(
            same_texel(want, got),
            "at {point}: the floor has {want:?}, the slope {got:?}"
        );
    }
    slope
}

/// Face verbs 15, the copy half: `face copy` from a floor face onto a
/// sloped Valve 220 face keeps the texture coordinate of each point on
/// their shared edge, by projection and by rotation. Projection keeps the
/// floor's axes, since the slope leans less than 45° from it; rotation
/// turns them about the edge into the slope's plane, so the two differ.
#[test]
fn face_copy_keeps_the_shared_edges_texture_coordinates() {
    let (_root, bench) = in_mod(&floor_and_ramp(), &TEXTURES);
    let before = bench.text();
    let output = bench.run_face("copy", &[FLOOR_TOP, SLOPE, "--json"]);
    ok(&output);
    let projected = assert_edge_continues(&bench.text());
    let floor = face_at(&parse(&before), AT_FLOOR_TOP).0;
    assert_eq!(axes(&projected), axes(&floor), "projection keeps the axes");
    // Only the slope's line changes, and its name, scales and rotation are
    // the floor's.
    let changed = changed_lines(&before, &bench.text());
    assert_eq!(changed.len(), 1, "{changed:?}");
    assert!(changed[0].1.ends_with(" 30 0.5 2"), "{changed:?}");
    let report = &json(&output)["copied"];
    assert_eq!(report["source"], FLOOR_TOP);
    assert_eq!(report["wrap"], "projection");
    assert_eq!(report["faces"], 1);

    bench.replace(&before);
    let output = bench.run_face("copy", &[FLOOR_TOP, SLOPE, "--wrap", "rotation"]);
    ok(&output);
    assert!(
        output
            .stdout
            .contains(&format!("copied '{FLOOR_TOP}' to 1 face by rotation:")),
        "{}",
        output.stdout
    );
    let rotated = assert_edge_continues(&bench.text());
    assert_ne!(axes(&rotated), axes(&projected));
    let normal = AT_SLOPE.1;
    for axis in axes(&rotated) {
        assert!(axis.dot(normal).abs() < 1e-12, "{axis} lies in the slope");
    }
}

/// A Standard face takes the source's fields, its rotation into
/// `[0, 360)` as TrenchBroom's update leaves it; a source held at -90
/// writes 270.
#[test]
fn face_copy_onto_a_standard_face_takes_the_source_fields() {
    let text =
        standard(&floor_and_ramp()).replacen("stone/a 0 0 0 1 1", "stone/a 8.5 4 30 0.5 2", 1);
    let (_root, bench) = in_mod(&text, &TEXTURES);
    ok(&bench.run_face("copy", &[FLOOR_TOP, SLOPE]));
    let (slope, _) = face_at(&parse(&bench.text()), AT_SLOPE);
    let line = crate::map::style::face_line(&slope, "\n");
    assert!(line.ends_with(" stone/a 8.5 4 30 0.5 2\n"), "{line:?}");

    bench.replace(&text.replacen("stone/a 8.5 4 30 0.5 2", "stone/a 8.5 4 -90 0.5 2", 1));
    ok(&bench.run_face("copy", &[FLOOR_TOP, SLOPE]));
    let (slope, _) = face_at(&parse(&bench.text()), AT_SLOPE);
    let line = crate::map::style::face_line(&slope, "\n");
    assert!(line.ends_with(" stone/a 8.5 4 270 0.5 2\n"), "{line:?}");
}

/// A source selecting no face, or more than one, refuses, exit 1, naming
/// the count; nothing is written.
#[test]
fn face_copy_source_must_be_one_face() {
    let (_root, bench) = in_mod(&floor_and_ramp(), &TEXTURES);
    let before = bench.text();
    for (source, says) in [
        (FLOOR, "selects 6 faces"),
        ("brush[900,900,900..964,964,964]:+z", "selects 0 faces"),
    ] {
        let output = bench.run_face("copy", &[source, SLOPE]);
        assert_eq!(output.code, 1, "{source}: {output:?}");
        assert!(output.stderr.contains(says), "{source}: {}", output.stderr);
        assert_eq!(bench.text(), before, "{source} wrote");
    }
    // A malformed source term is a bad argument.
    assert_eq!(bench.run_face("copy", &["brush[", SLOPE]).code, 2);
    assert_eq!(
        bench
            .run_face("copy", &[FLOOR_TOP, SLOPE, "--wrap", "sideways"])
            .code,
        2
    );
    assert_eq!(
        bench
            .run_face("set", &[SLOPE, "scale=2", "--wrap", "rotation"])
            .code,
        2
    );
}

/// The source face, caught by the selection, keeps its line; the floor's
/// other faces take its texture.
#[test]
fn face_copy_source_in_the_selection_keeps_its_line() {
    let (_root, bench) = in_mod(&floor_and_ramp(), &TEXTURES);
    let before = bench.text();
    let output = bench.run_face("copy", &[FLOOR_TOP, FLOOR, "--json"]);
    ok(&output);
    assert_eq!(json(&output)["copied"]["faces"], 5);
    let after = bench.text();
    let source_line = |text: &str| {
        let (face, _) = face_at(&parse(text), AT_FLOOR_TOP);
        crate::map::style::face_line(&face, "\n")
    };
    assert_eq!(source_line(&after), source_line(&before));
    assert!(after.contains(FLOOR_TOP_SURFACE), "{after}");
    let floor = &parse(&after).entities[0].brushes[0];
    assert!(
        floor
            .faces
            .iter()
            .all(|face| face.surface.texture == "stone/a"),
        "{after}"
    );
}

/// `--dry-run` prints the report and writes nothing.
#[test]
fn face_copy_dry_run_writes_nothing() {
    let (_root, bench) = in_mod(&floor_and_ramp(), &TEXTURES);
    let before = bench.text();
    let output = bench.run_face("copy", &[FLOOR_TOP, SLOPE, "--dry-run"]);
    ok(&output);
    assert_eq!(bench.text(), before);
    assert!(
        output
            .stdout
            .contains(&format!("copied '{FLOOR_TOP}' to 1 face by projection:")),
        "{}",
        output.stdout
    );
    for field in ["axes", "offset", "rotation", "scale", "texture"] {
        assert!(
            output.stdout.contains(&format!("     1  {field}\n")),
            "{field}: {}",
            output.stdout
        );
    }
}

/// A copied name the texture rule does not find warns as `retexture`'s
/// does, and the offsets it wraps by one texel warn as a carry's do.
#[test]
fn face_copy_of_a_texture_not_found_warns() {
    let text = floor_and_ramp().replace(
        FLOOR_TOP_SURFACE,
        &FLOOR_TOP_SURFACE.replace("stone/a", "stone/gone"),
    );
    let (_root, bench) = in_mod(&text, &TEXTURES);
    let output = bench.run_face("copy", &[FLOOR_TOP, SLOPE, "--json"]);
    ok(&output);
    let warnings = strings(&json(&output)["warnings"]);
    for says in [
        "texture `stone/gone` is not under the map's textures folder",
        "texture `stone/gone` is not found under the map's textures folder, so its offsets wrap by 1",
    ] {
        assert!(
            warnings.iter().any(|warning| warning.starts_with(says)),
            "{says}: {warnings:?}"
        );
    }
    let (slope, _) = face_at(&parse(&bench.text()), AT_SLOPE);
    assert_eq!(slope.surface.texture, "stone/gone");
}

/// A quarter turn about z, then 512 along x.
const TURNED: &str = "0 -1 0 512 1 0 0 0 0 0 1 0 0 0 0 1";

fn turned(p: DVec3) -> DVec3 {
    DVec3::new(512.0 - p.y, p.x, p.z)
}

/// Link `room` in two instances of one 64 x 32 x 16 box, every face
/// `stone/b` but the source instance's top, [`FLOOR_TOP_SURFACE`] at its
/// height; the copy is a quarter turn about z moved to x 512, its top
/// `stone/b` too but default aligned, so the link proves on names alone
/// once the top carries. A worldspawn floor beside them holds the same
/// texture as an unlinked source.
fn rooms() -> String {
    let instance = |number: usize, id: &str, placement: Option<&str>, brush: String| {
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
    };
    let source_box = cuboid([0.0; 3], [64.0, 32.0, 16.0], ["stone/b"; 6]).replacen(
        "stone/b [ 1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1",
        "stone/b [ 0.8 0.6 0 8.5 ] [ 0.6 -0.8 0 4 ] 30 0.5 2",
        1,
    );
    map(&[
        worldspawn(&[cuboid(
            [-256.0, -256.0, -16.0],
            [-128.0, -128.0, 0.0],
            ["stone/b"; 6],
        )
        .replacen(
            "stone/b [ 1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1",
            FLOOR_TOP_SURFACE,
            1,
        )]),
        instance(1, "1", None, source_box),
        instance(
            2,
            "2",
            Some(TURNED),
            cuboid([480.0, 0.0, 0.0], [512.0, 64.0, 16.0], ["stone/b"; 6]),
        ),
    ])
}

const IN_SOURCE_TOP: (DVec3, DVec3) = (DVec3::ZERO, DVec3::Z);
const IN_SOURCE_FRONT: (DVec3, DVec3) = (DVec3::ZERO, DVec3::NEG_Y);
const IN_TURNED_TOP: (DVec3, DVec3) = (DVec3::new(480.0, 0.0, 0.0), DVec3::Z);
/// The turned instance's copy of the source instance's -y face.
const IN_TURNED_FRONT: (DVec3, DVec3) = (DVec3::new(480.0, 0.0, 0.0), DVec3::X);

/// Every vertex of `from`'s face, carried by `motion`, has on `to`'s face
/// the texel it had, and the two faces hold `texture`.
fn assert_carried(text: &str, from: (DVec3, DVec3), to: (DVec3, DVec3), texture: &str) {
    let document = parse(text);
    let (source, polygon) = face_at(&document, from);
    let (copy, copy_polygon) = face_at(&document, to);
    assert_eq!(source.surface.texture, texture);
    assert_eq!(copy.surface.texture, texture);
    for vertex in polygon {
        let moved = turned(vertex);
        assert!(
            copy_polygon
                .iter()
                .any(|corner| corner.distance(moved) < 1e-6),
            "{moved} is no vertex of {copy_polygon:?}"
        );
        assert!(
            same_texel(coordinate(&source, vertex), coordinate(&copy, moved)),
            "at {vertex}"
        );
    }
}

/// Linked groups: a copy onto a face of the turned instance, from an
/// unlinked source, lands in every instance. A copy from the source
/// instance's top onto the turned instance's box lands on each face's
/// counterpart in the source instance, as TrenchBroom remaps it, and
/// carries out; the turned instance's top, the source's own copy, is left
/// and noted. The instances still prove copies.
#[test]
fn face_copy_into_a_turned_instance_lands_in_every_instance() {
    let world_top = "brush[-256,-256,-16..-128,-128,0]:+z";
    let turned_front = "brush[480,0,0..512,64,16]:+x";
    let turned_top = "brush[480,0,0..512,64,16]:+z";
    let source_top = "brush[0,0,0..64,32,16]:+z";

    let (_root, bench) = in_mod(&rooms(), &TEXTURES);
    let output = bench.run_face("copy", &[world_top, turned_front, "--json"]);
    ok(&output);
    let after = bench.text();
    assert!(proves(&after), "{after}");
    assert_carried(&after, IN_SOURCE_FRONT, IN_TURNED_FRONT, "stone/a");
    assert_eq!(json(&output)["copied"]["faces"], 2);

    let (_root, bench) = in_mod(&rooms(), &TEXTURES);
    let before = bench.text();
    // The whole turned box: each face stands for its counterpart in the
    // source instance.
    let output = bench.run_face("copy", &[source_top, "brush[480,0,0..512,64,16]", "--json"]);
    ok(&output);
    assert_eq!(json(&output)["copied"]["faces"], 10);
    let after = bench.text();
    assert!(proves(&after), "{after}");
    assert_carried(&after, IN_SOURCE_FRONT, IN_TURNED_FRONT, "stone/b");
    // The source instance's front took the copy: at its centre projected
    // onto the edge it shares with the top, (32, 0, 16), it has the top's
    // texel. Projection turns the top's axes a quarter about u, which does
    // not run along that edge, so elsewhere on it the texels part, as
    // TrenchBroom's do.
    let document = parse(&after);
    let (top, _) = face_at(&document, IN_SOURCE_TOP);
    let (front, _) = face_at(&document, IN_SOURCE_FRONT);
    let reference = DVec3::new(32.0, 0.0, 16.0);
    assert!(same_texel(
        coordinate(&top, reference),
        coordinate(&front, reference)
    ));
    // The turned top, the source's own copy, keeps its line.
    let top_line = |text: &str| {
        let (face, _) = face_at(&parse(text), IN_TURNED_TOP);
        crate::map::style::face_line(&face, "\n")
    };
    assert_eq!(top_line(&after), top_line(&before));
    let notes = strings(&json(&output)["notes"]);
    assert!(
        notes.iter().any(|note| note.contains(turned_top)
            && note.contains("the source face's own copy in another linked instance")),
        "{notes:?}"
    );
}

/// From an unlinked source onto both instances of a link: each face's copy
/// lands on the first instance's and carries out to the other, whose every
/// face is noted, by name, as taking that face's copy rather than its own.
#[test]
fn face_copy_onto_two_instances_of_a_link_notes_the_carried_ones() {
    let world_top = "brush[-256,-256,-16..-128,-128,0]:+z";
    let source_front = "brush[0,0,0..64,32,16]:-y";
    let turned_front = "brush[480,0,0..512,64,16]:+x";

    let (_root, bench) = in_mod(&rooms(), &TEXTURES);
    let output = bench.run_face("copy", &[world_top, "link:room", "--all", "--json"]);
    ok(&output);
    assert_eq!(json(&output)["copied"]["faces"], 12);
    let after = bench.text();
    assert!(proves(&after), "{after}");
    assert_carried(&after, IN_SOURCE_FRONT, IN_TURNED_FRONT, "stone/a");
    // The turned box was default aligned, so each of its faces also notes
    // that it differed from the carried face.
    let notes: Vec<String> = strings(&json(&output)["notes"])
        .into_iter()
        .filter(|note| note.contains("not its own copy from the source"))
        .collect();
    assert_eq!(notes.len(), 6, "{notes:?}");
    assert!(
        notes
            .iter()
            .all(|note| note.starts_with("'brush[480,0,0..512,64,16]:")),
        "{notes:?}"
    );
    assert!(
        notes.iter().any(|note| note.starts_with(&format!(
            "'{turned_front}' is the linked copy of '{source_front}', an earlier target"
        ))),
        "{notes:?}"
    );
}

/// A source face whose rotation lies so far below 0 that TrenchBroom never
/// brings it into `[0, 360)` (its Alt-click would not return): the copy
/// refuses, exit 1, naming the target and the source's rotation, and
/// writes nothing.
#[test]
fn face_copy_refuses_a_source_rotation_trenchbroom_never_turns() {
    let text = floor_and_ramp().replace(" 30 0.5 2", " -1e10 0.5 2");
    let (_root, bench) = in_mod(&text, &TEXTURES);
    let before = bench.text();
    let output = bench.run_face("copy", &[FLOOR_TOP, SLOPE]);
    assert_eq!(output.code, 1, "{output:?}");
    assert!(
        output.stderr.contains(&format!(
            "'{SLOPE}': the source face's rotation -10000000000 lies so far below 0"
        )),
        "{}",
        output.stderr
    );
    assert_eq!(bench.text(), before);
}
