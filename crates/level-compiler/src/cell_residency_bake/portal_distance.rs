//! Untruncated portal-path distance between cells: the id-46 hub metric,
//! recomputed with every partner kept.
//!
//! Id 46 stores, per source cell, only its `CELL_VISIBILITY_FANOUT_K` nearest
//! partners, so a cell with more than K partners inside a bound loses some.
//! This rebuilds the bake's portal hub metric from Cells (id 38) and Portals
//! (id 15) — cell AABB center to portal centroid to next cell center, shortest
//! path — and keeps every partner within a bound. The residency bake reads it
//! as the movement lead; the test-only `lightmap_residency_dry_run` checks it
//! against the stored id-46 records.

use postretro_level_format::cell_visibility::{
    CELL_VISIBILITY_DISTANCE_FIXED_POINT_SCALE, CoupledPairRecord,
};
use postretro_level_format::portal_graph::{HubGraph, PortalGraphInput};
use rayon::prelude::*;

use crate::cell_visibility_bake::metrics::fixed_point_value;

/// Every unordered cell pair whose hub-metric distance is within `max_fixed`,
/// sorted by `(cell_a, cell_b)`. Sources settle in parallel; the sort makes
/// the result independent of scheduling.
pub(crate) fn recompute_pairs(graph: &PortalGraphInput, max_fixed: u32) -> Vec<CoupledPairRecord> {
    let hubs = HubGraph::new(graph);
    // Stop expanding once a path exceeds the bound, with slack so rounding at
    // the boundary is decided by the fixed-point value alone.
    let max_meters =
        f64::from(max_fixed) / f64::from(CELL_VISIBILITY_DISTANCE_FIXED_POINT_SCALE) + 1.0;
    let per_source: Vec<Vec<CoupledPairRecord>> = hubs
        .hub_cells()
        .par_iter()
        .map_init(
            || hubs.scratch(),
            |scratch, &source_cell| {
                hubs.settle_from(source_cell, max_meters, scratch);
                hubs.settled_cells(scratch)
                    .filter(|&(target_cell, _)| target_cell > source_cell)
                    .filter_map(|(target_cell, meters)| {
                        let (fixed, _) =
                            fixed_point_value(meters, CELL_VISIBILITY_DISTANCE_FIXED_POINT_SCALE);
                        (fixed <= max_fixed).then_some(CoupledPairRecord {
                            cell_a: source_cell,
                            cell_b: target_cell,
                            distance: fixed,
                            aperture: 0,
                        })
                    })
                    .collect()
            },
        )
        .collect();
    let mut pairs = per_source.concat();
    pairs.sort_unstable_by_key(|pair| (pair.cell_a, pair.cell_b));
    pairs
}

/// Coupled partners of each cell with their fixed-point distance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Neighbors {
    per_cell: Vec<Vec<(u32, u32)>>,
}

impl Neighbors {
    pub(crate) fn from_pairs(cell_count: usize, pairs: &[CoupledPairRecord]) -> Self {
        let mut per_cell = vec![Vec::new(); cell_count];
        for pair in pairs {
            per_cell[pair.cell_a as usize].push((pair.cell_b, pair.distance));
            per_cell[pair.cell_b as usize].push((pair.cell_a, pair.distance));
        }
        for partners in &mut per_cell {
            partners.sort_unstable_by_key(|&(cell, distance)| (distance, cell));
        }
        Self { per_cell }
    }

    /// Partners within `fixed` (inclusive) with their fixed-point distance,
    /// nearest first.
    pub(crate) fn within_distances(
        &self,
        cell: u32,
        fixed: u32,
    ) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.per_cell[cell as usize]
            .iter()
            .take_while(move |&&(_, distance)| distance <= fixed)
            .copied()
    }

    /// Partners within `fixed` (inclusive), nearest first.
    #[cfg(test)]
    pub(crate) fn within(&self, cell: u32, fixed: u32) -> impl Iterator<Item = u32> + '_ {
        self.within_distances(cell, fixed).map(|(other, _)| other)
    }
}
