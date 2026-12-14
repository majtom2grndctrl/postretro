//! An exact solid as face lines: kept faces keep their lines, new faces
//! state three of their own vertices, every point one a printed number
//! states exactly, faces in TrenchBroom's order. New faces take
//! TrenchBroom 2026.2's default alignment in the map's dialect.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use glam::DVec3;

use super::{Plane, Point, Solid, printed};
use crate::map::document::{Document, Face, Node, Surface, SurfaceField};
use crate::map::edit::translate::face_order;
use crate::map::edit::uv::parallel;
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

/// A new face's surface as TrenchBroom 2026.2 gives a face it makes:
/// offsets 0, rotation 0, scales 1 (`BrushFaceAttributes`; the project's
/// game config sets no defaults). Valve 220 states the axes
/// `computeInitialAxes` picks from the normal of the points as written.
pub(crate) fn new_surface(texture: &str, dialect: Dialect, points: &[DVec3; 3]) -> Surface {
    let number = SurfaceField::Number;
    let fields = match dialect {
        Dialect::Standard => vec![
            number(0.0),
            number(0.0),
            number(0.0),
            number(1.0),
            number(1.0),
        ],
        Dialect::Valve => {
            let [u, v] = initial_axes(points);
            let word = |text: &str| SurfaceField::Word(text.to_string());
            vec![
                word("["),
                number(u.x),
                number(u.y),
                number(u.z),
                number(0.0),
                word("]"),
                word("["),
                number(v.x),
                number(v.y),
                number(v.z),
                number(0.0),
                word("]"),
                number(0.0),
                number(1.0),
                number(1.0),
            ]
        }
    };
    Surface {
        texture: texture.to_string(),
        fields,
    }
}

/// `ParallelUVCoordSystem`'s constructor at rotation 0: the initial axes
/// for the normal of `points`, in the editor's `f64` steps so the written
/// axes match its own to the bit.
fn initial_axes(points: &[DVec3; 3]) -> [DVec3; 2] {
    let normal = vm::normalize(vm::cross(points[2] - points[0], points[1] - points[0]));
    parallel::initial_axes(normal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_valve_faces_take_the_axes_trenchbroom_gives_a_box() {
        // The axes TrenchBroom writes on a box it builds (`test_maps::AXES`
        // order): -x and +z faces.
        let west = [DVec3::ZERO, DVec3::Y, DVec3::Z];
        let [u, v] = initial_axes(&west);
        assert_eq!((u, v.z), (DVec3::new(0.0, -1.0, 0.0), -1.0));
        let top = [DVec3::Z, DVec3::Z + DVec3::Y, DVec3::Z + DVec3::X];
        let [u, v] = initial_axes(&top);
        assert_eq!((u, v), (DVec3::X, DVec3::new(0.0, -1.0, 0.0)));
    }
}
