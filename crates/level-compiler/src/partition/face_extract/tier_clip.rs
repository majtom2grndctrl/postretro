// Face extraction's first walk: clip a brush side through the occluder
// tier's nodes only, so each fragment lies in one tier leaf and no split
// below the tier cuts it.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 3)

use glam::DVec3;

use super::planes::{PlaneMatch, SPLIT_EPSILON, classify_plane_vs_node};
use crate::geometry_utils::split_polygon;
use crate::partition::types::{BspChild, BspTree};

/// One fragment of a side inside one occluder-tier leaf: the root of the
/// leaf's sub-tree in the full tree (a node below the tier, or the one
/// full-tree leaf when nothing split the region) and the fragment's polygon.
pub(super) struct TierFragment {
    pub(super) subtree: BspChild,
    pub(super) polygon: Vec<DVec3>,
}

/// Clip `polygon`, on the plane (`side_normal`, `side_distance`), through
/// every node of `tree` that `node_is_tier` marks, from `child` down, and
/// push one fragment per tier leaf it reaches, in walk order (front before
/// back). A side on a node's own plane routes whole to the side it faces, as
/// the BSP's routing does, so it is never split along its own plane.
pub(super) fn clip_side_by_tier(
    tree: &BspTree,
    node_is_tier: &[bool],
    child: &BspChild,
    polygon: Vec<DVec3>,
    (side_normal, side_distance): (DVec3, f64),
    out: &mut Vec<TierFragment>,
) {
    if polygon.len() < 3 {
        return;
    }
    let idx = match child {
        BspChild::Node(idx) if node_is_tier[*idx] => *idx,
        _ => {
            out.push(TierFragment {
                subtree: child.clone(),
                polygon,
            });
            return;
        }
    };
    let node = &tree.nodes[idx];
    let plane = (side_normal, side_distance);
    match classify_plane_vs_node(
        side_normal,
        side_distance,
        node.plane_normal,
        node.plane_distance,
    ) {
        // Outward normal along the node's: the side lies in front.
        PlaneMatch::Same => clip_side_by_tier(tree, node_is_tier, &node.front, polygon, plane, out),
        // Outward normal against the node's: the side lies behind.
        PlaneMatch::Opposite => {
            clip_side_by_tier(tree, node_is_tier, &node.back, polygon, plane, out)
        }
        PlaneMatch::Different => {
            let (front, back) = split_polygon(
                &polygon,
                node.plane_normal,
                node.plane_distance,
                SPLIT_EPSILON,
            );
            if let Some(front) = front {
                clip_side_by_tier(tree, node_is_tier, &node.front, front, plane, out);
            }
            if let Some(back) = back {
                clip_side_by_tier(tree, node_is_tier, &node.back, back, plane, out);
            }
        }
    }
}
