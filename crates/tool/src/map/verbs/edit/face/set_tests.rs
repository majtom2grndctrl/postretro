//! `face set` as a caller sees it: which fields of which face lines change
//! and how, the texture turning with a Valve 220 rotation, the stored
//! rotation an absolute one turns from, the typed-zero refusals, and the
//! report's counts.
//!
//! See: context/lib/testing_guide.md

use glam::DVec3;

use super::super::moves_tests::standard;
use super::super::tests::{Bench, changed_lines, json};
use crate::map::document::{Document, Face};
use crate::map::edit::uv::Alignment;
use crate::map::geometry::{Hull, Plane};
use crate::map::output::Output;
use crate::map::test_maps::{cuboid, map, parse, worldspawn};
use crate::map::vm::{self, Quat};

const BOX: &str = "brush[0,0,0..64,64,64]";
const TOP: &str = "brush[0,0,0..64,64,64]:+z";

/// One 64-unit box at the origin, every face `wall`, as TrenchBroom writes
/// a new Valve 220 box.
fn one_box() -> String {
    map(&[worldspawn(&[cuboid([0.0; 3], [64.0; 3], ["wall"; 6])])])
}

fn ok(output: &Output) {
    assert_eq!(output.code, 0, "{output:?}");
}

/// A bad argument: exit 2, nothing written.
fn bad_argument(bench: &Bench, command: &str, args: &[&str]) -> Output {
    let before = bench.text();
    let output = bench.run_face(command, args);
    assert_eq!(output.code, 2, "{args:?}: {output:?}");
    assert_eq!(bench.text(), before, "{args:?} wrote");
    output
}

/// The `realigned` report's per-field counts, as `(field, faces)`.
fn field_counts(output: &Output) -> Vec<(String, u64)> {
    json(output)["realigned"]["fields"]
        .as_array()
        .expect("fields")
        .iter()
        .map(|row| {
            (
                row["field"].as_str().expect("a field").to_string(),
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

/// The face of the map's first brush whose outward normal is `normal`,
/// and its polygon.
fn face_facing(document: &Document, normal: DVec3) -> (Face, Vec<DVec3>) {
    let brush = &document.entities[0].brushes[0];
    let planes: Vec<Option<Plane>> = brush
        .faces
        .iter()
        .map(|face| Plane::from_points(&face.points))
        .collect();
    let hull = Hull::of(&planes).expect("a closed brush");
    let held = hull
        .faces
        .iter()
        .find(|face| face.plane.normal.distance(normal) < 1e-9)
        .expect("a face with that normal");
    (brush.faces[held.line].clone(), held.polygon.clone())
}

fn alignment(face: &Face) -> Alignment {
    Alignment::read(&face.surface).expect("a readable alignment")
}

/// A face's texture coordinate at `point` before offsets, along each axis
/// over its scale.
fn coordinate(face: &Face, point: DVec3) -> [f64; 2] {
    let alignment = alignment(face);
    let axes = alignment.axes.expect("Valve axes");
    let scale = alignment.attributes.scale;
    [
        point.dot(axes[0]) / f64::from(scale[0]),
        point.dot(axes[1]) / f64::from(scale[1]),
    ]
}

/// Face verbs 14: `scale=2,2` and `offset+=16,0` on a brush change those
/// fields on every face and nothing else of its lines; the report counts
/// the faces per field, under `--dry-run` as after the write.
#[test]
fn face_set_fields_and_relative_ops() {
    let before = one_box();
    let bench = Bench::new(&before);
    let dry = bench.run_face("set", &[BOX, "scale=2,2", "offset+=16,0", "--dry-run"]);
    ok(&dry);
    assert_eq!(bench.text(), before, "a dry run writes nothing");
    assert!(
        dry.stdout
            .contains("realigned 6 faces (face set):\n     6  offset\n     6  scale\n"),
        "{}",
        dry.stdout
    );

    let output = bench.run_face("set", &[BOX, "scale=2,2", "offset+=16,0", "--json"]);
    ok(&output);
    assert_eq!(json(&output)["realigned"]["command"], "face set");
    assert_eq!(json(&output)["realigned"]["faces"], 6);
    assert_eq!(field_counts(&output), named(&[("offset", 6), ("scale", 6)]));
    let after = bench.text();
    let changed = changed_lines(&before, &after);
    assert_eq!(changed.len(), 6, "{changed:?}");
    for (old, new) in &changed {
        let want = old
            .replacen(" 0 ] [", " 16 ] [", 1)
            .replace("] 0 1 1", "] 0 2 2");
        assert_eq!(*new, want);
    }
}

/// Face verbs 14: `rotation+=90` on a Valve 220 face turns its axes a
/// quarter about the texture's normal, and the texture with them: at each
/// vertex the new coordinate is the old one turned a quarter. On a
/// Standard face only the field changes.
#[test]
fn face_set_rotation_turns_a_valve_face_and_sets_a_standard_field() {
    let before = one_box();
    let bench = Bench::new(&before);
    let output = bench.run_face("set", &[TOP, "rotation+=90", "--json"]);
    ok(&output);
    assert_eq!(
        field_counts(&output),
        named(&[("axes", 1), ("rotation", 1)])
    );
    let (old, polygon) = face_facing(&parse(&before), DVec3::Z);
    let (new, _) = face_facing(&parse(&bench.text()), DVec3::Z);
    assert_eq!(alignment(&new).attributes.rotation, 90.0);
    // TrenchBroom turns by the `f32` difference in `f32` radians, a few
    // 1e-8 off a quarter: some 1e-6 texels at 64 units, within the
    // precision a face line is written at.
    for vertex in polygon {
        let [u, v] = coordinate(&old, vertex);
        let turned = coordinate(&new, vertex);
        assert!(
            (turned[0] - v).abs() < 1e-4 && (turned[1] + u).abs() < 1e-4,
            "at {vertex}: {turned:?} from {:?}",
            [u, v]
        );
    }

    let before = standard(&one_box());
    let bench = Bench::new(&before);
    ok(&bench.run_face("set", &[TOP, "rotation+=90"]));
    let changed = changed_lines(&before, &bench.text());
    assert_eq!(changed.len(), 1, "{changed:?}");
    let (old, new) = &changed[0];
    assert!(old.ends_with(" wall 0 0 0 1 1"), "{old}");
    assert_eq!(*new, old.replace(" wall 0 0 0 1 1", " wall 0 0 90 1 1"));
}

/// The Valve rotation field is written as TrenchBroom writes it: its face
/// attributes update (`UpdateBrushFaceAttributes.cpp` `evaluate`) puts the
/// rotation into `[0, 360)` whatever field it sets, and
/// `BrushFace::setAttributes` turns a Valve 220 face's axes by the change,
/// in `f32` radians (`ParallelUVCoordSystem::setRotation`). So `scale=2,2`
/// on a face held at -90 writes 270, the axes a hair off a full turn, on a
/// Valve face; only the field on a Standard face. A face already in range
/// keeps its rotation and axes.
#[test]
fn face_edits_normalise_the_rotation_as_trenchbroom_does() {
    let held = one_box()
        .replace(
            "wall [ 1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1",
            "wall [ 1 0 0 0 ] [ 0 -1 0 0 ] -90 1 1",
        )
        .replace(
            "wall [ -1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1",
            "wall [ -1 0 0 0 ] [ 0 -1 0 0 ] 90 1 1",
        );
    let bench = Bench::new(&held);
    let output = bench.run_face("set", &[BOX, "scale=2,2", "--json"]);
    ok(&output);
    assert_eq!(
        field_counts(&output),
        named(&[("axes", 1), ("rotation", 1), ("scale", 6)])
    );
    let (old_top, _) = face_facing(&parse(&held), DVec3::Z);
    let (top, _) = face_facing(&parse(&bench.text()), DVec3::Z);
    let top = alignment(&top);
    assert_eq!(top.attributes.rotation, 270.0);
    assert_eq!(top.attributes.scale, [2.0, 2.0]);
    let old_axes = alignment(&old_top).axes.expect("Valve axes");
    let turned = crate::map::edit::uv::parallel::set_rotation(old_axes, -90.0, 270.0);
    assert_eq!(top.axes, Some(turned));
    assert_ne!(
        turned, old_axes,
        "a turn of 360 in f32 radians is not exact"
    );
    for axis in 0..2 {
        assert!(turned[axis].abs_diff_eq(old_axes[axis], 1e-6));
    }
    // In range: the field and the axes stay.
    let (old_bottom, _) = face_facing(&parse(&held), DVec3::NEG_Z);
    let (bottom, _) = face_facing(&parse(&bench.text()), DVec3::NEG_Z);
    assert_eq!(alignment(&bottom).attributes.rotation, 90.0);
    assert_eq!(alignment(&bottom).axes, alignment(&old_bottom).axes);

    let held = standard(&one_box()).replacen(" wall 0 0 0 1 1", " wall 0 0 -90 1 1", 4);
    let bench = Bench::new(&held);
    ok(&bench.run_face("set", &[TOP, "scale=2,2"]));
    let changed = changed_lines(&held, &bench.text());
    assert_eq!(changed.len(), 1, "{changed:?}");
    assert!(changed[0].1.ends_with(" wall 0 0 270 2 2"), "{changed:?}");
    assert!(changed[0].0.ends_with(" wall 0 0 -90 1 1"), "{changed:?}");
}

/// Face verbs 18 (research FS-2): an absolute rotation turns the axes from
/// the stored field. On a face whose axes are turned a quarter but whose
/// field reads 0, `rotation=0` changes no byte, and `rotation=90` writes
/// what `rotation+=90` writes.
#[test]
fn face_set_absolute_rotation_from_stored_field() {
    let turned = one_box().replace(
        "wall [ 1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1",
        "wall [ 0 -1 0 0 ] [ -1 0 0 0 ] 0 1 1",
    );
    let bench = Bench::new(&turned);
    let output = bench.run_face("set", &[TOP, "rotation=0", "--json"]);
    ok(&output);
    assert_eq!(bench.text(), turned, "rotation=0 on a field of 0 writes");
    assert_eq!(json(&output)["realigned"]["faces"], 0);
    assert_eq!(
        json(&output)["notes"][0],
        "1 selected face already holds that alignment; left as it is"
    );

    let absolute = Bench::new(&turned);
    ok(&absolute.run_face("set", &[TOP, "rotation=90"]));
    let relative = Bench::new(&turned);
    ok(&relative.run_face("set", &[TOP, "rotation+=90"]));
    assert_eq!(absolute.text(), relative.text());
    assert_ne!(absolute.text(), turned);
}

/// Texture lock 3, `face set` half: TrenchBroom's `testValveRotation`
/// (issue 2001), through the verb. A 45° turn of the pyramid's -x face
/// writes the field 45 and both axes turned 45° about the texture normal.
#[test]
fn face_set_rotation_writes_what_trenchbroom_test_valve_rotation_asserts() {
    let pyramid = "\
// Game: Generic
// Format: Valve
// entity 0
{
\"classname\" \"worldspawn\"
// brush 0
{
( 24 8 48 ) ( 32 16 -16 ) ( 24 -8 48 ) tlight11 [ 0 1 0 0 ] [ 0 0 -1 56 ] -0 1 1
( 8 -8 48 ) ( -0 -16 -16 ) ( 8 8 48 ) tlight11 [ 0 1 0 0 ] [ 0 0 -1 56 ] -0 1 1
( 8 8 48 ) ( -0 16 -16 ) ( 24 8 48 ) tlight11 [ 1 0 0 -0 ] [ 0 0 -1 56 ] -0 1 1
( 24 -8 48 ) ( 32 -16 -16 ) ( 8 -8 48 ) tlight11 [ 1 0 0 0 ] [ 0 0 -1 56 ] -0 1 1
( 8 -8 48 ) ( 8 8 48 ) ( 24 -8 48 ) tlight11 [ 1 0 0 0 ] [ 0 -1 0 48 ] -0 1 1
( -0 16 -16 ) ( -0 -16 -16 ) ( 32 16 -16 ) tlight11 [ -1 0 0 -0 ] [ 0 -1 0 48 ] -0 1 1
}
}
";
    let bench = Bench::new(pyramid);
    // The -x face, found by its descriptor's normal.
    let found = json(&bench.run("find", &["kind:face", "--json"]));
    let west = found["objects"]
        .as_array()
        .expect("objects")
        .iter()
        .map(|object| object["descriptor"].as_str().expect("a descriptor"))
        .find(|descriptor| descriptor.contains(":(-0.99"))
        .expect("the -x face")
        .to_string();
    ok(&bench.run_face("set", &[&west, "rotation+=45"]));

    let west_normal = DVec3::new(-1024.0, 0.0, 128.0).normalize();
    let (old, _) = face_facing(&parse(pyramid), west_normal);
    let (new, _) = face_facing(&parse(&bench.text()), west_normal);
    let old_axes = alignment(&old).axes.expect("Valve axes");
    assert_eq!(old_axes, [DVec3::Y, DVec3::NEG_Z]);
    let new = alignment(&new);
    assert_eq!(new.attributes.rotation, 45.0);
    let texture_normal = vm::normalize(vm::cross(old_axes[0], old_axes[1]));
    let turn = Quat::new(texture_normal, vm::to_radians64(45.0));
    let axes = new.axes.expect("Valve axes");
    for axis in 0..2 {
        assert!(
            axes[axis].abs_diff_eq(turn.rotate(old_axes[axis]), 1e-6),
            "{axes:?}"
        );
    }
}

/// Face verbs 20, typed half (research FS-1): a typed scale of 0, or a `*=`
/// factor of 0 on it, and a fit count of 0, are bad arguments. A scale the
/// map holds at 0 reads as 1 where a relative op reads it; an edit that
/// leaves a scale of 0 refuses.
#[test]
fn zero_scale_arguments_and_held_zero() {
    let bench = Bench::new(&one_box());
    for typed in [
        "scale=0,2",
        "scale=2,0",
        "scale*=0",
        "scale*=0,1",
        "scale=-0",
    ] {
        let output = bad_argument(&bench, "set", &[TOP, typed]);
        assert!(output.stderr.contains("a scale of 0"), "{}", output.stderr);
    }
    let output = bad_argument(&bench, "align", &[TOP, "fit", "0,1"]);
    assert!(output.stderr.contains("above 0"), "{}", output.stderr);

    let held_zero = one_box().replace(
        "wall [ 1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1",
        "wall [ 1 0 0 0 ] [ 0 -1 0 0 ] 0 0 0",
    );
    let bench = Bench::new(&held_zero);
    ok(&bench.run_face("set", &[TOP, "scale*=2"]));
    let (top, _) = face_facing(&parse(&bench.text()), DVec3::Z);
    assert_eq!(alignment(&top).attributes.scale, [2.0, 2.0]);

    let bench = Bench::new(&one_box());
    let before = bench.text();
    let output = bench.run_face("set", &[TOP, "scale+=-1,0"]);
    assert_eq!(output.code, 1, "{output:?}");
    assert!(
        output.stderr.contains("leaves a scale of 0"),
        "{}",
        output.stderr
    );
    assert_eq!(bench.text(), before);
}

/// Field words `face set` cannot read are bad arguments, and so is a run
/// with no field or no selection.
#[test]
fn face_set_argument_refusals() {
    let bench = Bench::new(&one_box());
    for (args, says) in [
        (&[TOP, "rotate=90"][..], "unknown field `rotate`"),
        (&[TOP, "rotation=90,0"], "rotation takes one number"),
        (&[TOP, "offset=1,2,3"], "or u,v"),
        (&[TOP, "offset=a,2"], "finite numbers"),
        (&[TOP, "scale=inf"], "finite numbers"),
        (&[TOP], "at least one field=value"),
        (&["scale=2"], "needs a selection"),
    ] {
        let output = bad_argument(&bench, "set", args);
        assert!(output.stderr.contains(says), "{args:?}: {}", output.stderr);
    }
    let output = bench.run_face("shear", &[TOP]);
    assert_eq!(output.code, 2, "{output:?}");
    assert!(output.stderr.contains("unknown command `shear`"));
}
