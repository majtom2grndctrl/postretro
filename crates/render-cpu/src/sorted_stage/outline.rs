// A flat unit's install-time shape: its plane, its bounds and the convex
// pieces that cover it.
// See: context/lib/rendering_pipeline.md §7.3a

use glam::{Vec2, Vec3};

use super::order::SortedUnit;

/// A corner this near the line through its neighbours, metres, is dropped:
/// T-junction inserts put thousands on an edge and shape nothing.
const COLLINEAR_DISTANCE: f32 = 2.0e-4;

/// How much of its hull's area a triangle list may miss and still be the
/// convex polygon its corners span.
const CONVEX_AREA_SLACK: f32 = 1.0e-3;

/// One flat unit as built at install.
#[derive(Debug, Clone, PartialEq)]
pub struct UnitOutline {
    normal: Vec3,
    point: Vec3,
    bounds_min: Vec3,
    bounds_max: Vec3,
    hull: Vec<Vec3>,
    corners: Vec<Vec3>,
    piece_ends: Vec<u32>,
}

impl UnitOutline {
    /// The convex `polygons` of one plane with unit `normal`. `None` when none
    /// has three points. A sliver too thin to have a hull stays, as given: it
    /// covers no pixel the order could turn on, but it still draws.
    pub fn from_polygons<'a>(
        normal: Vec3,
        polygons: impl IntoIterator<Item = &'a [Vec3]>,
    ) -> Option<Self> {
        let mut corners: Vec<Vec3> = Vec::new();
        let mut piece_ends = Vec::new();
        for polygon in polygons {
            if polygon.len() < 3 {
                continue;
            }
            let piece = convex_hull(polygon, normal);
            if piece.len() >= 3 {
                corners.extend(piece);
            } else {
                corners.extend_from_slice(polygon);
            }
            piece_ends.push(corners.len() as u32);
        }
        let point = *corners.first()?;
        let (bounds_min, bounds_max) = corners
            .iter()
            .fold((point, point), |(min, max), &p| (min.min(p), max.max(p)));
        Some(Self {
            normal,
            point,
            bounds_min,
            bounds_max,
            hull: if piece_ends.len() == 1 {
                corners.clone()
            } else {
                convex_hull(&corners, normal)
            },
            corners,
            piece_ends,
        })
    }

    /// The flat face `triangles` cover, its normal by their winding. One piece
    /// when they fill their hull, as a compiled face's fan does; else one
    /// piece per triangle. `None` for a face with no area.
    pub fn from_triangles(triangles: &[[Vec3; 3]]) -> Option<Self> {
        let doubled: Vec3 = triangles
            .iter()
            .map(|&[a, b, c]| (b - a).cross(c - a))
            .sum();
        let area = doubled.length();
        if !area.is_finite() || area <= f32::EPSILON {
            return None;
        }
        let normal = doubled / area;
        let points: Vec<Vec3> = triangles.iter().flatten().copied().collect();
        let hull = convex_hull(&points, normal);
        let hull_area = doubled_area(&hull, normal);
        if hull_area - area <= hull_area * CONVEX_AREA_SLACK {
            Self::from_polygons(normal, [hull.as_slice()])
        } else {
            Self::from_polygons(normal, triangles.iter().map(|triangle| &triangle[..]))
        }
    }

    pub fn normal(&self) -> Vec3 {
        self.normal
    }

    pub fn bounds(&self) -> (Vec3, Vec3) {
        (self.bounds_min, self.bounds_max)
    }

    /// Whether `eye` is on the side `normal` points to.
    pub fn faces(&self, eye: Vec3) -> bool {
        self.normal.dot(eye - self.point) > 0.0
    }

    pub fn as_unit(&self) -> SortedUnit<'_> {
        SortedUnit {
            normal: self.normal,
            point: self.point,
            bounds_min: self.bounds_min,
            bounds_max: self.bounds_max,
            hull: &self.hull,
            corners: &self.corners,
            piece_ends: &self.piece_ends,
        }
    }
}

fn doubled_area(ring: &[Vec3], normal: Vec3) -> f32 {
    let Some(&first) = ring.first() else {
        return 0.0;
    };
    (1..ring.len().saturating_sub(1))
        .map(|i| (ring[i] - first).cross(ring[i + 1] - first))
        .sum::<Vec3>()
        .dot(normal)
        .abs()
}

/// The convex hull of coplanar `points`, counter-clockwise about `normal`,
/// corners only. Fewer than three points come back for a sliver.
fn convex_hull(points: &[Vec3], normal: Vec3) -> Vec<Vec3> {
    let Some(&origin) = points.first() else {
        return Vec::new();
    };
    let (tangent, bitangent) = normal.any_orthonormal_pair();
    let flat = |p: Vec3| Vec2::new(tangent.dot(p - origin), bitangent.dot(p - origin));
    let mut sorted: Vec<(Vec2, Vec3)> = points.iter().map(|&p| (flat(p), p)).collect();
    sorted.sort_by(|(a, _), (b, _)| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));

    // Andrew's monotone chain: the lower side out, the upper side back.
    let mut hull: Vec<(Vec2, Vec3)> = Vec::new();
    for pass in 0..2 {
        // The upper side starts from the lower side's last corner.
        let floor = hull.len().max(1);
        let mut add = |entry: (Vec2, Vec3)| {
            while hull.len() > floor && !turns_left(&hull, entry.0) {
                hull.pop();
            }
            if hull.last().is_none_or(|last| last.0 != entry.0) {
                hull.push(entry);
            }
        };
        if pass == 0 {
            sorted.iter().copied().for_each(&mut add);
        } else {
            sorted.iter().rev().skip(1).copied().for_each(&mut add);
        }
    }
    // The upper side ends on the first corner again.
    if hull.len() > 1 && hull[0].0 == hull[hull.len() - 1].0 {
        hull.pop();
    }
    drop_collinear(hull)
}

fn turns_left(hull: &[(Vec2, Vec3)], next: Vec2) -> bool {
    let [.., (a, _), (b, _)] = hull else {
        return true;
    };
    (*b - *a).perp_dot(next - *b) > 0.0
}

fn drop_collinear(mut ring: Vec<(Vec2, Vec3)>) -> Vec<Vec3> {
    let mut i = 0;
    while ring.len() >= 3 && i < ring.len() {
        let count = ring.len();
        let (a, p, c) = (
            ring[(i + count - 1) % count].0,
            ring[i].0,
            ring[(i + 1) % count].0,
        );
        let chord = c - a;
        let height = chord.perp_dot(p - a).abs();
        if height <= COLLINEAR_DISTANCE * chord.length() {
            ring.remove(i);
        } else {
            i += 1;
        }
    }
    ring.into_iter().map(|(_, p)| p).collect()
}
