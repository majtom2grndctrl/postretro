//! Two warnings on a seamless seam that could never swap: one no place in which
//! is hidden from the rest of the map with its doors closed, and one a door of
//! which cannot start the level closed. The engine reads the same walk
//! (`postretro_visibility::blind`) from each player's eye at play time.
//! See: context/lib/build_pipeline.md §PRL section IDs (Seam compile checks)

use glam::{DVec3, Vec3};
use postretro_level_format::cells::CellsSection;
use postretro_level_format::environment_volumes::EnvironmentBrush;
use postretro_level_format::kinematic_geometry::{
    KinematicGeometrySection, KinematicMoverRecord, holds_shut_from_start,
};
use postretro_level_format::portals::{PortalRecord, PortalsSection};
use postretro_level_format::seams::SeamsSection;
use postretro_level_loader::LevelWorld;
use postretro_visibility::{Blind, PortalWalkScratch, blind, cells_in_all_directions};

use crate::format::quake_map::engine_to_map_units;
use crate::map_format::MapFormat;
use crate::partition::BspTree;
use crate::seam_windows::SeamWindowCells;

/// Metres between tried eyes across a brush, until [`MAX_EYES_ACROSS`] of them
/// would not span it.
const EYE_SPACING_METERS: f32 = 1.0;
const MIN_EYES_ACROSS: usize = 3;
const MAX_EYES_ACROSS: usize = 16;
/// Eyes tried from a brush's floor to its top.
const EYES_UP: usize = 3;
/// Openings one warning lists.
const MAX_OPENINGS_LISTED: usize = 4;

pub(crate) struct SeamSightInputs<'a> {
    pub(crate) seams: &'a SeamsSection,
    pub(crate) windows: &'a [SeamWindowCells],
    pub(crate) cells: &'a CellsSection,
    pub(crate) portals: &'a PortalsSection,
    /// The tree of runtime cells, which the cell locator is written from.
    pub(crate) tree: &'a BspTree,
    pub(crate) movers: Option<&'a KinematicGeometrySection>,
}

/// Why the engine would never swap at a seam, or never into this map.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SeamSightFault {
    /// No eye tried inside the seam is blind with every sealing mover closed.
    NeverBlind {
        eyes: usize,
        /// The eye that sees out through the fewest openings, engine metres.
        best_eye: Vec3,
        /// The openings it sees out through, as portal ids; empty when its walk
        /// gave no answer.
        openings: Vec<u32>,
    },
    /// A mover that closes an opening of the seam moves from the level's start.
    MovesAtStart { mover: usize },
    /// A mover that closes an opening of the seam has one waypoint, so it only
    /// turns in place and the engine never counts it closed.
    OneWaypoint { mover: usize },
}

/// Every fault of every seamless seam, with its record's index in id 61.
///
/// The two rules do not overlap: the first takes every sealing mover for
/// closed, and the second names each that cannot be.
pub(crate) fn check(inputs: &SeamSightInputs<'_>) -> anyhow::Result<Vec<(u32, SeamSightFault)>> {
    if inputs.windows.is_empty() {
        return Ok(Vec::new());
    }
    let locator = crate::pack::encode_cell_locator(inputs.tree)?;
    let world = LevelWorld::visibility_only_from_sections(inputs.cells, inputs.portals, &locator)
        .map_err(|error| anyhow::anyhow!("seam checks: the runtime loader would reject this level's cells, portals or locator: {error}"))?;
    Ok(check_world(inputs, &world))
}

fn check_world(inputs: &SeamSightInputs<'_>, world: &LevelWorld) -> Vec<(u32, SeamSightFault)> {
    let movers = inputs.movers.map_or(&[][..], |section| &section.movers);
    let closed = sealed_by(movers.iter(), inputs.portals);
    let closes_at_start = |mover: &&KinematicMoverRecord| {
        holds_shut_from_start(mover.nodes.len(), mover.start_on_spawn)
    };
    let closed_at_start = sealed_by(movers.iter().filter(closes_at_start), inputs.portals);
    let mut faults = Vec::new();
    for window in inputs.windows {
        let brushes = &inputs.seams.seams[window.seam_index as usize].brushes;
        let mut add = |fault| faults.push((window.seam_index, fault));
        if let Some(fault) = never_blind(brushes, &window.seam, inputs.portals, world, &closed) {
            add(fault);
        }
        for (index, mover) in movers.iter().enumerate() {
            // An opening another mover holds shut needs nothing of this one.
            let alone_closes_an_opening = mover.sealed_portal_ids.iter().any(|&portal| {
                !closed_at_start[portal as usize]
                    && leads_out(&inputs.portals.portals[portal as usize], &window.seam)
            });
            if !alone_closes_an_opening {
                continue;
            }
            if mover.nodes.len() < 2 {
                add(SeamSightFault::OneWaypoint { mover: index });
            } else if mover.start_on_spawn {
                add(SeamSightFault::MovesAtStart { mover: index });
            }
        }
    }
    faults
}

/// Per portal, whether any of `movers` seals it shut.
fn sealed_by<'a>(
    movers: impl Iterator<Item = &'a KinematicMoverRecord>,
    portals: &PortalsSection,
) -> Vec<bool> {
    let mut sealed = vec![false; portals.portals.len()];
    for &portal in movers.flat_map(|mover| &mover.sealed_portal_ids) {
        sealed[portal as usize] = true;
    }
    sealed
}

/// The fault of a seam none of whose eyes is blind under door state `closed`,
/// or `None` as soon as one is. A seam no eye fits in has none: its cells are
/// too thin to stand in, and nothing was learned.
fn never_blind(
    brushes: &[EnvironmentBrush],
    seam: &[u32],
    portals: &PortalsSection,
    world: &LevelWorld,
    closed: &[bool],
) -> Option<SeamSightFault> {
    let mut scratch = PortalWalkScratch::new();
    let eyes = eyes_inside(brushes, seam, world);
    if eyes
        .iter()
        .any(|&eye| blind(eye, seam, world, closed, &mut scratch) == Blind::Blind)
    {
        return None;
    }
    // An eye whose walk gave no answer names no opening, so it is the best only
    // where no other is.
    let (best_eye, openings) = eyes
        .iter()
        .map(|&eye| {
            let reached = cells_in_all_directions(eye, world, closed, &mut scratch);
            let openings = reached.map_or_else(
                |_| Vec::new(),
                |reached| openings_out(portals, seam, &reached, closed),
            );
            (eye, openings)
        })
        .min_by_key(|(_, openings)| match openings.len() {
            0 => usize::MAX,
            count => count,
        })?;
    Some(SeamSightFault::NeverBlind {
        eyes: eyes.len(),
        best_eye,
        openings,
    })
}

/// Eyes on a grid through each brush, each inside the brush and in a cell of
/// the seam.
fn eyes_inside(brushes: &[EnvironmentBrush], seam: &[u32], world: &LevelWorld) -> Vec<Vec3> {
    let mut eyes = Vec::new();
    for brush in brushes {
        let brush_min = Vec3::from(brush.aabb_min);
        let brush_max = Vec3::from(brush.aabb_max);
        for &cell in seam {
            let bounds = &world.cells[cell as usize];
            let min = bounds.bounds_min.max(brush_min);
            let size = bounds.bounds_max.min(brush_max) - min;
            if size.min_element() <= 0.0 {
                continue;
            }
            let across = |length: f32| {
                ((length / EYE_SPACING_METERS).ceil() as usize)
                    .clamp(MIN_EYES_ACROSS, MAX_EYES_ACROSS)
            };
            let steps = [across(size.x), EYES_UP, across(size.z)];
            for i in 0..steps[0] * steps[1] * steps[2] {
                let at = [
                    i % steps[0],
                    i / steps[0] % steps[1],
                    i / (steps[0] * steps[1]),
                ];
                let share = |axis: usize| (at[axis] as f32 + 0.5) / steps[axis] as f32;
                let eye = min + size * Vec3::new(share(0), share(1), share(2));
                let inside = brush
                    .planes
                    .iter()
                    .all(|plane| Vec3::from(plane.normal).dot(eye) <= plane.distance);
                if inside && world.locate_cell(eye) == cell as usize {
                    eyes.push(eye);
                }
            }
        }
    }
    eyes
}

/// The portals between a cell of `seam` and one outside it, both in `reached`,
/// that no closed mover seals. Ascending.
fn openings_out(
    portals: &PortalsSection,
    seam: &[u32],
    reached: &[u32],
    closed: &[bool],
) -> Vec<u32> {
    let holds = |cell: u32| reached.binary_search(&cell).is_ok();
    portals
        .portals
        .iter()
        .enumerate()
        .filter(|&(index, portal)| {
            !closed[index]
                && leads_out(portal, seam)
                && holds(portal.front_leaf)
                && holds(portal.back_leaf)
        })
        .map(|(index, _)| index as u32)
        .collect()
}

fn leads_out(portal: &PortalRecord, seam: &[u32]) -> bool {
    let inside = |cell: u32| seam.binary_search(&cell).is_ok();
    inside(portal.front_leaf) != inside(portal.back_leaf)
}

/// Warn once per fault, naming the seam, the mover or the openings, and what to
/// change.
pub(crate) fn warn(
    faults: &[(u32, SeamSightFault)],
    inputs: &SeamSightInputs<'_>,
    format: MapFormat,
) {
    for (seam, fault) in faults {
        log::warn!("{}", warning(*seam, fault, inputs, format));
    }
}

fn warning(
    seam: u32,
    fault: &SeamSightFault,
    inputs: &SeamSightInputs<'_>,
    format: MapFormat,
) -> String {
    let seam = &inputs.seams.seams[seam as usize].name;
    let mover = |index: usize| {
        let movers = inputs.movers.map_or(&[][..], |section| &section.movers);
        movers[index].name.as_str()
    };
    match fault {
        SeamSightFault::NeverBlind {
            eyes,
            best_eye,
            openings,
        } => {
            let eye = map_position(best_eye.as_dvec3(), format);
            let sights = if openings.is_empty() {
                format!("Too much is in view from it to tell where, as from ({eye}).")
            } else {
                let listed: Vec<String> = openings
                    .iter()
                    .take(MAX_OPENINGS_LISTED)
                    .map(|&portal| {
                        let centre = portal_centre(inputs.portals, portal);
                        format!("({})", map_position(centre, format))
                    })
                    .collect();
                let more = match openings.len().saturating_sub(MAX_OPENINGS_LISTED) {
                    0 => String::new(),
                    more => format!(" and {more} more"),
                };
                format!(
                    "The fewest are in view from ({eye}), which sees out near {}{more}.",
                    listed.join(", ")
                )
            };
            format!(
                "[Compiler] Seam `{seam}` can never cross with no loading screen: even with every \
                 door closed, a player anywhere in it sees out of it ({eyes} places tried). \
                 {sights} Close each such opening with a door that fills it when shut, or end the \
                 seam's brushes at doors that do. In map units."
            )
        }
        SeamSightFault::MovesAtStart { mover: index } => format!(
            "[Compiler] Seam `{seam}`: kinematic_mover '{}' closes an opening of it but is \
             already moving when this map begins, so a player who would see that opening cannot \
             cross into this map here. Set its `start_on_spawn` to 0, and start it from a \
             trigger.",
            mover(*index)
        ),
        SeamSightFault::OneWaypoint { mover: index } => format!(
            "[Compiler] Seam `{seam}`: kinematic_mover '{}' closes an opening of it but has only \
             one waypoint, so it never counts as closed, and a player who would see that opening \
             cannot cross here either way. Give it a second waypoint, or close that opening with \
             another mover.",
            mover(*index)
        ),
    }
}

fn portal_centre(portals: &PortalsSection, portal: u32) -> DVec3 {
    let record = &portals.portals[portal as usize];
    let start = record.vertex_start as usize;
    let polygon = &portals.vertices[start..start + record.vertex_count as usize];
    let sum: DVec3 = polygon
        .iter()
        .map(|vertex| Vec3::from(*vertex).as_dvec3())
        .sum();
    sum / polygon.len().max(1) as f64
}

/// `x, y, z` in whole map units.
fn map_position(engine: DVec3, format: MapFormat) -> String {
    engine_to_map_units(engine, format)
        .to_array()
        // Adding zero turns a rounded -0 into 0.
        .map(|value| format!("{:.0}", value.round() + 0.0))
        .join(", ")
}

#[cfg(test)]
mod tests;
