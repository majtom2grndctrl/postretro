//! The build's per-stage unit counts: each stage's progress settled as it
//! finishes, and the final counts handed to the Build Summary.
//! See: `context/lib/build_pipeline.md` §Progress reporting, controls, and logging

use std::sync::{Arc, Mutex};

use super::{BuildSummary, ProgressCounts, Reporter, StageProgress};
use crate::pipeline::StageId;

#[derive(Default)]
struct Ledger {
    /// Each stage's declared progress, until it finishes.
    declared: Vec<(StageId, StageProgress)>,
    /// Each finished stage's settled counts, in finish order.
    settled: Vec<(StageId, ProgressCounts)>,
}

/// Wraps the build's reporter: records each stage's declared progress,
/// settles it when the stage finishes or skips (cached plus fresh equals
/// the last published total, [`StageProgress::settle`]), and fills the
/// Build Summary's counts at finalize. A stage that declared no progress
/// settles with null counts. Every call is forwarded unchanged.
pub(crate) struct ProgressLedger {
    inner: Arc<dyn Reporter>,
    ledger: Mutex<Ledger>,
}

impl ProgressLedger {
    pub(crate) fn wrap(inner: Arc<dyn Reporter>) -> Arc<dyn Reporter> {
        Arc::new(Self {
            inner,
            ledger: Mutex::new(Ledger::default()),
        })
    }

    fn settle(&self, id: StageId) {
        let mut ledger = self.ledger.lock().unwrap_or_else(|p| p.into_inner());
        let counts = match ledger.declared.iter().position(|(known, _)| *known == id) {
            Some(index) => ledger.declared.remove(index).1.settle(id.label()),
            None => ProgressCounts::default(),
        };
        ledger.settled.push((id, counts));
    }
}

impl Reporter for ProgressLedger {
    fn begin_stage(&self, id: StageId) {
        self.inner.begin_stage(id);
    }

    fn begin_background_stage(&self, id: StageId) {
        self.inner.begin_background_stage(id);
    }

    fn declare_progress(&self, id: StageId, progress: StageProgress) {
        {
            let mut ledger = self.ledger.lock().unwrap_or_else(|p| p.into_inner());
            ledger.declared.retain(|(known, _)| *known != id);
            ledger.declared.push((id, progress.clone()));
        }
        self.inner.declare_progress(id, progress);
    }

    fn finish_stage(&self, id: StageId) {
        self.settle(id);
        self.inner.finish_stage(id);
    }

    fn skip_stage(&self, id: StageId) {
        self.settle(id);
        self.inner.skip_stage(id);
    }

    fn finalize(&self, mut summary: BuildSummary) {
        summary.stage_counts = self
            .ledger
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .settled
            .clone();
        self.inner.finalize(summary);
    }

    fn finalize_failure(&self) {
        self.inner.finalize_failure();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[derive(Default)]
    struct Keep(Mutex<Option<BuildSummary>>);

    impl Reporter for Keep {
        fn begin_stage(&self, _: StageId) {}
        fn declare_progress(&self, _: StageId, _: StageProgress) {}
        fn finish_stage(&self, _: StageId) {}
        fn skip_stage(&self, _: StageId) {}
        fn finalize(&self, summary: BuildSummary) {
            *self.0.lock().unwrap() = Some(summary);
        }
        fn finalize_failure(&self) {}
    }

    #[test]
    fn the_summary_carries_each_stage_s_settled_counts_and_null_without_a_total() {
        let inner = Arc::new(Keep::default());
        let ledger = ProgressLedger::wrap(inner.clone());
        let lightmap = StageProgress::with_total(3);
        ledger.begin_stage(StageId::LightmapBake);
        ledger.declare_progress(StageId::LightmapBake, lightmap.clone());
        lightmap.advance_cached(2);
        lightmap.advance_fresh(1);
        ledger.finish_stage(StageId::LightmapBake);
        ledger.begin_stage(StageId::NavMesh);
        ledger.skip_stage(StageId::NavMesh);
        ledger.finalize(BuildSummary::new(Vec::new(), Duration::ZERO, Vec::new()));

        let summary = inner.0.lock().unwrap().take().unwrap();
        assert_eq!(
            summary.stage_counts,
            [
                (
                    StageId::LightmapBake,
                    ProgressCounts {
                        cached: 2,
                        fresh: 1,
                        total: Some(3)
                    }
                ),
                (StageId::NavMesh, ProgressCounts::default()),
            ]
        );
    }
}
