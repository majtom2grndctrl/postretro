//! The door's one wait: which seam it is at, what holds it, and for how long the
//! level beyond has not been ready.
//! See: context/lib/entity_model.md §7e (Seamless crossing)

use std::time::Instant;

use super::report::CrossingNames;
use super::table::{Holders, PrefetchReading};
use crate::startup::settle_decision::SETTLE_TIMEOUT;

/// An activated seam waits to swap. It outlives any load: whatever ends one, the
/// player still stands at the door.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SeamWait {
    pub(super) seam: u16,
    pub(super) opened: Instant,
    /// Since when every evaluation read the load unready; `None` while one read
    /// it ready last. Only an evaluation moves it.
    pub(super) loading_since: Option<Instant>,
    /// What held it at the last evaluation.
    pub(super) holders: Holders,
    pub(super) names: CrossingNames,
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
            loading_since: None,
            holders,
            names,
        };
        wait.read(prefetch, now);
        wait
    }

    /// An evaluation read the load as `prefetch`. Whether it has now been unready
    /// for as long as a wait may last.
    pub(super) fn read(&mut self, prefetch: PrefetchReading, now: Instant) -> bool {
        if prefetch != PrefetchReading::Loading {
            self.loading_since = None;
            return false;
        }
        let since = *self.loading_since.get_or_insert(now);
        now.duration_since(since) >= SETTLE_TIMEOUT
    }
}

#[cfg(test)]
#[path = "wait_tests.rs"]
mod tests;
