// Navmesh bake: span grid, regions and portals, then mover gates and links from posed movers.
// See: context/lib/build_pipeline.md §Navigation bake

use glam::Vec3;
use postretro_level_format::blocking_volumes::BlockingVolumeRecord;
use postretro_level_format::navmesh::{NAVMESH_VERSION, NavMeshSection, NavPortal, NavRegion};

use crate::bake_math;
use crate::geometry::GeometryResult;
use crate::map_data::{BrushVolume, MapKinematicMover, MapKinematicWaypoint, NavParams};

mod blocking_volumes;
mod floor_profile;
mod hull_solid;
mod mover_footprint;
mod mover_gates;
mod mover_links;
mod mover_poses;
mod see_through;
mod stage;

pub use see_through::see_through_hulls;
pub use stage::{NavMeshCache, bake_or_load_navmesh};

use hull_solid::{Footing, Hull, HullSolid};
use mover_footprint::MoverFootprints;
use mover_poses::nav_poses;

/// Bump when the bake algorithm or its input layout changes. Folded into the
/// stage cache key so a stale on-disk entry from a prior version is a miss on
/// the first build after the bump and a hit on the second (matches the SDF and
/// SH stage pattern).
///
/// 6: the key folds the pre-atlas geometry's digest, not its postcard bytes.
/// 7: transcendentals come from `bake_math` (libm), so every OS bakes the same bits.
pub const NAVMESH_STAGE_VERSION: u32 = 7;

/// Tolerance on every `step_height` comparison. A floor delta exactly equal to
/// `step_height` must count as a climbable step (a one-step riser is reachable),
/// but f32 round-trips through interpolation and subtraction leave a delta of,
/// e.g., 0.5 a hair above the f32 `step_height`. This slack keeps the
/// region-merge and portal step-rules agreeing on the boundary case so a shared
/// edge at exactly `step_height` always yields a portal.
const STEP_EPS: f32 = 1.0e-4;

/// One merged vertical span in a grid column: a walkable (or non-walkable)
/// floor band plus the vertical clearance above it. Bake-internal only — never
/// serialized.
#[derive(Debug, Clone, Copy)]
struct Span {
    /// Floor height of the span (world meters): the top of the supporting
    /// surface, used as the standable height.
    floor_y: f32,
    /// Highest walkable surface merged into the span: where a body stands.
    feet_y: f32,
    /// Top of the merged solid band (world meters). Clearance is measured from
    /// here to the next span's floor.
    top_y: f32,
    /// Whether the supporting surface passed the slope filter.
    walkable: bool,
    /// Vertical gap to the next span above (open sky = +inf).
    clearance: f32,
}

/// A raw span fragment from a single triangle before per-column merging.
#[derive(Debug, Clone, Copy)]
struct Fragment {
    min_y: f32,
    max_y: f32,
    walkable: bool,
}

/// The walkable grid: per `(x, z)` column, the ascending-sorted floor heights of
/// every surviving walkable span (slope + clearance + erosion passed). A column
/// holds more than one entry only over stacked floors. Bake-internal; only the
/// grid header is serialized.
struct WalkGrid {
    origin: Vec3,
    cell_size: f32,
    dim_x: u32,
    dim_z: u32,
    /// Row-major (`z * dim_x + x`) list of walkable floor heights for the
    /// column, ascending. Empty where no walkable span exists.
    cells: Vec<Vec<f32>>,
}

impl WalkGrid {
    #[inline]
    fn idx(&self, x: u32, z: u32) -> usize {
        (z as usize) * (self.dim_x as usize) + (x as usize)
    }

    #[inline]
    fn heights_at(&self, x: u32, z: u32) -> &[f32] {
        &self.cells[self.idx(x, z)]
    }

    /// The neighbor column's walkable floor height closest to `reference` and
    /// within `step` of it. `None` when the neighbor is out of bounds or has no
    /// walkable span reachable by a climbable step — a true non-walkable
    /// boundary for the span at `reference`.
    fn neighbor_floor_within_step(
        &self,
        nx: i64,
        nz: i64,
        reference: f32,
        step: f32,
    ) -> Option<f32> {
        if nx < 0 || nz < 0 || nx >= self.dim_x as i64 || nz >= self.dim_z as i64 {
            return None;
        }
        let mut best: Option<f32> = None;
        for &h in self.heights_at(nx as u32, nz as u32) {
            let delta = (h - reference).abs();
            if delta <= step + STEP_EPS {
                match best {
                    Some(b) if (b - reference).abs() <= delta => {}
                    _ => best = Some(h),
                }
            }
        }
        best
    }
}

/// Bake a navmesh with no movers, blocking volumes or see-through brushes:
/// [`bake_navmesh_with_movers`] with those inputs empty. The `prl-build`
/// pipeline always passes the map's, so this is library surface, for bake
/// contract tests in other crates.
#[cfg_attr(not(test), allow(dead_code))]
pub fn bake_navmesh(geo: &GeometryResult, params: &NavParams) -> Option<NavMeshSection> {
    bake_navmesh_with_movers(geo, params, &[], &[], &[], &[])
}

/// Bake a navmesh from the extracted geometry's triangles plus the resolved
/// nav parameters, with mover gates and links for `movers` along `waypoints`.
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
    waypoints: &[MapKinematicWaypoint],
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
    let grid = rasterize(&triangles, &hulls, params)?;
    let poses = nav_poses(movers, waypoints, params);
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

/// Rasterize triangles into column spans, bury the floors the drawn `hulls` cover,
/// merge per column, take out what `hulls` block or cut off, then erode walkable
/// cells against true non-walkable boundaries. Returns the surviving walkable
/// grid, or `None` if the geometry has no finite XZ extent.
fn rasterize(triangles: &[Triangle], hulls: &[Hull], params: &NavParams) -> Option<WalkGrid> {
    let cell = params.cell_size;
    let cos_max_slope = bake_math::cos(params.max_slope_deg.to_radians());

    // World XZ extent across all triangle vertices defines the grid footprint.
    let mut min_x = f32::INFINITY;
    let mut min_z = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_z = f32::NEG_INFINITY;
    for t in triangles {
        for v in [t.a, t.b, t.c] {
            min_x = min_x.min(v.x);
            min_z = min_z.min(v.z);
            min_y = min_y.min(v.y);
            max_x = max_x.max(v.x);
            max_z = max_z.max(v.z);
        }
    }
    if !(min_x.is_finite() && min_z.is_finite() && max_x.is_finite() && max_z.is_finite()) {
        return None;
    }

    // Grid origin snaps to a cell-size lattice anchored at the world min corner
    // so decoded region coords map back to world via `origin + cell_size * i`.
    let origin = Vec3::new(min_x, min_y, min_z);
    let dim_x = (((max_x - min_x) / cell).ceil() as i64).max(1) as u32;
    let dim_z = (((max_z - min_z) / cell).ceil() as i64).max(1) as u32;
    let cells = (dim_x as usize) * (dim_z as usize);

    // Per-column fragment lists, indexed row-major (z * dim_x + x).
    let mut fragments: Vec<Vec<Fragment>> = vec![Vec::new(); cells];

    for t in triangles {
        // Upward normal in normal-Y space; degenerate triangles (zero-area)
        // produce a zero normal and are skipped (no walkable contribution).
        let normal = (t.b - t.a).cross(t.c - t.a);
        let len = normal.length();
        if len <= f32::EPSILON {
            continue;
        }
        let normal_y = normal.y / len;
        // A downward-facing surface (ceiling) is never walkable; flip is not
        // applied — only upward-facing surfaces support the agent.
        let walkable = normal_y >= cos_max_slope;

        // Clip the triangle's XZ footprint to the overlapped columns. The
        // per-column span uses the triangle's interpolated Y at the column
        // center, clamped to the triangle's own Y range.
        let tmin_x = t.a.x.min(t.b.x).min(t.c.x);
        let tmax_x = t.a.x.max(t.b.x).max(t.c.x);
        let tmin_z = t.a.z.min(t.b.z).min(t.c.z);
        let tmax_z = t.a.z.max(t.b.z).max(t.c.z);

        let x0 = column_index_floor(tmin_x - origin.x, cell, dim_x);
        let x1 = column_index_ceil(tmax_x - origin.x, cell, dim_x);
        let z0 = column_index_floor(tmin_z - origin.z, cell, dim_z);
        let z1 = column_index_ceil(tmax_z - origin.z, cell, dim_z);

        for z in z0..z1 {
            for x in x0..x1 {
                let cx = origin.x + (x as f32 + 0.5) * cell;
                let cz = origin.z + (z as f32 + 0.5) * cell;
                let Some(y) = sample_triangle_y(t, cx, cz) else {
                    continue;
                };
                let idx = (z as usize) * (dim_x as usize) + (x as usize);
                fragments[idx].push(Fragment {
                    min_y: y,
                    max_y: y,
                    walkable,
                });
            }
        }
    }

    let hulls = HullSolid {
        hulls,
        triangles,
        origin: origin.as_dvec3(),
        cell_size: f64::from(cell),
        dim_x,
        dim_z,
        params,
    };
    let buried = hulls.bury_floors(&mut fragments, merge_distance(params.agent_height));

    // Merge fragments per column bottom-up into spans, then keep every walkable
    // span whose clearance admits the agent (ascending by floor height). A
    // column with two stacked floors keeps both, so the decomposition can build
    // a region on each level.
    let mut footings: Vec<Vec<Footing>> = Vec::with_capacity(cells);
    for frags in &mut fragments {
        let spans = merge_column(frags, params.agent_height);
        let standable = spans
            .iter()
            .filter(|s| s.walkable && s.clearance >= params.agent_height)
            .map(|s| Footing {
                floor: s.floor_y,
                feet: s.feet_y,
            });
        footings.push(standable.collect());
    }
    // Before erosion, which then keeps the agent radius off a hull as it does
    // off a wall.
    hulls.drop_blocked_spans(&mut footings, buried);

    let grid = WalkGrid {
        origin,
        cell_size: cell,
        dim_x,
        dim_z,
        cells: footings
            .iter()
            .map(|column| column.iter().map(|footing| footing.floor).collect())
            .collect(),
    };
    Some(erode(grid, params))
}

/// Floor of the column index for a coordinate offset from the grid origin,
/// clamped to `[0, dim)`.
fn column_index_floor(offset: f32, cell: f32, dim: u32) -> u32 {
    if offset <= 0.0 {
        return 0;
    }
    ((offset / cell).floor() as i64).clamp(0, dim as i64 - 1) as u32
}

/// One past the last column index a coordinate offset touches, clamped to
/// `[1, dim]` (an exclusive upper bound for iteration).
fn column_index_ceil(offset: f32, cell: f32, dim: u32) -> u32 {
    if offset <= 0.0 {
        return 1;
    }
    (((offset / cell).floor() as i64) + 1).clamp(1, dim as i64) as u32
}

/// Interpolate the triangle's Y at world `(x, z)` via barycentric coordinates
/// in the XZ plane. Returns `None` when the point lies outside the triangle or
/// the triangle is XZ-degenerate (vertical wall — contributes no floor).
fn sample_triangle_y(t: &Triangle, x: f32, z: f32) -> Option<f32> {
    let (ax, az) = (t.a.x, t.a.z);
    let (bx, bz) = (t.b.x, t.b.z);
    let (cx, cz) = (t.c.x, t.c.z);

    let det = (bz - cz) * (ax - cx) + (cx - bx) * (az - cz);
    if det.abs() <= f32::EPSILON {
        return None;
    }
    let l1 = ((bz - cz) * (x - cx) + (cx - bx) * (z - cz)) / det;
    let l2 = ((cz - az) * (x - cx) + (ax - cx) * (z - cz)) / det;
    let l3 = 1.0 - l1 - l2;
    // Small epsilon tolerance so a column center exactly on a shared edge is
    // attributed to at least one triangle.
    const BARY_EPS: f32 = 1.0e-4;
    if l1 < -BARY_EPS || l2 < -BARY_EPS || l3 < -BARY_EPS {
        return None;
    }
    Some(l1 * t.a.y + l2 * t.b.y + l3 * t.c.y)
}

/// The gap up to which [`merge_column`] reads two fragments as one physical
/// surface sampled by adjacent triangles: a small fraction of agent height.
fn merge_distance(agent_height: f32) -> f32 {
    (agent_height * 0.25).max(1.0e-3)
}

/// Merge a column's raw fragments into bottom-up spans and compute clearance.
/// Fragments whose floors are within [`merge_distance`] collapse into one span;
/// a span is walkable iff any contributing fragment is walkable (a walkable
/// surface is not masked by a coincident non-walkable one). A merged span's floor
/// tracks the lowest WALKABLE surface — the height an agent stands on. Non-walkable
/// fragments (e.g. a thin deck's underside) do not drag the floor down: if they
/// did, the region would sink a slab-thickness below the walk surface and the
/// step delta to flush ground would exceed `step_height`, leaving it a
/// disconnected island. Clearance is the gap from a span's top to the next
/// span's floor; the topmost span has open sky (+inf).
fn merge_column(fragments: &mut [Fragment], agent_height: f32) -> Vec<Span> {
    if fragments.is_empty() {
        return Vec::new();
    }
    // Stable sort by floor so identical inputs merge identically.
    fragments.sort_by(|a, b| a.min_y.total_cmp(&b.min_y));

    let merge_eps = merge_distance(agent_height);

    let mut spans: Vec<Span> = Vec::new();
    for frag in fragments.iter() {
        if let Some(last) = spans.last_mut()
            && frag.min_y - last.top_y <= merge_eps
        {
            last.top_y = last.top_y.max(frag.max_y);
            if frag.walkable {
                // The standable floor is the lowest walkable fragment; a
                // walkable fragment merging onto a non-walkable span (a thin
                // deck's top over its own underside) lifts the floor to it.
                last.floor_y = if last.walkable {
                    last.floor_y.min(frag.min_y)
                } else {
                    frag.min_y
                };
                last.feet_y = frag.max_y;
                last.walkable = true;
            }
            continue;
        }
        spans.push(Span {
            floor_y: frag.min_y,
            feet_y: frag.max_y,
            top_y: frag.max_y,
            walkable: frag.walkable,
            clearance: f32::INFINITY,
        });
    }

    for i in 0..spans.len() {
        spans[i].clearance = if i + 1 < spans.len() {
            spans[i + 1].floor_y - spans[i].top_y
        } else {
            f32::INFINITY
        };
    }
    spans
}

/// One walkable cell instance: a column position plus the specific span height
/// that survived filtering. Stacked floors over a column produce distinct
/// `NavCell`s (one per height). The decomposition and portal passes operate on
/// these so a region never spans two floor levels.
#[derive(Debug, Clone, Copy)]
struct NavCell {
    x: u32,
    z: u32,
    floor_y: f32,
}

/// Flatten the grid's per-column span heights into one `NavCell` per walkable
/// span, ascending by `(z, x, floor_y)` for a deterministic scan order.
fn flatten_cells(grid: &WalkGrid) -> Vec<NavCell> {
    let mut cells = Vec::new();
    for z in 0..grid.dim_z {
        for x in 0..grid.dim_x {
            for &h in grid.heights_at(x, z) {
                cells.push(NavCell { x, z, floor_y: h });
            }
        }
    }
    cells
}

/// Erode walkable spans by `agent_radius` against TRUE non-walkable boundaries
/// only. A span is a boundary when a 4-neighbor column has no walkable span
/// within `step_height` of it (a wall, an unclimbable drop, or the grid edge).
/// A climbable-step neighbor (a walkable span within `step_height`) is NOT a
/// boundary and does not erode its neighbors — this keeps doorway-width paths
/// beside steps connected. Removes every walkable span whose square can reach
/// the agent-radius disk around a boundary span at a matching floor height.
fn erode(grid: WalkGrid, params: &NavParams) -> WalkGrid {
    let agent_radius = params.agent_radius;
    if agent_radius <= 0.0 {
        return grid;
    }
    let step = params.step_height;

    // Boundary spans, recorded as (x, z, floor_y).
    let mut boundary: Vec<NavCell> = Vec::new();
    for cell in flatten_cells(&grid) {
        if is_boundary_span(&grid, &cell, step) {
            boundary.push(cell);
        }
    }

    // Build the surviving span set: drop any span whose square can lie within
    // the agent-radius disk around a boundary span at a compatible height.
    let mut eroded: Vec<Vec<f32>> = vec![Vec::new(); grid.cells.len()];
    let mut eroded_count = 0usize;
    for cell in flatten_cells(&grid) {
        if near_boundary(&boundary, &cell, agent_radius, grid.cell_size, step) {
            eroded_count += 1;
            continue;
        }
        let idx = grid.idx(cell.x, cell.z);
        eroded[idx].push(cell.floor_y);
    }
    // Heights stay ascending (flatten visited them ascending per column).

    log::info!("[Compiler] NavMesh: eroded {eroded_count} cells against non-walkable boundaries");

    WalkGrid {
        cells: eroded,
        ..grid
    }
}

/// Whether `cell`'s span borders a true non-walkable boundary: any 4-neighbor
/// column lacks a walkable span within `step` of this span's floor.
fn is_boundary_span(grid: &WalkGrid, cell: &NavCell, step: f32) -> bool {
    for (dx, dz) in [(-1i64, 0i64), (1, 0), (0, -1), (0, 1)] {
        let nx = cell.x as i64 + dx;
        let nz = cell.z as i64 + dz;
        if grid
            .neighbor_floor_within_step(nx, nz, cell.floor_y, step)
            .is_none()
        {
            return true;
        }
    }
    false
}

/// Whether any point of `cell` can lie within `agent_radius` of a true
/// non-walkable boundary span. Center distance includes a half cell diagonal,
/// conservatively covering the whole candidate cell instead of quantizing the
/// radius to a Chebyshev number of cells.
fn near_boundary(
    boundary: &[NavCell],
    cell: &NavCell,
    agent_radius: f32,
    cell_size: f32,
    step: f32,
) -> bool {
    let center_reach = agent_radius + cell_size * std::f32::consts::FRAC_1_SQRT_2;
    let center_reach_sq = center_reach * center_reach;

    boundary.iter().any(|b| {
        let dx = (b.x as f32 - cell.x as f32) * cell_size;
        let dz = (b.z as f32 - cell.z as f32) * cell_size;
        dx * dx + dz * dz <= center_reach_sq && (b.floor_y - cell.floor_y).abs() <= step + STEP_EPS
    })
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
/// also merges only with spans under the same mover poses, so a posed mover's
/// footprint edge is always a region boundary, and a portal the gate pass can
/// test. Returns regions sorted by the section's invariant order.
fn decompose_regions(grid: &WalkGrid, footprints: &MoverFootprints) -> Vec<NavRegion> {
    let dim_x = grid.dim_x;
    let dim_z = grid.dim_z;
    // Per-column claimed span heights (claiming a span removes it from
    // consideration). A column may have spans on multiple levels.
    let mut claimed: Vec<Vec<f32>> = vec![Vec::new(); grid.cells.len()];
    let mut regions: Vec<NavRegion> = Vec::new();

    for seed in flatten_cells(grid) {
        if is_claimed(&claimed, grid, seed.x, seed.z, seed.floor_y) {
            continue;
        }

        let growth = RegionGrowth {
            grid,
            footprints,
            seed_poses: footprints.poses_at(seed.x, seed.z, seed.floor_y),
            // The tight same-level band, not `step_height`: a region is one
            // floor level, so a climbable step becomes a region boundary (and a
            // portal), not an in-region delta.
            step: LEVEL_EPS,
        };

        // Grow the x-run from the seed: include the next column only while it
        // carries an unclaimed span within step of the run's previous height.
        let mut prev_h = seed.floor_y;
        let mut row_heights = vec![seed.floor_y];
        let mut x1 = seed.x + 1;
        while x1 < dim_x {
            match growth.next_span(&claimed, x1, seed.z, prev_h) {
                Some(h) => {
                    prev_h = h;
                    row_heights.push(h);
                    x1 += 1;
                }
                None => break,
            }
        }

        // Grow z: accept the next row only if every column in [seed.x, x1)
        // carries an unclaimed span within step of the cell directly below.
        let mut accepted_rows = vec![row_heights.clone()];
        let mut z1 = seed.z + 1;
        while z1 < dim_z {
            let Some(next_heights) = growth.row_extends(&claimed, seed.x, x1, z1, &row_heights)
            else {
                break;
            };
            row_heights = next_heights;
            accepted_rows.push(row_heights.clone());
            z1 += 1;
        }

        // Claim every span in the rectangle and accumulate floor extent. Use
        // the exact per-row heights accepted during growth: a locally level
        // run can accumulate more total float drift than LEVEL_EPS over many
        // rows, so re-looking-up the seed row from the final row can fail even
        // though every adjacent row pair is a valid same-level merge.
        let mut fmin = f32::INFINITY;
        let mut fmax = f32::NEG_INFINITY;
        for (row, z) in (seed.z..z1).enumerate() {
            for (col, x) in (seed.x..x1).enumerate() {
                let h = accepted_rows[row][col];
                claimed[grid.idx(x, z)].push(h);
                fmin = fmin.min(h);
                fmax = fmax.max(h);
            }
        }

        regions.push(NavRegion {
            x0: seed.x,
            z0: seed.z,
            x1,
            z1,
            floor_y_min: fmin,
            floor_y_max: fmax,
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

/// The walkable span height at `(x, z)` closest to `reference` and within
/// `step` of it, or `None` when the column has no such span.
fn span_height_at(grid: &WalkGrid, x: u32, z: u32, reference: f32, step: f32) -> Option<f32> {
    grid.neighbor_floor_within_step(x as i64, z as i64, reference, step)
}

/// Whether the span at `(x, z, height)` has already been claimed by a region
/// (matched within a tight epsilon so float jitter never double-claims).
fn is_claimed(claimed: &[Vec<f32>], grid: &WalkGrid, x: u32, z: u32, height: f32) -> bool {
    claimed[grid.idx(x, z)]
        .iter()
        .any(|&c| (c - height).abs() <= 1.0e-4)
}

/// What one growing rectangle may absorb: the seed's level and mover poses.
struct RegionGrowth<'a> {
    grid: &'a WalkGrid,
    footprints: &'a MoverFootprints,
    seed_poses: &'a [u32],
    step: f32,
}

impl RegionGrowth<'_> {
    /// The unclaimed span at `(x, z)` within `step` of `reference` and under the
    /// seed's mover poses, or `None`.
    fn next_span(&self, claimed: &[Vec<f32>], x: u32, z: u32, reference: f32) -> Option<f32> {
        let h = span_height_at(self.grid, x, z, reference, self.step)?;
        if is_claimed(claimed, self.grid, x, z, h) {
            return None;
        }
        (self.footprints.poses_at(x, z, h) == self.seed_poses).then_some(h)
    }

    /// Whether row `z` over columns `[x0, x1)` can extend the growing rectangle:
    /// every column carries a [`Self::next_span`] from the cell directly below
    /// it (`below_heights`, parallel to the column range). Returns the row's
    /// span heights on success so the next row references them.
    fn row_extends(
        &self,
        claimed: &[Vec<f32>],
        x0: u32,
        x1: u32,
        z: u32,
        below_heights: &[f32],
    ) -> Option<Vec<f32>> {
        let mut heights = Vec::with_capacity((x1 - x0) as usize);
        for (col, x) in (x0..x1).enumerate() {
            heights.push(self.next_span(claimed, x, z, below_heights[col])?);
        }
        Some(heights)
    }
}

/// Extract portals over shared region edges. A portal exists where two regions
/// share an edge run whose floor delta along the run stays within `step_height`;
/// its world-space segment spans the shared run, with Y the minimum of the two
/// regions' floor heights along it. A shared edge exceeding `step_height` yields
/// no portal (a ledge). Returns portals sorted by the section's invariant order.
fn extract_portals(grid: &WalkGrid, regions: &[NavRegion], params: &NavParams) -> Vec<NavPortal> {
    let step = params.step_height;
    let mut portals: Vec<NavPortal> = Vec::new();

    // O(n^2) over regions: deterministic, allocation-stable, and region counts
    // are small at v1 scale (logged for fragmentation feedback).
    for a in 0..regions.len() {
        for b in (a + 1)..regions.len() {
            let ra = &regions[a];
            let rb = &regions[b];

            // Vertical shared edge: ra's right edge meets rb's left edge (or
            // vice versa) at a common X, overlapping in Z.
            if let Some(portal) = shared_vertical_edge(grid, ra, rb, a as u32, b as u32, step) {
                portals.push(portal);
                continue;
            }
            // Horizontal shared edge: shared Z line, overlapping in X.
            if let Some(portal) = shared_horizontal_edge(grid, ra, rb, a as u32, b as u32, step) {
                portals.push(portal);
            }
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

/// A portal across a shared vertical cell edge (constant X) between two regions,
/// or `None` when they do not abut vertically, do not overlap in Z, or the
/// floor delta along the shared run exceeds `step`. Region floor heights gate
/// the level match: the two regions must be on the same floor level (their
/// shared-run spans within `step`), so stacked floors never portal across.
fn shared_vertical_edge(
    grid: &WalkGrid,
    ra: &NavRegion,
    rb: &NavRegion,
    region_a: u32,
    region_b: u32,
    step: f32,
) -> Option<NavPortal> {
    // `ra` is `regions[region_a]`, `rb` is `regions[region_b]` with
    // `region_a < region_b`, so `region_a → region_b` traversal leaves `ra`. When
    // `ra` is the geometrically west region the crossing is +X; when it is the
    // east region the crossing is −X. The stored `left`/`right` order depends on
    // that crossing direction (see the emit below and the `NavPortal` convention).
    let (edge_x, left_region, right_region, ra_is_west) = if ra.x1 == rb.x0 {
        (ra.x1, ra, rb, true)
    } else if rb.x1 == ra.x0 {
        (rb.x1, rb, ra, false)
    } else {
        return None;
    };

    let z_lo = ra.z0.max(rb.z0);
    let z_hi = ra.z1.min(rb.z1);
    if z_lo >= z_hi {
        return None;
    }

    // The shared run is the cells on each side of `edge_x` for z in [z_lo,
    // z_hi). Match the left cell against `left_region`'s level and the right
    // against `right_region`'s level, then require the two within `step`.
    let mut seg_y = f32::INFINITY;
    let mut matched = false;
    for z in z_lo..z_hi {
        let left = span_height_at(grid, edge_x - 1, z, region_ref_height(left_region), step)?;
        let right = span_height_at(grid, edge_x, z, region_ref_height(right_region), step)?;
        if (left - right).abs() > step + STEP_EPS {
            return None;
        }
        seg_y = seg_y.min(left).min(right);
        matched = true;
    }
    if !matched {
        return None;
    }

    let world_x = grid.origin.x + edge_x as f32 * grid.cell_size;
    let world_z0 = grid.origin.z + z_lo as f32 * grid.cell_size;
    let world_z1 = grid.origin.z + z_hi as f32 * grid.cell_size;

    let z_lo_endpoint = [world_x, seg_y, world_z0];
    let z_hi_endpoint = [world_x, seg_y, world_z1];
    // Orient for `region_a → region_b` (the `NavPortal` convention). When `ra` is
    // the west region the crossing is +X, so `left` is the greater-Z endpoint;
    // when `ra` is the east region the crossing is −X and `left` is the lesser-Z
    // endpoint. (Version-1 bakes emitted z-lo-first unconditionally, so their
    // west-`region_a` portals were wrong-handed — the bug this fixes.)
    let (left, right) = if ra_is_west {
        (z_hi_endpoint, z_lo_endpoint)
    } else {
        (z_lo_endpoint, z_hi_endpoint)
    };

    Some(NavPortal {
        region_a,
        region_b,
        left,
        right,
    })
}

/// A portal across a shared horizontal cell edge (constant Z) between two
/// regions, or `None` when they do not abut horizontally, do not overlap in X,
/// or the floor delta along the shared run exceeds `step`.
fn shared_horizontal_edge(
    grid: &WalkGrid,
    ra: &NavRegion,
    rb: &NavRegion,
    region_a: u32,
    region_b: u32,
    step: f32,
) -> Option<NavPortal> {
    let (edge_z, lower_region, upper_region) = if ra.z1 == rb.z0 {
        (ra.z1, ra, rb)
    } else if rb.z1 == ra.z0 {
        (rb.z1, rb, ra)
    } else {
        return None;
    };

    let x_lo = ra.x0.max(rb.x0);
    let x_hi = ra.x1.min(rb.x1);
    if x_lo >= x_hi {
        return None;
    }

    let mut seg_y = f32::INFINITY;
    let mut matched = false;
    for x in x_lo..x_hi {
        let below = span_height_at(grid, x, edge_z - 1, region_ref_height(lower_region), step)?;
        let above = span_height_at(grid, x, edge_z, region_ref_height(upper_region), step)?;
        if (below - above).abs() > step + STEP_EPS {
            return None;
        }
        seg_y = seg_y.min(below).min(above);
        matched = true;
    }
    if !matched {
        return None;
    }

    let world_z = grid.origin.z + edge_z as f32 * grid.cell_size;
    let world_x0 = grid.origin.x + x_lo as f32 * grid.cell_size;
    let world_x1 = grid.origin.x + x_hi as f32 * grid.cell_size;

    // Unlike the vertical case this needs no orientation branch: two Z-abutting
    // regions cannot share a z0 (the south region's z0 < its z1 == the north's
    // z0), so the south region always sorts first under the (z0, …) region sort
    // and is therefore always `region_a`. `region_a → region_b` is thus always
    // +Z travel, and the `NavPortal` convention (crossed toward +Z → `left` is
    // the lesser-X endpoint) is satisfied by emitting `left = x_lo` outright.
    Some(NavPortal {
        region_a,
        region_b,
        left: [world_x0, seg_y, world_z],
        right: [world_x1, seg_y, world_z],
    })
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
mod tests;
