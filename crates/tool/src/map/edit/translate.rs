//! A brush translated as TrenchBroom 2026.2 translates it with texture lock
//! on: each face's three stored points move and snap within 0.001, each
//! offset keeps the texel under the face centre in place, wrapped by the
//! texture's size, and the faces re-sort by plane. Valve 220 faces also
//! turn their rotation field by the angle from the `u` axis to the `v` axis
//! about the face normal, as `ParallelUVCoordSystem::transform` does on any
//! transform; the axes themselves stay.
//!
//! TrenchBroom computes texture coordinates in `f32`; this module does the
//! same where the written text depends on it.
//!
//! The file also exports `locked_surface`, one face's texture fields for a
//! brush moved (used by `push` and by faces carried into linked copies), and
//! `face_order`, the plane sort `exact/write.rs` reuses.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::cmp::Ordering;

use glam::DVec3;

use crate::map::document::{Brush, Face, Surface, SurfaceField};
use crate::map::geometry::{Hull, Plane};
use crate::map::query::diff::lock::paraxial_axes;
use crate::map::query::diff::textures::Size;
use crate::map::style::correct;

/// Field positions on a Valve 220 face line: `[ ux uy uz uo ] [ vx vy vz
/// vo ] rotation sx sy`.
const VALVE_U: usize = 1;
const VALVE_V: usize = 7;
const VALVE_ROTATION: usize = 12;
/// On a Standard line: `uo vo rotation sx sy`.
const STANDARD_ROTATION: usize = 2;

fn number(fields: &[SurfaceField], at: usize) -> Option<f64> {
    match fields.get(at)? {
        SurfaceField::Number(value) => Some(*value),
        SurfaceField::Word(_) => None,
    }
}

/// An `f32` as the `f64` its shortest text reads back as, so it prints as
/// TrenchBroom prints the float (`0.1`, not `0.10000000149011612`).
fn from_f32(value: f32) -> f64 {
    format!("{value}").parse().unwrap_or(f64::from(value))
}

/// `vm::normalize_degrees`: into `[0, 360)`.
pub(crate) fn normalize_degrees(degrees: f64) -> f64 {
    let wrapped = degrees % 360.0;
    if wrapped < 0.0 {
        wrapped + 360.0
    } else {
        wrapped
    }
}

/// `vm::measure_angle(v, axis, up)` in degrees: the angle from `axis` to
/// `v`, counter-clockwise about `up`.
fn measure_angle(v: DVec3, axis: DVec3, up: DVec3) -> f64 {
    let cos = v.dot(axis);
    if (cos - 1.0).abs() < 1e-12 {
        return 0.0;
    }
    if (cos + 1.0).abs() < 1e-12 {
        return 180.0;
    }
    let angle = cos.clamp(-1.0, 1.0).acos().to_degrees();
    if axis.cross(v).dot(up) >= 0.0 {
        angle
    } else {
        360.0 - angle
    }
}

/// The rotation field a Valve 220 face writes after any transform with
/// texture lock: `rotation` turned by the angle from `u` to the transformed
/// `v` about the face normal. A translation leaves `v` as it was.
pub(crate) fn lock_rotation(rotation: f64, axes: [DVec3; 2], normal: DVec3) -> f64 {
    let (u, v) = (axes[0].normalize_or_zero(), axes[1].normalize_or_zero());
    let turned = rotation as f32 as f64 + measure_angle(v, u, normal);
    from_f32(correct(normalize_degrees(turned), 4) as f32)
}

/// `BrushFaceAttributes::modOffset`: wrapped by the texture size,
/// truncating toward zero.
fn wrap(offset: f32, size: u32) -> f32 {
    let size = size as f32;
    offset - (offset / size).trunc() * size
}

/// The new offset on one texture axis: the texel under `centre` stays.
fn locked_offset(
    offset: f64,
    axis: DVec3,
    scale: f64,
    centre: DVec3,
    delta: DVec3,
    size: u32,
) -> f64 {
    let scale = if scale == 0.0 { 1.0 } else { scale };
    let axis = axis / scale;
    let old = centre.dot(axis) as f32 + offset as f32;
    let new = (centre + delta).dot(axis) as f32;
    from_f32(correct(f64::from(wrap(old - new, size)), 4) as f32)
}

/// `face` moved by `delta`; `centre` is its centre before the move, `size`
/// its texture's size as TrenchBroom finds it.
fn translate_face(face: &Face, delta: DVec3, centre: DVec3, size: Size) -> Face {
    let mut moved = face.clone();
    for point in &mut moved.points {
        let shifted = *point + delta;
        *point = DVec3::new(
            correct(shifted.x, 0),
            correct(shifted.y, 0),
            correct(shifted.z, 0),
        );
    }
    moved.source.text = None;
    let normal = Plane::from_points(&face.points).map_or(DVec3::ZERO, |plane| plane.normal);
    let valve = moved.surface.states_axes();
    let fields = &mut moved.surface.fields;
    if valve {
        let read = fields.clone();
        let axis = |at: usize| -> Option<DVec3> {
            Some(DVec3::new(
                number(&read, at)?,
                number(&read, at + 1)?,
                number(&read, at + 2)?,
            ))
        };
        let (Some(u), Some(v)) = (axis(VALVE_U), axis(VALVE_V)) else {
            return moved;
        };
        let (Some(rotation), Some(su), Some(sv)) = (
            number(fields, VALVE_ROTATION),
            number(fields, VALVE_ROTATION + 1),
            number(fields, VALVE_ROTATION + 2),
        ) else {
            return moved;
        };
        for (at, axis, scale, size) in
            [(VALVE_U + 3, u, su, size[0]), (VALVE_V + 3, v, sv, size[1])]
        {
            if let Some(offset) = number(fields, at) {
                fields[at] =
                    SurfaceField::Number(locked_offset(offset, axis, scale, centre, delta, size));
            }
        }
        fields[VALVE_ROTATION] = SurfaceField::Number(lock_rotation(rotation, [u, v], normal));
    } else {
        let (Some(rotation), Some(su), Some(sv)) = (
            number(fields, STANDARD_ROTATION),
            number(fields, STANDARD_ROTATION + 1),
            number(fields, STANDARD_ROTATION + 2),
        ) else {
            return moved;
        };
        let axes = paraxial_axes(normal, rotation);
        for (at, axis, scale, size) in [(0, axes[0], su, size[0]), (1, axes[1], sv, size[1])] {
            if let Some(offset) = number(fields, at) {
                fields[at] =
                    SurfaceField::Number(locked_offset(offset, axis, scale, centre, delta, size));
            }
        }
    }
    moved
}

/// Each face's centre: the average of its polygon's vertices, as
/// TrenchBroom takes it; the average of its three points where the faces
/// bound no solid.
fn centres(faces: &[Face]) -> Vec<DVec3> {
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
/// `move` writes them for the whole brush moved by `delta`: texture lock
/// about the face's centre in that brush. Its points are left to the caller.
pub(crate) fn locked_surface(faces: &[Face], line: usize, delta: DVec3, size: Size) -> Surface {
    let centre = centres(faces)[line];
    translate_face(&faces[line], delta, centre, size).surface
}

/// Move `brush` by `delta` with texture lock, `size` giving each texture's
/// size. Its label and the text around it stay; every face line reprints.
pub(crate) fn translate_brush(brush: &mut Brush, delta: DVec3, size: impl Fn(&str) -> Size) {
    let centres = centres(&brush.faces);
    let mut faces: Vec<Face> = brush
        .faces
        .iter()
        .zip(centres)
        .map(|(face, centre)| translate_face(face, delta, centre, size(&face.surface.texture)))
        .collect();
    // Leads stay in place; the faces under them re-sort.
    let leads: Vec<String> = faces.iter().map(|face| face.source.lead.clone()).collect();
    faces.sort_by(face_order);
    for (face, lead) in faces.iter_mut().zip(leads) {
        face.source.lead = lead;
    }
    brush.faces = faces;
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

    #[test]
    fn offsets_keep_the_centre_texel_and_wrap_toward_zero() {
        // 8 units along u on a 64-texel texture at scale 1.
        let offset = locked_offset(
            0.0,
            DVec3::X,
            1.0,
            DVec3::new(32.0, 0.0, 0.0),
            DVec3::new(8.0, 0.0, 0.0),
            64,
        );
        assert_eq!(offset, -8.0);
        let offset = locked_offset(
            -60.0,
            DVec3::X,
            1.0,
            DVec3::ZERO,
            DVec3::new(8.0, 0.0, 0.0),
            64,
        );
        assert_eq!(offset, -4.0);
        // A missing texture wraps by one texel.
        let offset = locked_offset(
            0.0,
            DVec3::X,
            1.0,
            DVec3::ZERO,
            DVec3::new(8.5, 0.0, 0.0),
            1,
        );
        assert_eq!(offset, -0.5);
    }
}
