// How long a streamed run holds its level at entry: to play's own settled
// test, and no longer than play would wait once nothing more arrives.
// See: context/lib/boot_sequence.md §1, context/lib/rendering_pipeline.md §7.8

use std::time::Instant;

use thiserror::Error;

use crate::session::level_streaming::settle::SettleReport;
use crate::startup::settling::{SETTLE_TIMEOUT, SettleRelease, settle_decision, unsettled_units};

#[derive(Debug, Error, PartialEq, Eq)]
#[error(
    "the level never settled for its first view: nothing more became resident for {} s ({}); \
     capture.residency \"settled\" reads each view's resources without this wait",
    SETTLE_TIMEOUT.as_secs(),
    .report.describe()
)]
pub(super) struct EntryStalled {
    report: SettleReport,
}

/// Play reveals a level its timeout after entry, whatever is missing. No
/// player waits here, so the timeout runs from the last progress instead: a
/// slow machine still settles, and one that is stuck fails.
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

    /// Whether the entry has settled, by what a frame completed at `now`
    /// reported.
    pub(super) fn has_settled(
        &mut self,
        report: SettleReport,
        now: Instant,
    ) -> Result<bool, EntryStalled> {
        if let Some(unsettled) = unsettled_units(report)
            && self
                .fewest_unsettled
                .is_none_or(|fewest| unsettled < fewest)
        {
            self.fewest_unsettled = Some(unsettled);
            self.last_progress = now;
        }
        match settle_decision(report, now.duration_since(self.last_progress)) {
            Some(SettleRelease::Settled) => Ok(true),
            Some(SettleRelease::TimedOut(report)) => Err(EntryStalled { report }),
            None => Ok(false),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::session::level_streaming::settle::ResourceSettle;
    use crate::streaming::request::PerResource;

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
        let started = Instant::now();
        let mut hold = EntryHold::new(started);
        assert_eq!(hold.has_settled(unsettled(2), started), Ok(false));
        assert_eq!(hold.has_settled(unsettled(0), started), Ok(true));
    }

    #[test]
    fn entry_hold_outlasts_the_timeout_while_resources_arrive() {
        let mut now = Instant::now();
        let mut hold = EntryHold::new(now);
        for left in (1..5).rev() {
            now += BEFORE_TIMEOUT;
            assert_eq!(hold.has_settled(unsettled(left), now), Ok(false));
        }
    }

    // A count that rises and falls back is no progress, or a run whose pools
    // cannot hold the view would never end.
    #[test]
    fn entry_hold_without_progress_fails_naming_what_is_missing() {
        let started = Instant::now();
        let mut hold = EntryHold::new(started);
        assert_eq!(hold.has_settled(unsettled(3), started), Ok(false));
        assert_eq!(
            hold.has_settled(unsettled(5), started + BEFORE_TIMEOUT),
            Ok(false)
        );
        let error = hold
            .has_settled(unsettled(3), started + SETTLE_TIMEOUT)
            .expect_err("nothing arrived");
        assert_eq!(
            error,
            EntryStalled {
                report: unsettled(3)
            }
        );
        let message = error.to_string();
        for named in ["10 s", "SH 3 unsettled", "lightmap settled"] {
            assert!(message.contains(named), "{message}");
        }
    }

    #[test]
    fn entry_hold_never_asked_fails_at_the_timeout() {
        let started = Instant::now();
        let mut hold = EntryHold::new(started);
        let unasked = PerResource([ResourceSettle::NotAsked; 3]);
        assert_eq!(hold.has_settled(unasked, started), Ok(false));
        assert!(hold.has_settled(unasked, started + SETTLE_TIMEOUT).is_err());
    }
}
