//! Display-only progress counters for one quantifiable stage: cached and
//! fresh units against a total that may arrive late or rise mid-stage.
//! See: `context/lib/build_pipeline.md` §Progress reporting, controls, and logging

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// How this build produced a completed unit. There is no third kind: every
/// unit a stage completes is exactly one of these.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnitKind {
    /// Served from cache, re-evaluated from records, patched without a
    /// re-trace, or proven to need no work.
    Cached,
    /// Computed by this build: traced, where the unit's work traces;
    /// otherwise run rather than read or replayed.
    Fresh,
}

/// One reading of a stage's counters. `total` is `None` until the stage
/// publishes one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProgressCounts {
    pub cached: usize,
    pub fresh: usize,
    pub total: Option<usize>,
}

impl ProgressCounts {
    /// Units completed, of either kind.
    pub fn done(&self) -> usize {
        self.cached.saturating_add(self.fresh)
    }

    /// Units not yet completed, once a total is published.
    pub fn pending(&self) -> Option<usize> {
        self.total.map(|total| total.saturating_sub(self.done()))
    }

    /// Whether a published, non-empty total completed with nothing fresh.
    pub fn fully_cached(&self) -> bool {
        self.total.is_some_and(|total| total > 0) && self.fresh == 0 && self.pending() == Some(0)
    }
}

#[derive(Debug, Default)]
struct Counters {
    cached: AtomicUsize,
    fresh: AtomicUsize,
    total: AtomicUsize,
    total_published: AtomicBool,
}

/// Shared, display-only progress state for one quantifiable stage.
///
/// Publication is tracked separately from the value, so a late-published zero
/// means a present stage completed without work rather than indeterminate.
/// A total may be published late and re-published (raised) mid-stage; at
/// stage end cached plus fresh equals the last published total
/// ([`StageProgress::settle`]).
#[derive(Clone, Debug)]
pub struct StageProgress {
    counters: Arc<Counters>,
}

impl StageProgress {
    pub fn indeterminate() -> Self {
        Self {
            counters: Arc::new(Counters::default()),
        }
    }

    pub fn with_total(total: usize) -> Self {
        let progress = Self::indeterminate();
        progress.publish_total(total);
        progress
    }

    pub fn publish_total(&self, total: usize) {
        self.counters.total.store(total, Ordering::Release);
        self.counters.total_published.store(true, Ordering::Release);
    }

    pub fn advance(&self, kind: UnitKind, units: usize) {
        let counter = match kind {
            UnitKind::Cached => &self.counters.cached,
            UnitKind::Fresh => &self.counters.fresh,
        };
        counter.fetch_add(units, Ordering::Relaxed);
    }

    pub fn advance_cached(&self, units: usize) {
        self.advance(UnitKind::Cached, units);
    }

    pub fn advance_fresh(&self, units: usize) {
        self.advance(UnitKind::Fresh, units);
    }

    pub fn cached(&self) -> usize {
        self.counters.cached.load(Ordering::Relaxed)
    }

    pub fn fresh(&self) -> usize {
        self.counters.fresh.load(Ordering::Relaxed)
    }

    /// Units completed, of either kind.
    pub fn completed(&self) -> usize {
        self.cached().saturating_add(self.fresh())
    }

    pub fn total(&self) -> Option<usize> {
        if self.counters.total_published.load(Ordering::Acquire) {
            Some(self.counters.total.load(Ordering::Acquire))
        } else {
            None
        }
    }

    pub fn counts(&self) -> ProgressCounts {
        let total = self.total();
        ProgressCounts {
            cached: self.cached(),
            fresh: self.fresh(),
            total,
        }
    }

    /// The stage's final counts, checked against its contract: with a
    /// published total, cached plus fresh equals it. A mismatch is a
    /// debug assertion, and in release an error naming the stage; progress
    /// is display-only, so it never fails the build.
    pub fn settle(&self, stage: &str) -> ProgressCounts {
        let counts = self.counts();
        if let Err(message) = check_balanced(stage, counts) {
            debug_assert!(false, "{message}");
            log::error!("{message}");
        }
        counts
    }
}

/// `Err` names the stage and its counts when a published total and the
/// completed units disagree.
fn check_balanced(stage: &str, counts: ProgressCounts) -> Result<(), String> {
    match counts.total {
        Some(total) if counts.done() != total => Err(format!(
            "[Progress] {stage}: {} cached + {} fresh units at stage end, but its total is {total}",
            counts.cached, counts.fresh
        )),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settled(progress: &StageProgress) -> ProgressCounts {
        let counts = progress.counts();
        check_balanced("test", counts).expect("balanced at stage end");
        counts
    }

    #[test]
    fn an_all_hit_stage_counts_every_unit_cached() {
        let progress = StageProgress::with_total(4);
        for _ in 0..4 {
            progress.advance_cached(1);
        }
        let counts = settled(&progress);
        assert_eq!((counts.cached, counts.fresh), (4, 0));
        assert!(counts.fully_cached());
    }

    #[test]
    fn an_all_fresh_stage_counts_every_unit_fresh() {
        let progress = StageProgress::with_total(3);
        progress.advance_fresh(2);
        progress.advance(UnitKind::Fresh, 1);
        let counts = settled(&progress);
        assert_eq!((counts.cached, counts.fresh), (0, 3));
        assert!(!counts.fully_cached());
    }

    #[test]
    fn a_mixed_stage_lands_each_unit_in_exactly_one_kind() {
        let progress = StageProgress::with_total(10);
        for unit in 0..10 {
            let kind = if unit % 3 == 0 {
                UnitKind::Fresh
            } else {
                UnitKind::Cached
            };
            progress.advance(kind, 1);
        }
        let counts = settled(&progress);
        assert_eq!((counts.cached, counts.fresh), (6, 4));
        assert_eq!(counts.done(), 10);
    }

    #[test]
    fn a_whole_stage_hit_advances_its_full_total_cached_at_once() {
        let progress = StageProgress::indeterminate();
        progress.publish_total(1_000);
        progress.advance_cached(1_000);
        let counts = settled(&progress);
        assert_eq!(counts.cached, 1_000);
        assert!(counts.fully_cached());
        assert_eq!(counts.pending(), Some(0));
    }

    #[test]
    fn a_zero_unit_stage_is_complete_and_not_fully_cached() {
        let progress = StageProgress::with_total(0);
        let counts = settled(&progress);
        assert_eq!(counts.total, Some(0));
        assert_eq!(counts.pending(), Some(0));
        assert!(!counts.fully_cached(), "nothing to serve is not a hit");
    }

    #[test]
    fn a_late_total_keeps_units_completed_before_it() {
        let progress = StageProgress::indeterminate();
        progress.advance_cached(2);
        progress.advance_fresh(1);
        assert_eq!(progress.total(), None);
        assert_eq!(progress.counts().pending(), None);
        progress.publish_total(8);
        assert_eq!(progress.counts().pending(), Some(5));
        progress.advance_fresh(5);
        let counts = settled(&progress);
        assert_eq!((counts.cached, counts.fresh, counts.total), (2, 6, Some(8)));
    }

    #[test]
    fn a_total_raised_mid_stage_balances_against_the_last_one() {
        let progress = StageProgress::with_total(4);
        progress.advance_cached(4);
        assert!(check_balanced("test", progress.counts()).is_ok());
        progress.publish_total(7);
        assert!(check_balanced("test", progress.counts()).is_err());
        progress.advance_fresh(3);
        let counts = settled(&progress);
        assert_eq!((counts.cached, counts.fresh, counts.total), (4, 3, Some(7)));
    }

    #[test]
    fn an_unbalanced_stage_end_names_the_stage_and_its_counts() {
        let progress = StageProgress::with_total(5);
        progress.advance_cached(1);
        progress.advance_fresh(1);
        let error = check_balanced("Lightmap Bake", progress.counts()).unwrap_err();
        assert!(error.contains("Lightmap Bake"), "{error}");
        assert!(error.contains("1 cached + 1 fresh"), "{error}");
        assert!(error.contains("total is 5"), "{error}");
    }

    #[test]
    fn an_unpublished_total_settles_with_null_counts() {
        let progress = StageProgress::indeterminate();
        progress.advance_fresh(3);
        let counts = settled(&progress);
        assert_eq!(counts.total, None);
        assert_eq!(counts.pending(), None);
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "at stage end")]
    fn settle_asserts_in_debug_builds() {
        let progress = StageProgress::with_total(2);
        progress.advance_fresh(1);
        progress.settle("test");
    }
}
