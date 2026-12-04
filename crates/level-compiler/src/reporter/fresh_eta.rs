//! A stage's remaining wall time, projected from its fresh-unit rate.
//! See: `context/lib/build_pipeline.md` §Progress reporting, controls, and logging

use std::time::{Duration, Instant};

use super::ProgressCounts;

/// One observation: when, how many units of each kind had landed, and how
/// long the build had spent paused by then.
#[derive(Clone, Copy, Debug)]
struct Sample {
    at: Instant,
    cached: usize,
    fresh: usize,
    paused: Duration,
}

/// Projects a stage's remaining time as pending units × the fresh-unit rate.
///
/// The observer samples the stage's counts with the time and the build's
/// paused time so far. Between two samples the *unpaused span* is the wall
/// time less the pause time accrued in it. That span is *fresh time* unless
/// only cached units landed in it (cached rose, fresh did not): such a span
/// served the cache. A span in which nothing landed is fresh time too, since
/// a unit in flight is fresh work (a cached unit costs a read, not a span).
/// The rate is fresh time ÷ fresh units, and the projection is
/// pending × rate, where pending is total − cached − fresh. Paused time never
/// counts, and with no fresh unit yet, an all-cached stage included, there is
/// no projection: no made-up number. The projection updates only when the
/// counts change, so a stalled stage keeps its last one rather than
/// counting down. It is pessimistic when later units hit, which an author
/// prefers to an estimate that grows.
#[derive(Clone, Debug)]
pub struct FreshEta {
    last: Sample,
    total: Option<usize>,
    fresh_time: Duration,
    projected: Option<Duration>,
}

impl FreshEta {
    /// Begin at the stage's start, before any unit lands, with the build's
    /// paused time at that moment.
    pub fn start(at: Instant, paused: Duration) -> Self {
        Self {
            last: Sample {
                at,
                cached: 0,
                fresh: 0,
                paused,
            },
            total: None,
            fresh_time: Duration::ZERO,
            projected: None,
        }
    }

    /// Fold in a sample taken at `at`, when the build had spent `paused`
    /// paused in all.
    pub fn observe(&mut self, at: Instant, counts: ProgressCounts, paused: Duration) {
        let span = at
            .saturating_duration_since(self.last.at)
            .saturating_sub(paused.saturating_sub(self.last.paused));
        let cached_rose = counts.cached > self.last.cached;
        let fresh_rose = counts.fresh > self.last.fresh;
        if !(cached_rose && !fresh_rose) {
            self.fresh_time += span;
        }
        let changed = cached_rose || fresh_rose || counts.total != self.total;
        self.last = Sample {
            at,
            cached: counts.cached,
            fresh: counts.fresh,
            paused,
        };
        self.total = counts.total;
        if changed {
            self.projected = self.project(counts);
        }
    }

    fn project(&self, counts: ProgressCounts) -> Option<Duration> {
        let pending = counts.pending()?;
        if counts.fresh == 0 {
            return None;
        }
        if pending == 0 {
            return Some(Duration::ZERO);
        }
        Some(
            self.fresh_time
                .mul_f64(pending as f64 / counts.fresh as f64),
        )
    }

    /// The projection as of the last change in counts.
    pub fn remaining(&self) -> Option<Duration> {
        self.projected
    }

    /// Unpaused time spent on fresh work so far.
    #[cfg(test)]
    pub fn fresh_time(&self) -> Duration {
        self.fresh_time
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts(cached: usize, fresh: usize, total: usize) -> ProgressCounts {
        ProgressCounts {
            cached,
            fresh,
            total: Some(total),
        }
    }

    const NO_PAUSE: Duration = Duration::ZERO;

    #[test]
    fn the_rate_comes_from_fresh_units_over_fresh_time() {
        let start = Instant::now();
        let mut eta = FreshEta::start(start, NO_PAUSE);
        // 2 fresh units in 4 s: 2 s each, 8 pending.
        eta.observe(start + Duration::from_secs(4), counts(0, 2, 10), NO_PAUSE);
        assert_eq!(eta.remaining(), Some(Duration::from_secs(16)));
    }

    #[test]
    fn a_span_that_only_served_the_cache_is_not_fresh_time() {
        let start = Instant::now();
        let mut eta = FreshEta::start(start, NO_PAUSE);
        // 900 hits in the first 10 s, then one fresh unit takes 2 s.
        eta.observe(
            start + Duration::from_secs(10),
            counts(900, 0, 1000),
            NO_PAUSE,
        );
        assert_eq!(eta.remaining(), None, "nothing fresh yet: no ETA");
        eta.observe(
            start + Duration::from_secs(12),
            counts(900, 1, 1000),
            NO_PAUSE,
        );
        assert_eq!(eta.fresh_time(), Duration::from_secs(2));
        // 99 pending at 2 s each, not at the hit-inflated whole-stage rate.
        assert_eq!(eta.remaining(), Some(Duration::from_secs(198)));
    }

    #[test]
    fn a_span_with_nothing_landed_counts_as_fresh_work_in_flight() {
        let start = Instant::now();
        let mut eta = FreshEta::start(start, NO_PAUSE);
        eta.observe(start + Duration::from_secs(3), counts(0, 0, 4), NO_PAUSE);
        eta.observe(start + Duration::from_secs(5), counts(0, 1, 4), NO_PAUSE);
        assert_eq!(eta.fresh_time(), Duration::from_secs(5));
        assert_eq!(eta.remaining(), Some(Duration::from_secs(15)));
    }

    #[test]
    fn paused_time_never_counts_as_fresh_time() {
        let start = Instant::now();
        let mut eta = FreshEta::start(start, Duration::from_secs(1));
        // 10 s of wall time, 6 of them paused: 4 s of fresh time for 2 units.
        eta.observe(
            start + Duration::from_secs(10),
            counts(0, 2, 4),
            Duration::from_secs(7),
        );
        assert_eq!(eta.fresh_time(), Duration::from_secs(4));
        assert_eq!(eta.remaining(), Some(Duration::from_secs(4)));
    }

    #[test]
    fn an_all_cached_stage_shows_no_eta_even_when_complete() {
        let start = Instant::now();
        let mut eta = FreshEta::start(start, NO_PAUSE);
        eta.observe(start + Duration::from_secs(1), counts(5, 0, 10), NO_PAUSE);
        assert_eq!(eta.remaining(), None);
        eta.observe(start + Duration::from_secs(2), counts(10, 0, 10), NO_PAUSE);
        assert_eq!(eta.remaining(), None);
    }

    #[test]
    fn a_stalled_stage_keeps_its_projection() {
        let start = Instant::now();
        let mut eta = FreshEta::start(start, NO_PAUSE);
        eta.observe(start + Duration::from_secs(5), counts(0, 5, 10), NO_PAUSE);
        assert_eq!(eta.remaining(), Some(Duration::from_secs(5)));
        eta.observe(start + Duration::from_secs(35), counts(0, 5, 10), NO_PAUSE);
        assert_eq!(eta.remaining(), Some(Duration::from_secs(5)));
        // The stall is fresh time once the next unit lands.
        eta.observe(start + Duration::from_secs(36), counts(0, 6, 10), NO_PAUSE);
        assert_eq!(eta.remaining(), Some(Duration::from_secs(24)));
    }

    #[test]
    fn no_total_means_no_projection_and_a_late_total_recalibrates() {
        let start = Instant::now();
        let mut eta = FreshEta::start(start, NO_PAUSE);
        let unpublished = ProgressCounts {
            cached: 0,
            fresh: 3,
            total: None,
        };
        eta.observe(start + Duration::from_secs(3), unpublished, NO_PAUSE);
        assert_eq!(eta.remaining(), None);
        eta.observe(start + Duration::from_secs(3), counts(0, 3, 6), NO_PAUSE);
        assert_eq!(eta.remaining(), Some(Duration::from_secs(3)));
    }
}
