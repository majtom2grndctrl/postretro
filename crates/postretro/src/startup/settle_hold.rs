//! One level entry's settle hold: its timeout, the settle set it waits for, its
//! per-frame advance and the decision that releases it.
//! See: context/lib/boot_sequence.md §1 (Settling)

use std::time::{Duration, Instant};

use postretro_visibility::VisibleCells;

use crate::App;
use crate::app::world_less_frame::HeldLevelFrame;
use crate::session::level_streaming::LevelStreaming;
use crate::session::level_streaming::settle::{ResourceSettle, SettleReport, SettleSetSize};
use crate::startup::settle_log::SettleLog;

/// How long a level entry waits for its settle set before revealing with
/// each resource's miss fallback.
pub(crate) const SETTLE_TIMEOUT: Duration = Duration::from_secs(10);

/// Why a Settling stretch ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettleRelease {
    Settled,
    TimedOut(SettleReport),
}

/// One level entry's Settling stretch. Created fresh at install and dropped at
/// reveal, unload or suspend, so no entry inherits another's timer.
#[derive(Debug)]
pub(crate) struct SettleState {
    started: Instant,
    /// Decided on the previous Settling frame, which painted the bar full; the
    /// next redraw, after its request drain, reveals.
    pub(super) release: Option<SettleRelease>,
    /// Entry to the latest decision; at release, to the deciding frame.
    pub(super) hold: Duration,
    /// What the per-entry `[Settling]` line reports.
    pub(super) log: SettleLog,
    /// Line C's `settle_hold` was recorded, at the first release decided.
    pub(super) hold_marked: bool,
}

impl SettleState {
    pub(crate) fn new(started: Instant) -> Self {
        Self {
            started,
            release: None,
            hold: Duration::ZERO,
            log: SettleLog::default(),
            hold_marked: false,
        }
    }
}

/// Settles first, so a set that completes on the deadline frame releases
/// without a warning.
pub(crate) fn settle_decision(report: SettleReport, elapsed: Duration) -> Option<SettleRelease> {
    if report.settled() {
        Some(SettleRelease::Settled)
    } else if elapsed >= SETTLE_TIMEOUT {
        Some(SettleRelease::TimedOut(report))
    } else {
        None
    }
}

fn unsettled_units(report: SettleReport) -> Option<usize> {
    let units = |answer: ResourceSettle| match answer {
        ResourceSettle::NotStreamed | ResourceSettle::Settled => Some(0),
        ResourceSettle::NotAsked => None,
        ResourceSettle::Unsettled(count) => Some(count),
    };
    report
        .0
        .into_iter()
        .try_fold(0, |sum, answer| Some(sum + units(answer)?))
}

impl App {
    /// The streaming state of the level the player is in or entering.
    pub(crate) fn running_level_streaming(&self) -> Option<&LevelStreaming> {
        self.session.as_ref()?.streaming.running()
    }

    /// The held level's settle check and settle-set size, as its streaming
    /// sessions answer them now.
    pub(super) fn settle_answer(&self) -> (SettleReport, SettleSetSize) {
        let load = self.running_level_streaming();
        (
            SettleReport::of(load),
            load.map(LevelStreaming::settle_set_size)
                .unwrap_or_default(),
        )
    }

    /// What one held frame saw, for the entry's `[Settling]` line. `held` is
    /// `None` when the frame walked nothing.
    pub(super) fn observe_settle_frame(
        &mut self,
        held: Option<&HeldLevelFrame>,
        report: SettleReport,
        set: SettleSetSize,
    ) {
        // The plane the held pose's mirror drew, and the lightmap blocks
        // only it demands past the camera cell's baked set. A frame with
        // no held level frame walked nothing, so it leaves the last held
        // frame's values standing.
        let planar = held.map(|held| {
            let plane = self.planar_render.camera().map(|mirror| mirror.h);
            // The mirror's drawable cells: what its draw adds to the
            // drawn set, and so to lightmap demand. Its empty reach
            // demands no block.
            let mirror_cells: &[u32] = match self.planar_render.visible() {
                VisibleCells::Culled(cells) if self.planar_render.camera().is_some() => cells,
                _ => &[],
            };
            let mirror_only_blocks = self.running_level_streaming().and_then(|load| {
                load.mirror_only_lightmap_blocks(held.visible_cells(), mirror_cells)
            });
            (plane, mirror_only_blocks)
        });
        if let Some(settle) = self.settle.as_mut() {
            let path = held.map(|held| held.path());
            settle.log.observe_frame(path, report, set);
            if let Some((plane, mirror_only_blocks)) = planar {
                settle.log.observe_planar(plane, mirror_only_blocks);
            }
        }
    }

    /// Decide this frame's release and move the bar, never down: the settle
    /// set's shortfall credits the load's Settling phase, and a release
    /// (settled or timed out) fills the bar. The first release decided
    /// closes line C's `settle_hold`, as the `[Settling]` line's `hold_ms`
    /// ends at the deciding frame.
    pub(in crate::startup) fn advance_settle(&mut self, report: SettleReport, now: Instant) {
        let Some(settle) = self.settle.as_mut() else {
            return;
        };
        let elapsed = now.duration_since(settle.started);
        let release = settle_decision(report, elapsed);
        settle.release = release;
        settle.hold = elapsed;
        let close_hold = release.is_some() && !settle.hold_marked;
        settle.hold_marked |= close_hold;
        if close_hold {
            self.level_timings.record("settle_hold");
        }
        self.credit_settle_progress(unsettled_units(report), release.is_some());
    }
}

#[cfg(test)]
#[path = "settle_hold_tests.rs"]
mod tests;
