// The collapse pass's guards that keep a split whatever its sides see: a
// door's planes, and a split a `stream_split_volume` crosses.
// See: context/lib/build_pipeline.md §Compiler pipeline

use std::collections::HashSet;

use glam::DVec3;

use crate::map_data::MapStreamingHintRegion;
use crate::partition::brush_bsp::{REGION_CLASSIFICATION_EPSILON, planes_equivalent};
use crate::partition::{Aabb, BspTree, CellTree, OccluderTier};
use crate::portals;
use crate::streaming_hints::CheckedSplitRegion;

/// A recognised door as the pass reads it: its broad and edge planes, and
/// the bounds of its closed brushes.
#[derive(Debug, Clone)]
pub(crate) struct DoorPlanes {
    pub(crate) planes: Vec<(DVec3, f64)>,
    pub(crate) bounds: Aabb,
}

impl DoorPlanes {
    /// True when `plane` is one of the door's planes, either facing.
    pub(crate) fn on_plane(&self, plane: (DVec3, f64)) -> bool {
        self.planes.iter().any(|&(normal, distance)| {
            planes_equivalent((normal, distance), plane)
                || planes_equivalent((-normal, -distance), plane)
        })
    }

    /// True when `bounds` overlap the door's closed bounds by more than
    /// `REGION_CLASSIFICATION_EPSILON` on every axis: the 1 mm pre-test door
    /// recognition uses, so a box that only touches the door does not reach
    /// it. Empty bounds reach no door.
    pub(crate) fn reaches(&self, bounds: &Aabb) -> bool {
        bounds.is_valid()
            && (0..3).all(|axis| {
                bounds.max[axis] > self.bounds.min[axis] + REGION_CLASSIFICATION_EPSILON
                    && self.bounds.max[axis] > bounds.min[axis] + REGION_CLASSIFICATION_EPSILON
            })
    }

    /// True when a split on `plane` through `bounds` would be this door's:
    /// the plane is one of the door's, and the bounds reach the door. The
    /// tests read a whole region this way; the pass reads each open leaf.
    #[cfg(test)]
    pub(crate) fn splits(&self, plane: (DVec3, f64), bounds: &Aabb) -> bool {
        self.on_plane(plane) && self.reaches(bounds)
    }
}

/// The doors in `doors` that `bounds`, one open full-tree leaf's box, reach,
/// by index. A side's doors are those its open leaves reach, one leaf at a
/// time: a door's closed slab is open doorway air, so the side holding the
/// door holds an open leaf overlapping it. A union box would reach across a
/// side's own void or an L-shaped room to a door it does not hold.
pub(super) fn doors_reached(doors: &[DoorPlanes], bounds: &Aabb) -> Vec<usize> {
    (0..doors.len())
        .filter(|&door| doors[door].reaches(bounds))
        .collect()
}

/// The tier nodes whose own runtime portal, among the portals of `tier`
/// before the pass, a `stream_split_volume` in `split_hints` crosses, by the
/// match that resolves the hint. A hint keeps every split it crosses, as it
/// seams every portal it crosses, so an author draws it thin across the one
/// opening they mean. The cells and portals here are the pre-pass tier's, so
/// nothing built here is reused after the pass; nothing is built without
/// hints, and a hint that fails validation keeps nothing and fails the build
/// when it resolves. After the pass a kept split's portal grows as its sides
/// merge, so the hint still matches it. The one exception: the portal pass
/// pools a cell pair's small openings into one hull that spans the solid
/// between them, and after a merge some can join a larger opening, so a hint
/// lying only over that solid can stop matching. A portal that matched no
/// hint before the pass can match one after, without being kept.
pub(super) fn hinted_splits(
    tree: &BspTree,
    tier: &OccluderTier,
    exterior: &HashSet<usize>,
    split_hints: &[MapStreamingHintRegion],
) -> HashSet<usize> {
    let hints: Vec<CheckedSplitRegion> = split_hints
        .iter()
        .filter_map(|hint| CheckedSplitRegion::check(hint).ok())
        .collect();
    if hints.is_empty() {
        return HashSet::new();
    }
    let pockets = portals::interior_pockets(tree, tier, exterior);
    let cells = CellTree::build(tree, tier, exterior, &pockets);
    portals::generate_runtime_portals_at_nodes(tree, tier, &cells)
        .into_iter()
        .filter(|(_, portal)| hints.iter().any(|hint| hint.matches(portal)))
        .map(|(node, _)| node)
        .collect()
}
