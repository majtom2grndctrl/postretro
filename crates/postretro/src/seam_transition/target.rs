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
        let watches = |seam: u16| {
            let window = windows.record_for(usize::from(seam));
            window.is_some_and(|window| self.eye_cells.any_in(&window.window_cells))
        };
        let need_released = self.seam_transition.need_released;
        let loads = |seam: u16| {
            let held = self.seam_transition.prefetch.as_ref();
            held.is_some_and(|held| held.seam == seam)
        };
        let need_released = need_released.filter(|&seam| loads(seam) || watches(seam));
        let occupied: Vec<u16> = windows
            .records
            .iter()
            .filter(|record| self.eye_cells.any_in(&record.region_cells))
            .filter_map(|record| u16::try_from(record.seam_index).ok())
            .collect();
        let transition = &mut self.seam_transition;
        transition.need_released = need_released;
        let current = transition.loaded_for().or(transition.target);
        let waiting = transition.waiting_seam();
        let queued = transition.queued.map(|swap| swap.seam);
        let failed: Vec<u16> = transition.failed.iter().map(|failed| failed.seam).collect();
        transition.target = pick_target(&TargetFacts {
            current,
            current_waits_or_queued: current.is_some() && (waiting == current || queued == current),
            occupied: &occupied,
            waiting_elsewhere: waiting.filter(|_| waiting != current),
            failed: &failed,
        });
    }
}

#[cfg(test)]
#[path = "target_tests.rs"]
mod tests;
