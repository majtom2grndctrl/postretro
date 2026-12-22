//! Convex brush geometry in map units and map axes: planes from face points,
//! and the solid a set of planes bounds.
//!
//! See: context/lib/build_pipeline.md §Map editing

use glam::DVec3;

/// How far a point may sit from a plane and still count as on it, in map
/// units. Fixed, not scaled with distance: it is one step of the `f32` the
/// compiler reads coordinates as at about a thousand units from the origin,
/// finer than the compiler resolves beyond that and coarser nearer in.
pub(crate) const ON_PLANE_EPSILON: f64 = 1e-4;

/// Two unit normals closer than this (as `1 - dot`) face the same way.
pub(crate) const PARALLEL_EPSILON: f64 = 1e-9;

/// Classification slack while clipping a face polygon.
const CLIP_EPSILON: f64 = 1e-6;
/// A face smaller than this, in square units, is no face: its plane is
/// redundant.
const MIN_FACE_AREA: f64 = 1e-6;
/// A solid smaller than this, in cubic units, is flat.
const MIN_VOLUME: f64 = 1e-6;
/// Half-size of the quad each face starts from before clipping.
const BASE_QUAD_EXTENT: f64 = 2_097_152.0;
/// A vertex beyond this was never clipped: the planes do not close.
pub(crate) const MAX_COORDINATE: f64 = 524_288.0;

/// The points `p` with `normal · p == distance`; the brush lies where
/// `normal · p <= distance`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Plane {
    /// Unit length, pointing out of the brush.
    pub(crate) normal: DVec3,
    pub(crate) distance: f64,
}

impl Plane {
    /// The plane through a face line's three points, which wind clockwise
    /// seen from outside. `None` when the points are collinear.
    pub(crate) fn from_points(points: &[DVec3; 3]) -> Option<Self> {
        let normal = (points[2] - points[0]).cross(points[1] - points[0]);
        let length = normal.length();
        if !length.is_finite() || length < 1e-9 {
            return None;
        }
        let normal = normal / length;
        Some(Self {
            normal,
            distance: normal.dot(points[0]),
        })
    }

    /// Signed distance of `point` from the plane, positive outside.
    pub(crate) fn offset(&self, point: DVec3) -> f64 {
        self.normal.dot(point) - self.distance
    }

    /// Whether every vertex of `polygon` lies on this plane.
    pub(crate) fn holds(&self, polygon: &[DVec3]) -> bool {
        polygon
            .iter()
            .all(|&vertex| self.offset(vertex).abs() <= ON_PLANE_EPSILON)
    }
}

/// A bounded convex solid in which every plane carries a face.
#[derive(Debug, Clone)]
pub(crate) struct Solid {
    pub(crate) planes: Vec<Plane>,
    /// One polygon per plane, same order.
    pub(crate) faces: Vec<Vec<DVec3>>,
    pub(crate) volume: f64,
}

impl Solid {
    /// The solid `planes` bound. `None` when it is empty, open, flat, or
    /// when a plane is redundant or repeated: such a brush is left alone
    /// rather than reasoned about.
    pub(crate) fn from_planes(planes: Vec<Plane>) -> Option<Self> {
        if planes.len() < 4 {
            return None;
        }
        let mut faces = Vec::with_capacity(planes.len());
        let mut volume = 0.0;
        for (index, plane) in planes.iter().enumerate() {
            let mut polygon = base_quad(plane);
            for (other_index, other) in planes.iter().enumerate() {
                if other_index == index {
                    continue;
                }
                // Two planes facing the same way cannot both carry a face.
                if plane.normal.dot(other.normal) > 1.0 - PARALLEL_EPSILON {
                    return None;
                }
                polygon = clip(&polygon, other);
                if polygon.len() < 3 {
                    return None;
                }
            }
            let face_area = area(&polygon);
            let open = polygon
                .iter()
                .any(|vertex| vertex.abs().max_element() > MAX_COORDINATE);
            if open || face_area < MIN_FACE_AREA {
                return None;
            }
            faces.push(polygon);
        }
        // Each face is the base of a pyramid whose apex is one vertex of
        // the solid; a nearby apex keeps the sum exact far from the origin.
        let apex = faces[0][0];
        for (plane, face) in planes.iter().zip(&faces) {
            volume -= area(face) * plane.offset(apex) / 3.0;
        }
        if volume < MIN_VOLUME {
            return None;
        }
        Some(Self {
            planes,
            faces,
            volume,
        })
    }

    pub(crate) fn vertices(&self) -> impl Iterator<Item = DVec3> + '_ {
        self.faces.iter().flatten().copied()
    }

    pub(crate) fn surface_area(&self) -> f64 {
        self.faces.iter().map(|face| area(face)).sum()
    }
}

/// The solid a brush's planes bound, read as an editor draws it rather than
/// as an edit reasons about it: a plane that carries no face (redundant,
/// repeated, or behind a parallel one) is skipped instead of refusing the
/// brush. A face line whose points are collinear has no plane at all.
#[derive(Debug, Clone)]
pub(crate) struct Hull {
    /// In plane order.
    pub(crate) faces: Vec<HullFace>,
    pub(crate) volume: f64,
}

#[derive(Debug, Clone)]
pub(crate) struct HullFace {
    /// The index of its plane among those given.
    pub(crate) line: usize,
    pub(crate) plane: Plane,
    pub(crate) polygon: Vec<DVec3>,
}

impl Hull {
    /// `None` when the planes that carry faces bound nothing closed with
    /// volume.
    pub(crate) fn of(planes: &[Option<Plane>]) -> Option<Self> {
        let same = |a: &Plane, b: &Plane| {
            a.normal.dot(b.normal) > 1.0 - PARALLEL_EPSILON
                && (a.distance - b.distance).abs() <= ON_PLANE_EPSILON
        };
        let mut faces = Vec::new();
        for (index, plane) in planes.iter().enumerate() {
            let Some(plane) = plane else { continue };
            // A plane repeated: the first copy carries the face.
            if planes[..index]
                .iter()
                .flatten()
                .any(|earlier| same(earlier, plane))
            {
                continue;
            }
            let mut polygon = base_quad(plane);
            for (other_index, other) in planes.iter().enumerate() {
                let Some(other) = other else { continue };
                if other_index == index || same(other, plane) {
                    continue;
                }
                polygon = clip(&polygon, other);
                if polygon.len() < 3 {
                    break;
                }
            }
            if polygon.len() >= 3 && area(&polygon) >= MIN_FACE_AREA {
                faces.push(HullFace {
                    line: index,
                    plane: *plane,
                    polygon,
                });
            }
        }
        if faces.len() < 4 {
            return None;
        }
        let open = faces
            .iter()
            .flat_map(|face| &face.polygon)
            .any(|vertex| vertex.abs().max_element() > MAX_COORDINATE);
        if open {
            return None;
        }
        let apex = faces[0].polygon[0];
        let volume: f64 = faces
            .iter()
            .map(|face| -area(&face.polygon) * face.plane.offset(apex) / 3.0)
            .sum();
        (volume >= MIN_VOLUME).then_some(Self { faces, volume })
    }

    /// The box `min..max` as a hull.
    pub(crate) fn of_box(min: DVec3, max: DVec3) -> Option<Self> {
        let planes = [
            (DVec3::NEG_X, -min.x),
            (DVec3::NEG_Y, -min.y),
            (DVec3::NEG_Z, -min.z),
            (DVec3::X, max.x),
            (DVec3::Y, max.y),
            (DVec3::Z, max.z),
        ]
        .map(|(normal, distance)| Some(Plane { normal, distance }));
        Self::of(&planes)
    }

    pub(crate) fn vertices(&self) -> impl Iterator<Item = DVec3> + '_ {
        self.faces.iter().flat_map(|face| &face.polygon).copied()
    }

    /// Whether `point` lies inside the solid or on its surface.
    pub(crate) fn holds(&self, point: DVec3) -> bool {
        self.faces
            .iter()
            .all(|face| face.plane.offset(point) <= ON_PLANE_EPSILON)
    }

    /// Unit directions of the solid's edges, each once up to sign.
    fn edge_directions(&self) -> Vec<DVec3> {
        let mut directions: Vec<DVec3> = Vec::new();
        for face in &self.faces {
            let polygon = &face.polygon;
            for index in 0..polygon.len() {
                let Some(direction) =
                    (polygon[(index + 1) % polygon.len()] - polygon[index]).try_normalize()
                else {
                    continue;
                };
                let known = directions
                    .iter()
                    .any(|known| known.dot(direction).abs() > 1.0 - PARALLEL_EPSILON);
                if !known {
                    directions.push(direction);
                }
            }
        }
        directions
    }

    /// Whether the two solids share positive volume. Touching at a face,
    /// an edge or a vertex is not overlap. Separating axes: each solid's
    /// face normals and the cross products of their edge directions, which
    /// decide convex polytopes.
    pub(crate) fn overlaps(&self, other: &Self) -> bool {
        let mut axes: Vec<DVec3> = self
            .faces
            .iter()
            .chain(&other.faces)
            .map(|face| face.plane.normal)
            .collect();
        let theirs = other.edge_directions();
        for mine in self.edge_directions() {
            for &their in &theirs {
                if let Some(axis) = mine.cross(their).try_normalize() {
                    axes.push(axis);
                }
            }
        }
        let span = |hull: &Self, axis: DVec3| {
            hull.vertices()
                .map(|vertex| vertex.dot(axis))
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), value| {
                    (low.min(value), high.max(value))
                })
        };
        axes.into_iter().all(|axis| {
            let (low, high) = span(self, axis);
            let (their_low, their_high) = span(other, axis);
            high > their_low + ON_PLANE_EPSILON && their_high > low + ON_PLANE_EPSILON
        })
    }
}

pub(crate) fn area(polygon: &[DVec3]) -> f64 {
    let Some((&first, rest)) = polygon.split_first() else {
        return 0.0;
    };
    let doubled: DVec3 = rest
        .windows(2)
        .map(|edge| (edge[0] - first).cross(edge[1] - first))
        .sum();
    doubled.length() / 2.0
}

pub(crate) fn perimeter(polygon: &[DVec3]) -> f64 {
    (0..polygon.len())
        .map(|index| polygon[index].distance(polygon[(index + 1) % polygon.len()]))
        .sum()
}

fn base_quad(plane: &Plane) -> Vec<DVec3> {
    // Cross with the axis the normal leans on least, for a well-conditioned
    // tangent.
    let magnitudes = plane.normal.abs();
    let axis = if magnitudes.x <= magnitudes.y && magnitudes.x <= magnitudes.z {
        DVec3::X
    } else if magnitudes.y <= magnitudes.z {
        DVec3::Y
    } else {
        DVec3::Z
    };
    let u = plane.normal.cross(axis).normalize() * BASE_QUAD_EXTENT;
    let v = plane.normal.cross(u);
    let center = plane.normal * plane.distance;
    vec![
        center - u - v,
        center + u - v,
        center + u + v,
        center - u + v,
    ]
}

/// The part of `polygon` on or behind `plane` (Sutherland–Hodgman).
fn clip(polygon: &[DVec3], plane: &Plane) -> Vec<DVec3> {
    let mut kept: Vec<DVec3> = Vec::with_capacity(polygon.len() + 1);
    let mut push = |vertex: DVec3| {
        if kept
            .last()
            .is_none_or(|last| last.distance_squared(vertex) > CLIP_EPSILON * CLIP_EPSILON)
        {
            kept.push(vertex);
        }
    };
    for index in 0..polygon.len() {
        let current = polygon[index];
        let next = polygon[(index + 1) % polygon.len()];
        let current_offset = plane.offset(current);
        let next_offset = plane.offset(next);
        if current_offset <= CLIP_EPSILON {
            push(current);
        }
        let crosses = (current_offset > CLIP_EPSILON && next_offset < -CLIP_EPSILON)
            || (current_offset < -CLIP_EPSILON && next_offset > CLIP_EPSILON);
        if crosses {
            let along = current_offset / (current_offset - next_offset);
            push(current + (next - current) * along);
        }
    }
    if kept.len() > 1
        && kept[0].distance_squared(kept[kept.len() - 1]) <= CLIP_EPSILON * CLIP_EPSILON
    {
        kept.pop();
    }
    kept
}
