// Convex coplanar polygon helpers for face extraction: containment, overlap
// and subtraction on one oriented plane.
// See: context/lib/build_pipeline.md §PRL Compilation

use glam::DVec3;

use crate::geometry_utils::split_polygon;

/// True when convex `inner` lies fully inside convex `outer`, both on the same
/// oriented plane (`plane_normal`, CCW from +normal). Points on an edge pass;
/// 1 mm tolerance absorbs split-clipping noise without admitting visible outsiders.
pub(super) fn convex_contains(outer: &[DVec3], inner: &[DVec3], plane_normal: DVec3) -> bool {
    const INSIDE_TOLERANCE: f64 = 1e-3;

    if outer.len() < 3 || inner.is_empty() {
        return false;
    }

    for &p in inner {
        for i in 0..outer.len() {
            let a = outer[i];
            let b = outer[(i + 1) % outer.len()];
            let edge = b - a;
            let edge_len = edge.length();
            if edge_len < 1e-12 {
                continue;
            }
            // For CCW from +plane_normal: inside edge a→b is where
            // cross(edge, p-a)·normal ≥ 0. Dividing by edge length gives
            // perpendicular distance in world units.
            let signed_distance = edge.cross(p - a).dot(plane_normal) / edge_len;
            if signed_distance < -INSIDE_TOLERANCE {
                return false;
            }
        }
    }
    true
}

/// Penetration below this is touching, not overlap, in meters. Matches
/// `convex_contains`: abutting coplanar faces share an edge and must stay whole.
const OVERLAP_TOLERANCE: f64 = 1e-3;
/// Split epsilon for coplanar subtraction, in meters. Tighter than
/// `SPLIT_EPSILON`: it cuts visible faces, so it must not round off real edges.
const SUBTRACT_EPSILON: f64 = 1e-4;

/// In-plane outward unit normals of a convex polygon's edges, with each edge's
/// start vertex. Orientation comes from the centroid, so it holds for either
/// winding.
fn edge_outward_normals(poly: &[DVec3], plane_normal: DVec3) -> Vec<(DVec3, DVec3)> {
    let centroid = poly.iter().copied().sum::<DVec3>() / poly.len() as f64;
    let mut out = Vec::with_capacity(poly.len());
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        let outward = (b - a).cross(plane_normal);
        if outward.length_squared() < 1e-24 {
            continue;
        }
        let mut outward = outward.normalize();
        if (centroid - a).dot(outward) > 0.0 {
            outward = -outward;
        }
        out.push((a, outward));
    }
    out
}

/// True when convex coplanar `a` and `b` overlap by more than
/// `OVERLAP_TOLERANCE` (separating-axis test over both polygons' edges).
/// Polygons that only share an edge or a vertex do not overlap.
pub(super) fn convex_overlaps(a: &[DVec3], b: &[DVec3], plane_normal: DVec3) -> bool {
    if a.len() < 3 || b.len() < 3 {
        return false;
    }
    let separated_by = |edges_of: &[DVec3], other: &[DVec3]| {
        edge_outward_normals(edges_of, plane_normal)
            .iter()
            .any(|&(start, outward)| {
                other
                    .iter()
                    .all(|&p| (p - start).dot(outward) >= -OVERLAP_TOLERANCE)
            })
    };
    !separated_by(a, b) && !separated_by(b, a)
}

/// `subject` minus `clip`, both convex and coplanar, as convex pieces that
/// tile the difference. Each clip edge plane peels off the part of the
/// remainder outside it; what survives every edge lies inside `clip`.
pub(super) fn convex_subtract(
    subject: &[DVec3],
    clip: &[DVec3],
    plane_normal: DVec3,
) -> Vec<Vec<DVec3>> {
    if !convex_overlaps(subject, clip, plane_normal) {
        return vec![subject.to_vec()];
    }
    let mut pieces = Vec::new();
    let mut remainder = subject.to_vec();
    for (start, outward) in edge_outward_normals(clip, plane_normal) {
        let (outside, inside) =
            split_polygon(&remainder, outward, outward.dot(start), SUBTRACT_EPSILON);
        if let Some(outside) = outside
            && polygon_area(&outside, plane_normal) > 1e-12
        {
            pieces.push(outside);
        }
        match inside {
            Some(inside) => remainder = inside,
            None => break,
        }
    }
    pieces
}

pub(super) fn polygon_area(poly: &[DVec3], plane_normal: DVec3) -> f64 {
    let mut twice = DVec3::ZERO;
    for i in 0..poly.len() {
        twice += poly[i].cross(poly[(i + 1) % poly.len()]);
    }
    0.5 * twice.dot(plane_normal).abs()
}

/// `subject` minus the region inside every one of `planes` (each `(n, d)`
/// keeping `n·x <= d`), as convex pieces that tile the difference, cut at
/// `epsilon`. Each plane in turn peels off the part of the remainder
/// outside it; a remainder within `epsilon` of a plane lies on it, which
/// counts as inside, and is not cut. What survives every plane is the
/// overlap, and is dropped. Planes peel in the order given, so a caller
/// that wants pieces independent of its input order sorts them first.
pub(super) fn subtract_half_spaces(
    subject: &[DVec3],
    planes: &[(DVec3, f64)],
    plane_normal: DVec3,
    epsilon: f64,
) -> Vec<Vec<DVec3>> {
    let mut pieces = Vec::new();
    let mut remainder = subject.to_vec();
    for &(normal, distance) in planes {
        if remainder
            .iter()
            .all(|p| (p.dot(normal) - distance).abs() <= epsilon)
        {
            continue;
        }
        let (outside, inside) = split_polygon(&remainder, normal, distance, epsilon);
        if let Some(outside) = outside
            && polygon_area(&outside, plane_normal) > 1e-12
        {
            pieces.push(outside);
        }
        match inside {
            Some(inside) => remainder = inside,
            None => return pieces,
        }
    }
    pieces
}

/// Narrowest extent of convex `poly` across any of its edges, in its plane:
/// how far it reaches past a line it touches. Under a tolerance it is a
/// sliver along an edge, which is touching, not overlap.
pub(super) fn convex_width(poly: &[DVec3], plane_normal: DVec3) -> f64 {
    if poly.len() < 3 {
        return 0.0;
    }
    let mut width = f64::INFINITY;
    for i in 0..poly.len() {
        let a = poly[i];
        let edge = poly[(i + 1) % poly.len()] - a;
        if edge.length_squared() < 1e-24 {
            continue;
        }
        let across = plane_normal.cross(edge).normalize();
        let reach = poly
            .iter()
            .map(|&p| (p - a).dot(across).abs())
            .fold(0.0, f64::max);
        width = width.min(reach);
    }
    if width.is_finite() { width } else { 0.0 }
}
