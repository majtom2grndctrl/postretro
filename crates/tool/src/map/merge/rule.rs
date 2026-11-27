//! The merge rule: when two brushes are one convex brush that draws the same.
//!
//! See: context/lib/build_pipeline.md §Map editing

use crate::map::document::{Brush, Surface};
use crate::map::geometry::{ON_PLANE_EPSILON, PARALLEL_EPSILON, Plane, Solid, area, perimeter};

/// A face of the entity as first parsed: which brush, which face line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FaceSource {
    pub(crate) brush: usize,
    pub(crate) face: usize,
}

/// A brush while merging: its faces, each still naming the line it came
/// from, and the solid they bound.
#[derive(Debug, Clone)]
pub(crate) struct Shape<'a> {
    pub(crate) sources: Vec<FaceSource>,
    surfaces: Vec<&'a Surface>,
    pub(crate) solid: Solid,
}

/// How two shapes joined: the abutting face each lost, and the faces of the
/// second that the first gained, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Join {
    first_abutting: usize,
    second_abutting: usize,
    second_kept: Vec<usize>,
}

impl<'a> Shape<'a> {
    /// `brush` as a shape, or `None` when its faces do not bound a solid
    /// with a face on every plane.
    pub(crate) fn from_brush(index: usize, brush: &'a Brush) -> Option<Self> {
        let order: Vec<usize> = (0..brush.faces.len()).collect();
        Self::from_brush_ordered(index, brush, &order)
    }

    /// As [`Self::from_brush`], with the faces taken in `order`: how a
    /// linked instance lines its faces up with the first instance's.
    pub(crate) fn from_brush_ordered(
        index: usize,
        brush: &'a Brush,
        order: &[usize],
    ) -> Option<Self> {
        let faces = || order.iter().map(|&face| &brush.faces[face]);
        let planes = faces()
            .map(|face| Plane::from_points(&face.points))
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            sources: order
                .iter()
                .map(|&face| FaceSource { brush: index, face })
                .collect(),
            surfaces: faces().map(|face| &face.surface).collect(),
            solid: Solid::from_planes(planes)?,
        })
    }
}

/// `first` and `second` as one brush, when their union is exactly one convex
/// solid and every face of it draws as before. The result keeps `first`'s
/// faces in order, then `second`'s that lie on planes `first` lacks.
pub(crate) fn join<'a>(first: &Shape<'a>, second: &Shape<'a>) -> Option<(Join, Shape<'a>)> {
    for first_face in 0..first.sources.len() {
        for second_face in 0..second.sources.len() {
            if abut(&first.solid, first_face, &second.solid, second_face)
                && let Some(joined) = join_at(first, first_face, second, second_face)
            {
                return Some(joined);
            }
        }
    }
    None
}

/// Whether the two faces lie on one plane, back to back.
fn abut(first: &Solid, first_face: usize, second: &Solid, second_face: usize) -> bool {
    let (a, b) = (&first.planes[first_face], &second.planes[second_face]);
    a.normal.dot(b.normal) < PARALLEL_EPSILON - 1.0
        && a.holds(&second.faces[second_face])
        && b.holds(&first.faces[first_face])
}

/// Whether the two faces lie on one plane, facing the same way.
fn coplanar(first: &Solid, first_face: usize, second: &Solid, second_face: usize) -> bool {
    let (a, b) = (&first.planes[first_face], &second.planes[second_face]);
    a.normal.dot(b.normal) > 1.0 - PARALLEL_EPSILON
        && a.holds(&second.faces[second_face])
        && b.holds(&first.faces[first_face])
}

fn join_at<'a>(
    first: &Shape<'a>,
    first_abutting: usize,
    second: &Shape<'a>,
    second_abutting: usize,
) -> Option<(Join, Shape<'a>)> {
    // A plane both brushes have a face on becomes one face, so the two must
    // already draw alike.
    let mut second_kept = Vec::new();
    let mut gained = vec![0.0; first.sources.len()];
    for face in (0..second.sources.len()).filter(|&face| face != second_abutting) {
        let shared = (0..first.sources.len()).find(|&candidate| {
            candidate != first_abutting && coplanar(&first.solid, candidate, &second.solid, face)
        });
        match shared {
            Some(candidate) if first.surfaces[candidate] == second.surfaces[face] => {
                gained[candidate] += area(&second.solid.faces[face]);
            }
            Some(_) => return None,
            None => second_kept.push(face),
        }
    }

    // The solid bounded by every remaining plane always lies inside the
    // union: cut at the abutting plane, each half satisfies one brush's
    // planes. It equals the union exactly when each brush also lies inside
    // the other's remaining planes.
    let inside = |solid: &Solid, other: &Solid, skipped: usize| {
        other
            .planes
            .iter()
            .enumerate()
            .filter(|&(index, _)| index != skipped)
            .all(|(_, plane)| {
                solid
                    .vertices()
                    .all(|vertex| plane.offset(vertex) <= ON_PLANE_EPSILON)
            })
    };
    if !inside(&first.solid, &second.solid, second_abutting)
        || !inside(&second.solid, &first.solid, first_abutting)
    {
        return None;
    }

    let kept_first = (0..first.sources.len()).filter(|&face| face != first_abutting);
    let mut sources = Vec::new();
    let mut surfaces = Vec::new();
    let mut planes = Vec::new();
    let mut expected_areas = Vec::new();
    for face in kept_first {
        sources.push(first.sources[face]);
        surfaces.push(first.surfaces[face]);
        planes.push(first.solid.planes[face]);
        expected_areas.push(area(&first.solid.faces[face]) + gained[face]);
    }
    for &face in &second_kept {
        sources.push(second.sources[face]);
        surfaces.push(second.surfaces[face]);
        planes.push(second.solid.planes[face]);
        expected_areas.push(area(&second.solid.faces[face]));
    }
    let solid = Solid::from_planes(planes)?;

    // Independent of the argument above: nothing gained or lost in volume,
    // and every face exactly the faces it replaces.
    let volume_slack = ON_PLANE_EPSILON * solid.surface_area() + 1e-9 * solid.volume;
    if (solid.volume - first.solid.volume - second.solid.volume).abs() > volume_slack {
        return None;
    }
    for (face, expected) in solid.faces.iter().zip(&expected_areas) {
        let slack = ON_PLANE_EPSILON * perimeter(face) + 1e-9 * expected;
        if (area(face) - expected).abs() > slack {
            return None;
        }
    }

    Some((
        Join {
            first_abutting,
            second_abutting,
            second_kept,
        },
        Shape {
            sources,
            surfaces,
            solid,
        },
    ))
}
