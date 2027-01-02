//! Where in a level a crossing puts its players, and where its placements stand
//! from there: what a swap frame places, and the order the rest follows in.
//! See: context/lib/boot_sequence.md §3 (Swap in parts)

use std::sync::Arc;

use postretro_level_format::portal_graph::{HubCell, HubGraph, HubPortal, PortalGraphInput};
use postretro_level_loader::LevelWorld;
use postretro_render_cpu::mesh_pass::locate_mesh_cell;
use postretro_render_cpu::seam_window::SeamWindowCells;

use crate::scripting::map_entity::MapEntity;

/// The cells a swap frame places entities in, and the order of every placement
/// from the seam the players arrive through.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ArrivalCells {
    /// Ascending.
    first: Vec<u32>,
    placements: Arc<PlacementOrder>,
}

/// The level's map entities, each by its map ordinal.
#[derive(Debug, PartialEq)]
struct PlacementOrder {
    /// The cell each stands in, if any.
    cells: Vec<Option<u32>>,
    /// By metres along portals from the seam's own cells, those no path reaches
    /// and those in no cell last.
    nearest_first: Vec<u32>,
}

impl ArrivalCells {
    /// Arrival through the seam `window` was compiled for. Walks the level's
    /// whole portal graph and finds every placement's cell, so a load does it on
    /// its pool.
    pub(crate) fn at_seam(world: &LevelWorld, window: &SeamWindowCells) -> Self {
        Self {
            first: window.seam.clone(),
            placements: Arc::new(PlacementOrder::from_cells(world, &window.seam)),
        }
    }

    /// Place what stands in `cells` on the swap frame too: what a player who
    /// arrives elsewhere sees. The order stays the seam's.
    pub(crate) fn also_placing(mut self, cells: &[u32]) -> Self {
        self.first.extend(cells);
        self.first.sort_unstable();
        self.first.dedup();
        self
    }

    /// Whether the swap frame places what stands in `cell`.
    pub(crate) fn hold(&self, cell: Option<u32>) -> bool {
        cell.is_some_and(|cell| self.first.binary_search(&cell).is_ok())
    }

    /// The cell the map entity `ordinal` stands in, if any.
    pub(crate) fn cell_of(&self, ordinal: u32) -> Option<u32> {
        self.placements.cells[ordinal as usize]
    }

    /// The ordinal of every map entity, nearest the seam first.
    pub(crate) fn nearest_first(&self) -> &[u32] {
        &self.placements.nearest_first
    }
}

impl PlacementOrder {
    fn from_cells(world: &LevelWorld, seam: &[u32]) -> Self {
        let meters = meters_by_cell(world, seam);
        let cells: Vec<Option<u32>> = world
            .map_entities
            .iter()
            .map(|record| placement_cell(world, &MapEntity::from(record.clone())))
            .collect();
        let ranks: Vec<f64> = cells
            .iter()
            .map(|cell| cell.map_or(f64::INFINITY, |cell| meters[cell as usize]))
            .collect();
        let mut nearest_first: Vec<u32> = (0..cells.len() as u32).collect();
        // Stable, so map order breaks a tie.
        nearest_first.sort_by(|&a, &b| ranks[a as usize].total_cmp(&ranks[b as usize]));
        Self {
            cells,
            nearest_first,
        }
    }
}

/// Metres along portals from the cells `seam`, by cell: infinite where no path
/// reaches.
fn meters_by_cell(world: &LevelWorld, seam: &[u32]) -> Vec<f64> {
    HubGraph::new(&portal_graph(world)).meters_from(seam)
}

/// The compiler's distances are over this graph too, built there from the
/// level's sections.
fn portal_graph(world: &LevelWorld) -> PortalGraphInput {
    PortalGraphInput {
        cells: world
            .cells
            .iter()
            .map(|cell| HubCell {
                bounds_min: cell.bounds_min.to_array(),
                bounds_max: cell.bounds_max.to_array(),
                solid: cell.is_solid,
            })
            .collect(),
        portals: world
            .portals
            .iter()
            .map(|portal| HubPortal {
                front: portal.front_cell as u32,
                back: portal.back_cell as u32,
                vertices: portal
                    .polygon
                    .iter()
                    .map(|vertex| vertex.to_array())
                    .collect(),
            })
            .collect(),
    }
}

/// The cell `placement` stands in ([`locate_mesh_cell`]'s rule, so a floor
/// plane it stands on does not put it in the solid below). `None` in solid or
/// outside the level. A model also draws by any cell its box reaches, so one that
/// only reaches into a seen cell can show some frames after the swap.
fn placement_cell(world: &LevelWorld, placement: &MapEntity) -> Option<u32> {
    let model = glam::Mat4::from_rotation_translation(placement.rotation_quat(), placement.origin);
    let cell = locate_mesh_cell(world, &model);
    world
        .cells
        .get(cell as usize)
        .is_some_and(|cell| !cell.is_solid && !cell.is_exterior)
        .then_some(cell)
}

#[cfg(test)]
#[path = "arrival_cells_tests.rs"]
mod tests;
