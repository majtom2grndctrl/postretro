//! Display-only progress and cooperative admission state for instrumented bakes.
//! See: `context/lib/build_pipeline.md`.

use std::sync::Arc;

use crate::governor::Governor;
use crate::reporter::{StageProgress, UnitKind};

/// Shared state carried to an outermost bake work-item boundary: the admission
/// governor plus the stage's `StageProgress`. Every completion states its
/// kind (cached or fresh); a unit a stage completes without doing its work
/// advances cached.
#[derive(Clone, Debug)]
pub struct BakeControl {
    governor: Arc<Governor>,
    progress: StageProgress,
    /// Added to every total this control publishes: units an earlier bake
    /// of the same stage already published ([`BakeControl::continuing`]).
    total_offset: usize,
}

impl BakeControl {
    pub fn new(governor: Arc<Governor>, progress: &StageProgress) -> Self {
        Self {
            governor,
            progress: progress.clone(),
            total_offset: 0,
        }
    }

    /// A control for a second bake in a stage `progress` already counts:
    /// its totals add to the total published so far, so one stage reports
    /// two bakes in one unit count.
    pub fn continuing(governor: Arc<Governor>, progress: &StageProgress) -> Self {
        Self {
            total_offset: progress.total().unwrap_or(0),
            ..Self::new(governor, progress)
        }
    }

    /// Control used by compatibility entry points and unit tests that do not
    /// observe progress. It never throttles practical bake concurrency.
    pub fn unrestricted() -> Self {
        let progress = StageProgress::indeterminate();
        Self::new(Arc::new(Governor::new(usize::MAX, false)), &progress)
    }

    pub fn governor(&self) -> &Governor {
        &self.governor
    }

    pub fn publish_total(&self, total: usize) {
        self.progress
            .publish_total(self.total_offset.saturating_add(total));
    }

    pub fn advance(&self, kind: UnitKind, units: usize) {
        self.progress.advance(kind, units);
    }

    pub fn advance_cached(&self, units: usize) {
        self.progress.advance_cached(units);
    }

    pub fn advance_fresh(&self, units: usize) {
        self.progress.advance_fresh(units);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_updates_the_reporter_handles() {
        let progress = StageProgress::indeterminate();
        let control = BakeControl::new(Arc::new(Governor::new(1, false)), &progress);

        control.publish_total(7);
        control.advance_cached(2);
        control.advance_fresh(1);

        assert_eq!(progress.total(), Some(7));
        assert_eq!((progress.cached(), progress.fresh()), (2, 1));
        assert_eq!(progress.completed(), 3);
    }

    #[test]
    fn a_continuing_control_adds_its_total_to_the_stage_so_far() {
        let progress = StageProgress::indeterminate();
        let governor = Arc::new(Governor::new(1, false));
        let first = BakeControl::new(Arc::clone(&governor), &progress);
        first.publish_total(3);
        first.advance_fresh(3);
        let second = BakeControl::continuing(governor, &progress);
        second.publish_total(2);
        second.advance_cached(2);

        let counts = progress.counts();
        assert_eq!((counts.cached, counts.fresh, counts.total), (2, 3, Some(5)));
    }

    #[test]
    fn control_can_publish_zero_work() {
        let progress = StageProgress::indeterminate();
        let control = BakeControl::new(Arc::new(Governor::new(1, false)), &progress);

        control.publish_total(0);

        assert_eq!(progress.total(), Some(0));
    }
}
