//! Which cell each player's eye is in this frame: what targets a prefetch and
//! what sizes the running level's pools around a seam.
//! See: context/lib/rendering_pipeline.md §4 (Seam windows)

use postretro_entities::{EntityId, EntityRegistry};
use postretro_foundation::Seat;
use postretro_level_loader::LevelWorld;

use crate::App;
use crate::local_eye::pawn_eye_position;

/// Whose eye it is. Only the local one draws, so only it sizes pools; every
/// player's keeps the level beside.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Viewer {
    Local,
    Remote(Seat),
}

impl Viewer {
    pub(crate) fn pawn(self, registry: &EntityRegistry) -> Option<EntityId> {
        match self {
            Self::Local => registry.local_player_pawn(),
            Self::Remote(seat) => registry.pawn_for_seat(seat),
        }
    }
}

/// Each player's eye, and the last cell it was in that was neither solid nor
/// exterior: an eye clipped into a wall counts as where it was. `None` for one
/// that has been in no such cell of this level.
#[derive(Debug, Default)]
pub(crate) struct EyeCells {
    eyes: Vec<(Viewer, Option<u32>)>,
}

impl EyeCells {
    /// This frame's eyes, each once. An eye not among them is forgotten.
    pub(crate) fn follow(&mut self, now: impl IntoIterator<Item = (Viewer, Option<u32>)>) {
        let before = self.eyes.len();
        for (viewer, cell) in now {
            let cell = cell.or_else(|| self.of(viewer));
            self.eyes.push((viewer, cell));
        }
        self.eyes.drain(..before);
    }

    pub(crate) fn of(&self, viewer: Viewer) -> Option<u32> {
        let mut eyes = self.eyes.iter();
        eyes.find(|(eye, _)| *eye == viewer)?.1
    }

    /// Whether any player's eye is in one of `cells`, which ascend.
    pub(crate) fn any_in(&self, cells: &[u32]) -> bool {
        self.eyes
            .iter()
            .filter_map(|&(_, cell)| cell)
            .any(|cell| cells.binary_search(&cell).is_ok())
    }
}

impl App {
    /// Once a Running frame, when its eye is known: `camera_cell` holds the eye
    /// the frame draws from. On a host each other seat's is its pawn's; a client
    /// has its own alone.
    pub(crate) fn follow_player_eyes(&mut self, camera_cell: u32) {
        let Some(level) = self.level.as_ref() else {
            self.eye_cells = EyeCells::default();
            return;
        };
        let local = (Viewer::Local, open_cell(level, camera_cell));
        let seats = self
            .session
            .as_ref()
            .and_then(|session| Some((session, session.seat_table.as_ref()?)));
        let Some((session, seats)) = seats else {
            self.eye_cells.follow([local]);
            return;
        };
        let registry = session.scripting.script_ctx.registry.borrow();
        let local_pawn = registry.local_player_pawn();
        let remote = seats.seats().into_iter().filter_map(|seat| {
            let pawn = registry.pawn_for_seat(seat)?;
            if Some(pawn) == local_pawn {
                return None;
            }
            let eye = pawn_eye_position(&registry, pawn, glam::Vec3::ZERO)?;
            let cell = open_cell(level, level.locate_cell(eye) as u32);
            Some((Viewer::Remote(seat), cell))
        });
        self.eye_cells.follow([local].into_iter().chain(remote));
    }
}

/// `cell`, unless it is one no player can stand in.
fn open_cell(level: &LevelWorld, cell: u32) -> Option<u32> {
    let located = level.cells.get(cell as usize)?;
    (!located.is_solid && !located.is_exterior).then_some(cell)
}

#[cfg(test)]
#[path = "eye_cells_tests.rs"]
mod tests;
