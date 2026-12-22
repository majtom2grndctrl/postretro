//! An exact solid as face lines: kept faces keep their lines, new faces
//! state three of their own vertices, every point one a printed number
//! states exactly, faces in TrenchBroom's order. New faces take the
//! alignment the new-face rule gives them, written as TrenchBroom 2026.2's
//! brush builder writes it in the map's dialect.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use glam::DVec3;

use super::{Plane, Point, Solid, printed};
use crate::map::document::{Document, Face, Node, Surface, SurfaceField};
use crate::map::edit::transform::face_order;
use crate::map::edit::uv::{Attributes, from_f32, parallel};
use crate::map::vm;

/// How a map states texture alignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Dialect {
    /// Offsets, rotation and scales; the axes follow the face normal.
    Standard,
    /// Valve 220: the texture axes written on the line.
    Valve,
}

impl Dialect {
    /// The dialect most of `document`'s faces use; Standard in a map with
    /// no face or an even split.
    pub(crate) fn of(document: &Document) -> Self {
        let (mut valve, mut standard) = (0usize, 0usize);
        for face in document
            .entities
            .iter()
            .flat_map(|entity| &entity.brushes)
            .flat_map(|brush| &brush.faces)
        {
            if face.surface.states_axes() {
                valve += 1;
            } else {
                standard += 1;
            }
        }
        if valve > standard {
            Self::Valve
        } else {
            Self::Standard
        }
    }
}

/// A face whose plane no three printable vertices state: the first vertex,
/// in the face's order, that no printed number states exactly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Unprintable {
    pub(crate) plane: Plane,
    pub(crate) vertex: Point,
}

/// The face lines of `solid`. A plane that already holds a face in `kept`
/// keeps that face line as it is; every other plane gets a new face line
/// through three of its vertices, its surface from `surface` given the
/// plane and the points as written. Faces come back in TrenchBroom's order.
pub(crate) fn faces(
    solid: &Solid,
    kept: &[(Plane, Face)],
    surface: impl FnMut(&Plane, &[DVec3; 3]) -> Surface,
) -> Result<Vec<Face>, Box<Unprintable>> {
    faces_with(solid, kept, &[], surface)
}

/// [`faces`], where a plane `given` names takes those three points, wound
/// for it, when no three of its vertices print exactly: a cut's typed
/// plane, or a cutter face's own points.
pub(crate) fn faces_with(
    solid: &Solid,
    kept: &[(Plane, Face)],
    given: &[(Plane, [DVec3; 3])],
    mut surface: impl FnMut(&Plane, &[DVec3; 3]) -> Surface,
) -> Result<Vec<Face>, Box<Unprintable>> {
    let mut faces = Vec::with_capacity(solid.planes.len());
    for (plane, polygon) in solid.planes.iter().zip(&solid.faces) {
        if let Some((_, face)) = kept.iter().find(|(held, _)| held == plane) {
            faces.push(face.clone());
            continue;
        }
        let fallback = given
            .iter()
            .find(|(held, _)| held == plane)
            .map(|(_, points)| *points);
        let points = match (written_points(polygon), fallback) {
            (Ok(points), _) | (Err(_), Some(points)) => points,
            (Err(vertex), None) => {
                return Err(Box::new(Unprintable {
                    plane: plane.clone(),
                    vertex: *vertex,
                }));
            }
        };
        faces.push(Face {
            points,
            surface: surface(plane, &points),
            source: Node {
                lead: String::new(),
                text: None,
            },
        });
    }
    faces.sort_by(face_order);
    Ok(faces)
}

/// Three vertices of a convex face, wound clockwise seen from outside as a
/// face line states them: the first triple, from the least vertex around
/// the face, whose points all print exactly. `Err` names the first vertex
/// that does not when no triple prints.
fn written_points(polygon: &[Point]) -> Result<[DVec3; 3], Box<Point>> {
    let n = polygon.len();
    let start = (0..n).min_by_key(|&at| &polygon[at]).unwrap_or(0);
    let order: Vec<&Point> = (0..n).map(|step| &polygon[(start + step) % n]).collect();
    let text: Vec<Option<DVec3>> = order.iter().map(|point| as_printed(point)).collect();
    for i in 0..n {
        for j in i + 1..n {
            for k in j + 1..n {
                // `order` runs counter-clockwise seen from outside.
                if let (Some(a), Some(b), Some(c)) = (text[i], text[j], text[k]) {
                    return Ok([a, c, b]);
                }
            }
        }
    }
    let first = text.iter().position(Option::is_none).unwrap_or(0);
    Err(Box::new(order[first].clone()))
}

/// The point as the doubles its printed text reads back as, when that text
/// states it exactly.
pub(crate) fn as_printed(point: &Point) -> Option<DVec3> {
    let mut read = [0.0; 3];
    for (axis, value) in point.0.iter().enumerate() {
        read[axis] = printed(value)?.parse().ok()?;
    }
    Some(DVec3::from_array(read))
}

/// A new face's surface as TrenchBroom 2026.2's brush builder gives a face
/// it makes from `alignment` (`BrushFace::create`, with the defaults the
/// new-face rule resolves). Standard writes offsets, rotation and scales as
/// given (`createCubeDefaults`). Valve 220 writes them as given too, and
/// states the axes `ParallelUVCoordSystem`'s constructor picks from the
/// normal of the points as written and the rotation.
pub(crate) fn new_surface(
    texture: &str,
    dialect: Dialect,
    points: &[DVec3; 3],
    alignment: &Attributes,
) -> Surface {
    let number = SurfaceField::Number;
    let [offset_u, offset_v] = alignment.offset.map(from_f32);
    let rotation = from_f32(alignment.rotation);
    let [scale_u, scale_v] = alignment.scale.map(from_f32);
    let fields = match dialect {
        Dialect::Standard => vec![
            number(offset_u),
            number(offset_v),
            number(rotation),
            number(scale_u),
            number(scale_v),
        ],
        Dialect::Valve => {
            let [u, v] = constructed_axes(points, alignment.rotation);
            let word = |text: &str| SurfaceField::Word(text.to_string());
            vec![
                word("["),
                number(u.x),
                number(u.y),
                number(u.z),
                number(offset_u),
                word("]"),
                word("["),
                number(v.x),
                number(v.y),
                number(v.z),
                number(offset_v),
                word("]"),
                number(rotation),
                number(scale_u),
                number(scale_v),
            ]
        }
    };
    Surface {
        texture: texture.to_string(),
        fields,
    }
}

/// `ParallelUVCoordSystem`'s constructor: the axes for the normal of
/// `points`, turned by `rotation`, in the editor's `f64` steps so the
/// written axes match its own to the bit.
fn constructed_axes(points: &[DVec3; 3], rotation: f32) -> [DVec3; 2] {
    let normal = vm::normalize(vm::cross(points[2] - points[0], points[1] - points[0]));
    parallel::constructed_axes(normal, rotation)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::edit::new_face::BUILT_IN;

    /// The fields of a new face's line after its texture.
    fn fields(dialect: Dialect, points: &[DVec3; 3], alignment: &Attributes) -> Vec<SurfaceField> {
        new_surface("wall", dialect, points, alignment).fields
    }

    fn numbers(fields: &[SurfaceField]) -> Vec<f64> {
        fields
            .iter()
            .filter_map(|field| match field {
                SurfaceField::Number(value) => Some(*value),
                SurfaceField::Word(_) => None,
            })
            .collect()
    }

    /// `[u, v]` of a Valve 220 line's fields.
    fn axes(fields: &[SurfaceField]) -> [DVec3; 2] {
        let n = numbers(fields);
        [DVec3::new(n[0], n[1], n[2]), DVec3::new(n[4], n[5], n[6])]
    }

    /// TrenchBroom's `createCube(128)` faces: left, right, front, back, top
    /// and bottom.
    fn cube() -> [[DVec3; 3]; 6] {
        let (min, max) = (DVec3::splat(-64.0), DVec3::splat(64.0));
        let (x, y, z) = (DVec3::X, DVec3::Y, DVec3::Z);
        [
            [min, min + y, min + z],
            [max, max + z, max + y],
            [min, min + z, min + x],
            [max, max + x, max + z],
            [max, max + y, max + x],
            [min, min + x, min + y],
        ]
    }

    #[test]
    fn new_valve_faces_take_the_axes_trenchbroom_gives_a_box() {
        // The axes TrenchBroom writes on a box it builds (`test_maps::AXES`,
        // in `cuboid`'s face order -x, -y, -z, +z, +y, +x): the -x and +z faces.
        let west = [DVec3::ZERO, DVec3::Y, DVec3::Z];
        let [u, v] = axes(&fields(Dialect::Valve, &west, &BUILT_IN));
        assert_eq!((u, v.z), (DVec3::new(0.0, -1.0, 0.0), -1.0));
        let top = [DVec3::Z, DVec3::Z + DVec3::Y, DVec3::Z + DVec3::X];
        let [u, v] = axes(&fields(Dialect::Valve, &top, &BUILT_IN));
        assert_eq!((u, v), (DVec3::X, DVec3::new(0.0, -1.0, 0.0)));
    }

    /// The constructor turns the axes even at rotation 0, as v2026.2's
    /// `ParallelUVCoordSystem` does: `computeInitialAxes` gives the -y face
    /// `u = (1, 0, -0)`, and the turn leaves it `(1, 0, 0)`, so the line
    /// reads `[ 1 0 0 0 ]` as `test_maps::AXES` has it from TrenchBroom.
    #[test]
    fn a_new_valve_face_at_rotation_zero_writes_no_negative_zero_axis() {
        let south = [DVec3::ZERO, DVec3::Z, DVec3::X];
        let surface = new_surface("wall", Dialect::Valve, &south, &BUILT_IN);
        let [u, _] = axes(&surface.fields);
        assert_eq!(u, DVec3::X);
        assert!(u.z.is_sign_positive(), "{u:?}");
        let line = crate::map::style::face_line(
            &crate::map::document::Face {
                points: south,
                surface,
                source: crate::map::document::Node {
                    lead: String::new(),
                    text: None,
                },
            },
            "\n",
        );
        assert!(
            line.contains("wall [ 1 0 0 0 ] [ 0 0 -1 0 ] 0 1 1"),
            "{line}"
        );
    }

    /// Port of v2026.2 `tst_BrushBuilder.cpp` `createCubeDefaults`: a
    /// Standard builder gives every face the default attributes as they are.
    #[test]
    fn a_new_standard_face_writes_the_default_alignment_as_given() {
        let defaults = Attributes {
            offset: [0.5, 0.5],
            rotation: 45.0,
            scale: [0.5, 0.5],
        };
        for points in cube() {
            assert_eq!(
                numbers(&fields(Dialect::Standard, &points, &defaults)),
                [0.5, 0.5, 45.0, 0.5, 0.5]
            );
        }
    }

    /// v2026.2's `ParallelUVCoordSystem(point0, point1, point2, attribs)`
    /// turns the initial axes by `double(attribs.rotation())` through
    /// `applyRotation`, which takes radians: rotation 45 turns the top
    /// face's axes 45 radians about +z, not 45 degrees. The line still
    /// records offsets, rotation and scales as given.
    #[test]
    fn a_new_valve_face_turns_its_axes_by_the_rotation_read_as_radians() {
        let defaults = Attributes {
            offset: [16.0, 8.0],
            rotation: 45.0,
            scale: [2.0, 2.0],
        };
        let top = cube()[4];
        let fields = fields(Dialect::Valve, &top, &defaults);
        let [u, v] = axes(&fields);
        // Initial axes u = +x, v = -y, turned counter-clockwise about +z.
        let (sin, cos) = 45.0_f64.sin_cos();
        let close = |a: DVec3, b: DVec3| (a - b).length() < 1e-12;
        assert!(close(u, DVec3::new(cos, sin, 0.0)), "{u:?}");
        assert!(close(v, DVec3::new(sin, -cos, 0.0)), "{v:?}");
        // Not the 45-degree turn.
        let half = std::f64::consts::FRAC_1_SQRT_2;
        assert!(!close(u, DVec3::new(half, half, 0.0)));
        let n = numbers(&fields);
        assert_eq!((n[3], n[7]), (16.0, 8.0));
        assert_eq!(&n[8..], [45.0, 2.0, 2.0]);
    }
}
