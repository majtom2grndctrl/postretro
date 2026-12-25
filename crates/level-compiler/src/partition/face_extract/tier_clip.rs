// Face extraction's first walk: clip a brush side through the occluder
// tier's nodes only, so each fragment lies in one tier leaf and no split
// below the tier cuts it.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 3)

use glam::DVec3;

use super::planes::{PlaneMatch, SPLIT_EPSILON, classify_plane_vs_node, route_see_through_side};
use crate::geometry_utils::split_polygon;
use crate::partition::types::{BspChild, BspTree};

/// One fragment of a side inside one occluder-tier leaf: the root of the
/// leaf's sub-tree in the full tree (a node below the tier, or the one
/// full-tree leaf when nothing split the region) and the fragment's polygon.
pub(super) struct TierFragment {
    pub(super) subtree: BspChild,
    pub(super) polygon: Vec<DVec3>,
}

/// The occluder tier a side is clipped through: the full tree, and which of
/// its nodes are the tier's.
#[derive(Clone, Copy)]
pub(super) struct TierNodes<'a> {
    pub(super) tree: &'a BspTree,
    pub(super) node_is_tier: &'a [bool],
}

/// Clip `polygon`, on the plane (`side_normal`, `side_distance`), through
/// every node of the tree that `node_is_tier` marks, from `child` down, and
/// push one fragment per tier leaf it reaches, in walk order (front before
/// back). A side on a node's own plane routes whole to the side it faces, as
/// the BSP's routing does, so it is never split along its own plane; a side
/// of a see-through brush does so within the split tolerance
/// ([`route_see_through_side`]).
pub(super) fn clip_side_by_tier(
    tier: TierNodes<'_>,
    child: &BspChild,
    polygon: Vec<DVec3>,
    plane: (DVec3, f64),
    see_through: bool,
    out: &mut Vec<TierFragment>,
) {
    if polygon.len() < 3 {
        return;
    }
    let idx = match child {
        BspChild::Node(idx) if tier.node_is_tier[*idx] => *idx,
        _ => {
            out.push(TierFragment {
                subtree: child.clone(),
                polygon,
            });
            return;
        }
    };
    let node = &tier.tree.nodes[idx];
    let (node_normal, node_distance) = (node.plane_normal, node.plane_distance);
    let matched = if see_through {
        route_see_through_side(plane, &polygon, node_normal, node_distance)
    } else {
        classify_plane_vs_node(plane.0, plane.1, node_normal, node_distance)
    };
    match matched {
        // Outward normal along the node's: the side lies in front.
        PlaneMatch::Same => clip_side_by_tier(tier, &node.front, polygon, plane, see_through, out),
        // Outward normal against the node's: the side lies behind.
        PlaneMatch::Opposite => {
            clip_side_by_tier(tier, &node.back, polygon, plane, see_through, out)
        }
        PlaneMatch::Different => {
            let (front, back) = split_polygon(&polygon, node_normal, node_distance, SPLIT_EPSILON);
            if let Some(front) = front {
                clip_side_by_tier(tier, &node.front, front, plane, see_through, out);
            }
            if let Some(back) = back {
                clip_side_by_tier(tier, &node.back, back, plane, see_through, out);
            }
        }
    }
}
