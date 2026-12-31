//! The door's one wait: which seam it is at, what holds it, and for how long the
//! level beyond has not been ready.
//! See: context/lib/entity_model.md §7e (Seamless crossing)

use std::time::{Duration, Instant};

use super::report::CrossingNames;
use super::table::{Holders, PrefetchReading};
use crate::frame_timing::MAX_ACCUMULATOR;
use crate::startup::settle_decision::SETTLE_TIMEOUT;

/// An activated seam waits to swap. It outlives any load: whatever ends one, the
/// player still stands at the door.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SeamWait {
    pub(super) seam: u16,
    pub(super) opened: Instant,
    /// How long the load has been unready, by the evaluations that read it so,
    /// one after another; `None` while one read it ready last.
    pub(super) unready: Option<Unready>,
    /// What held it at the last evaluation.
    pub(super) holders: Holders,
    pub(super) names: CrossingNames,
}

/// A stretch in which every evaluation read the load unready.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Unready {
    pub(super) lasted: Duration,
    /// The last evaluation of it.
    pub(super) read: Instant,
}

/// Why a wait ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WaitEnd {
    /// In a swap.
    Ready,
    /// Behind a loading screen.
    Fallback,
    /// Nobody is in the seam any more, with the level running on.
    Emptied,
    Disarmed,
    /// Another seam took the table.
    AnotherSeam,
    /// A level change or an unload was asked for.
    LevelRequest,
    Suspend,
    SessionEnd,
}

impl SeamWait {
    pub(super) fn open(
        seam: u16,
        prefetch: PrefetchReading,
        holders: Holders,
        names: CrossingNames,
        now: Instant,
    ) -> Self {
        let mut wait = Self {
            seam,
            opened: now,
            unready: None,
            holders,
            names,
        };
        wait.read(prefetch, now);
        wait
    }

    /// An evaluation read the load as `prefetch`. Whether it has now been unready
    /// for as long as a wait may last. No two evaluations are further apart than
    /// one frame plays: a hidden window draws none, and its load gets none of the
    /// time that goes by.
    pub(super) fn read(&mut self, prefetch: PrefetchReading, now: Instant) -> bool {
        if prefetch != PrefetchReading::Loading {
            self.unready = None;
            return false;
        }
        let lasted = self.unready.map_or(Duration::ZERO, |unready| {
            unready.lasted + now.duration_since(unready.read).min(MAX_ACCUMULATOR)
        });
        self.unready = Some(Unready { lasted, read: now });
        lasted >= SETTLE_TIMEOUT
    }
}

#[cfg(test)]
#[path = "wait_tests.rs"]
mod tests;
