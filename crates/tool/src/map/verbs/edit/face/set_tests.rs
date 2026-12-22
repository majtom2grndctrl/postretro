//! `face set` as a caller sees it: which fields of which face lines change
//! and how, the texture turning with a Valve 220 rotation, the stored
//! rotation an absolute one turns from, the typed-zero refusals, and the
//! report's counts.
//!
//! See: context/lib/testing_guide.md

use glam::DVec3;

use super::super::face_carry_tests::in_mod;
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

/// `scale=2,2` and `offset+=16,0` on a brush change those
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

/// `rotation+=90` on a Valve 220 face turns its axes a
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

/// A box whose top face holds rotation -90 and bottom face 90, every face
/// `wall`.
fn held_at_minus_90() -> String {
    one_box()
        .replace(
            "wall [ 1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1",
            "wall [ 1 0 0 0 ] [ 0 -1 0 0 ] -90 1 1",
        )
        .replace(
            "wall [ -1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1",
            "wall [ -1 0 0 0 ] [ 0 -1 0 0 ] 90 1 1",
        )
}

/// Owner ruling 2026-12-13: an edit that does not set the rotation leaves
/// it as held, outside `[0, 360)` included, with a Valve 220 face's axes;
/// TrenchBroom reads and draws such a face the same. `scale=2,2` on a face
/// at -90 changes only the scales, on a Valve and a Standard face, and so
/// does `face align fit`.
#[test]
fn face_edits_leave_a_rotation_they_do_not_set() {
    let held = held_at_minus_90();
    let bench = Bench::new(&held);
    let output = bench.run_face("set", &[BOX, "scale=2,2", "--json"]);
    ok(&output);
    assert_eq!(field_counts(&output), named(&[("scale", 6)]));
    let changed = changed_lines(&held, &bench.text());
    assert_eq!(changed.len(), 6, "{changed:?}");
    for (old, new) in &changed {
        let want = old
            .replace("] -90 1 1", "] -90 2 2")
            .replace("] 90 1 1", "] 90 2 2");
        assert_eq!(*new, want.replace("] 0 1 1", "] 0 2 2"));
    }

    let held = standard(&one_box()).replacen(" wall 0 0 0 1 1", " wall 0 0 -90 1 1", 4);
    let bench = Bench::new(&held);
    ok(&bench.run_face("set", &[TOP, "scale=2,2"]));
    let changed = changed_lines(&held, &bench.text());
    assert_eq!(changed.len(), 1, "{changed:?}");
    assert!(changed[0].0.ends_with(" wall 0 0 -90 1 1"), "{changed:?}");
    assert!(changed[0].1.ends_with(" wall 0 0 -90 2 2"), "{changed:?}");

    let held = held_at_minus_90();
    let (_root, bench) = in_mod(&held, &["wall"]);
    ok(&bench.run_face("align", &[TOP, "fit", "2,2"]));
    let changed = changed_lines(&held, &bench.text());
    assert_eq!(changed.len(), 1, "{changed:?}");
    assert_eq!(
        changed[0].1,
        changed[0].0.replace("] -90 1 1", "] -90 0.5 0.5")
    );
    let (old_top, _) = face_facing(&parse(&held), DVec3::Z);
    let (top, _) = face_facing(&parse(&bench.text()), DVec3::Z);
    assert_eq!(alignment(&top).attributes.rotation, -90.0);
    assert_eq!(alignment(&top).axes, alignment(&old_top).axes);
}

/// An edit that sets the rotation puts it into `[0, 360)`, as TrenchBroom's
/// face attributes update does (`UpdateBrushFaceAttributes.cpp`
/// `evaluate`), and turns a Valve 220 face's axes by the change, in `f32`
/// radians (`ParallelUVCoordSystem::setRotation`): `rotation+=0` and
/// `rotation=-90` on a face held at -90 write 270, the axes a hair off a
/// full turn; `rotation=450` writes 90. On a Standard face only the field.
#[test]
fn face_set_rotation_normalises_what_it_sets() {
    let held = held_at_minus_90();
    let (old_top, _) = face_facing(&parse(&held), DVec3::Z);
    let old_axes = alignment(&old_top).axes.expect("Valve axes");
    let turned = crate::map::edit::uv::parallel::set_rotation(old_axes, -90.0, 270.0);
    assert_ne!(
        turned, old_axes,
        "a turn of 360 in f32 radians is not exact"
    );
    for axis in 0..2 {
        assert!(turned[axis].abs_diff_eq(old_axes[axis], 1e-6));
    }
    for typed in ["rotation+=0", "rotation=-90"] {
        let bench = Bench::new(&held);
        let output = bench.run_face("set", &[TOP, typed, "--json"]);
        ok(&output);
        assert_eq!(
            field_counts(&output),
            named(&[("axes", 1), ("rotation", 1)]),
            "{typed}"
        );
        let (top, _) = face_facing(&parse(&bench.text()), DVec3::Z);
        let top = alignment(&top);
        assert_eq!(top.attributes.rotation, 270.0, "{typed}");
        assert_eq!(top.axes, Some(turned), "{typed}");
    }
    let bench = Bench::new(&one_box());
    ok(&bench.run_face("set", &[TOP, "rotation=450"]));
    let (top, _) = face_facing(&parse(&bench.text()), DVec3::Z);
    assert_eq!(alignment(&top).attributes.rotation, 90.0);

    let held = standard(&one_box()).replacen(" wall 0 0 0 1 1", " wall 0 0 -90 1 1", 4);
    let bench = Bench::new(&held);
    ok(&bench.run_face("set", &[TOP, "rotation+=0"]));
    let changed = changed_lines(&held, &bench.text());
    assert_eq!(changed.len(), 1, "{changed:?}");
    assert!(changed[0].1.ends_with(" wall 0 0 270 1 1"), "{changed:?}");
}

/// An absolute rotation turns the axes from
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

/// The `face set` half: TrenchBroom's `testValveRotation`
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

/// A typed scale within 0.001 of 0 (the
/// range TrenchBroom's `safeScale` draws as 1), a `*=` factor of 0 on it,
/// and a fit count of 0, are bad arguments. A scale the map holds there
/// reads as 1, as TrenchBroom draws it (`safeScaleAxis`): `show` reports
/// scale 1 and its texel numbers, and a relative op reads 1; an edit that
/// leaves a scale there refuses, exit 1, naming the face.
#[test]
fn zero_scale_arguments_and_held_zero() {
    let bench = Bench::new(&one_box());
    for typed in [
        "scale=0,2",
        "scale=2,0",
        "scale*=0",
        "scale*=0,1",
        "scale=-0",
        "scale=0.0005",
        "scale=2,0.000999",
        "scale=-0.0009,2",
    ] {
        let output = bad_argument(&bench, "set", &[TOP, typed]);
        assert!(
            output.stderr.contains("a scale within 0.001 of 0"),
            "{typed}: {}",
            output.stderr
        );
    }
    // Just outside the range draws as written: TrenchBroom compares the
    // `f32` scale widened to `f64`, and `0.001` as an `f32` lies above it.
    ok(&bench.run_face("set", &[TOP, "scale=0.001"]));
    let bench = Bench::new(&one_box());
    let output = bad_argument(&bench, "align", &[TOP, "fit", "0,1"]);
    assert!(output.stderr.contains("above 0"), "{}", output.stderr);

    for held in ["0 0", "0.0005 -0.0009"] {
        let held_zero = one_box().replace(
            "wall [ 1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1",
            &format!("wall [ 1 0 0 0 ] [ 0 -1 0 0 ] 0 {held}"),
        );
        let (_root, bench) = in_mod(&held_zero, &["wall"]);
        let shown = bench.run("show", &[TOP, "--json"]);
        ok(&shown);
        let numbers = &json(&shown)["objects"][0]["alignment"];
        for field in ["scale", "texels_per_unit", "repeats"] {
            assert_eq!(
                numbers[field],
                serde_json::json!([1, 1]),
                "{held}: {numbers}"
            );
        }
        ok(&bench.run_face("set", &[TOP, "scale*=2"]));
        let (top, _) = face_facing(&parse(&bench.text()), DVec3::Z);
        assert_eq!(alignment(&top).attributes.scale, [2.0, 2.0], "{held}");
    }

    for computed in ["scale+=-1,0", "scale*=0.0005", "scale+=-0.9995"] {
        let bench = Bench::new(&one_box());
        let before = bench.text();
        let output = bench.run_face("set", &[TOP, computed]);
        assert_eq!(output.code, 1, "{computed}: {output:?}");
        assert!(
            output.stderr.contains(TOP) && output.stderr.contains("within 0.001 of 0"),
            "{computed}: {}",
            output.stderr
        );
        assert_eq!(bench.text(), before);
    }
}

/// An edit whose result no map can hold refuses, exit 1, naming the face
/// and the field, and writes nothing: an offset or scale past the largest
/// `f32`, and axes that are not numbers (a rotation turns a Valve 220
/// face's axes about their normal, and zero axes have none).
#[test]
fn face_set_refuses_a_number_no_map_can_hold() {
    let zero_axes = one_box().replace(
        "wall [ 1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1",
        "wall [ 0 0 0 0 ] [ 0 0 0 0 ] 0 1 1",
    );
    for (text, fields, says) in [
        (
            one_box(),
            &["offset=3e38", "offset+=3e38"][..],
            "inf for its u offset",
        ),
        (
            one_box(),
            &["scale=3e38", "scale*=2"],
            "inf for its u scale",
        ),
        (zero_axes, &["rotation=90"], "nan for its u axis"),
    ] {
        let bench = Bench::new(&text);
        let before = bench.text();
        let mut args = vec![TOP];
        args.extend(fields);
        let output = bench.run_face("set", &args);
        assert_eq!(output.code, 1, "{fields:?}: {output:?}");
        assert!(
            output
                .stderr
                .contains(&format!("'{TOP}': the edit would write {says}")),
            "{fields:?}: {}",
            output.stderr
        );
        assert!(
            !output.stderr.contains("internal error"),
            "{}",
            output.stderr
        );
        assert_eq!(bench.text(), before, "{fields:?} wrote");
    }
}

/// A rotation so far below 0 that TrenchBroom's `normalize_degrees` never
/// brings it into `[0, 360)` (the editor would not return): typed, it is a
/// bad argument; reached by `+=`, the face refuses, exit 1. A face that
/// holds one keeps it under an edit that does not set the rotation, and
/// takes a new one from `rotation=`.
#[test]
fn face_set_refuses_a_rotation_trenchbroom_never_turns() {
    let bench = Bench::new(&one_box());
    let output = bad_argument(&bench, "set", &[TOP, "rotation=-1e10"]);
    assert!(
        output.stderr.contains("never brings it into [0, 360)"),
        "{}",
        output.stderr
    );
    let before = bench.text();
    let output = bench.run_face("set", &[TOP, "rotation+=-1e10"]);
    assert_eq!(output.code, 1, "{output:?}");
    assert!(
        output.stderr.contains(&format!(
            "'{TOP}': after the edit, its rotation -10000000000"
        )),
        "{}",
        output.stderr
    );
    assert_eq!(bench.text(), before);

    let held = one_box().replace(
        "wall [ 1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1",
        "wall [ 1 0 0 0 ] [ 0 -1 0 0 ] -1e10 1 1",
    );
    let bench = Bench::new(&held);
    ok(&bench.run_face("set", &[TOP, "scale=2"]));
    let (top, _) = face_facing(&parse(&bench.text()), DVec3::Z);
    assert_eq!(alignment(&top).attributes.rotation, -1e10);
    ok(&bench.run_face("set", &[TOP, "rotation=30"]));
    let (top, _) = face_facing(&parse(&bench.text()), DVec3::Z);
    assert_eq!(alignment(&top).attributes.rotation, 30.0);
}

/// A rotation an edit takes past the largest `f32`, as `rotation*=1e30`
/// does to a held 1e10, refuses, exit 1, and says so: not that it lies
/// below 0, since TrenchBroom does not loop on `inf`.
#[test]
fn face_set_refuses_a_rotation_past_the_largest_number() {
    let held = one_box().replace(
        "wall [ 1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1",
        "wall [ 1 0 0 0 ] [ 0 -1 0 0 ] 1e10 1 1",
    );
    let bench = Bench::new(&held);
    let output = bench.run_face("set", &[TOP, "rotation*=1e30"]);
    assert_eq!(output.code, 1, "{output:?}");
    assert!(
        output.stderr.contains(&format!(
            "'{TOP}': after the edit, its rotation lies past the largest number TrenchBroom \
             can hold"
        )),
        "{}",
        output.stderr
    );
    assert!(!output.stderr.contains("below 0"), "{}", output.stderr);
    assert_eq!(bench.text(), held);

    // Typed, a number past the largest `f32` is a bad argument, exit 2,
    // and says why: it is finite as typed.
    for typed in ["rotation=1e39", "rotation+=-1e39", "offset=1e39,0"] {
        let output = bad_argument(&bench, "set", &[TOP, typed]);
        assert!(
            output
                .stderr
                .contains("lies past the largest number TrenchBroom can hold"),
            "{typed}: {}",
            output.stderr
        );
        assert!(
            !output.stderr.contains("finite"),
            "{typed}: {}",
            output.stderr
        );
    }
}

// Regression: `rotation=` on a face holding a rotation past the largest
// `f32` turned its axes by an infinite change, and the refusal named the
// `nan` axis with no advice.
/// A Valve 220 face holding a rotation past the largest `f32` either way,
/// which TrenchBroom holds as `inf` or `-inf`: `rotation=30` refuses,
/// exit 1, pointing at `face align reset`, after which it lands.
#[test]
fn face_set_rotation_on_a_held_infinite_rotation_points_at_reset() {
    for held_rotation in ["1e39", "-1e39"] {
        let held = one_box().replace(
            "wall [ 1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1",
            &format!("wall [ 1 0 0 0 ] [ 0 -1 0 0 ] {held_rotation} 1 1"),
        );
        let bench = Bench::new(&held);
        let output = bench.run_face("set", &[TOP, "rotation=30"]);
        assert_eq!(output.code, 1, "{held_rotation}: {output:?}");
        assert!(
            output.stderr.contains(&format!("'{TOP}': its rotation ")),
            "{held_rotation}: {}",
            output.stderr
        );
        assert!(
            output
                .stderr
                .contains("; give it one with face align reset first"),
            "{held_rotation}: {}",
            output.stderr
        );
        assert!(!output.stderr.contains("nan"), "{}", output.stderr);
        assert_eq!(bench.text(), held);
        ok(&bench.run_face("align", &[TOP, "reset"]));
        ok(&bench.run_face("set", &[TOP, "rotation=30"]));
        let (top, _) = face_facing(&parse(&bench.text()), DVec3::Z);
        assert_eq!(alignment(&top).attributes.rotation, 30.0);
    }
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
