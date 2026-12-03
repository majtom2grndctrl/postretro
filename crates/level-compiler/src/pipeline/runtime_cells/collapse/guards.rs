// The collapse pass's guards that keep a split whatever its sides see: a
// door's planes, and a split a `stream_split_volume` sits on.
// See: context/lib/build_pipeline.md §Compiler pipeline

use std::collections::HashSet;

use glam::DVec3;

use crate::map_data::MapStreamingHintRegion;
use crate::partition::brush_bsp::{REGION_CLASSIFICATION_EPSILON, planes_equivalent};
use crate::partition::{Aabb, BspTree, CellTree, OccluderTier};
use crate::portals;
use crate::streaming_hints::split_region_matches_portal;
/// A recognised door as the pass reads it: its broad and edge planes, and
/// the bounds of its closed brushes.
#[derive(Debug, Clone)]
pub(crate) struct DoorPlanes {
    pub(crate) planes: Vec<(DVec3, f64)>,
    pub(crate) bounds: Aabb,
}

impl DoorPlanes {
    /// True when a split on `plane` whose sides' geometry is bounded by
    /// `region_bounds` is this door's: the plane is one of the door's, and
    /// the bounds reach the door, as the door rank only splits a region that
    /// holds it. A wall plane in another room that runs on through a door's
    /// plane is no door plane. Empty bounds, a split with no geometry, reach
    /// no door.
    pub(crate) fn splits(&self, plane: (DVec3, f64), region_bounds: &Aabb) -> bool {
        if !region_bounds.is_valid() {
            return false;
        }
        let on_plane = self.planes.iter().any(|&(normal, distance)| {
            planes_equivalent((normal, distance), plane)
                || planes_equivalent((-normal, -distance), plane)
        });
        let separated = (0..3).any(|axis| {
            region_bounds.max[axis] <= self.bounds.min[axis] + REGION_CLASSIFICATION_EPSILON
                || self.bounds.max[axis] <= region_bounds.min[axis] + REGION_CLASSIFICATION_EPSILON
        });
        on_plane && !separated
    }
}

/// The tier nodes a `stream_split_volume` in `split_hints` matches a runtime
/// portal on, among the portals of `tier` before the pass. Matching reuses
/// the resolver's test, so the guard keeps exactly the splits whose portals
/// resolving would find; a node is matched only where its own portal meets
/// the hint, never elsewhere on its plane. Nothing is built without hints.
pub(super) fn hinted_splits(
    tree: &BspTree,
    tier: &OccluderTier,
    exterior: &HashSet<usize>,
    split_hints: &[MapStreamingHintRegion],
) -> HashSet<usize> {
    if split_hints.is_empty() {
        return HashSet::new();
    }
    let pockets = portals::interior_pockets(tree, tier, exterior);
    let cells = CellTree::build(tree, tier, exterior, &pockets);
    portals::generate_runtime_portals_at_nodes(tree, tier, &cells)
        .into_iter()
        .filter(|(_, portal)| {
            split_hints
                .iter()
                .any(|hint| split_region_matches_portal(hint, portal))
        })
        .map(|(node, _)| node)
        .collect()
}
