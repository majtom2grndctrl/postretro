//! Where in a level a crossing puts its players, and how far every other cell
//! lies from there: what a swap frame places, and the order the rest follows
//! in.
//! See: context/lib/boot_sequence.md §3 (Swap in parts)

use postretro_level_format::portal_graph::{HubCell, HubGraph, HubPortal, PortalGraphInput};
use postretro_level_loader::LevelWorld;
use postretro_render_cpu::mesh_pass::locate_mesh_cell;
use postretro_render_cpu::seam_window::SeamWindowCells;

use crate::scripting::map_entity::MapEntity;

/// The cells a swap frame places entities in, and every cell's distance from
/// the seam the players arrive through.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ArrivalCells {
    /// Ascending.
    first: Vec<u32>,
    /// Metres along portals from the seam's own cells, by cell.
    meters: Vec<f64>,
}

impl ArrivalCells {
    /// Arrival through the seam `window` was compiled for. Walks the level's
    /// whole portal graph, so a load does it on its pool.
    pub(crate) fn at_seam(world: &LevelWorld, window: &SeamWindowCells) -> Self {
        Self {
            first: window.seam.clone(),
            meters: HubGraph::new(&portal_graph(world)).meters_from(&window.seam),
        }
    }

    /// Place what stands in `cells` on the swap frame too: what a player who
    /// arrives elsewhere sees. The order stays the seam's.
    // Only tests call it: no swap commits a level in play.
    #[cfg_attr(not(test), allow(dead_code))]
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

    /// Infinite for no cell, and for one no path reaches.
    pub(crate) fn meters_to(&self, cell: Option<u32>) -> f64 {
        cell.and_then(|cell| self.meters.get(cell as usize))
            .copied()
            .unwrap_or(f64::INFINITY)
    }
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

/// The cell `placement` is drawn from ([`locate_mesh_cell`]'s rule, so a floor
/// plane it stands on does not put it in the solid below). `None` in solid or
/// outside the level.
pub(crate) fn placement_cell(world: &LevelWorld, placement: &MapEntity) -> Option<u32> {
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
