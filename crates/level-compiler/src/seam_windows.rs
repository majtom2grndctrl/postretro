//! Which cells each level seam overlaps, prefetches from and windows over. Runs
//! uncached before packing, which bounds the pools over each window and writes
//! id 63.
//! See: context/lib/build_pipeline.md §PRL section IDs (SeamWindows, id 63)

use postretro_level_format::cells::CellsSection;
use postretro_level_format::environment_volumes::EnvironmentBrush;
use postretro_level_format::portal_graph::{HubGraph, portal_graph_from_sections};
use postretro_level_format::portals::PortalsSection;
use postretro_level_format::seams::{SeamMode, SeamsSection};

use crate::brush_cells::cells_overlapped_by;
use crate::cell_residency_bake::camera_cells;
use crate::cell_residency_bake::lead_map::{dilate_one_hop, portal_neighbours};
use crate::map_data::MapSeamPrefetchRegion;
use crate::partition::CellHull;

mod crossing;

pub(crate) use crossing::RegionCrossing;

/// The top of the sustained player speeds the engine sizes streaming for
/// (`lead_map::MAX_LEAD_METERS`).
pub(crate) const SUSTAINED_SPEED_METERS_PER_SECOND: f64 = 15.0;
/// Provisional: the slowest load on the slowest target, 1.9 s, plus the slowest
/// settle beside a running level there, 2.2 s.
const DISPATCH_TO_READY_SECONDS: f64 = 4.1;
/// How far from a seam's cells its generated region reaches, along portals, so
/// a player running at the seam arrives as the next level is ready.
pub(crate) const GENERATED_PREFETCH_METERS: f64 =
    SUSTAINED_SPEED_METERS_PER_SECOND * DISPATCH_TO_READY_SECONDS;

/// One seamless seam's cell sets. Each list ascends, holds camera cells only,
/// and contains the one before it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SeamWindowCells {
    /// This seam's record in id 61.
    pub(crate) seam_index: u32,
    pub(crate) seam: Vec<u32>,
    pub(crate) region: Vec<u32>,
    /// Never empty.
    pub(crate) window: Vec<u32>,
}

pub(crate) struct SeamWindowInputs<'a> {
    pub(crate) seams: &'a SeamsSection,
    pub(crate) authored: &'a [MapSeamPrefetchRegion],
    pub(crate) cells: &'a CellsSection,
    pub(crate) portals: &'a PortalsSection,
    /// Per runtime cell, the convex pieces its leaves make.
    pub(crate) hulls: &'a [CellHull],
}

/// Each seam's own cells, in id-61 order and whatever its mode: the playable
/// cells its brushes overlap. The blind check takes them for the seam's inside,
/// so a room the brushes only end against is not one. The one list id 63 stores
/// and every build check on a seam reads.
pub(crate) fn seam_own_cells(
    seams: &SeamsSection,
    cells: &CellsSection,
    hulls: &[CellHull],
) -> anyhow::Result<Vec<Vec<u32>>> {
    let regions: Vec<&[EnvironmentBrush]> = seams
        .seams
        .iter()
        .map(|seam| seam.brushes.as_slice())
        .collect();
    cells_overlapped_by(&regions, cells, hulls)
}

/// The cell sets of every seamless seam whose window holds a camera cell, in
/// id-61 order. Classic seams have none.
pub(crate) fn plan_seam_windows(
    inputs: SeamWindowInputs<'_>,
) -> anyhow::Result<Vec<SeamWindowCells>> {
    let SeamWindowInputs {
        seams,
        authored,
        cells,
        portals,
        hulls,
    } = inputs;
    if seams
        .seams
        .iter()
        .all(|seam| seam.mode != SeamMode::Seamless)
    {
        return Ok(Vec::new());
    }
    let mut own = seam_own_cells(seams, cells, hulls)?;
    let authored_brushes: Vec<&[EnvironmentBrush]> = authored
        .iter()
        .map(|region| region.brushes.as_slice())
        .collect();
    // By the seam's own rule: a region drawn up to a doorway holds none of the
    // room past it, and the window's portal hop still keeps that room's light.
    let authored_cells = cells_overlapped_by(&authored_brushes, cells, hulls)?;
    let graph = portal_graph_from_sections(cells, portals);
    let hubs = HubGraph::new(&graph);
    let neighbours = portal_neighbours(&graph);
    // Portals can lead outside the hull, where no eye counts as standing.
    let camera = camera_cells(cells);
    let keep_camera = |mut list: Vec<u32>| {
        list.retain(|cell| camera.binary_search(cell).is_ok());
        list.sort_unstable();
        list.dedup();
        list
    };

    let mut windows = Vec::new();
    for (index, seam) in seams.seams.iter().enumerate() {
        if seam.mode != SeamMode::Seamless {
            continue;
        }
        let seam_index = u32::try_from(index)?;
        let seam = std::mem::take(&mut own[index]);
        let mut region = match authored
            .iter()
            .position(|region| region.seam_index == seam_index)
        {
            Some(at) => authored_cells[at].clone(),
            None => cells_within(&hubs, &seam, GENERATED_PREFETCH_METERS),
        };
        // An authored region may leave these out, and a cell with no portal
        // reaches nothing, itself included.
        region.extend_from_slice(&seam);
        let region = keep_camera(region);
        let window = dilate_one_hop(std::slice::from_ref(&region), &neighbours).concat();
        let window = keep_camera(window);
        if window.is_empty() {
            log::warn!(
                "[Compiler] Seam `{}` is seamless but gets no window: none of its cells, and \
                 none of its prefetch region's, is one a player can stand in",
                seams.seams[index].name,
            );
            continue;
        }
        windows.push(SeamWindowCells {
            seam_index,
            seam,
            region,
            window,
        });
    }
    Ok(windows)
}

/// Every cell whose hub lies within `max_meters` of a hub of `sources`, along
/// portals. Unordered, with repeats.
fn cells_within(hubs: &HubGraph, sources: &[u32], max_meters: f64) -> Vec<u32> {
    let mut settled = hubs.scratch();
    let mut cells = Vec::new();
    for &source in sources {
        if hubs.settle_from(source, max_meters, &mut settled) {
            cells.extend(hubs.settled_cells(&settled).map(|(cell, _)| cell));
        }
    }
    cells
}

#[cfg(test)]
mod tests;
