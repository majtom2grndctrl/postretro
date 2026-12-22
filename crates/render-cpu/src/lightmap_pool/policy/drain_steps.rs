// What a drain's bounded steps took, and which of them a count stopped with work left.
// See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds), §12 (Camera-Route Playback)

use std::time::Instant;

use super::LightmapPoolModel;

/// The frame-thread steps whose work a drain bounds, or that spend the time
/// those steps share. The rest of a drain is its fixed work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrainStep {
    /// Pairs that waited out a level hold, seated whole: never cut.
    Waiters,
    /// The drain's other pairs: mandatory and visible, then band.
    Placement,
    /// Room held for changed targets, and retries of those without room.
    RoomHolding,
    /// A from-empty reset's old table entries, named for clearing.
    ResetClearing,
}

impl DrainStep {
    pub const COUNT: usize = 4;
    pub const ALL: [Self; Self::COUNT] = [
        Self::Waiters,
        Self::Placement,
        Self::RoomHolding,
        Self::ResetClearing,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Waiters => "waiters",
            Self::Placement => "placement",
            Self::RoomHolding => "room_holding",
            Self::ResetClearing => "reset_clearing",
        }
    }
}

/// One drain's steps, read after it planned; a held drain runs none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DrainSteps {
    /// Frame-thread nanoseconds, by [`DrainStep`]. Always timed: two clock
    /// reads a step that runs.
    pub ns: [u64; DrainStep::COUNT],
    /// A count stopped the step with work left for a later drain.
    pub at_ceiling: [bool; DrainStep::COUNT],
}

impl LightmapPoolModel {
    /// The last drain's steps.
    pub fn drain_steps(&self) -> DrainSteps {
        self.steps
    }

    /// Run `work` as part of `step`.
    pub(super) fn timed(&mut self, step: DrainStep, work: impl FnOnce(&mut Self)) {
        let started = Instant::now();
        work(self);
        let ns = u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX);
        let total = &mut self.steps.ns[step as usize];
        *total = total.saturating_add(ns);
    }

    /// `step` stopped at its count with work left.
    pub(super) fn note_ceiling(&mut self, step: DrainStep) {
        self.steps.at_ceiling[step as usize] = true;
    }
}
