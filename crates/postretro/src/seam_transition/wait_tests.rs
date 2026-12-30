//! The wait's clock over scripted instants.
//! See: context/lib/testing_guide.md

use std::time::Duration;

use super::PrefetchReading::{Failed, Loading, Ready};
use super::*;

const JUST_SHORT: Duration = SETTLE_TIMEOUT.saturating_sub(Duration::from_millis(1));

fn opened_as(prefetch: PrefetchReading, now: Instant) -> SeamWait {
    SeamWait::open(0, prefetch, Holders::new(), CrossingNames::default(), now)
}

/// Read `wait`'s load unready from `from` to `until`, in frames as long as the
/// clock counts whole. Whether the last one found it expired, and none before.
fn unready(wait: &mut SeamWait, from: Instant, until: Instant) -> bool {
    let mut now = from;
    while now < until {
        now = until.min(now + MAX_ACCUMULATOR);
        let expired = wait.read(Loading, now);
        assert!(!expired || now == until, "expired {:?} early", until - now);
        if now == until {
            return expired;
        }
    }
    false
}

#[test]
fn the_clock_runs_from_the_evaluation_that_opened_an_unready_wait() {
    let start = Instant::now();
    let mut wait = opened_as(Loading, start);
    let opened = Unready {
        lasted: Duration::ZERO,
        read: start,
    };
    assert_eq!(wait.unready, Some(opened));
    assert!(!unready(&mut wait, start, start + JUST_SHORT));
    assert!(wait.read(Loading, start + SETTLE_TIMEOUT));
}

#[test]
fn a_ready_level_stops_the_clock_and_the_next_unready_stretch_starts_it_afresh() {
    let start = Instant::now();
    let mut wait = opened_as(Ready, start);
    assert_eq!(wait.unready, None, "opened on sight alone");
    // Long held by an eye, then its load starts again.
    let restarted = start + 5 * SETTLE_TIMEOUT;
    assert!(!wait.read(Ready, restarted - JUST_SHORT));
    assert!(!wait.read(Loading, restarted));
    assert!(!unready(&mut wait, restarted, restarted + JUST_SHORT));
    // Ready for one evaluation, a moment short of the end.
    assert!(!wait.read(Ready, restarted + JUST_SHORT));
    let again = restarted + SETTLE_TIMEOUT;
    assert!(!wait.read(Loading, again));
    assert!(!unready(&mut wait, again, again + JUST_SHORT));
    assert!(wait.read(Loading, again + SETTLE_TIMEOUT));
}

// A minute behind another window, however many times over.
#[test]
fn time_that_draws_no_frame_costs_the_wait_one_frame() {
    let start = Instant::now();
    let mut wait = opened_as(Loading, start);
    let mut now = start;
    for hidden in 1..10 {
        now += Duration::from_secs(60);
        assert!(!wait.read(Loading, now));
        let lasted = wait.unready.unwrap().lasted;
        assert_eq!(lasted, hidden * MAX_ACCUMULATOR);
    }
}

#[test]
fn a_load_that_cannot_be_had_needs_no_clock() {
    let start = Instant::now();
    let mut wait = opened_as(Loading, start);
    assert!(!unready(&mut wait, start, start + JUST_SHORT));
    assert!(!wait.read(Failed, start + SETTLE_TIMEOUT));
}
