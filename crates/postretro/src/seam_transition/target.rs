//! Which seam's next level should be loading beside the running one.
//! See: context/lib/entity_model.md §7e

use crate::App;
use crate::session::role_state::SessionRole;

/// One frame's facts. A seam is its record's index, so the lowest is first in
/// map order.
#[derive(Debug, Default)]
pub(crate) struct TargetFacts<'a> {
    /// The seam loaded for, or the one last targeted.
    pub(crate) current: Option<u16>,
    /// `current` has an open wait or a queued swap.
    pub(crate) current_waits_or_queued: bool,
    /// The seams with a player's eye in their region, in map order.
    pub(crate) occupied: &'a [u16],
    /// Another seam with an open wait, first in map order.
    pub(crate) waiting_elsewhere: Option<u16>,
    /// The seams whose load failed: none retries before a level change.
    pub(crate) failed: &'a [u16],
}

/// The seam to load for, the first rule that holds first.
pub(crate) fn pick_target(facts: &TargetFacts<'_>) -> Option<u16> {
    let current = facts.current;
    if current.is_some() && facts.current_waits_or_queued {
        return current;
    }
    if facts.waiting_elsewhere.is_some() {
        return facts.waiting_elsewhere;
    }
    if current.is_some_and(|current| facts.occupied.contains(&current)) {
        return current;
    }
    let mut open = facts.occupied.iter().copied();
    open.find(|seam| !facts.failed.contains(seam)).or(current)
}

impl App {
    /// Pick the seam to load for, from where every player's eye is this frame.
    /// Once a Running frame, ticks or none; the next redraw boundary dispatches
    /// it. A client picks none, and nor does a level played by nobody.
    pub(crate) fn pick_prefetch_target(&mut self) {
        if self.session_role() == SessionRole::Client || self.seam_stage.is_inert() {
            return;
        }
        let windows = self
            .level
            .as_ref()
            .and_then(|level| level.seam_windows.as_ref());
        let Some(windows) = windows else {
            return;
        };
        let occupied: Vec<u16> = windows
            .records
            .iter()
            .filter(|record| self.eye_cells.any_in(&record.region_cells))
            .filter_map(|record| u16::try_from(record.seam_index).ok())
            .collect();
        let transition = &self.seam_transition;
        self.seam_transition.target = pick_target(&TargetFacts {
            current: transition
                .prefetch
                .map(|prefetch| prefetch.seam)
                .or(transition.target),
            current_waits_or_queued: self.seam_pools.crosses(),
            occupied: &occupied,
            waiting_elsewhere: None,
            failed: &transition.failed,
        });
    }
}

#[cfg(test)]
#[path = "target_tests.rs"]
mod tests;
