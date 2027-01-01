//! Two warnings on a seamless seam that could never swap: one no place in which
//! is hidden from the rest of the map with its doors closed, and one that is
//! hidden only by a door that cannot start the level closed. The engine reads
//! the same walk (`postretro_visibility::blind`) from each player's eye at play
//! time.
//! See: context/lib/build_pipeline.md §PRL section IDs (Seam compile checks)

use glam::{DVec3, Vec3};
use postretro_level_format::cells::CellsSection;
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

mod eyes;

use eyes::player_eyes;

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
    /// No eye tried at the seam is blind with every sealing mover closed.
    NeverBlind {
        eyes: usize,
        /// The eye in the seam's cells that sees out through the fewest
        /// openings, engine metres.
        best_eye: Vec3,
        /// The openings it sees out through, as portal ids; empty when its walk
        /// gave no answer.
        openings: Vec<u32>,
    },
    /// Every eye tried is outside the seam's cells, as over a low brush.
    EyesOutside { eyes: usize, eye: Vec3 },
    /// A mover that must be shut for the seam to be blind moves from the level's
    /// start. `inner` when it stands between two of the seam's cells, and not at
    /// an opening out of them.
    MovesAtStart { mover: usize, inner: bool },
    /// Such a mover has one waypoint, so it only turns in place and the engine
    /// never counts it closed.
    OneWaypoint { mover: usize, inner: bool },
}

/// Every fault of every seamless seam, with its record's index in id 61.
///
/// The two rules do not overlap: the first takes every sealing mover for
/// closed, and the second names each that cannot be and must.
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
        let view = SeamView {
            seam: &window.seam,
            eyes: player_eyes(brushes, &window.seam, world),
            portals: inputs.portals,
            world,
        };
        let mut add = |fault| faults.push((window.seam_index, fault));
        let hidden = view.can_be_blind(&closed);
        if !hidden {
            add(view.never_blind(&closed));
        }
        // What is shut from the start, once each mover named below is too.
        let mut shut = closed_at_start.clone();
        for (index, mover) in movers.iter().enumerate() {
            // An opening another mover holds shut needs nothing of this one.
            let alone_closes_an_opening = mover.sealed_portal_ids.iter().any(|&portal| {
                !closed_at_start[portal as usize]
                    && leads_out(&inputs.portals.portals[portal as usize], &window.seam)
            });
            if alone_closes_an_opening && let Some(fault) = cannot_start_closed(index, mover, false)
            {
                add(fault);
                for &portal in &mover.sealed_portal_ids {
                    shut[portal as usize] = true;
                }
            }
        }
        if hidden && !view.can_be_blind(&shut) {
            view.movers_that_hide(movers, &shut)
                .into_iter()
                .filter_map(|index| cannot_start_closed(index, &movers[index], true))
                .for_each(add);
        }
    }
    faults
}

/// The fault of a mover that a level cannot start with shut, or `None`.
fn cannot_start_closed(
    mover: usize,
    record: &KinematicMoverRecord,
    inner: bool,
) -> Option<SeamSightFault> {
    if holds_shut_from_start(record.nodes.len(), record.start_on_spawn) {
        None
    } else if record.nodes.len() < 2 {
        Some(SeamSightFault::OneWaypoint { mover, inner })
    } else {
        Some(SeamSightFault::MovesAtStart { mover, inner })
    }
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

/// One seam's cells, and the eyes tried at it.
struct SeamView<'a> {
    seam: &'a [u32],
    eyes: Vec<Vec3>,
    portals: &'a PortalsSection,
    world: &'a LevelWorld,
}

impl SeamView<'_> {
    /// Whether an eye is blind under door state `closed`. A seam no eye fits in
    /// counts as one that can be: its cells are too thin to stand in, and nothing
    /// was learned.
    fn can_be_blind(&self, closed: &[bool]) -> bool {
        let mut scratch = PortalWalkScratch::new();
        self.eyes.is_empty()
            || self
                .eyes
                .iter()
                .any(|&eye| blind(eye, self.seam, self.world, closed, &mut scratch) == Blind::Blind)
    }

    /// What to say of a seam that cannot be blind under `closed`.
    fn never_blind(&self, closed: &[bool]) -> SeamSightFault {
        let mut scratch = PortalWalkScratch::new();
        let in_seam = |eye: Vec3| holds(self.seam, self.world.locate_cell(eye) as u32);
        // An eye whose walk gave no answer names no opening, so it is the best
        // only where no other is.
        let best = self
            .eyes
            .iter()
            .filter(|&&eye| in_seam(eye))
            .map(|&eye| {
                let reached = cells_in_all_directions(eye, self.world, closed, &mut scratch);
                let openings = reached.map_or_else(
                    |_| Vec::new(),
                    |reached| openings_out(self.portals, self.seam, &reached, closed),
                );
                (eye, openings)
            })
            .min_by_key(|(_, openings)| match openings.len() {
                0 => usize::MAX,
                count => count,
            });
        let eyes = self.eyes.len();
        match best {
            Some((best_eye, openings)) => SeamSightFault::NeverBlind {
                eyes,
                best_eye,
                openings,
            },
            None => SeamSightFault::EyesOutside {
                eyes,
                eye: self.eyes[0],
            },
        }
    }

    /// The movers between two of the seam's cells, not shut under `shut`, that
    /// hide the rest of the map from it: each without which no eye is blind with
    /// every other mover closed, or all of them where any one would do.
    fn movers_that_hide(&self, movers: &[KinematicMoverRecord], shut: &[bool]) -> Vec<usize> {
        let stands_open_inside = |mover: &KinematicMoverRecord| {
            mover.sealed_portal_ids.iter().any(|&portal| {
                let record = &self.portals.portals[portal as usize];
                !shut[portal as usize]
                    && holds(self.seam, record.front_leaf)
                    && holds(self.seam, record.back_leaf)
            })
        };
        let open: Vec<usize> = (0..movers.len())
            .filter(|&index| stands_open_inside(&movers[index]))
            .collect();
        let needed: Vec<usize> = open
            .iter()
            .copied()
            .filter(|&index| {
                let others = movers[..index].iter().chain(&movers[index + 1..]);
                !self.can_be_blind(&sealed_by(others, self.portals))
            })
            .collect();
        if needed.is_empty() { open } else { needed }
    }
}

/// The portals between a cell of `seam` and one outside it, both in `reached`,
/// that no closed mover seals. Ascending.
fn openings_out(
    portals: &PortalsSection,
    seam: &[u32],
    reached: &[u32],
    closed: &[bool],
) -> Vec<u32> {
    portals
        .portals
        .iter()
        .enumerate()
        .filter(|&(index, portal)| {
            !closed[index]
                && leads_out(portal, seam)
                && holds(reached, portal.front_leaf)
                && holds(reached, portal.back_leaf)
        })
        .map(|(index, _)| index as u32)
        .collect()
}

fn leads_out(portal: &PortalRecord, seam: &[u32]) -> bool {
    holds(seam, portal.front_leaf) != holds(seam, portal.back_leaf)
}

/// Whether `cells`, ascending, hold `cell`.
fn holds(cells: &[u32], cell: u32) -> bool {
    cells.binary_search(&cell).is_ok()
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
    let part = |inner: bool| {
        if inner {
            "hides the rest of the map from a player in it"
        } else {
            "closes an opening of it"
        }
    };
    match fault {
        // The engine draws such a map whole.
        SeamSightFault::NeverBlind { .. } if inputs.portals.portals.is_empty() => format!(
            "[Compiler] Seam `{seam}` can never cross with no loading screen: no space in this \
             map opens into another, so the game takes a player in the seam to see all of it. \
             Make the seam a room of its own, with a door that fills each doorway when shut."
        ),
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
        SeamSightFault::EyesOutside { eyes, eye } => format!(
            "[Compiler] Seam `{seam}` can never cross with no loading screen: a player who \
             touches its brushes looks out from outside its space, as at ({}) ({eyes} places \
             tried). Draw the brushes from the floor to the ceiling. In map units.",
            map_position(eye.as_dvec3(), format)
        ),
        SeamSightFault::MovesAtStart {
            mover: index,
            inner,
        } => format!(
            "[Compiler] Seam `{seam}`: kinematic_mover '{}' {} but is already moving when this \
             map begins, so a player who would see past the mover cannot cross into this map \
             here. Set its `start_on_spawn` to 0, and start it from a trigger.",
            mover(*index),
            part(*inner)
        ),
        SeamSightFault::OneWaypoint {
            mover: index,
            inner,
        } => format!(
            "[Compiler] Seam `{seam}`: kinematic_mover '{}' {} but has only one waypoint, so it \
             never counts as closed, and a player who would see past the mover cannot cross here \
             either way. Give it a second waypoint, or put another mover in its place.",
            mover(*index),
            part(*inner)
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
