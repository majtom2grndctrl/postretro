//! `face align` as a caller sees it: `reset` giving each face the new-face
//! rule's alignment from the map as read, `fit` scaling the texture to a
//! repeat count by the size `diff`'s texture rule finds, and the refusals.
//!
//! See: context/lib/testing_guide.md

use glam::DVec3;

use super::super::face_carry_tests::in_mod;
use super::super::moves_tests::standard;
use super::super::new_face_tests::{faces_at, project};
use super::super::tests::{Bench, changed_lines, json};
use crate::map::document::{Document, Face};
use crate::map::edit::uv::{self, Alignment};
use crate::map::geometry::{Hull, Plane};
use crate::map::output::Output;
use crate::map::test_maps::{cuboid, map, parse, worldspawn};

/// A Valve 220 slab 256 wide, 16 deep and 64 tall, every face `texture`.
fn slab(texture: &str) -> String {
    map(&[worldspawn(&[cuboid(
        [0.0; 3],
        [256.0, 16.0, 64.0],
        [texture; 6],
    )])])
}

/// The slab's -y face: 256 along its texture's u axis, 64 along v.
const FRONT: &str = "brush[0,0,0..256,16,64]:-y";

fn ok(output: &Output) {
    assert_eq!(output.code, 0, "{output:?}");
}

/// Every face of `document`'s brushes with its polygon.
fn faces_with_polygons(document: &Document) -> Vec<(Face, Vec<DVec3>)> {
    let mut out = Vec::new();
    for brush in document.entities.iter().flat_map(|entity| &entity.brushes) {
        let planes: Vec<Option<Plane>> = brush
            .faces
            .iter()
            .map(|face| Plane::from_points(&face.points))
            .collect();
        let hull = Hull::of(&planes).expect("a closed brush");
        for held in &hull.faces {
            out.push((brush.faces[held.line].clone(), held.polygon.clone()));
        }
    }
    out
}

/// The face of `text` whose outward normal is `normal`, and its polygon.
fn face_facing(text: &str, normal: DVec3) -> (Face, Vec<DVec3>) {
    faces_with_polygons(&parse(text))
        .into_iter()
        .find(|(face, _)| {
            Plane::from_points(&face.points)
                .is_some_and(|plane| plane.normal.distance(normal) < 1e-9)
        })
        .expect("a face with that normal")
}

fn scale(face: &Face) -> [f32; 2] {
    uv::scale(&face.surface).expect("a readable scale")
}

/// How many times a texture `size` texels square repeats across the
/// polygon along each of the face's texture axes, as TrenchBroom draws it.
fn repeats(face: &Face, polygon: &[DVec3], size: f64) -> [f64; 2] {
    let axes = uv::texture_axes(face).expect("texture axes");
    let scale = scale(face);
    [0, 1].map(|axis| {
        let along: Vec<f64> = polygon
            .iter()
            .map(|point| point.dot(axes[axis]) / f64::from(scale[axis]))
            .collect();
        let low = along.iter().copied().fold(f64::INFINITY, f64::min);
        let high = along.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        (high - low) / size
    })
}

/// Face verbs 15 (`fit` half): `fit 2,1` on a 256-wide face of a 64-texel
/// texture sets the scale so two repeats span it along u, one along v,
/// keeping a held negative scale's sign; nothing else of the line changes.
/// A Standard face fits by its base axes alike.
#[test]
fn face_align_fit_two_by_one_on_a_256_wide_face() {
    let before = slab("stone/a");
    let (_root, bench) = in_mod(&before, &["stone/a"]);
    let output = bench.run_face("align", &[FRONT, "fit", "2,1", "--json"]);
    ok(&output);
    let report = json(&output)["realigned"].clone();
    assert_eq!(report["command"], "face align fit");
    assert_eq!(report["faces"], 1);
    let after = bench.text();
    let changed = changed_lines(&before, &after);
    assert_eq!(changed.len(), 1, "{changed:?}");
    assert!(changed[0].1.ends_with("] 0 2 1"), "{changed:?}");
    let (face, polygon) = face_facing(&after, DVec3::NEG_Y);
    assert_eq!(repeats(&face, &polygon, 64.0), [2.0, 1.0]);

    let flipped = before.replacen(
        "[ 1 0 0 0 ] [ 0 0 -1 0 ] 0 1 1",
        "[ 1 0 0 0 ] [ 0 0 -1 0 ] 0 -1 1",
        1,
    );
    let (_root, bench) = in_mod(&flipped, &["stone/a"]);
    ok(&bench.run_face("align", &[FRONT, "fit", "2,1"]));
    let (face, _) = face_facing(&bench.text(), DVec3::NEG_Y);
    assert_eq!(scale(&face), [-2.0, 1.0]);

    let (_root, bench) = in_mod(&standard(&before), &["stone/a"]);
    ok(&bench.run_face("align", &[FRONT, "fit", "2,1"]));
    let (face, polygon) = face_facing(&bench.text(), DVec3::NEG_Y);
    assert_eq!(scale(&face), [2.0, 1.0]);
    assert_eq!(repeats(&face, &polygon, 64.0), [2.0, 1.0]);
}

/// `show`'s alignment object for the one face `term` selects.
fn shown_alignment(bench: &Bench, term: &str) -> serde_json::Value {
    let output = bench.run("show", &[term, "--json"]);
    ok(&output);
    json(&output)["objects"][0]["alignment"].clone()
}

/// Face verbs 21: `show` on the slab's 256-wide face of a 64-texel texture
/// at scale `2 2` reads 0.5 texels per unit on each axis, 2 repeats along
/// u and 0.5 along v (64 tall); a negative scale reads by its size. After
/// `fit 3,1` it reads 3 and 1 repeats, as `fit` set them. On a texture not
/// found it says so and gives no texel numbers. Text prints the same
/// block.
#[test]
fn show_face_alignment_numbers() {
    let at_two = slab("stone/a").replace("] 0 1 1", "] 0 2 2");
    let (root, bench) = in_mod(&at_two, &["stone/a"]);
    let png = root.path().join("textures/stone/a.png");
    assert_eq!(
        shown_alignment(&bench, FRONT),
        serde_json::json!({
            "texture": "found",
            "png": png.display().to_string(),
            "size": [64, 64],
            "scale": [2, 2],
            "texels_per_unit": [0.5, 0.5],
            "repeats": [2, 0.5],
        })
    );
    let text = bench.run("show", &[FRONT]).stdout;
    assert!(
        text.contains(&format!(
            "alignment:\n  texture: found\n  png: {}\n  size: 64,64\n  scale: 2,2\n  \
             texels_per_unit: 0.5,0.5\n  repeats: 2,0.5\n",
            png.display()
        )),
        "{text}"
    );

    bench.replace(&at_two.replacen("] 0 2 2", "] 0 -2 0.25", 1));
    let alignment = shown_alignment(&bench, "brush[0,0,0..256,16,64]:-x");
    assert_eq!(alignment["scale"], serde_json::json!([-2, 0.25]));
    assert_eq!(alignment["texels_per_unit"], serde_json::json!([0.5, 4]));

    ok(&bench.run_face("align", &[FRONT, "fit", "3,1"]));
    let alignment = shown_alignment(&bench, FRONT);
    assert_eq!(
        alignment["repeats"],
        serde_json::json!([3, 1]),
        "{alignment}"
    );

    let (_root, bench) = in_mod(&slab("stone/none"), &["stone/a"]);
    let alignment = shown_alignment(&bench, FRONT);
    assert_eq!(alignment["texture"], "missing");
    assert_eq!(alignment["scale"], serde_json::json!([1, 1]));
    for field in ["png", "size", "texels_per_unit", "repeats"] {
        assert!(alignment[field].is_null(), "{field}: {alignment}");
    }
    let text = bench.run("show", &[FRONT]).stdout;
    assert!(
        text.contains("alignment:\n  texture: missing\n  png: none\n"),
        "{text}"
    );
}

/// TrenchBroom projects a Valve 220 texture along the face's axes as
/// stated (`UVCoordSystem::computeUVCoords`), so an axis of length 2 draws
/// the texture twice as often. `fit 1,1` on a 256-wide face whose u axis
/// is `[2 0 0]` sets u scale 8, one repeat; `show` reads 1 repeat and a
/// quarter texel per unit along it.
#[test]
fn fit_and_show_project_along_the_axis_as_stated() {
    let long_u = slab("stone/a").replacen(
        "[ 1 0 0 0 ] [ 0 0 -1 0 ] 0 1 1",
        "[ 2 0 0 0 ] [ 0 0 -1 0 ] 0 1 1",
        1,
    );
    let (_root, bench) = in_mod(&long_u, &["stone/a"]);
    let alignment = shown_alignment(&bench, FRONT);
    assert_eq!(
        alignment["repeats"],
        serde_json::json!([8, 1]),
        "{alignment}"
    );
    assert_eq!(alignment["texels_per_unit"], serde_json::json!([2, 1]));
    ok(&bench.run_face("align", &[FRONT, "fit", "1,1"]));
    let (face, polygon) = face_facing(&bench.text(), DVec3::NEG_Y);
    assert_eq!(scale(&face), [8.0, 1.0]);
    assert_eq!(repeats(&face, &polygon, 64.0), [1.0, 1.0]);
    let alignment = shown_alignment(&bench, FRONT);
    assert_eq!(
        alignment["repeats"],
        serde_json::json!([1, 1]),
        "{alignment}"
    );
    assert_eq!(alignment["texels_per_unit"], serde_json::json!([0.25, 1]));
}

/// `show --json` stays JSON whatever a face holds: a scale past the largest
/// `f32` (TrenchBroom reads it as infinite) prints `null`, and so does
/// what follows from it; a Valve 220 axis of length 0 reads 0 texels and 0
/// repeats along it, as TrenchBroom projects it.
#[test]
fn show_prints_null_for_a_number_json_cannot_hold() {
    let huge = slab("stone/a").replacen(
        "[ 1 0 0 0 ] [ 0 0 -1 0 ] 0 1 1",
        "[ 1 0 0 0 ] [ 0 0 -1 0 ] 0 1e39 1",
        1,
    );
    let (_root, bench) = in_mod(&huge, &["stone/a"]);
    let alignment = shown_alignment(&bench, FRONT);
    assert_eq!(
        alignment["scale"],
        serde_json::json!([null, 1]),
        "{alignment}"
    );
    assert_eq!(
        alignment["repeats"],
        serde_json::json!([0, 1]),
        "{alignment}"
    );

    let flat_u = slab("stone/a").replacen(
        "[ 1 0 0 0 ] [ 0 0 -1 0 ] 0 1 1",
        "[ 0 0 0 0 ] [ 0 0 -1 0 ] 0 1 1",
        1,
    );
    let (_root, bench) = in_mod(&flat_u, &["stone/a"]);
    let alignment = shown_alignment(&bench, FRONT);
    assert_eq!(
        alignment["texels_per_unit"],
        serde_json::json!([0, 1]),
        "{alignment}"
    );
    assert_eq!(
        alignment["repeats"],
        serde_json::json!([0, 1]),
        "{alignment}"
    );
}

/// A fit whose scale no map can hold, or one TrenchBroom draws as 1
/// (within 0.001 of 0), refuses, exit 1, naming the face; nothing is
/// written.
#[test]
fn fit_refuses_a_scale_it_cannot_write() {
    for (counts, says) in [
        ("1e-40,1", "the edit would write inf for its u scale"),
        (
            "1000000,1",
            "the fit needs u scale 4e-06, within 0.001 of 0",
        ),
    ] {
        let (_root, bench) = in_mod(&slab("stone/a"), &["stone/a"]);
        let before = bench.text();
        let output = bench.run_face("align", &[FRONT, "fit", counts]);
        assert_eq!(output.code, 1, "{counts}: {output:?}");
        assert!(
            output.stderr.contains(&format!("'{FRONT}': {says}")),
            "{counts}: {}",
            output.stderr
        );
        assert_eq!(bench.text(), before, "{counts} wrote");
    }
}

/// Face verbs 19: `fit` with no counts gives one repeat on each axis.
#[test]
fn face_align_fit_defaults_to_one_repeat() {
    let (_root, bench) = in_mod(&slab("stone/a"), &["stone/a"]);
    ok(&bench.run_face("align", &[FRONT, "fit"]));
    let (face, polygon) = face_facing(&bench.text(), DVec3::NEG_Y);
    assert_eq!(scale(&face), [4.0, 1.0]);
    assert_eq!(repeats(&face, &polygon, 64.0), [1.0, 1.0]);
}

/// Face verbs 15 (`fit` refusals, research FT-1): a texture not found
/// refuses, naming it; one whose PNG is found but cannot be read refuses,
/// naming the file. Nothing is written.
#[test]
fn face_align_fit_refuses_a_texture_it_cannot_size() {
    let (root, bench) = in_mod(&slab("stone/none"), &["stone/a"]);
    let before = bench.text();
    let output = bench.run_face("align", &[FRONT, "fit"]);
    assert_eq!(output.code, 1, "{output:?}");
    assert!(
        output
            .stderr
            .contains("texture `stone/none` (1 face) is not found"),
        "{}",
        output.stderr
    );
    assert_eq!(bench.text(), before);

    let unreadable = root.path().join("textures/stone/bad.png");
    std::fs::write(&unreadable, b"not a png").expect("the file writes");
    bench.replace(&slab("stone/bad"));
    let output = bench.run_face("align", &["brush[0,0,0..256,16,64]", "fit"]);
    assert_eq!(output.code, 1, "{output:?}");
    assert!(
        output.stderr.contains("texture `stone/bad` (6 faces)")
            && output.stderr.contains("bad.png cannot be read as a PNG"),
        "{}",
        output.stderr
    );
    assert_eq!(bench.text(), slab("stone/bad"));
}

/// The face lines of a box whose six faces take `scales` in cuboid order,
/// every one `stone/a`.
fn box_at_scales(min: f64, scales: [&str; 6]) -> String {
    faces_at("stone/a", "1 1", min)
        .lines()
        .zip(scales)
        .map(|(line, scale)| format!("{}\n", line.replace("] 0 1 1", &format!("] 0 {scale}"))))
        .collect()
}

/// Default alignment 4 (research DA-1): `reset` over every `stone/a` face
/// tallies the map as read, so faces mostly at `2 2` all take `2 2`, the
/// lines already there keeping their text; over a tie, the project's
/// default.
#[test]
fn face_align_reset_tallies_the_map_as_read() {
    let before = map(&[worldspawn(&[
        faces_at("stone/a", "2 2", 0.0),
        faces_at("stone/a", "2 2", 64.0),
        faces_at("stone/a", "1 1", 128.0),
    ])]);
    let bench = Bench::new(&before);
    let all = ["kind:face", "texture:stone/a", "--all", "reset", "--json"];
    let output = bench.run_face("align", &all);
    ok(&output);
    let after = bench.text();
    let changed = changed_lines(&before, &after);
    assert_eq!(changed.len(), 6, "{changed:?}");
    for (old, new) in &changed {
        assert_eq!(*new, old.replace("] 0 1 1", "] 0 2 2"));
    }
    let report = json(&output);
    assert_eq!(report["realigned"]["command"], "face align reset");
    assert_eq!(report["realigned"]["faces"], 6);
    assert_eq!(
        report["new_faces"][0]["scale"],
        serde_json::json!({"value": [2, 2], "source": "map", "faces": 12, "of": 18})
    );
    assert!(
        report["notes"][0]
            .as_str()
            .is_some_and(|note| note.starts_with("12 selected faces already hold")),
        "{report}"
    );

    let tie = map(&[worldspawn(&[box_at_scales(
        0.0,
        ["2 2", "2 2", "1 1", "1 1", "2 2", "1 1"],
    )])]);
    let bench = Bench::new(&tie);
    project(&bench, "[trenchbroom.face_defaults]\nscale = [4, 4]\n");
    let output = bench.run_face("align", &all);
    ok(&output);
    for (face, _) in faces_with_polygons(&parse(&bench.text())) {
        assert_eq!(scale(&face), [4.0, 4.0]);
    }
    assert_eq!(json(&output)["new_faces"][0]["scale"]["source"], "project");
}

/// `reset` writes the alignment a new face of the texture takes on the
/// face's plane, as `brush box` writes it, project offset and rotation
/// included; a Valve 220 face takes the constructed axes, a Standard face
/// its fields. The name stays. A project rotation outside `[0, 360)` is
/// written as the create verbs write it, not normalised: reset sets the
/// rotation from the new-face rule.
#[test]
fn face_align_reset_writes_a_new_faces_alignment() {
    for rotation in ["30", "-30"] {
        let table =
            format!("[trenchbroom.face_defaults]\noffset = [16, 8]\nrotation = {rotation}\n");
        let held = map(&[worldspawn(&[faces_at("stone/a", "1 1", 0.0)
            .replace(" 0 ] [", " 5 ] [")
            .replace("] 0 1 1", "] 15 1 1")])]);

        let reset = Bench::new(&held);
        project(&reset, &table);
        ok(&reset.run_face("align", &["brush[0,0,0..64,64,64]", "reset"]));
        let made = Bench::new(&map(&[worldspawn(&[faces_at("stone/a", "1 1", 0.0)])]));
        project(&made, &table);
        ok(&made.run_brush("box", &["0,0,128..64,64,192", "--texture", "stone/a"]));
        for normal in [
            DVec3::X,
            DVec3::NEG_X,
            DVec3::Y,
            DVec3::NEG_Y,
            DVec3::Z,
            DVec3::NEG_Z,
        ] {
            let (reset_face, _) = face_facing(&reset.text(), normal);
            let made_face = faces_with_polygons(&parse(&made.text()))
                .into_iter()
                .map(|(face, _)| face)
                .rfind(|face| {
                    Plane::from_points(&face.points)
                        .is_some_and(|plane| plane.normal.distance(normal) < 1e-9)
                })
                .expect("the new box's face");
            assert_eq!(reset_face.surface.texture, "stone/a");
            let reset_alignment = Alignment::read(&reset_face.surface).expect("an alignment");
            assert_eq!(
                Some(reset_alignment),
                Alignment::read(&made_face.surface),
                "{rotation} {normal}"
            );
            assert_eq!(reset_alignment.attributes.rotation.to_string(), rotation);
        }

        let reset = Bench::new(&standard(&held));
        project(&reset, &table);
        ok(&reset.run_face("align", &["brush[0,0,0..64,64,64]", "reset"]));
        for line in reset.text().lines().filter(|line| line.starts_with('(')) {
            assert!(
                line.ends_with(&format!(" stone/a 16 8 {rotation} 1 1")),
                "{line}"
            );
        }
    }
}

/// A mode `face align` does not take, or none, is a bad argument.
#[test]
fn face_align_argument_refusals() {
    let bench = Bench::new(&slab("stone/a"));
    let before = bench.text();
    for args in [
        &[FRONT][..],
        &[FRONT, "twist"],
        &[FRONT, "fit", "2"],
        &[FRONT, "fit", "2,-1"],
        &["reset"],
    ] {
        let output = bench.run_face("align", args);
        assert_eq!(output.code, 2, "{args:?}: {output:?}");
        assert_eq!(bench.text(), before);
    }
}
