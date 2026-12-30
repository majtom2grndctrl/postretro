//! Whether a player inside a seam sees past it, in the level they are in and
//! in the one they would arrive in. A swap may show in neither.
//! See: context/lib/entity_model.md §7e · context/lib/rendering_pipeline.md §2 (Blind walk)

use glam::Vec3;
use postretro_level_loader::LevelWorld;
use postretro_visibility::{Blind, PortalWalkScratch, blind};

use super::Viewer;
use super::arrivals::MappedArrival;
use super::table::Side;
use crate::App;
use crate::local_eye::pawn_eye_position;
use crate::scene_presentation::rebuild_blocked_portals;

/// What one player sees past a seam's two sides, whichever way they look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SeamSight {
    /// From their eye, in the running level.
    pub(crate) running: Blind,
    /// From where that eye would arrive, in the held one.
    pub(crate) held: Blind,
}

impl SeamSight {
    /// They see nothing past the seam in the level on `side`. A swap wants both.
    pub(crate) fn is_blind_in(&self, side: Side) -> bool {
        let seen = match side {
            Side::Running => self.running,
            Side::Held => self.held,
        };
        seen == Blind::Blind
    }
}

/// The running level's doors as they stand now, read once for every player.
///
/// Read it after a frame's last fixed tick, and only on that frame: only a tick
/// moves a door, so it is what the frame goes on to draw. The mask the
/// presentation keeps is the frame before's until this frame's visibility.
#[derive(Debug, Default)]
pub(crate) struct LiveDoors {
    blocked: Vec<bool>,
    scratch: PortalWalkScratch,
}

/// One level as an eye in the seam's cells there walks it.
struct WalkSide<'a> {
    level: &'a LevelWorld,
    /// By that level's own record, never from the seam's brushes.
    seam_cells: &'a [u32],
    blocked: &'a [bool],
}

impl<'a> WalkSide<'a> {
    /// `None` for a seam with no window there.
    fn of(level: &'a LevelWorld, seam: u16, blocked: &'a [bool]) -> Option<Self> {
        let windows = level.seam_windows.as_ref()?;
        Some(Self {
            level,
            seam_cells: &windows.record_for(usize::from(seam))?.seam_cells,
            blocked,
        })
    }

    fn blind(&self, eye: Vec3, scratch: &mut PortalWalkScratch) -> Blind {
        blind(eye, self.seam_cells, self.level, self.blocked, scratch)
    }
}

impl App {
    /// Bring `doors` to now. False without a level running.
    pub(super) fn read_live_doors(&self, doors: &mut LiveDoors) -> bool {
        let (Some(level), Some(session)) = (self.level.as_ref(), self.session.as_ref()) else {
            return false;
        };
        let registry = session.scripting.script_ctx.registry.borrow();
        rebuild_blocked_portals(&mut doors.blocked, Some(level), &registry);
        true
    }

    #[cfg(test)]
    pub(crate) fn live_doors(&self) -> Option<LiveDoors> {
        let mut doors = LiveDoors::default();
        self.read_live_doors(&mut doors).then_some(doors)
    }

    /// What the player `arrival` maps sees past the running level's `seam` and
    /// past the held level's side of it, this tick. For one inside the seam;
    /// one outside it may see it, and holds nothing.
    ///
    /// `None` when it cannot be told, which is not blind: no level is held, a
    /// side has no window, or the player has no pawn.
    pub(crate) fn seam_sight(
        &self,
        seam: u16,
        arrival: &MappedArrival,
        doors: &mut LiveDoors,
    ) -> Option<SeamSight> {
        let LiveDoors { blocked, scratch } = doors;
        let running = WalkSide::of(self.level.as_ref()?, seam, blocked)?;
        let held = self.held_seam()?;
        let beyond = WalkSide::of(self.held_level()?.world, held.index, held.blocked_at_spawn)?;
        let eye = self.pawn_eye(arrival.viewer)?;
        Some(SeamSight {
            running: running.blind(eye, scratch),
            held: beyond.blind(arrival.eye, scratch),
        })
    }

    /// Where `viewer`'s pawn has its eye since the last tick.
    fn pawn_eye(&self, viewer: Viewer) -> Option<Vec3> {
        let session = self.session.as_ref()?;
        let registry = session.scripting.script_ctx.registry.borrow();
        pawn_eye_position(&registry, viewer.pawn(&registry)?, Vec3::ZERO)
    }
}
