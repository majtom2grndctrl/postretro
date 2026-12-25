// World faces at the partition seam: the full tree's exterior flood, the
// uncollapsed occluder tier's interior pockets, then faces per (brush side,
// pre-collapse pocket). Pockets come before the collapse, so a collapse
// verdict that flips re-cuts no face; every pre-collapse pocket lies inside
// one runtime cell (`pocket_premise_tests`), so the cell a face's leaf joins
// is its pocket's.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 3)

use std::collections::HashSet;

use super::{FullFlood, full_exterior_flood};
use crate::map_data::BrushVolume;
use crate::partition::{self, BspTree, OccluderTier, PartitionResult, PocketScope};
use crate::portals;

/// The faces of a two-tier tree and the flood they were listed by.
pub(super) struct WorldFaces {
    pub(super) result: PartitionResult,
    /// The full tree's exterior leaves, flooded over its own portals.
    pub(super) full_exterior: HashSet<usize>,
    /// Those portals' count, for the runtime-cells log.
    pub(super) full_tree_portal_count: usize,
    /// The same portals' void flood, for the leak test.
    pub(super) void_reach: crate::visibility::VoidReach,
}

/// Flood `tree` from outside, group each of `tier`'s leaves into interior
/// pockets, and extract the world faces against that tier and those pockets.
/// `see_through` flags the brushes the tree was built without.
pub(super) fn extract_world_faces(
    tree: BspTree,
    tier: &OccluderTier,
    brushes: &[BrushVolume],
    see_through: &[bool],
) -> WorldFaces {
    let FullFlood {
        exterior: full_exterior,
        portal_count: full_tree_portal_count,
        void_reach,
    } = full_exterior_flood(&tree);
    let pockets = portals::interior_pockets(&tree, tier, &full_exterior);
    let result = partition::pocket_faces(
        tree,
        brushes,
        &PocketScope {
            node_is_tier: &tier.node_is_tier,
            pockets: &pockets,
            exterior: &full_exterior,
            see_through,
        },
    );
    WorldFaces {
        result,
        full_exterior,
        full_tree_portal_count,
        void_reach,
    }
}
