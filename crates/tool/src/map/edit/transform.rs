//! A brush under a rigid motion as TrenchBroom 2026.2 transforms it with
//! texture lock on: each face's three stored points move and snap within
//! 0.001, a mirror swaps its last two, its texture fields follow the general
//! texture lock (`edit::uv`), and the faces re-sort by plane. A pure
//! translation of a Valve 220 face keeps the axes and the texel under the
//! face centre, and turns the rotation field by the angle from `u` to `v`,
//! as TrenchBroom's lock does on any transform.
//!
//! The file also exports `locked_surface`, one face's texture fields for a
//! brush shifted (`push`), `centres`, the point texture lock holds still, and
//! `face_order`, the plane sort `exact/write.rs` reuses.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::cmp::Ordering;

use glam::DVec3;

use super::uv::{self, parallel};
use crate::map::document::{Brush, Face, Surface};
use crate::map::geometry::{Hull, Plane};
use crate::map::merge_brushes::linked::Motion;
use crate::map::query::diff::textures::Size;
use crate::map::vm;

/// The rotation field a Valve 220 face writes after a translation with
/// texture lock: `rotation` turned by the angle from `u` to `v` about the
/// face's `normal`.
pub(crate) fn lock_rotation(rotation: f64, axes: [DVec3; 2], normal: DVec3) -> f64 {
    uv::from_f32(parallel::turned_rotation(
        rotation as f32,
        axes,
        normal,
        &vm::Mat4::IDENTITY,
    ))
}

/// The points of a face line after `motion`, as TrenchBroom writes them:
/// each snapped to a whole number within 0.001, the last two swapped under a
/// mirror so they still wind clockwise seen from outside.
pub(crate) fn moved_points(points: &[DVec3; 3], motion: &Motion) -> [DVec3; 3] {
    let mut moved = points.map(|point| {
        let moved = motion.point(point);
        DVec3::new(
            vm::correct(moved.x, 0),
            vm::correct(moved.y, 0),
            vm::correct(moved.z, 0),
        )
    });
    if motion.mirrors() {
        moved.swap(1, 2);
    }
    moved
}

/// `face` after `motion`; `centre` is its centre before it, `size` its
/// texture's size as TrenchBroom finds it.
fn transform_face(face: &Face, motion: &Motion, centre: DVec3, size: Size) -> Face {
    let mut moved = face.clone();
    moved.points = moved_points(&face.points, motion);
    moved.source.text = None;
    moved.surface = uv::transform(face, centre, motion, size);
    moved
}

/// Each face's centre: the average of its polygon's vertices, as
/// TrenchBroom takes it; the average of its three points where the faces
/// bound no solid. Texture lock keeps the texel there.
pub(crate) fn centres(faces: &[Face]) -> Vec<DVec3> {
    let planes: Vec<Option<Plane>> = faces
        .iter()
        .map(|face| Plane::from_points(&face.points))
        .collect();
    let hull = Hull::of(&planes);
    faces
        .iter()
        .enumerate()
        .map(|(line, face)| {
            hull.as_ref()
                .and_then(|hull| hull.faces.iter().find(|held| held.line == line))
                .filter(|held| !held.polygon.is_empty())
                .map_or_else(
                    || (face.points[0] + face.points[1] + face.points[2]) / 3.0,
                    |held| held.polygon.iter().copied().sum::<DVec3>() / held.polygon.len() as f64,
                )
        })
        .collect()
}

/// TrenchBroom's face order: by boundary normal, x then y then z, then by
/// plane distance.
pub(crate) fn face_order(a: &Face, b: &Face) -> Ordering {
    // TrenchBroom compares values, so `-0` equals `0`; `total_cmp` alone
    // would put a `-0` component first and skip the components after it.
    let by = |a: f64, b: f64| (a + 0.0).total_cmp(&(b + 0.0));
    match (Plane::from_points(&a.points), Plane::from_points(&b.points)) {
        (Some(a), Some(b)) => by(a.normal.x, b.normal.x)
            .then(by(a.normal.y, b.normal.y))
            .then(by(a.normal.z, b.normal.z))
            .then(by(a.distance, b.distance)),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

/// Face line `line` of a brush holding `faces`, with its texture fields as
/// `move` writes them for the whole brush shifted by `delta`: texture lock
/// about the face's centre in that brush. Its points are left to the caller.
pub(crate) fn locked_surface(faces: &[Face], line: usize, delta: DVec3, size: Size) -> Surface {
    let centre = centres(faces)[line];
    uv::transform(&faces[line], centre, &Motion::shift(delta), size)
}

/// Carry `brush` by `motion` with texture lock, `size` giving each texture's
/// size. Its label and the text around it stay; every face line reprints.
pub(crate) fn transform_brush(brush: &mut Brush, motion: &Motion, size: impl Fn(&str) -> Size) {
    let centres = centres(&brush.faces);
    let mut faces: Vec<Face> = brush
        .faces
        .iter()
        .zip(centres)
        .map(|(face, centre)| transform_face(face, motion, centre, size(&face.surface.texture)))
        .collect();
    // Leads stay in place; the faces under them re-sort.
    let leads: Vec<String> = faces.iter().map(|face| face.source.lead.clone()).collect();
    faces.sort_by(face_order);
    for (face, lead) in faces.iter_mut().zip(leads) {
        face.source.lead = lead;
    }
    brush.edit().faces = faces;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valve_rotation_turns_by_the_angle_from_u_to_v() {
        // A floor face as TrenchBroom writes it: u = +x, v = -y, normal +z.
        let turned = lock_rotation(0.0, [DVec3::X, DVec3::NEG_Y], DVec3::Z);
        assert_eq!(turned, 270.0);
        let turned = lock_rotation(0.0, [DVec3::X, DVec3::Y], DVec3::Z);
        assert_eq!(turned, 90.0);
    }

    fn face(points: [DVec3; 3]) -> Face {
        Face {
            points,
            surface: crate::map::document::Surface {
                texture: "wall".to_string(),
                fields: Vec::new(),
            },
            source: crate::map::document::Node {
                lead: String::new(),
                text: None,
            },
        }
    }

    #[test]
    fn face_order_reads_negative_zero_as_zero() {
        // Normal (-0, 1, 0): the cross product leaves x at -0.
        let up = face([DVec3::ZERO, DVec3::new(0.0, 0.0, -1.0), DVec3::X]);
        let normal = Plane::from_points(&up.points).expect("a plane").normal;
        assert!(normal.x == 0.0 && normal.x.is_sign_negative(), "{normal:?}");
        assert_eq!(normal.y, 1.0);
        // Normal (0, -1, 0).
        let down = face([DVec3::ZERO, DVec3::Z, DVec3::X]);
        let normal = Plane::from_points(&down.points).expect("a plane").normal;
        assert!(normal.x == 0.0 && normal.x.is_sign_positive(), "{normal:?}");
        // x ties, so y decides: -1 before 1.
        assert_eq!(face_order(&down, &up), Ordering::Less);
        assert_eq!(face_order(&up, &down), Ordering::Greater);
    }

    /// Dev-map brushes moved by [`REGRESSION_DELTAS`], one line per map: a
    /// hash of the map's text and the texture sizes its moves wrap by, then
    /// a hash of the moved face lines, recorded from the general
    /// texture-lock rule (`edit::uv`). Valve 220 lines equal the bytes a
    /// plain translation wrote before the rule existed; Standard lines
    /// follow TrenchBroom v2026.2 (`vm::correct`, the `f32` scale,
    /// `rotateAxes`). A map or a texture that changed, or a new map, has no
    /// recorded line and is unchecked. A recorded map whose lines differ
    /// means translation lock no longer writes what it did: find the lines
    /// before re-recording.
    const RECORDED: &str = include_str!("../../../tests/fixtures/map/translation-golden.tsv");

    /// A whole-unit move, a mixed-sign one and a fractional one.
    const REGRESSION_DELTAS: [DVec3; 3] = [
        DVec3::new(16.0, 32.0, 48.0),
        DVec3::new(-24.0, 40.0, -8.0),
        DVec3::new(0.5, -1.25, 7.0),
    ];

    /// The tracked dev maps. TrenchBroom's `autosave/` copies are left out:
    /// they are local, untracked files and would make the digest differ per
    /// machine.
    fn tracked_dev_maps() -> Vec<std::path::PathBuf> {
        let crate_root = std::path::PathBuf::from(
            std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"),
        );
        crate::map::document_tests::maps_under(&crate_root.join("../../content/dev/maps"))
    }

    /// Pure translation through the general rule writes the recorded lines
    /// for every recorded dev map: Valve 220 lines as a plain translation
    /// wrote them before the rule, Standard lines as TrenchBroom v2026.2
    /// writes them. To record, run it with
    /// `POSTRETRO_TRANSLATION_GOLDEN_RECORD` naming the file to write.
    #[test]
    fn translation_through_the_general_rule_matches_shipped_move() {
        let recorded: std::collections::HashMap<&str, &str> = RECORDED
            .lines()
            .filter(|line| !line.starts_with('#'))
            .filter_map(|line| line.split_once('\t'))
            .collect();
        let mut fresh = std::collections::BTreeSet::new();
        let mut checked = 0usize;
        for path in &tracked_dev_maps() {
            let text = std::fs::read_to_string(path).expect("a dev map reads");
            let mut input = blake3::Hasher::new();
            input.update(text.as_bytes());
            let document = crate::map::document::Document::parse(text)
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            let sizes = crate::map::query::diff::textures::TextureSizes::for_map(path);
            let brushes = || document.entities.iter().flat_map(|entity| &entity.brushes);
            let textures: std::collections::BTreeSet<&str> = brushes()
                .flat_map(|brush| &brush.faces)
                .map(|face| face.surface.texture.as_str())
                .collect();
            for texture in textures {
                input.update(format!("{texture} {:?}\n", sizes.size(texture)).as_bytes());
            }
            let mut output = blake3::Hasher::new();
            let mut lines = 0usize;
            for brush in brushes() {
                for delta in REGRESSION_DELTAS {
                    let mut moved = brush.clone();
                    transform_brush(&mut moved, &Motion::shift(delta), |texture| {
                        sizes.size(texture)
                    });
                    for face in &moved.faces {
                        output.update(crate::map::style::face_line(face, "\n").as_bytes());
                        lines += 1;
                    }
                }
            }
            let (input, output) = (input.finalize().to_hex(), output.finalize().to_hex());
            if let Some(&expected) = recorded.get(input.as_str()) {
                assert_eq!(output.as_str(), expected, "{}", path.display());
                checked += lines;
            }
            fresh.insert(format!("{input}\t{output}\n"));
        }
        if let Some(path) = std::env::var_os("POSTRETRO_TRANSLATION_GOLDEN_RECORD") {
            let mut text = String::from("# Dev-map brushes moved by `move` (edit/transform.rs).\n");
            text.extend(fresh);
            std::fs::write(path, text).expect("the record writes");
            return;
        }
        assert!(
            checked > 100_000,
            "only {checked} face lines are recorded; look over the maps that changed and re-record"
        );
    }

    #[test]
    fn offsets_keep_the_centre_texel_and_wrap_toward_zero() {
        // A floor face, u = +x at scale 1, its u offset after `delta`.
        let u_offset = |offset: f64, centre: DVec3, delta: DVec3, size: Size| {
            let text = format!(
                "{{\n\"classname\" \"worldspawn\"\n{{\n( 0 0 0 ) ( 0 1 0 ) ( 1 0 0 ) wall [ 1 0 0 {offset} ] [ 0 -1 0 0 ] 0 1 1\n}}\n}}\n"
            );
            let document = crate::map::document::Document::parse(text).expect("a face line");
            let floor = &document.entities[0].brushes[0].faces[0];
            let moved = transform_face(floor, &Motion::shift(delta), centre, size);
            match moved.surface.fields[4] {
                crate::map::document::SurfaceField::Number(value) => value,
                ref other => panic!("{other:?}"),
            }
        };
        let east = DVec3::new(8.0, 0.0, 0.0);
        // 8 units along u on a 64-texel texture at scale 1.
        assert_eq!(
            u_offset(0.0, DVec3::new(32.0, 0.0, 0.0), east, [64, 64]),
            -8.0
        );
        assert_eq!(u_offset(-60.0, DVec3::ZERO, east, [64, 64]), -4.0);
        // A missing texture wraps by one texel.
        let half = DVec3::new(8.5, 0.0, 0.0);
        assert_eq!(u_offset(0.0, DVec3::ZERO, half, [1, 1]), -0.5);
    }
}
