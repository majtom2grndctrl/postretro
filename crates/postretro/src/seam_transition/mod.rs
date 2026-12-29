//! Loading the next level ahead of a seam: from the region a player's eye is
//! in to a load beside the running level, held and settling. It names that load
//! by its generation and leaves its phase to `LevelLoads`.
//! See: context/lib/entity_model.md §7e · context/lib/rendering_pipeline.md §4 (Seam windows)

mod arrivals;
mod dispatch;
mod eye_cells;
mod settle;
mod target;

pub(crate) use dispatch::PrefetchEnd;
pub(crate) use eye_cells::{EyeCells, Viewer};
#[cfg(test)]
pub(crate) use settle::SettleKey;
pub(crate) use settle::SettleTarget;

use crate::App;

/// What the running level wants of the level beyond its seams. A seam is its
/// index in id 61.
#[derive(Debug, Default)]
pub(crate) struct SeamTransition {
    /// The last frame's pick.
    target: Option<u16>,
    prefetch: Option<Prefetch>,
    /// Seams whose load failed. None loads again before a level change.
    failed: Vec<u16>,
}

/// The seam the load beside the running level is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Prefetch {
    seam: u16,
    generation: u64,
}

impl App {
    /// Follow every player's eye, pick the seam to load for, then size the
    /// running level's pools. Once a Running frame, ticks or none, after its
    /// polls and before its streaming drains. `camera_cell` holds the eye the
    /// frame draws from.
    pub(crate) fn step_seams(&mut self, camera_cell: u32) {
        self.follow_player_eyes(camera_cell);
        self.pick_prefetch_target();
        self.step_seam_pools();
    }

    /// Turn the held prefetch's streaming to where the players arrive, once a
    /// Running frame ahead of its streaming step.
    pub(crate) fn settle_held_prefetch(&mut self) {
        let Some(Prefetch { seam, .. }) = self.seam_transition.prefetch else {
            return;
        };
        if let Some(arrivals) = self.mapped_arrivals(seam) {
            let key = self.settle_key(seam, &arrivals);
            self.drive_held_level(&key);
        }
    }
}

#[cfg(test)]
impl SeamTransition {
    pub(crate) fn target(&self) -> Option<u16> {
        self.target
    }

    /// The seam loaded for, and that load's generation.
    pub(crate) fn prefetch(&self) -> Option<(u16, u64)> {
        self.prefetch.map(|held| (held.seam, held.generation))
    }

    pub(crate) fn failed(&self) -> &[u16] {
        &self.failed
    }
}
