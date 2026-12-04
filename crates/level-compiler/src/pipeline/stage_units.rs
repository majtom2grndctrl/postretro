// How a stage declares its progress units to the reporter.
// See: context/lib/build_pipeline.md §Progress reporting, controls, and logging

use crate::reporter::{Reporter, StageProgress, UnitKind};

use super::StageId;

/// Declare `id`'s progress, whose bake publishes its total and advances
/// its units, and return it.
pub(super) fn declare(reporter: &dyn Reporter, id: StageId) -> StageProgress {
    let progress = StageProgress::indeterminate();
    reporter.declare_progress(id, progress.clone());
    progress
}

/// A stage with no unit loop of its own counts its run as one unit:
/// cached when its whole-stage memo served it, fresh when it ran.
pub(super) fn whole_stage(reporter: &dyn Reporter, id: StageId, kind: UnitKind) {
    let progress = StageProgress::with_total(1);
    progress.advance(kind, 1);
    reporter.declare_progress(id, progress);
}

/// Declare a stage whose units are all known when it ends: `cached` and
/// `fresh` of their sum.
pub(super) fn settled(reporter: &dyn Reporter, id: StageId, cached: usize, fresh: usize) {
    let progress = StageProgress::with_total(cached + fresh);
    progress.advance_cached(cached);
    progress.advance_fresh(fresh);
    reporter.declare_progress(id, progress);
}

/// How the cache served a whole-stage memo: hit or ran.
pub(super) fn served(hit: bool) -> UnitKind {
    if hit {
        UnitKind::Cached
    } else {
        UnitKind::Fresh
    }
}

/// End a declared stage whose bake may have returned before publishing:
/// one that advanced nothing and published no total found no work, and
/// publishes zero units.
pub(super) fn close(progress: &StageProgress) {
    if progress.total().is_none() && progress.completed() == 0 {
        progress.publish_total(0);
    }
}
