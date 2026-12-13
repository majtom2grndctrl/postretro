//! The solid a brush's planes bound, decided exactly: bounded, not empty,
//! and every plane carrying a face. Vertices come from triples of planes in
//! integer arithmetic; nothing compares within a tolerance.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::BTreeSet;
use std::fmt;

use num_bigint::BigInt;
use num_integer::Integer;
use num_traits::{Signed, Zero};

use super::{Plane, Point, Q, face_points};
use crate::map::document::Brush;

/// A closed convex solid with a face on every plane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Solid {
    pub(crate) planes: Vec<Plane>,
    /// Per plane, same order: its face, wound counter-clockwise seen from
    /// outside.
    pub(crate) faces: Vec<Vec<Point>>,
    pub(crate) volume: Q,
}

/// Why planes bound no closed convex solid with a face on every plane.
/// Face numbers count a brush's face lines from 0 in file order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Unsound {
    /// A face line's points are collinear, or not numbers this reads.
    NoPlane { face: usize },
    /// Two face lines state one plane.
    Repeated { face: usize, first: usize },
    /// The planes leave the solid open in some direction.
    Open,
    /// The planes enclose nothing, or nothing with volume.
    Empty,
    /// A plane touches the solid at an edge or a vertex, or not at all.
    NoFace { face: usize },
}

impl fmt::Display for Unsound {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoPlane { face } => write!(formatter, "face {face} states no plane"),
            Self::Repeated { face, first } => {
                write!(formatter, "face {face} repeats the plane of face {first}")
            }
            Self::Open => formatter.write_str("its planes do not close it"),
            Self::Empty => formatter.write_str("its planes enclose no volume"),
            Self::NoFace { face } => write!(formatter, "face {face} carries no face"),
        }
    }
}

/// A vertex in homogeneous integers: `(x, y, z) / w`, `w > 0`, no common
/// factor, so one point has one form.
type Homogeneous = [BigInt; 4];

impl Solid {
    /// The brush read exactly, face lines in file order.
    pub(crate) fn of_brush(brush: &Brush) -> Result<Self, Unsound> {
        let planes = brush
            .faces
            .iter()
            .enumerate()
            .map(|(face, held)| {
                face_points(held)
                    .and_then(|points| Plane::from_points(&points))
                    .ok_or(Unsound::NoPlane { face })
            })
            .collect::<Result<Vec<_>, _>>()?;
        Self::from_planes(planes)
    }

    /// The solid `planes` bound, every plane carrying a face.
    pub(crate) fn from_planes(planes: Vec<Plane>) -> Result<Self, Unsound> {
        Self::build(planes, false)
    }

    /// The solid `planes` bound, keeping only the planes that carry a face
    /// of it: a cut's piece drops the planes the cut left behind. It also
    /// collapses repeated planes, which a cut produces by re-adding the
    /// parent's; `from_planes` refuses them as `Repeated`.
    pub(crate) fn trimmed(mut planes: Vec<Plane>) -> Result<Self, Unsound> {
        let mut seen = Vec::with_capacity(planes.len());
        planes.retain(|plane| {
            let fresh = !seen.contains(plane);
            if fresh {
                seen.push(plane.clone());
            }
            fresh
        });
        Self::build(planes, true)
    }

    fn build(mut planes: Vec<Plane>, drop_faceless: bool) -> Result<Self, Unsound> {
        for (face, plane) in planes.iter().enumerate() {
            if let Some(first) = planes[..face].iter().position(|held| held == plane) {
                return Err(Unsound::Repeated { face, first });
            }
        }
        if planes.len() < 4 || open(&planes) {
            return Err(Unsound::Open);
        }
        let vertices = vertices(&planes);
        if vertices.is_empty() {
            return Err(Unsound::Empty);
        }
        let mut faces = Vec::with_capacity(planes.len());
        let mut kept = Vec::with_capacity(planes.len());
        for (face, plane) in planes.iter().enumerate() {
            let on: Vec<Point> = vertices
                .iter()
                .filter(|vertex| on_plane(plane, vertex))
                .map(rational)
                .collect();
            // Three vertices of a convex solid are never collinear, so three
            // on one plane make a face with area.
            if on.len() < 3 {
                if drop_faceless {
                    kept.push(false);
                    continue;
                }
                return Err(Unsound::NoFace { face });
            }
            kept.push(true);
            faces.push(wind(plane, on));
        }
        let mut keep = kept.into_iter();
        planes.retain(|_| keep.next().unwrap_or(false));
        if faces.len() < 4 {
            return Err(Unsound::Empty);
        }
        let volume = volume(&faces);
        if !volume.is_positive() {
            return Err(Unsound::Empty);
        }
        Ok(Self {
            planes,
            faces,
            volume,
        })
    }

    /// Every vertex once.
    pub(crate) fn vertices(&self) -> BTreeSet<&Point> {
        self.faces.iter().flatten().collect()
    }
}

/// Whether some direction `u` leaves every plane: `n · u <= 0` for all.
/// Such a direction exists only if one lies along the meet of two planes,
/// or the normals span no volume; both show in some `n_i × n_j`.
fn open(planes: &[Plane]) -> bool {
    let normals: Vec<Point> = planes.iter().map(Plane::normal_point).collect();
    let mut spans = false;
    for (i, a) in normals.iter().enumerate() {
        for b in &normals[i + 1..] {
            let along = a.cross(b);
            if along.is_zero() {
                continue;
            }
            spans = true;
            let signs: Vec<Q> = normals.iter().map(|n| n.dot(&along)).collect();
            if signs.iter().all(|s| !s.is_positive()) || signs.iter().all(|s| !s.is_negative()) {
                return true;
            }
        }
    }
    !spans
}

/// Every point where three planes meet that no plane cuts away.
fn vertices(planes: &[Plane]) -> BTreeSet<Homogeneous> {
    let n = planes.len();
    let cross = |a: &[BigInt; 3], b: &[BigInt; 3]| -> [BigInt; 3] {
        [
            &a[1] * &b[2] - &a[2] * &b[1],
            &a[2] * &b[0] - &a[0] * &b[2],
            &a[0] * &b[1] - &a[1] * &b[0],
        ]
    };
    let dot = |a: &[BigInt; 3], b: &[BigInt; 3]| &a[0] * &b[0] + &a[1] * &b[1] + &a[2] * &b[2];
    let mut found = BTreeSet::new();
    for i in 0..n {
        for j in i + 1..n {
            let ij = cross(&planes[i].normal, &planes[j].normal);
            if ij.iter().all(Zero::is_zero) {
                continue;
            }
            for k in j + 1..n {
                let det = dot(&planes[k].normal, &ij);
                if det.is_zero() {
                    continue;
                }
                // Cramer: x = (d_i (n_j × n_k) + d_j (n_k × n_i) + d_k (n_i × n_j)) / det.
                let jk = cross(&planes[j].normal, &planes[k].normal);
                let ki = cross(&planes[k].normal, &planes[i].normal);
                let mut point: [BigInt; 4] = std::array::from_fn(|axis| {
                    if axis == 3 {
                        det.clone()
                    } else {
                        &planes[i].distance * &jk[axis]
                            + &planes[j].distance * &ki[axis]
                            + &planes[k].distance * &ij[axis]
                    }
                });
                if point[3].is_negative() {
                    for value in &mut point {
                        *value = -&*value;
                    }
                }
                let inside = planes.iter().all(|plane| {
                    dot(
                        &plane.normal,
                        &[point[0].clone(), point[1].clone(), point[2].clone()],
                    ) <= &plane.distance * &point[3]
                });
                if inside {
                    let common = point
                        .iter()
                        .fold(BigInt::zero(), |gcd, value| gcd.gcd(value));
                    found.insert(point.map(|value| value / &common));
                }
            }
        }
    }
    found
}

fn on_plane(plane: &Plane, vertex: &Homogeneous) -> bool {
    &plane.normal[0] * &vertex[0] + &plane.normal[1] * &vertex[1] + &plane.normal[2] * &vertex[2]
        == &plane.distance * &vertex[3]
}

fn rational(vertex: &Homogeneous) -> Point {
    Point(std::array::from_fn(|axis| {
        Q::new(vertex[axis].clone(), vertex[3].clone())
    }))
}

/// A convex face's vertices in counter-clockwise order seen from outside:
/// sorted by turn around the first, which every other vertex lies to one
/// side of.
fn wind(plane: &Plane, mut on: Vec<Point>) -> Vec<Point> {
    let normal = plane.normal_point();
    let first = on.remove(0);
    on.sort_by(|a, b| {
        let turn = normal.dot(&a.sub(&first).cross(&b.sub(&first)));
        turn.cmp(&Q::zero()).reverse()
    });
    on.insert(0, first);
    on
}

/// The sum of the pyramids each face makes with one vertex of the solid.
fn volume(faces: &[Vec<Point>]) -> Q {
    let apex = &faces[0][0];
    let mut six = Q::zero();
    for face in faces {
        let base = &face[0];
        let height = base.sub(apex);
        for pair in face[1..].windows(2) {
            let area = pair[0].sub(base).cross(&pair[1].sub(base));
            six += height.dot(&area);
        }
    }
    six / Q::from_integer(BigInt::from(6u32))
}
