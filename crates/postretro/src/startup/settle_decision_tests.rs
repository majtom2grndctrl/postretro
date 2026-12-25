// When a settle ends, and how short a report still is.
// See: context/lib/boot_sequence.md §1 (Settling)

use super::*;
use crate::streaming::request::PerResource;

const PENDING: SettleReport = PerResource([
    ResourceSettle::Unsettled(2),
    ResourceSettle::NotAsked,
    ResourceSettle::NotStreamed,
]);
const SETTLED: SettleReport = PerResource([
    ResourceSettle::Settled,
    ResourceSettle::NotStreamed,
    ResourceSettle::NotStreamed,
]);

const JUST_BEFORE: Duration = SETTLE_TIMEOUT.saturating_sub(Duration::from_millis(1));

#[test]
fn a_settled_set_releases_at_once() {
    assert_eq!(
        settle_decision(SETTLED, Duration::ZERO),
        Some(SettleRelease::Settled)
    );
}

#[test]
fn a_set_short_at_the_deadline_times_out_there_and_not_before() {
    assert_eq!(settle_decision(PENDING, JUST_BEFORE), None);
    assert_eq!(
        settle_decision(PENDING, SETTLE_TIMEOUT),
        Some(SettleRelease::TimedOut(PENDING))
    );
}

// A settle on the deadline frame is a settle, not a timeout.
#[test]
fn a_settle_on_the_deadline_frame_is_a_settle() {
    assert_eq!(
        settle_decision(SETTLED, SETTLE_TIMEOUT),
        Some(SettleRelease::Settled)
    );
}

#[test]
fn the_shortfall_is_unknown_until_every_stream_was_asked() {
    assert_eq!(unsettled_units(PENDING), None);
    assert_eq!(unsettled_units(SETTLED), Some(0));
    let both = PerResource([
        ResourceSettle::Unsettled(2),
        ResourceSettle::Settled,
        ResourceSettle::Unsettled(3),
    ]);
    assert_eq!(unsettled_units(both), Some(5));
}

// The one timeout warning names every resource, probes included.
#[test]
fn a_timeout_names_the_resources_that_were_short() {
    let probes_short = PerResource([
        ResourceSettle::Settled,
        ResourceSettle::NotStreamed,
        ResourceSettle::Unsettled(4),
    ]);
    assert_eq!(settle_decision(probes_short, JUST_BEFORE), None);
    let Some(SettleRelease::TimedOut(report)) = settle_decision(probes_short, SETTLE_TIMEOUT)
    else {
        panic!("probes hold the level to its deadline");
    };
    assert_eq!(
        report.describe(),
        "SH settled, lightmap not streamed, probe 4 unsettled"
    );
}
