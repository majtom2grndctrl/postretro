//! Face edits against maps TrenchBroom 2026.2 saved: each case runs a verb
//! on the map TrenchBroom had open and compares the faces the edit reaches
//! with the map TrenchBroom saved after the same edit. The maps are
//! `tests/fixtures/map/tb/`, texture lock on, every texture 64 texels
//! square.
//!
//! TrenchBroom's sync rewrites every face of a linked copy, the ones the
//! edit left alone included, and turns their Valve 220 rotation fields,
//! which it does not draw from. The verbs leave those faces as they are, so
//! the cases compare only the faces the edit reaches.
//!
//! See: context/lib/testing_guide.md

use std::path::PathBuf;

use glam::{DMat3, DVec3};

use super::face_carry_tests::in_mod;
use super::linked_tests::proves;
use super::tests::{Bench, changed_lines, json};
use crate::map::document::{Document, Face, Surface, SurfaceField};
use crate::map::edit::transform::centres;
use crate::map::edit::uv;
use crate::map::merge_brushes::linked::Motion;
use crate::map::test_maps::parse;
use crate::map::vm;

/// The project the maps were made in: every default set.
const EVERY_DEFAULT: &str = "offset = [16, 8]\nrotation = 30\nscale = [2, 2]\n";
/// The same project with only its scale.
const SCALE_ONLY: &str = "scale = [2, 2]\n";

/// The source instance of F2's and F3's link, a box `0..128` on each axis,
/// and F2's mirrored copy.
const SOURCE: &str = "brush[0,0,0..128,128,128]";
const F2_MIRRORED: &str = "brush[0,256,0..128,384,128]";

fn saved(name: &str) -> String {
    let root = std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
    let path = PathBuf::from(root).join(format!("tests/fixtures/map/tb/{name}.map"));
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// `text` in a project whose `[trenchbroom.face_defaults]` is `defaults`.
fn in_project(text: &str, defaults: &str) -> (tempfile::TempDir, Bench) {
    let (root, bench) = in_mod(text, &["kit/stone_a", "kit/stone_b"]);
    let manifest = format!(
        "[package]\nname = \"face-fixtures\"\nmod = \"fx\"\n\n[trenchbroom.face_defaults]\n{defaults}"
    );
    std::fs::write(root.path().join("postretro.toml"), manifest).expect("the manifest writes");
    (root, bench)
}

/// `before` after `face command args`, in the project `defaults` describes.
fn edited(before: &str, defaults: &str, command: &str, args: &[&str]) -> Document {
    let (_root, bench) = in_project(&saved(before), defaults);
    let output = bench.run_face(command, args);
    assert_eq!(output.code, 0, "{command} {args:?}: {output:?}");
    parse(&bench.text())
}

/// Every face of `document`, as `(entity, brush, line)`.
fn faces(document: &Document) -> Vec<((usize, usize, usize), &Face)> {
    let mut all = Vec::new();
    for (entity, held) in document.entities.iter().enumerate() {
        for (brush, held) in held.brushes.iter().enumerate() {
            for (line, face) in held.faces.iter().enumerate() {
                all.push(((entity, brush, line), face));
            }
        }
    }
    all
}

/// Whether two face lines hold one alignment: the same name and words, and
/// numbers within `1e-12`. TrenchBroom takes sine and cosine from its
/// platform's math library and the verbs from `libm`, so an axis may sit a
/// few units in the last place apart; offsets, rotations and scales are
/// `f32`, whose steps are far coarser.
fn same(ours: &Surface, theirs: &Surface) -> bool {
    ours.texture == theirs.texture
        && ours.fields.len() == theirs.fields.len()
        && ours
            .fields
            .iter()
            .zip(&theirs.fields)
            .all(|pair| match pair {
                (SurfaceField::Number(a), SurfaceField::Number(b)) => (a - b).abs() <= 1e-12,
                (a, b) => a == b,
            })
}

/// The faces `ours` changed from the map `before`, `count` of them, each as
/// TrenchBroom left it in the map `after`.
fn assert_changed_as_saved(before: &str, ours: &Document, after: &str, count: usize) {
    let (before, theirs) = (parse(&saved(before)), parse(&saved(after)));
    let (before, ours, theirs) = (faces(&before), faces(ours), faces(&theirs));
    assert_eq!(before.len(), ours.len());
    assert_eq!(theirs.len(), ours.len());
    let mut changed = 0;
    for ((read, ours), theirs) in before.iter().zip(&ours).zip(&theirs) {
        assert_eq!(ours.0, theirs.0);
        if read.1.surface == ours.1.surface {
            continue;
        }
        changed += 1;
        assert!(
            same(&ours.1.surface, &theirs.1.surface),
            "{after}, face {:?}:\nours   {:?}\ntheirs {:?}",
            ours.0,
            ours.1.surface,
            theirs.1.surface
        );
    }
    assert_eq!(changed, count, "{after}: faces changed");
}

#[test]
fn a_new_face_takes_the_alignment_trenchbroom_gives_it() {
    for name in ["f1-valve", "f1-standard"] {
        // A texture the map does not hold, so every field comes from the
        // project, as a new brush's does in TrenchBroom.
        let (_root, bench) = in_project(&saved(name), EVERY_DEFAULT);
        let output = bench.run_brush(
            "box",
            &["256,0,-16..400,144,16", "--texture", "kit/stone_b"],
        );
        assert_eq!(output.code, 0, "{output:?}");
        let ours = parse(&bench.text());
        let brushes = &ours.entities[0].brushes;
        assert_eq!(brushes.len(), 2);
        for theirs in &brushes[0].faces {
            let normal = vm::Plane::from_points(&theirs.points)
                .expect("a plane")
                .normal;
            let made = brushes[1]
                .faces
                .iter()
                .find(|face| {
                    let plane = vm::Plane::from_points(&face.points).expect("a plane");
                    vm::dot(plane.normal, normal) > 0.999
                })
                .expect("a box has a face each way");
            let mut made = made.surface.clone();
            made.texture.clone_from(&theirs.surface.texture);
            assert!(
                same(&made, &theirs.surface),
                "{name}, normal {normal}:\nours   {made:?}\ntheirs {:?}",
                theirs.surface
            );
        }
    }
}

/// `retexture` of one wall of the source changes only the name on each copy.
/// TrenchBroom's save holds the same names, and turns each copy's rotation
/// field, which it does not draw from. The copies hold the fields
/// TrenchBroom gave them when they were placed, never a sync's, and still
/// draw as the source, so none is flagged.
#[test]
fn a_linked_retexture_changes_only_the_names_trenchbroom_changed() {
    let before = saved("f2-before");
    let (_root, bench) = in_project(&before, EVERY_DEFAULT);
    let output = bench.run(
        "retexture",
        &[&format!("{SOURCE}:-x"), "kit/stone_b", "--json"],
    );
    assert_eq!(output.code, 0, "{output:?}");
    assert_eq!(json(&output)["notes"], serde_json::json!([]));
    let ours = bench.text();
    let changed = changed_lines(&before, &ours);
    assert_eq!(changed.len(), 3, "{changed:?}");
    for (old, new) in &changed {
        assert_eq!(*new, old.replacen("kit/stone_a", "kit/stone_b", 1));
    }
    let names = |text: &str| -> Vec<String> {
        faces(&parse(text))
            .into_iter()
            .map(|(_, face)| face.surface.texture.clone())
            .collect()
    };
    assert_eq!(names(&ours), names(&saved("f2-retexture")));
}

/// `face set rotation` on one face of a link's instance, the face and its
/// carried copies: a wall and the top of the source, and the floor of the
/// mirrored copy.
#[test]
fn a_linked_rotation_lands_as_trenchbroom_syncs_it() {
    for (face, after) in [
        (format!("{SOURCE}:-x"), "f2-rotation-90"),
        (format!("{SOURCE}:+z"), "f2-rotation-90-top"),
        (format!("{F2_MIRRORED}:-z"), "f2-rotation-90-mirror-floor"),
    ] {
        let ours = edited("f2-before", EVERY_DEFAULT, "set", &[&face, "rotation=90"]);
        assert_changed_as_saved("f2-before", &ours, after, 3);
    }
}

/// `face align reset` gives a face the project's defaults, where
/// TrenchBroom's reset gives offset 0, rotation 0 and the configured scale.
/// In a project that sets only a scale the two agree on all but the scale,
/// which the verb takes from the map's own faces.
#[test]
fn a_linked_reset_writes_trenchbrooms_axes_offset_and_rotation() {
    let mut ours = edited(
        "f2-before",
        SCALE_ONLY,
        "align",
        &[&format!("{SOURCE}:-x"), "reset"],
    );
    let read = parse(&saved("f2-before"));
    let read: Vec<Surface> = faces(&read)
        .into_iter()
        .map(|(_, face)| face.surface.clone())
        .collect();
    let lines = ours
        .entities
        .iter_mut()
        .flat_map(|entity| &mut entity.edit().brushes)
        .flat_map(|brush| &mut brush.edit().faces);
    for (face, read) in lines.zip(&read) {
        if face.surface == *read {
            continue;
        }
        let rotation = uv::rotation_field(&face.surface);
        for at in [rotation + 1, rotation + 2] {
            assert_eq!(face.surface.fields[at], SurfaceField::Number(1.0));
            face.surface.fields[at] = SurfaceField::Number(2.0);
        }
    }
    assert_changed_as_saved("f2-before", &ours, "f2-reset", 3);
}

#[test]
fn a_standard_carry_at_30_degrees_lands_as_trenchbroom_syncs_it() {
    let ours = edited(
        "f3-before",
        EVERY_DEFAULT,
        "set",
        &[&format!("{SOURCE}:-x"), "offset+=16,0"],
    );
    assert_changed_as_saved("f3-before", &ours, "f3-offset", 2);
}

/// TrenchBroom's Alt-click (projection) and Alt-Shift-click (rotation) from
/// a floor onto the slope beside it.
#[test]
fn face_copy_writes_the_line_trenchbroom_saved() {
    for map in ["f5", "f5s"] {
        for wrap in ["projection", "rotation"] {
            let before = format!("{map}-before");
            let ours = edited(
                &before,
                EVERY_DEFAULT,
                "copy",
                &[
                    "brush[-128,-128,-16..0,128,0]:+z",
                    "brush[0,-128,0..128,128,64]:(-0.4472,0,0.8944)",
                    "--wrap",
                    wrap,
                ],
            );
            assert_changed_as_saved(&before, &ours, &format!("{map}-copy-{wrap}"), 1);
        }
    }
}

/// Standard texture lock under TrenchBroom's own turns and flips of one
/// brush about its centre. TrenchBroom reorders the faces, so each is
/// matched by the plane it lands on.
#[test]
fn standard_lock_writes_the_fields_trenchbroom_saved() {
    let centre = DVec3::new(128.0, 96.0, 64.0);
    let about = |x: DVec3, y: DVec3, z: DVec3| {
        let rotation = DMat3::from_cols(x, y, z);
        Motion {
            rotation,
            translation: centre - rotation * centre,
        }
    };
    let (x, y, z) = (DVec3::X, DVec3::Y, DVec3::Z);
    let before = parse(&saved("f4-before"));
    let before = &before.entities[0].brushes[0].faces;
    let centres = centres(before);
    for (after, motion) in [
        ("f4-quarter", about(y, -x, z)),
        ("f4-half", about(-x, -y, z)),
        ("f4-flip-x", about(-x, y, z)),
        ("f4-flip-y", about(x, -y, z)),
        ("f4-flip-z", about(x, y, -z)),
    ] {
        let theirs = parse(&saved(after));
        let theirs = &theirs.entities[0].brushes[0].faces;
        assert_eq!(theirs.len(), before.len());
        for (face, &held) in before.iter().zip(&centres) {
            let ours = uv::transform(face, held, &motion, [64, 64]);
            let normal = vm::Plane::from_points(&face.points)
                .expect("a plane")
                .normal;
            let landed = motion.rotation * normal;
            let theirs = theirs
                .iter()
                .find(|face| {
                    let plane = vm::Plane::from_points(&face.points).expect("a plane");
                    vm::dot(plane.normal, landed) > 0.999
                })
                .expect("a face each way");
            assert!(
                same(&ours, &theirs.surface),
                "{after}, normal {landed}:\nours   {ours:?}\ntheirs {:?}",
                theirs.surface
            );
        }
    }
}

/// `verb args` on the box TrenchBroom turned and flipped about its centre,
/// against the map it saved: every face in its order, its points as written,
/// and its fields.
fn assert_writes_the_lines_saved(verb: &str, args: &[&str], after: &str) {
    let before = saved("f4-before");
    let selected = ["brush[64,32,0..192,160,128]"];
    let theirs = parse(&saved(after));
    // About the centre as typed, and as the default pivot.
    for about in [args, &args[..1]] {
        let (_root, bench) = in_project(&before, EVERY_DEFAULT);
        let output = bench.run(verb, &[&selected[..], about].concat());
        assert_eq!(output.code, 0, "{verb} {about:?}: {output:?}");
        let ours = parse(&bench.text());
        let (ours, theirs) = (faces(&ours), faces(&theirs));
        assert_eq!(ours.len(), theirs.len());
        for ((_, ours), (_, theirs)) in ours.into_iter().zip(theirs) {
            assert_eq!(ours.points, theirs.points, "{after}");
            assert!(
                same(&ours.surface, &theirs.surface),
                "{after}:\nours   {:?}\ntheirs {:?}",
                ours.surface,
                theirs.surface
            );
        }
    }
}

#[test]
fn rotate_writes_the_lines_trenchbroom_saved() {
    for (turn, after) in [("90", "f4-quarter"), ("180", "f4-half")] {
        assert_writes_the_lines_saved("rotate", &[turn, "--about", "128,96,64"], after);
    }
}

#[test]
fn mirror_writes_the_lines_trenchbroom_saved() {
    for (axis, at) in [("x", "128"), ("y", "96"), ("z", "64")] {
        let after = format!("f4-flip-{axis}");
        assert_writes_the_lines_saved("mirror", &[axis, "--about", at], &after);
    }
}

/// The links TrenchBroom made, one Valve 220 with a quarter turn and a
/// mirror, one Standard at 30 degrees: a member turned or flipped, and a
/// whole instance, leave copies that prove, and only the whole instance's
/// transformation changes.
#[test]
fn rotate_and_mirror_keep_links_trenchbroom_saved() {
    let placements = |text: &str| -> Vec<Option<String>> {
        let held = parse(text);
        let groups = held.entities.iter().skip(1);
        groups
            .map(|group| group.property("_tb_transformation").map(str::to_string))
            .collect()
    };
    for map in ["f2-before", "f3-before"] {
        let before = saved(map);
        assert!(proves(&before));
        for (verb, last) in [
            ("rotate", "90"),
            ("rotate", "180"),
            ("rotate", "270"),
            ("mirror", "x"),
            ("mirror", "y"),
            ("mirror", "z"),
        ] {
            for (selected, regrouped) in [(SOURCE, 0), ("group#1", 1)] {
                // Off the box's centre, where a flip would change nothing.
                let about = if verb == "rotate" { "16,-8,0" } else { "24" };
                let (_root, bench) = in_project(&before, EVERY_DEFAULT);
                let output = bench.run(verb, &[selected, last, "--about", about]);
                assert_eq!(output.code, 0, "{map} {verb} {last} {selected}: {output:?}");
                let after = bench.text();
                assert_ne!(after, before);
                assert!(proves(&after), "{map} {verb} {last} {selected}: {after}");
                let changed = placements(&before)
                    .into_iter()
                    .zip(placements(&after))
                    .filter(|(read, wrote)| read != wrote)
                    .count();
                assert_eq!(changed, regrouped, "{map} {verb} {last} {selected}");
            }
        }
    }
}
