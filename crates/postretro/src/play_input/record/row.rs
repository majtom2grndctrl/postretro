// One frame of a windowed run's record, and what kind of frame it was.
// See: context/lib/development_guide.md §6.4

use std::time::{Duration, Instant};

use serde::Serialize;

/// How far the load beside the running level is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum LoadPhase {
    /// Asked for; nothing runs yet.
    Queued,
    /// Reading, preparing and uploading.
    Loading,
    /// Its level is held, and streams what its first frame needs.
    Settling,
    /// Whole: the swap waits on the players alone.
    Held,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum FrameKind {
    Ordinary,
    /// A load beside the level, by its phase.
    Queued,
    Loading,
    Settling,
    Held,
    /// It left one level and drew the next.
    Swap,
    /// It committed some of the rest of the level entered.
    Stepper,
    /// It committed the last of it.
    LastStepper,
    /// The first frame with the level whole.
    FirstAfter,
    /// Not in play when it began or ended: a level behind a loading screen.
    LoadingScreen,
}

/// The swap under way as a frame began and as it ended, by its load.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct SwapSeen {
    pub(super) before: Option<u64>,
    pub(super) after: Option<u64>,
}

impl FrameKind {
    /// A swap names the frame ahead of any load beside it: the level entered may
    /// load the one it came from while its own commit still runs.
    pub(super) fn of(
        swap: SwapSeen,
        load: Option<LoadPhase>,
        last: Option<FrameKind>,
        in_play: bool,
    ) -> Self {
        if !in_play {
            return Self::LoadingScreen;
        }
        match (swap.before, swap.after) {
            (before, Some(_)) if before != swap.after => Self::Swap,
            (_, Some(_)) => Self::Stepper,
            (Some(_), None) => Self::LastStepper,
            (None, None) if last == Some(Self::LastStepper) => Self::FirstAfter,
            (None, None) => match load {
                None => Self::Ordinary,
                Some(LoadPhase::Queued) => Self::Queued,
                Some(LoadPhase::Loading) => Self::Loading,
                Some(LoadPhase::Settling) => Self::Settling,
                Some(LoadPhase::Held) => Self::Held,
            },
        }
    }
}

/// What the frame thread knows of a frame as it ends. Of fixed size: handing it
/// over allocates nothing.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub(super) struct FrameRow {
    pub(super) frame: u64,
    /// From the record's first frame.
    pub(super) at_ms: f64,
    pub(super) kind: FrameKind,
    pub(super) load: Option<LoadPhase>,
    /// Fixed ticks run.
    pub(super) ticks: u32,
    pub(super) presented: bool,
    /// From the last present to this one, both as the CPU handed them over.
    pub(super) interval_ms: Option<f64>,
    /// The frame's CPU time without what it waited for the display. Absent
    /// behind a loading screen, which times no wait.
    pub(super) work_ms: Option<f64>,
    /// What it waited for the display: the next two together.
    pub(super) wait_ms: Option<f64>,
    /// For a surface to draw to, and from when on the record's clock.
    pub(super) acquire_ms: Option<f64>,
    pub(super) acquire_at_ms: Option<f64>,
    /// In the present, and from when.
    pub(super) present_ms: Option<f64>,
    pub(super) present_at_ms: Option<f64>,
    /// SH rows composed for the running level, and for the level held beside it.
    pub(super) rows_composed: Option<u64>,
    pub(super) held_rows_composed: Option<u64>,
    pub(super) lights_promoted: u32,
}

/// `at` on a clock that began at `first`: below zero for what came before.
pub(super) fn ms_from(first: Instant, at: Instant) -> f64 {
    match at.checked_duration_since(first) {
        Some(after) => ms(after),
        None => -ms(first - at),
    }
}

pub(super) fn ms(time: Duration) -> f64 {
    time.as_nanos() as f64 / 1.0e6
}
