// Pass 1 of face extraction: clip each brush side through the tree and grow
// its visible hull from every fragment that reaches an empty leaf.
// See: context/lib/build_pipeline.md §PRL Compilation

use std::cmp::Ordering;

use glam::DVec3;

use super::planes::{PlaneMatch, SPLIT_EPSILON, classify_plane_vs_node};
use crate::geometry_utils::split_polygon;
use crate::partition::types::{BspChild, BspTree};

/// Pass 1: accumulate a visible hull from every fragment that reaches an empty leaf.
pub(super) fn clip_side_by_tree(
    tree: &BspTree,
    child: BspChild,
    polygon: &[DVec3],
    side_normal: DVec3,
    side_distance: f64,
    visible_hull: &mut Vec<DVec3>,
) {
    if polygon.len() < 3 {
        return;
    }

    match child {
        BspChild::Leaf(idx) => {
            if !tree.leaves[idx].is_solid {
                hull_union_into(visible_hull, polygon, side_normal);
            }
            // Solid leaf: fragment buried, drop it.
        }
        BspChild::Node(idx) => {
            let node = &tree.nodes[idx];
            match classify_plane_vs_node(
                side_normal,
                side_distance,
                node.plane_normal,
                node.plane_distance,
            ) {
                PlaneMatch::Same => {
                    // Outward normal matches the splitting plane's +normal;
                    // polygon lives entirely in front.
                    clip_side_by_tree(
                        tree,
                        node.front.clone(),
                        polygon,
                        side_normal,
                        side_distance,
                        visible_hull,
                    );
                }
                PlaneMatch::Opposite => {
                    // Outward normal opposes the splitting plane;
                    // polygon lives entirely behind.
                    clip_side_by_tree(
                        tree,
                        node.back.clone(),
                        polygon,
                        side_normal,
                        side_distance,
                        visible_hull,
                    );
                }
                PlaneMatch::Different => {
                    let (front, back) = split_polygon(
                        polygon,
                        node.plane_normal,
                        node.plane_distance,
                        SPLIT_EPSILON,
                    );
                    if let Some(front_poly) = front {
                        clip_side_by_tree(
                            tree,
                            node.front.clone(),
                            &front_poly,
                            side_normal,
                            side_distance,
                            visible_hull,
                        );
                    }
                    if let Some(back_poly) = back {
                        clip_side_by_tree(
                            tree,
                            node.back.clone(),
                            &back_poly,
                            side_normal,
                            side_distance,
                            visible_hull,
                        );
                    }
                }
            }
        }
    }
}

/// Expand the running visible hull to include `fragment`.
///
/// Coplanarity is guaranteed by Pass 1's routing: on-plane polygons are never
/// split, so every fragment and the hull share the same 2D subspace. A plain
/// 2D convex hull over the union of points is correct — no coplanarity test needed.
///
/// Projects to 2D via an orthonormal basis built from `side_normal`, runs
/// monotone-chain hull, lifts back to 3D.
pub(super) fn hull_union_into(hull: &mut Vec<DVec3>, fragment: &[DVec3], side_normal: DVec3) {
    if fragment.len() < 3 {
        return;
    }

    // Pick the helper axis least aligned with the normal to avoid a degenerate cross product.
    let n = side_normal.normalize_or_zero();
    if n.length_squared() < 0.5 {
        return;
    }
    let helper = if n.x.abs() < 0.9 { DVec3::X } else { DVec3::Y };
    let u = n.cross(helper).normalize();
    let v = n.cross(u).normalize();

    // Local origin keeps 2D coordinates near zero for numerical stability.
    // The least point, never a start corner (which follows the file's plane
    // points): the output and the quantized decisions round about it.
    let least = |a: &DVec3, b: &DVec3| -> Ordering {
        a.to_array()
            .iter()
            .zip(b.to_array())
            .map(|(x, y)| x.total_cmp(&y))
            .fold(Ordering::Equal, Ordering::then)
    };
    let origin = hull
        .iter()
        .chain(fragment)
        .copied()
        .min_by(least)
        .expect("corners");

    let mut points_2d: Vec<(f64, f64)> = Vec::with_capacity(hull.len() + fragment.len());
    for &p in hull.iter() {
        let d = p - origin;
        points_2d.push((d.dot(u), d.dot(v)));
    }
    for &p in fragment.iter() {
        let d = p - origin;
        points_2d.push((d.dot(u), d.dot(v)));
    }

    let hull_2d = monotone_chain_hull(&points_2d);
    if hull_2d.len() < 3 {
        return;
    }

    hull.clear();
    for (x, y) in hull_2d {
        hull.push(origin + u * x + v * y);
    }
}

/// Andrew's monotone chain, O(n log n). CCW from lowest-leftmost; no repeated start point.
///
/// Robustness: the input points come from clipping a large brush side and carry
/// floating-point noise (~1e-13 at metre scale), so points that are geometrically
/// collinear — e.g. the shared edge of two abutting floor fragments — differ by
/// that noise. Monotone chain anchors its hull on the sort-order extremes, and an
/// anchor is never subject to the turn test, so a noise-perturbed interior edge
/// point can become a false anchor and evict the true corner (dropping a whole
/// triangle of world geometry). To defeat this, all ordering and orientation
/// decisions run off a **quantized** copy of each coordinate — a fixed grid far
/// below any real feature but far above FP noise — while the original, un-rounded
/// points are emitted so vertex positions stay exact.
pub(super) fn monotone_chain_hull(points: &[(f64, f64)]) -> Vec<(f64, f64)> {
    // 0.1 µm grid: ~6 orders above f64 noise at metre scale, ~5 below the finest
    // real geometry (inch-scale maps), so it only collapses coincident points.
    const QUANTUM: f64 = 1e-7;
    let q = |v: f64| (v / QUANTUM).round() * QUANTUM;

    // (quantized key, original point). Decisions read `.0`; output emits `.1`.
    let mut pts: Vec<((f64, f64), (f64, f64))> =
        points.iter().map(|&p| ((q(p.0), q(p.1)), p)).collect();
    // Equal keys keep the least original point, never the first one input.
    pts.sort_by(|a, b| {
        a.0.0
            .partial_cmp(&b.0.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(
                a.0.1
                    .partial_cmp(&b.0.1)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
            .then(a.1.0.total_cmp(&b.1.0))
            .then(a.1.1.total_cmp(&b.1.1))
    });
    pts.dedup_by(|a, b| a.0 == b.0);

    if pts.len() < 3 {
        return pts.iter().map(|x| x.1).collect();
    }

    // Orientation on quantized keys: exactly-collinear points cross to 0 and are
    // popped (minimal hull preserved); genuine corners survive.
    let cross = |o: (f64, f64), a: (f64, f64), b: (f64, f64)| -> f64 {
        (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
    };

    let mut lower: Vec<((f64, f64), (f64, f64))> = Vec::new();
    for &p in pts.iter() {
        while lower.len() >= 2
            && cross(lower[lower.len() - 2].0, lower[lower.len() - 1].0, p.0) <= 0.0
        {
            lower.pop();
        }
        lower.push(p);
    }

    let mut upper: Vec<((f64, f64), (f64, f64))> = Vec::new();
    for &p in pts.iter().rev() {
        while upper.len() >= 2
            && cross(upper[upper.len() - 2].0, upper[upper.len() - 1].0, p.0) <= 0.0
        {
            upper.pop();
        }
        upper.push(p);
    }

    let mut lower: Vec<(f64, f64)> = lower.into_iter().map(|x| x.1).collect();
    let mut upper: Vec<(f64, f64)> = upper.into_iter().map(|x| x.1).collect();

    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}
