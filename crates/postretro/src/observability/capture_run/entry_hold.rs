// How long a streamed run holds its level at entry: to play's own settled
// test, or until nothing more has arrived for as long as play would wait.
// See: context/lib/boot_sequence.md §1, context/lib/rendering_pipeline.md §7.8

use std::time::Instant;

use crate::session::level_streaming::settle::SettleReport;
use crate::startup::settle_decision::{
    SETTLE_TIMEOUT, SettleRelease, settle_decision, unsettled_units,
};

/// Play commits a level its timeout after entry, settled or not, because a
/// player is waiting. Nobody waits here and a capture machine can be slow, so
/// the timeout runs from the last progress instead: it ends only a hold that
/// has stopped getting anywhere.
pub(super) struct EntryHold {
    last_progress: Instant,
    fewest_unsettled: Option<usize>,
}

impl EntryHold {
    pub(super) fn new(started: Instant) -> Self {
        Self {
            last_progress: started,
            fewest_unsettled: None,
        }
    }

    /// Whether the run goes on to its first view, by what a frame completed
    /// at `now` reported. A hold that ends with something missing warns, as
    /// play's commit does, and goes on as play does.
    pub(super) fn is_over(&mut self, report: SettleReport, now: Instant) -> bool {
        if let Some(unsettled) = unsettled_units(report)
            && self
                .fewest_unsettled
                .is_none_or(|fewest| unsettled < fewest)
        {
            self.fewest_unsettled = Some(unsettled);
            self.last_progress = now;
        }
        let release = settle_decision(report, now.duration_since(self.last_progress));
        if let Some(SettleRelease::TimedOut(report)) = release {
            log::warn!(
                "[Capture] drawing the first view before its level settled: nothing more became \
                 resident for {} s ({})",
                SETTLE_TIMEOUT.as_secs(),
                report.describe(),
            );
        }
        release.is_some()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use log::Level;
    use postretro_test_log_capture::LogCapture;

    use super::*;
    use crate::session::level_streaming::settle::ResourceSettle;
    use crate::streaming::request::PerResource;

    const UNSETTLED: &str = "drawing the first view before its level settled";
    const BEFORE_TIMEOUT: Duration = Duration::from_secs(SETTLE_TIMEOUT.as_secs() - 1);

    fn unsettled(sh: usize) -> SettleReport {
        PerResource([
            ResourceSettle::of(Some(Some(sh))),
            ResourceSettle::Settled,
            ResourceSettle::NotStreamed,
        ])
    }

    #[test]
    fn entry_hold_settles_on_plays_own_answer() {
        let capture = LogCapture::start();
        let started = Instant::now();
        let mut hold = EntryHold::new(started);
        assert!(!hold.is_over(unsettled(2), started));
        assert!(hold.is_over(unsettled(0), started));
        capture.assert_not_logged(Level::Warn, UNSETTLED);
    }

    #[test]
    fn entry_hold_outlasts_the_timeout_while_resources_arrive() {
        let mut now = Instant::now();
        let mut hold = EntryHold::new(now);
        for left in (1..5).rev() {
            now += BEFORE_TIMEOUT;
            assert!(!hold.is_over(unsettled(left), now));
        }
    }

    // A count that rises and falls back is no progress, or a run whose pools
    // cannot hold the view would never go on.
    #[test]
    fn entry_hold_without_progress_goes_on_naming_what_is_missing() {
        let capture = LogCapture::start();
        let started = Instant::now();
        let mut hold = EntryHold::new(started);
        assert!(!hold.is_over(unsettled(3), started));
        assert!(!hold.is_over(unsettled(5), started + BEFORE_TIMEOUT));
        capture.assert_not_logged(Level::Warn, UNSETTLED);
        assert!(hold.is_over(unsettled(3), started + SETTLE_TIMEOUT));
        capture.assert_logged_once(Level::Warn, UNSETTLED);
        for named in ["10 s", "SH 3 unsettled", "lightmap settled"] {
            capture.assert_logged_once(Level::Warn, named);
        }
    }

    #[test]
    fn entry_hold_never_asked_goes_on_at_the_timeout() {
        let started = Instant::now();
        let mut hold = EntryHold::new(started);
        let unasked = PerResource([ResourceSettle::NotAsked; 3]);
        assert!(!hold.is_over(unasked, started));
        assert!(hold.is_over(unasked, started + SETTLE_TIMEOUT));
    }
}
