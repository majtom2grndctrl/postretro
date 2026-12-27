//! Offline teleporter source/image cell couplings for id51.
//! See: context/lib/build_pipeline.md §PRL section IDs (CellResidencySet, Teleporters)
use super::portal_distance::Neighbors;
use crate::bake_math;
use crate::brush_cells::{Hull, brush_hulls, may_touch, playable_cell_hulls, touched_cells};
use crate::partition::{Aabb, CellHull};
use glam::{DVec3, Vec3};
use postretro_level_format::cells::CellsSection;
use postretro_level_format::teleporters::{TeleportMode, TeleportersSection};
use postretro_level_loader::LevelWorld;

/// The compiler keeps BSP half-spaces only until packing. Id55 supplies the
/// canonical f32 geometry; no source-format vocabulary enters this stage.
#[derive(Clone, Copy)]
pub struct TeleportResidencyInput<'a> {
    pub section: &'a TeleportersSection,
    /// Per runtime cell, its hull: the convex regions of its member leaves.
    pub hulls: &'a [CellHull],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TeleportResidencyRoute {
    pub source_cells: Vec<u32>,
    pub arrival_cells: Vec<u32>,
}

/// Match final playable cell regions, preserving their runtime IDs. No geometry
/// work is done for an empty section. Armed state is deliberately never read.
pub(crate) fn build_routes(
    input: TeleportResidencyInput<'_>,
    cells: &CellsSection,
    world: &LevelWorld,
) -> anyhow::Result<Vec<TeleportResidencyRoute>> {
    build_routes_with(input, cells, world, LeafPrefilter::On)
}

/// Whether hull pieces are built only for pieces a teleporter region can
/// reach.
#[derive(Clone, Copy, PartialEq, Eq)]
enum LeafPrefilter {
    On,
    /// Every playable cell's every piece: the exhaustive reference the
    /// prefilter must match.
    #[cfg(test)]
    Off,
}

/// A teleporter's arrival before cell matching: a located cell, or the
/// source union carried onto the target.
enum Arrival {
    Cell(usize),
    Image(Vec<Hull>),
}

fn build_routes_with(
    input: TeleportResidencyInput<'_>,
    cells: &CellsSection,
    world: &LevelWorld,
    prefilter: LeafPrefilter,
) -> anyhow::Result<Vec<TeleportResidencyRoute>> {
    if input.section.teleporters.is_empty() {
        return Ok(Vec::new());
    }
    // Regions first: they need no cell geometry.
    let regions: Vec<(Vec<Hull>, Arrival)> = input
        .section
        .teleporters
        .iter()
        .map(|teleporter| {
            let source = brush_hulls(&teleporter.brushes);
            let arrival = match teleporter.mode {
                TeleportMode::Classic => {
                    Arrival::Cell(world.locate_cell(Vec3::from(teleporter.destination_origin)))
                }
                TeleportMode::Seamless => {
                    let yaw = teleporter.destination_yaw - teleporter.landmark_yaw;
                    let rotation = bake_math::dquat_from_rotation_y(f64::from(yaw));
                    let landmark = DVec3::from(teleporter.landmark_origin.map(f64::from));
                    let target = DVec3::from(teleporter.destination_origin.map(f64::from));
                    Arrival::Image(
                        source
                            .iter()
                            .map(|hull| hull.transformed(rotation, target - rotation * landmark))
                            .collect(),
                    )
                }
            };
            (source, arrival)
        })
        .collect();
    // Clipping every piece dominates on large maps. A piece's hull lies
    // inside its bounds, so a piece whose bounds miss every region's (with
    // margin over the SAT's own AABB reject) cannot touch one: skipping it
    // changes nothing. A located arrival cell keeps every piece.
    let reach: Vec<&Aabb> = regions
        .iter()
        .flat_map(|(source, arrival)| {
            let image = match arrival {
                Arrival::Image(image) => image.as_slice(),
                Arrival::Cell(_) => &[],
            };
            source.iter().chain(image).map(|hull| &hull.bounds)
        })
        .collect();
    let mut arrival_cells = vec![false; cells.cells.len()];
    for (_, arrival) in &regions {
        if let &Arrival::Cell(cell) = arrival
            && let Some(slot) = arrival_cells.get_mut(cell)
        {
            *slot = true;
        }
    }
    let hulls = playable_cell_hulls(cells, input.hulls, |cell, piece| {
        prefilter != LeafPrefilter::On
            || arrival_cells[cell]
            || reach.iter().any(|region| may_touch(piece, region))
    })?;
    Ok(regions
        .iter()
        .map(|(source, arrival)| TeleportResidencyRoute {
            source_cells: touched_cells(source, &hulls),
            arrival_cells: match arrival {
                Arrival::Cell(cell) => {
                    if hulls.get(*cell).is_some_and(|pieces| !pieces.is_empty()) {
                        vec![*cell as u32]
                    } else {
                        Vec::new()
                    }
                }
                Arrival::Image(image) => touched_cells(image, &hulls),
            },
        })
        .collect())
}

/// Extra origins per camera cell. One source→arrival edge only: arriving at
/// another teleporter does not recursively traverse it. Distances use the
/// same untruncated hub metric as ordinary movement lead.
pub(crate) fn arrival_origins(
    routes: &[TeleportResidencyRoute],
    neighbors: &Neighbors,
    cameras: &[u32],
    cell_count: usize,
    max_lead: u32,
) -> Vec<Vec<(u32, u32)>> {
    if routes.is_empty() {
        return Vec::new();
    }
    let mut origins = vec![Vec::new(); cell_count];
    let mut camera_mask = vec![false; cell_count];
    for &camera in cameras {
        camera_mask[camera as usize] = true;
    }
    let mut distances = vec![u32::MAX; cell_count];
    let mut touched = Vec::new();
    for route in routes {
        if route.arrival_cells.is_empty() {
            continue;
        }
        for &source in &route.source_cells {
            for (cell, lead) in
                std::iter::once((source, 0)).chain(neighbors.within_distances(source, max_lead))
            {
                if !camera_mask[cell as usize] {
                    continue;
                }
                let distance = &mut distances[cell as usize];
                if *distance == u32::MAX {
                    touched.push(cell);
                }
                *distance = (*distance).min(lead);
            }
        }
        for camera in touched.drain(..) {
            let distance = &mut distances[camera as usize];
            origins[camera as usize].extend(
                route
                    .arrival_cells
                    .iter()
                    .map(|&arrival| (arrival, *distance)),
            );
            *distance = u32::MAX;
        }
    }
    for cells in &mut origins {
        cells.sort_unstable_by_key(|&(cell, lead)| (lead, cell));
        cells.dedup();
    }
    origins
}

#[cfg(test)]
mod tests;
