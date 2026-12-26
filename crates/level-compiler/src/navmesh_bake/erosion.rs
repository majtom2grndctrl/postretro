// Erosion: walkable spans too near a wall, a ledge or the grid's edge to stand on.
// See: context/lib/build_pipeline.md §Navigation bake

use glam::Vec2;

use super::STEP_EPS;
use super::join::floors_meet;
use super::walk_grid::{FloorSpan, NavCell, WalkGrid};
use crate::map_data::NavParams;

/// Erode walkable spans by `agent_radius` against TRUE non-walkable boundaries
/// only. A span is a boundary when a 4-neighbor column has no walkable span an
/// agent walks onto from it ([`WalkGrid::joined`]): a wall, an unclimbable drop,
/// or the grid edge. A climbable step or a ramp's rise is NOT a boundary and does
/// not erode its neighbors — this keeps doorway-width paths beside steps
/// connected. Removes every walkable span whose square can reach the agent-radius
/// disk around a boundary span on matching ground.
pub(super) fn erode(grid: WalkGrid, params: &NavParams) -> WalkGrid {
    let agent_radius = params.agent_radius;
    if agent_radius <= 0.0 {
        return grid;
    }
    let step = params.step_height;

    let cells = grid.flatten_cells();
    let boundary: Vec<NavCell> = cells
        .iter()
        .copied()
        .filter(|cell| is_boundary_span(&grid, cell, step))
        .collect();

    // Build the surviving span set: drop any span whose square can lie within
    // the agent-radius disk around a boundary span on compatible ground.
    let mut eroded: Vec<Vec<FloorSpan>> = vec![Vec::new(); grid.cells.len()];
    let mut eroded_count = 0usize;
    for cell in cells {
        if near_boundary(&boundary, &cell, agent_radius, grid.cell_size, step) {
            eroded_count += 1;
            continue;
        }
        let idx = grid.idx(cell.x, cell.z);
        eroded[idx].push(cell.floor);
    }
    // Heights stay ascending (flatten visited them ascending per column).

    log::info!("[Compiler] NavMesh: eroded {eroded_count} cells against non-walkable boundaries");

    WalkGrid {
        cells: eroded,
        ..grid
    }
}

/// Whether `cell`'s span borders a true non-walkable boundary: any 4-neighbor
/// column holds no span an agent walks onto from this one.
fn is_boundary_span(grid: &WalkGrid, cell: &NavCell, step: f32) -> bool {
    [(-1, 0), (1, 0), (0, -1), (0, 1)]
        .into_iter()
        .any(|(dx, dz)| !grid.joins_neighbor(cell, dx, dz, step))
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
        let offset = Vec2::new(b.x as f32 - cell.x as f32, b.z as f32 - cell.z as f32) * cell_size;
        offset.length_squared() <= center_reach_sq
            && floors_meet(&cell.floor, &b.floor, offset, step + STEP_EPS)
    })
}
