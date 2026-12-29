//! The wait's clock over scripted instants.
//! See: context/lib/testing_guide.md

use std::time::Duration;

use super::PrefetchReading::{Failed, Loading, Ready};
use super::*;

const JUST_SHORT: Duration = SETTLE_TIMEOUT.saturating_sub(Duration::from_millis(1));

fn opened_as(prefetch: PrefetchReading, now: Instant) -> SeamWait {
    SeamWait::open(0, prefetch, Holders::new(), CrossingNames::default(), now)
}

#[test]
fn the_clock_runs_from_the_evaluation_that_opened_an_unready_wait() {
    let start = Instant::now();
    let mut wait = opened_as(Loading, start);
    assert_eq!(wait.loading_since, Some(start));
    assert!(!wait.read(Loading, start + JUST_SHORT));
    assert!(wait.read(Loading, start + SETTLE_TIMEOUT));
}

#[test]
fn a_ready_level_stops_the_clock_and_the_next_unready_stretch_starts_it_afresh() {
    let start = Instant::now();
    let mut wait = opened_as(Ready, start);
    assert_eq!(wait.loading_since, None, "opened on sight alone");
    // Long held by an eye, then its load starts again.
    let restarted = start + 5 * SETTLE_TIMEOUT;
    assert!(!wait.read(Ready, restarted - JUST_SHORT));
    assert!(!wait.read(Loading, restarted));
    assert!(!wait.read(Loading, restarted + JUST_SHORT));
    // Ready for one evaluation, a moment short of the end.
    assert!(!wait.read(Ready, restarted + JUST_SHORT));
    let again = restarted + SETTLE_TIMEOUT;
    assert!(!wait.read(Loading, again));
    assert!(!wait.read(Loading, again + JUST_SHORT));
    assert!(wait.read(Loading, again + SETTLE_TIMEOUT));
}

#[test]
fn a_load_that_cannot_be_had_needs_no_clock() {
    let start = Instant::now();
    let mut wait = opened_as(Loading, start);
    assert!(!wait.read(Failed, start + 2 * SETTLE_TIMEOUT));
}
