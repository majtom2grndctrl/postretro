// The affinity grid's light flood, once per build: the portal graph, each light's reach and each cell's leaf.
// See: context/lib/build_pipeline.md §Build Cache (SH analysis)

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use glam::DVec3;

use super::{flood_from, flood_seeds, portal_adjacency, world_aabb_for_directional};
use crate::map_data::MapLight;
use crate::partition::{BspTree, find_leaf_for_point};
use crate::portals::Portal;
use crate::sh_bake::ProbeLattice;

/// A cell whose centroid has not been located yet.
const UNLOCATED: u32 = u32::MAX;
/// A cell whose centroid lies in a solid, exterior or missing leaf: the
/// portal filter keeps it whatever the light.
const BYPASS: u32 = u32::MAX - 1;

/// A light's flood seeds, by bits: lights that seed from the same points
/// reach the same cells, whatever else differs between them.
#[derive(Clone, PartialEq, Eq, Hash)]
struct FloodSeed(Vec<[u64; 3]>);

/// One light's reach: `None` bypasses the portal filter (a directional
/// source, or a seed in a solid or exterior cell).
type Reach = Option<Arc<HashSet<usize>>>;

/// What every affinity decomposition of one build shares: the base grid's
/// span of the world lattice, the world bounds a directional light covers,
/// the portal graph, each light's portal reach, and the leaf each affinity
/// cell's centroid lies in. The graph is built once; a light floods the first
/// time a decomposition asks for it and a cell is located the first time one
/// tests it, so every later decomposition of the build reads them.
pub struct AffinityFlood<'a> {
    pub(super) tree: &'a BspTree,
    pub(super) exterior_leaves: &'a HashSet<usize>,
    /// `None` with no geometry: no base grid, so no affinity cell.
    pub(super) lattice: Option<ProbeLattice>,
    pub(super) world_aabb: (DVec3, DVec3),
    adjacency: HashMap<usize, Vec<usize>>,
    reach: Mutex<HashMap<FloodSeed, Arc<OnceLock<Reach>>>>,
    /// Per affinity cell (x fastest): [`UNLOCATED`], [`BYPASS`] or its leaf.
    cell_leaves: Vec<AtomicU32>,
}

impl<'a> AffinityFlood<'a> {
    /// The flood over `portals` for a base grid spanning `geometry_vertices`
    /// at `probe_spacing`, as `sh_bake::probe_lattice` spans it. Builds the
    /// portal graph; floods no light and locates no cell.
    pub fn new(
        geometry_vertices: &[[f32; 3]],
        tree: &'a BspTree,
        exterior_leaves: &'a HashSet<usize>,
        portals: &[Portal],
        probe_spacing: f32,
    ) -> Self {
        let lattice = ProbeLattice::covering_vertices(geometry_vertices, probe_spacing);
        let cells = lattice.map_or(0, |lattice| {
            lattice
                .affinity_dims()
                .iter()
                .map(|&dim| dim as usize)
                .product()
        });
        #[cfg(test)]
        crate::bake_counters::bump(|counts| counts.portal_graphs += 1);
        Self {
            tree,
            exterior_leaves,
            lattice,
            world_aabb: world_aabb_for_directional(geometry_vertices),
            adjacency: portal_adjacency(portals),
            reach: Mutex::new(HashMap::new()),
            cell_leaves: (0..cells).map(|_| AtomicU32::new(UNLOCATED)).collect(),
        }
    }

    /// `light`'s portal reach, flooded once per build per seed set.
    pub(super) fn reach(&self, light: &MapLight) -> Reach {
        let points = flood_seeds(light)?;
        let seed = FloodSeed(
            points
                .iter()
                .map(|point| point.to_array().map(f64::to_bits))
                .collect(),
        );
        let slot = Arc::clone(
            self.reach
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .entry(seed)
                .or_default(),
        );
        slot.get_or_init(|| {
            #[cfg(test)]
            crate::bake_counters::bump(|counts| counts.light_floods += 1);
            flood_from(&points, self.tree, self.exterior_leaves, &self.adjacency).map(Arc::new)
        })
        .clone()
    }

    /// The leaf affinity cell `cell` (linear, x fastest) has its centroid
    /// `centroid` in, or `None` when the portal filter is bypassed there.
    /// Located once per build.
    pub(super) fn cell_leaf(&self, cell: usize, centroid: DVec3) -> Option<usize> {
        let slot = &self.cell_leaves[cell];
        let mut located = slot.load(Ordering::Relaxed);
        if located == UNLOCATED {
            #[cfg(test)]
            crate::bake_counters::bump(|counts| counts.cells_located += 1);
            let leaf = find_leaf_for_point(self.tree, centroid);
            let bypass = leaf >= self.tree.leaves.len()
                || self.tree.leaves[leaf].is_solid
                || self.exterior_leaves.contains(&leaf);
            located = if bypass {
                BYPASS
            } else {
                u32::try_from(leaf)
                    .ok()
                    .filter(|&leaf| leaf < BYPASS)
                    .expect("a leaf index fits below the cell sentinels")
            };
            slot.store(located, Ordering::Relaxed);
        }
        (located != BYPASS).then_some(located as usize)
    }
}
