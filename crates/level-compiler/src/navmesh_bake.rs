// Navmesh bake: span grid, regions and portals, then mover gates and links from posed movers.
// See: context/lib/build_pipeline.md §Navigation bake

use glam::Vec3;
use postretro_level_format::blocking_volumes::BlockingVolumeRecord;
use postretro_level_format::navmesh::{NAVMESH_VERSION, NavMeshSection, NavRegion};

use crate::geometry::GeometryResult;
use crate::map_data::{BrushVolume, MapKinematicMover, NavParams};

mod blocking_volumes;
mod erosion;
mod faces;
mod floor_profile;
mod hull_solid;
mod join;
mod mover_footprint;
mod mover_gates;
mod mover_links;
pub(crate) mod mover_poses;
mod portals;
mod see_through;
mod slope;
mod stage;
mod walk_grid;

pub use see_through::see_through_hulls;
pub use stage::{NavMeshCache, bake_or_load_navmesh};

use erosion::erode;
use hull_solid::Hull;
use mover_footprint::MoverFootprints;
use mover_poses::nav_poses;
use portals::extract_portals;
use slope::SAME_SLOPE_DEG;
use walk_grid::{FloorSpan, WalkGrid, rasterize};

/// Bump when the bake algorithm or its input layout changes. Folded into the
/// stage cache key so a stale on-disk entry from a prior version is a miss on
/// the first build after the bump and a hit on the second (matches the SDF and
/// SH stage pattern).
///
/// 6: the key folds the pre-atlas geometry's digest, not its postcard bytes.
/// 7: transcendentals come from `bake_math` (libm), so every OS bakes the same bits.
/// 8: each mover folds its own path, not the map's waypoint table.
/// 9: regions record their slope (section version 4), and cells join along a
///    ramp's own rise. A merged span's floor is the surface an agent stands on,
///    and headroom ends at the underside of what is overhead.
pub const NAVMESH_STAGE_VERSION: u32 = 9;

/// Tolerance on every `step_height` comparison. A floor delta exactly equal to
/// `step_height` must count as a climbable step (a one-step riser is reachable),
/// but f32 round-trips through interpolation and subtraction leave a delta of,
/// e.g., 0.5 a hair above the f32 `step_height`. This slack keeps the
/// region-merge and portal step-rules agreeing on the boundary case so a shared
/// edge at exactly `step_height` always yields a portal.
const STEP_EPS: f32 = 1.0e-4;

/// Bake a navmesh with no movers, blocking volumes or see-through brushes:
/// [`bake_navmesh_with_movers`] with those inputs empty. The `prl-build`
/// pipeline always passes the map's, so this is library surface, for bake
/// contract tests in other crates.
#[cfg_attr(not(test), allow(dead_code))]
pub fn bake_navmesh(geo: &GeometryResult, params: &NavParams) -> Option<NavMeshSection> {
    bake_navmesh_with_movers(geo, params, &[], &[], &[])
}

/// Bake a navmesh from the extracted geometry's triangles plus the resolved
/// nav parameters, with mover gates and links for `movers`.
///
/// Two kinds of brush are solid and bury no geometry: those of `volumes` that
/// stop NPCs (the rest change nothing), and the static ones in `see_through`.
/// Returns `None` when no walkable region survives (then the caller emits no
/// section and the build still succeeds).
///
/// Sequential and allocation-stable: no `HashMap`-iteration-ordered output and
/// no parallel reductions, so identical inputs produce byte-identical section
/// bytes (the stage cache keys on those bytes).
pub fn bake_navmesh_with_movers(
    geo: &GeometryResult,
    params: &NavParams,
    movers: &[MapKinematicMover],
    volumes: &[BlockingVolumeRecord],
    see_through: &[&BrushVolume],
) -> Option<NavMeshSection> {
    let triangles = collect_triangles(geo);
    if triangles.is_empty() {
        return None;
    }

    let mut hulls: Vec<Hull> = blocking_volumes::npc_hulls(volumes).collect();
    let volume_hulls = hulls.len();
    hulls.extend(see_through::solid_hulls(see_through));
    let grid = erode(rasterize(&triangles, &hulls, params)?, params);
    let poses = nav_poses(movers, params);
    let footprints = MoverFootprints::of_poses(&grid, &poses, params);
    let regions = decompose_regions(&grid, &footprints);
    if regions.is_empty() {
        return None;
    }
    let portals = extract_portals(&grid, &regions, params);
    let gates = mover_gates::bake_gates(&grid, &regions, &portals, &poses, params);
    // A see-through brush is among the triangles, which a link tests as walls.
    let volume_hulls = &hulls[..volume_hulls];
    let links = mover_links::bake_links(&grid, &regions, &poses, &triangles, volume_hulls, params);

    log::info!(
        "[Compiler] NavMesh: {} regions, {} portals ({}x{} grid @ {} m)",
        regions.len(),
        portals.len(),
        grid.dim_x,
        grid.dim_z,
        grid.cell_size,
    );
    log::info!(
        "[Compiler] NavMesh movers: {} gates, {} links ({} poses)",
        gates.len(),
        links.len(),
        poses.len(),
    );

    Some(NavMeshSection {
        version: NAVMESH_VERSION,
        origin: grid.origin.to_array(),
        cell_size: grid.cell_size,
        dim_x: grid.dim_x,
        dim_z: grid.dim_z,
        agent_radius: params.agent_radius,
        agent_height: params.agent_height,
        step_height: params.step_height,
        max_slope_deg: params.max_slope_deg,
        regions,
        portals,
        gates,
        links,
    })
}

/// One source triangle in world space.
struct Triangle {
    a: Vec3,
    b: Vec3,
    c: Vec3,
}

/// Pull the geometry section's triangles into world-space triangles. The
/// geometry is already filtered to empty, non-exterior leaf faces at
/// extraction, so no further leaf filtering is needed.
fn collect_triangles(geo: &GeometryResult) -> Vec<Triangle> {
    let verts = &geo.geometry.vertices;
    let indices = &geo.geometry.indices;
    let mut triangles = Vec::with_capacity(indices.len() / 3);
    for tri in indices.as_chunks::<3>().0 {
        let a = Vec3::from(verts[tri[0] as usize].position);
        let b = Vec3::from(verts[tri[1] as usize].position);
        let c = Vec3::from(verts[tri[2] as usize].position);
        triangles.push(Triangle { a, b, c });
    }
    triangles
}

/// Floor-delta tolerance that defines "same level" for region growth. A region
/// must carry a near-uniform floor (a rectangle is one walkable level), so the
/// greedy merge only absorbs cells within this tight band — NOT within
/// `step_height`. A `step_height` riser between two flat floors therefore splits
/// into two distinct regions joined by a portal (the portal step-rule, which
/// uses `step_height`, then bridges them). Sized like the column merge_eps floor
/// so f32 jitter on a flat surface never spuriously splits a region.
const LEVEL_EPS: f32 = 1.0e-3;

/// Greedy rectangular decomposition of the surviving walkable spans into
/// disjoint axis-aligned rectangles, one per floor level. Deterministic scan
/// order: ascending z then x; at each unclaimed span grow the x-run, then grow
/// z. A span merges into the growing rectangle only while every interior
/// adjacent-cell floor delta stays within `LEVEL_EPS` (a near-uniform level), so
/// a region carries a single floor level and a step riser splits regions. A span
/// also merges only with spans as steep as the seed, so a ramp never shares a
/// region with the ground at its foot or lip, and only with spans under the same
/// mover poses, so a posed mover's footprint edge is always a region boundary, and
/// a portal the gate pass can test. Returns regions sorted by the section's
/// invariant order.
fn decompose_regions(grid: &WalkGrid, footprints: &MoverFootprints) -> Vec<NavRegion> {
    let dim_x = grid.dim_x;
    let dim_z = grid.dim_z;
    // Per-column claimed span heights (claiming a span removes it from
    // consideration). A column may have spans on multiple levels.
    let mut claimed: Vec<Vec<f32>> = vec![Vec::new(); grid.cells.len()];
    let mut regions: Vec<NavRegion> = Vec::new();

    for seed in grid.flatten_cells() {
        if is_claimed(&claimed, grid, seed.x, seed.z, seed.floor.floor_y) {
            continue;
        }

        let growth = RegionGrowth {
            grid,
            footprints,
            seed_poses: footprints.poses_at(seed.x, seed.z, seed.floor.floor_y),
            seed_slope_deg: seed.floor.slope.recorded_deg,
            // The tight same-level band, not `step_height`: a region is one
            // floor level, so a climbable step becomes a region boundary (and a
            // portal), not an in-region delta.
            step: LEVEL_EPS,
        };

        // Grow the x-run from the seed: include the next column only while it
        // carries an unclaimed span within step of the run's previous height.
        let mut previous = seed.floor;
        let mut row = vec![seed.floor];
        let mut x1 = seed.x + 1;
        while x1 < dim_x
            && let Some(span) = growth.next_span(&claimed, x1, seed.z, previous.floor_y)
        {
            previous = span;
            row.push(span);
            x1 += 1;
        }

        // Grow z: accept the next row only if every column in [seed.x, x1)
        // carries an unclaimed span within step of the cell directly below.
        let mut accepted_rows = vec![row];
        let mut z1 = seed.z + 1;
        while z1 < dim_z
            && let Some(next) = growth.row_extends(
                &claimed,
                seed.x,
                z1,
                &accepted_rows[accepted_rows.len() - 1],
            )
        {
            accepted_rows.push(next);
            z1 += 1;
        }

        // Claim every span in the rectangle and accumulate floor extent and the
        // steepest slope. Use the exact spans accepted during growth: a locally
        // level run can accumulate more total float drift than LEVEL_EPS over many
        // rows, so re-looking-up the seed row from the final row can fail even
        // though every adjacent row pair is a valid same-level merge.
        let mut fmin = f32::INFINITY;
        let mut fmax = f32::NEG_INFINITY;
        let mut slope_deg = 0.0_f32;
        for (row, z) in accepted_rows.iter().zip(seed.z..) {
            for (span, x) in row.iter().zip(seed.x..) {
                claimed[grid.idx(x, z)].push(span.floor_y);
                fmin = fmin.min(span.floor_y);
                fmax = fmax.max(span.floor_y);
                slope_deg = slope_deg.max(span.slope.recorded_deg);
            }
        }

        regions.push(NavRegion {
            x0: seed.x,
            z0: seed.z,
            x1,
            z1,
            floor_y_min: fmin,
            floor_y_max: fmax,
            slope_deg,
        });
    }

    // Section invariant: regions sorted ascending by (z0, x0, x1, z1,
    // floor_y_min) and unique.
    regions.sort_by(|a, b| {
        a.z0.cmp(&b.z0)
            .then(a.x0.cmp(&b.x0))
            .then(a.x1.cmp(&b.x1))
            .then(a.z1.cmp(&b.z1))
            .then(a.floor_y_min.total_cmp(&b.floor_y_min))
    });
    regions.dedup();
    regions
}

/// Whether the span at `(x, z, height)` has already been claimed by a region
/// (matched within a tight epsilon so float jitter never double-claims).
fn is_claimed(claimed: &[Vec<f32>], grid: &WalkGrid, x: u32, z: u32, height: f32) -> bool {
    claimed[grid.idx(x, z)]
        .iter()
        .any(|&c| (c - height).abs() <= 1.0e-4)
}

/// What one growing rectangle may absorb: the seed's level, slope and mover poses.
struct RegionGrowth<'a> {
    grid: &'a WalkGrid,
    footprints: &'a MoverFootprints,
    seed_poses: &'a [u32],
    seed_slope_deg: f32,
    step: f32,
}

impl RegionGrowth<'_> {
    /// The unclaimed span at `(x, z)` within `step` of `reference`, as steep as
    /// the seed and under its mover poses, or `None`. A cell at a ramp's foot can
    /// match the floor's height; its slope keeps it from marking the floor steep.
    fn next_span(&self, claimed: &[Vec<f32>], x: u32, z: u32, reference: f32) -> Option<FloorSpan> {
        let span = *self.grid.span_near(x, z, reference, self.step + STEP_EPS)?;
        let same_slope = (span.slope.recorded_deg - self.seed_slope_deg).abs() <= SAME_SLOPE_DEG;
        (same_slope
            && !is_claimed(claimed, self.grid, x, z, span.floor_y)
            && self.footprints.poses_at(x, z, span.floor_y) == self.seed_poses)
            .then_some(span)
    }

    /// Whether row `z` can extend the growing rectangle, whose last row `below`
    /// starts at column `x0`: every column carries a [`Self::next_span`] from the
    /// cell directly below it. Returns the row's spans on success so the next row
    /// references them.
    fn row_extends(
        &self,
        claimed: &[Vec<f32>],
        x0: u32,
        z: u32,
        below: &[FloorSpan],
    ) -> Option<Vec<FloorSpan>> {
        below
            .iter()
            .zip(x0..)
            .map(|(span, x)| self.next_span(claimed, x, z, span.floor_y))
            .collect()
    }
}

/// A representative floor height for a region's level, used to disambiguate
/// which stacked span an edge cell belongs to.
fn region_ref_height(region: &NavRegion) -> f32 {
    0.5 * (region.floor_y_min + region.floor_y_max)
}

#[cfg(test)]
mod blocking_volume_tests;
#[cfg(test)]
mod mover_tests;
#[cfg(test)]
mod see_through_tests;
#[cfg(test)]
mod slope_tests;
#[cfg(test)]
mod tests;
