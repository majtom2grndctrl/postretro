//! One load's settle hold: the timer its checked bundle settles under, the pose
//! it settles toward and the release its frames decide. It lives in the load,
//! so a cancel ends it.
//! See: context/lib/boot_sequence.md §1 (Settling)

use std::time::{Duration, Instant};

use crate::App;
use crate::render::LevelSetId;
use crate::session::level_streaming::LevelStreaming;
use crate::session::level_streaming::settle::{SettleReport, SettleSetSize};
use crate::startup::presented_pose::PresentedPose;
use crate::startup::settle_decision::{
    SETTLE_TIMEOUT, SettleRelease, settle_decision, unsettled_units,
};
use crate::startup::settle_log::{SettleLog, SettleSummary};

#[derive(Debug)]
pub(crate) struct SettleHold {
    /// When the commit's checks passed: the timeout runs from here.
    started: Instant,
    /// Decided on the previous held frame, which painted the bar full; the
    /// next redraw, after its request drain, commits.
    release: Option<SettleRelease>,
    /// From the start to the latest decision.
    held: Duration,
    /// The pose the latest held frame streamed toward.
    pub(super) pose: Option<PresentedPose>,
    /// What the per-entry `[Settling]` line reports.
    pub(super) log: SettleLog,
}

impl SettleHold {
    pub(crate) fn new(started: Instant) -> Self {
        Self {
            started,
            release: None,
            held: Duration::ZERO,
            pose: None,
            log: SettleLog::default(),
        }
    }

    #[cfg(test)]
    pub(crate) fn started(&self) -> Instant {
        self.started
    }

    pub(crate) fn release(&self) -> Option<SettleRelease> {
        self.release
    }

    fn decide(&mut self, report: SettleReport, now: Instant) {
        self.held = now.duration_since(self.started);
        self.release = settle_decision(report, self.held);
    }

    /// End the hold at its commit: whether it timed out, and the entry's
    /// record. A commit no frame decided, which only a caller of a load beside
    /// a running level makes, ends as `report` stands at `now`. Warns when
    /// anything was still missing.
    pub(super) fn end(self, report: SettleReport, now: Instant) -> (bool, SettleSummary) {
        let (short, held) = match self.release {
            Some(SettleRelease::Settled) => (None, self.held),
            Some(SettleRelease::TimedOut(report)) => (Some(report), self.held),
            None => (
                (!report.settled()).then_some(report),
                now.duration_since(self.started),
            ),
        };
        if let Some(report) = short {
            log::warn!(
                "[Loader] committing the level {:.1} s into its {} s settle timeout, with its \
                 miss fallback: {}",
                held.as_secs_f64(),
                SETTLE_TIMEOUT.as_secs(),
                report.describe(),
            );
        }
        (short.is_some(), self.log.finish(short.is_some(), held))
    }
}

impl App {
    /// The streaming state of the level the player is in.
    pub(crate) fn running_level_streaming(&self) -> Option<&LevelStreaming> {
        self.session.as_ref()?.streaming.running()
    }

    /// The settle check and settle-set size of the load streaming into `set`,
    /// as its sessions answer them now. A level with no such load streams
    /// nothing, so it is settled.
    pub(crate) fn settle_answer(&self, set: Option<LevelSetId>) -> (SettleReport, SettleSetSize) {
        let load = set
            .zip(self.session.as_ref())
            .and_then(|(set, session)| session.streaming.load(set));
        (
            SettleReport::of(load),
            load.map(LevelStreaming::settle_set_size)
                .unwrap_or_default(),
        )
    }

    /// Whether the held bundle's settle ended on an earlier frame.
    pub(super) fn settle_release_decided(&self) -> bool {
        self.level_loads
            .settle_hold()
            .is_some_and(|hold| hold.release().is_some())
    }

    /// Decide this frame's release and move the bar, never down: the settle
    /// set's shortfall credits the load's settling phase, and a release
    /// (settled or timed out) fills the bar.
    pub(in crate::startup) fn advance_settle(&mut self, report: SettleReport, now: Instant) {
        let Some(hold) = self.level_loads.settle_hold_mut() else {
            return;
        };
        hold.decide(report, now);
        let released = hold.release.is_some();
        self.credit_settle_progress(unsettled_units(report), released);
    }
}

#[cfg(test)]
#[path = "settle_hold_tests.rs"]
mod tests;
