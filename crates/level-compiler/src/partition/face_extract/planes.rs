// Plane tolerances and plane-equality tests for face extraction: the split
// tolerance both tree walks use, node-plane routing, and coplanar matching.
// See: context/lib/build_pipeline.md §PRL Compilation

use glam::DVec3;

use crate::partition::brush_bsp::REGION_CLASSIFICATION_EPSILON;

/// Tolerance for splitting a brush side against BSP node planes. Derived from
/// the BSP builder's region classification tolerance: a wider value here drops
/// any exposed strip narrower than itself beside a splitting plane, while the
/// BSP still calls that region open, leaving a see-through hole. A tighter
/// value adds sliver triangles along sloped creases without closing their
/// sub-millimetre cracks, and slows the lightmap bake.
pub(super) const SPLIT_EPSILON: f64 = REGION_CLASSIFICATION_EPSILON;

/// Tight on purpose: the splitter pool reuses the same brush-side plane objects
/// the walker reads back, so this checks for exact reuse, not approximate parallelism.
const PLANE_NORMAL_EPSILON_SQ: f64 = 1e-6;
const PLANE_DISTANCE_EPSILON: f64 = 1e-4;

/// Looser than the node-equality tolerance: independently authored brushes may
/// carry slightly different plane coefficients that still collapse to the same surface.
const COPLANAR_NORMAL_EPSILON: f64 = 1e-4;
const COPLANAR_DISTANCE_EPSILON: f64 = 1e-3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PlaneMatch {
    /// Same oriented plane — route to front child only.
    Same,
    /// Same plane, opposite orientation — route to back child only.
    Opposite,
    /// Distinct planes — split normally.
    Different,
}

pub(super) fn classify_plane_vs_node(
    side_normal: DVec3,
    side_distance: f64,
    node_normal: DVec3,
    node_distance: f64,
) -> PlaneMatch {
    if (side_normal - node_normal).length_squared() < PLANE_NORMAL_EPSILON_SQ
        && (side_distance - node_distance).abs() < PLANE_DISTANCE_EPSILON
    {
        return PlaneMatch::Same;
    }
    if (side_normal + node_normal).length_squared() < PLANE_NORMAL_EPSILON_SQ
        && (side_distance + node_distance).abs() < PLANE_DISTANCE_EPSILON
    {
        return PlaneMatch::Opposite;
    }
    PlaneMatch::Different
}

/// Cosine above which a see-through side counts as facing along or against a
/// node. A side steeper than this lies whole within the split tolerance only
/// as a sliver under 3 mm wide, whose facing says nothing.
const NEAR_PARALLEL_COSINE: f64 = std::f64::consts::FRAC_1_SQRT_2;

/// How a side of a see-through brush routes at a node: by
/// `classify_plane_vs_node`, and by its facing when the split tolerance finds
/// every vertex of `polygon` on the node's plane. The split would hand such a
/// side whole to both children. Where an opaque brush owns the side one child
/// is solid, but around a see-through brush both can be open, and each would
/// draw the face.
pub(super) fn route_see_through_side(
    (side_normal, side_distance): (DVec3, f64),
    polygon: &[DVec3],
    node_normal: DVec3,
    node_distance: f64,
) -> PlaneMatch {
    let matched = classify_plane_vs_node(side_normal, side_distance, node_normal, node_distance);
    let facing = side_normal.dot(node_normal);
    let on_plane = |p: &DVec3| (p.dot(node_normal) - node_distance).abs() <= SPLIT_EPSILON;
    if matched != PlaneMatch::Different
        || facing.abs() < NEAR_PARALLEL_COSINE
        || !polygon.iter().all(on_plane)
    {
        matched
    } else if facing > 0.0 {
        PlaneMatch::Same
    } else {
        PlaneMatch::Opposite
    }
}

pub(super) fn planes_match_oriented(n1: DVec3, d1: f64, n2: DVec3, d2: f64) -> bool {
    (n1 - n2).length_squared() < COPLANAR_NORMAL_EPSILON * COPLANAR_NORMAL_EPSILON
        && (d1 - d2).abs() < COPLANAR_DISTANCE_EPSILON
}
