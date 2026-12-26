// Portals: the runs of region edges an agent can walk across.
// See: context/lib/build_pipeline.md §Navigation bake

use std::ops::Range;

use postretro_level_format::navmesh::{NavPortal, NavRegion};

use super::walk_grid::{NavCell, WalkGrid};
use super::{STEP_EPS, region_ref_height};
use crate::map_data::NavParams;

/// Extract portals over shared region edges. A portal covers a run of the shared
/// edge an agent walks across at every cell ([`WalkGrid::joined`]); its
/// world-space segment spans that run, with Y the minimum of the two regions'
/// floor heights along it. An edge no cell joins across yields no portal (a
/// ledge). Returns portals sorted by the section's invariant order.
pub(super) fn extract_portals(
    grid: &WalkGrid,
    regions: &[NavRegion],
    params: &NavParams,
) -> Vec<NavPortal> {
    let step = params.step_height;
    let mut portals: Vec<NavPortal> = Vec::new();

    // O(n^2) over regions: deterministic and allocation-stable. A ramp turned off
    // the grid bakes about a region per cell, so a ramp-heavy map has thousands
    // (logged for fragmentation feedback).
    for a in 0..regions.len() {
        for b in (a + 1)..regions.len() {
            let pair = RegionPair {
                grid,
                a: &regions[a],
                b: &regions[b],
                region_a: a as u32,
                region_b: b as u32,
                step,
            };
            // Disjoint rectangles share at most one of the two kinds of edge.
            pair.portals_across_x(&mut portals);
            pair.portals_across_z(&mut portals);
        }
    }

    // Section invariant: sort ascending by (region_a, region_b) then
    // lexicographically by left.x, left.y, left.z under f32 total order.
    portals.sort_by(|p, q| {
        p.region_a
            .cmp(&q.region_a)
            .then(p.region_b.cmp(&q.region_b))
            .then(p.left[0].total_cmp(&q.left[0]))
            .then(p.left[1].total_cmp(&q.left[1]))
            .then(p.left[2].total_cmp(&q.left[2]))
    });
    portals
}

/// Two regions that may share an edge. `a` is `regions[region_a]`, `b` is
/// `regions[region_b]`, and `region_a < region_b`.
struct RegionPair<'a> {
    grid: &'a WalkGrid,
    a: &'a NavRegion,
    b: &'a NavRegion,
    region_a: u32,
    region_b: u32,
    step: f32,
}

impl RegionPair<'_> {
    /// The portals across a shared constant-X edge. None when the regions do not
    /// abut in X or do not overlap in Z.
    fn portals_across_x(&self, portals: &mut Vec<NavPortal>) {
        // `region_a → region_b` traversal leaves `a`. When `a` is the west region
        // the crossing is +X; when it is the east region the crossing is −X. The
        // stored `left`/`right` order depends on that crossing direction (see the
        // emit below and the `NavPortal` convention).
        let (edge_x, west, east, a_is_west) = if self.a.x1 == self.b.x0 {
            (self.a.x1, self.a, self.b, true)
        } else if self.b.x1 == self.a.x0 {
            (self.b.x1, self.b, self.a, false)
        } else {
            return;
        };

        let world_x = self.grid.origin.x + edge_x as f32 * self.grid.cell_size;
        let world_z = |z: u32| self.grid.origin.z + z as f32 * self.grid.cell_size;
        let shared = self.a.z0.max(self.b.z0)..self.a.z1.min(self.b.z1);
        for (run, y) in joined_runs(shared, |z| {
            self.crossing_floor(((edge_x - 1, z), west), ((edge_x, z), east))
        }) {
            let z_lo = [world_x, y, world_z(run.start)];
            let z_hi = [world_x, y, world_z(run.end)];
            // Orient for `region_a → region_b` (the `NavPortal` convention). When
            // `a` is the west region the crossing is +X, so `left` is the greater-Z
            // endpoint; when `a` is the east region the crossing is −X and `left`
            // is the lesser-Z endpoint. (Version-1 bakes emitted z-lo-first
            // unconditionally, so their west-`region_a` portals were wrong-handed —
            // the bug this fixes.)
            let (left, right) = if a_is_west {
                (z_hi, z_lo)
            } else {
                (z_lo, z_hi)
            };
            portals.push(self.portal(left, right));
        }
    }

    /// The portals across a shared constant-Z edge. None when the regions do not
    /// abut in Z or do not overlap in X.
    fn portals_across_z(&self, portals: &mut Vec<NavPortal>) {
        let (edge_z, south, north) = if self.a.z1 == self.b.z0 {
            (self.a.z1, self.a, self.b)
        } else if self.b.z1 == self.a.z0 {
            (self.b.z1, self.b, self.a)
        } else {
            return;
        };

        let world_z = self.grid.origin.z + edge_z as f32 * self.grid.cell_size;
        let world_x = |x: u32| self.grid.origin.x + x as f32 * self.grid.cell_size;
        let shared = self.a.x0.max(self.b.x0)..self.a.x1.min(self.b.x1);
        for (run, y) in joined_runs(shared, |x| {
            self.crossing_floor(((x, edge_z - 1), south), ((x, edge_z), north))
        }) {
            // Unlike the constant-X case this needs no orientation branch: two
            // Z-abutting regions cannot share a z0 (the south region's z0 < its z1
            // == the north's z0), so the south region always sorts first under the
            // (z0, …) region sort and is therefore always `region_a`. `region_a →
            // region_b` is thus always +Z travel, and the `NavPortal` convention
            // (crossed toward +Z → `left` is the lesser-X endpoint) is satisfied by
            // emitting `left = run.start` outright.
            portals.push(self.portal(
                [world_x(run.start), y, world_z],
                [world_x(run.end), y, world_z],
            ));
        }
    }

    /// The lower floor of two facing edge cells, each on its own region's level,
    /// or `None` when no agent walks between them.
    fn crossing_floor(
        &self,
        (from, from_region): ((u32, u32), &NavRegion),
        (to, to_region): ((u32, u32), &NavRegion),
    ) -> Option<f32> {
        let on_level = |(x, z): (u32, u32), region: &NavRegion| {
            self.grid
                .span_near(x, z, region_ref_height(region), self.step + STEP_EPS)
                .map(|&floor| NavCell { x, z, floor })
        };
        let from = on_level(from, from_region)?;
        let to = on_level(to, to_region)?;
        self.grid
            .joined(&from, &to, self.step)
            .then(|| from.floor.floor_y.min(to.floor.floor_y))
    }

    fn portal(&self, left: [f32; 3], right: [f32; 3]) -> NavPortal {
        NavPortal {
            region_a: self.region_a,
            region_b: self.region_b,
            left,
            right,
        }
    }
}

/// The maximal runs of `cells` that `crossing_floor` finds a floor for, each with
/// its lowest. Level regions join over the whole shared edge or none of it, so
/// only sloped ones can give more than one run.
fn joined_runs(
    cells: Range<u32>,
    crossing_floor: impl Fn(u32) -> Option<f32>,
) -> Vec<(Range<u32>, f32)> {
    let mut runs: Vec<(Range<u32>, f32)> = Vec::new();
    for cell in cells {
        let Some(y) = crossing_floor(cell) else {
            continue;
        };
        match runs.last_mut() {
            Some((run, lowest)) if run.end == cell => {
                run.end += 1;
                *lowest = lowest.min(y);
            }
            _ => runs.push((cell..cell + 1, y)),
        }
    }
    runs
}
