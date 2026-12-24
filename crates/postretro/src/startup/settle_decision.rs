//! When a level entry's settle ends: its settle set resident, or its timeout.
//! See: context/lib/boot_sequence.md §1 (Settling)

use std::time::Duration;

use crate::session::level_streaming::settle::{ResourceSettle, SettleReport};

/// How long a level entry waits for its settle set before it commits with
/// each resource's miss fallback.
pub(crate) const SETTLE_TIMEOUT: Duration = Duration::from_secs(10);

/// Why a settle ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettleRelease {
    Settled,
    TimedOut(SettleReport),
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

/// How much of the settle set is still missing; `None` while a streamed
/// resource has not yet been asked.
pub(super) fn unsettled_units(report: SettleReport) -> Option<usize> {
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

#[cfg(test)]
#[path = "settle_decision_tests.rs"]
mod tests;
