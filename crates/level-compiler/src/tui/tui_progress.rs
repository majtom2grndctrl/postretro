//! Terminal-free formatting and timing for the active stage's progress footer.
//! See: `context/lib/build_pipeline.md`.

use std::time::{Duration, Instant};

use super::StepState;
use crate::reporter::{FreshEta, ProgressCounts};

/// The active step's remaining time, from its fresh-unit rate over
/// unpaused fresh time ([`FreshEta`]).
#[derive(Clone, Debug, Default)]
pub(super) struct RemainingEstimate {
    eta: Option<FreshEta>,
}

impl RemainingEstimate {
    /// Fold in the step's counts sampled at `now`, when the build had spent
    /// `paused` paused in all. The first sample starts the estimate at the
    /// step's `started`, taking the span before it (at most one render tick)
    /// as unpaused.
    pub(super) fn observe(
        &mut self,
        now: Instant,
        started: Instant,
        counts: ProgressCounts,
        paused: Duration,
    ) {
        self.eta
            .get_or_insert_with(|| FreshEta::start(started, paused))
            .observe(now, counts, paused);
    }

    fn remaining(&self) -> Option<Duration> {
        self.eta.as_ref().and_then(FreshEta::remaining)
    }
}

pub(super) fn progress_text(step: &StepState) -> (String, String) {
    const LABEL: &str = "Est. remaining";

    let Some(progress) = &step.progress else {
        return ("working".to_owned(), format!("{LABEL}  --"));
    };
    let Some(total) = progress.total() else {
        return ("working  --%".to_owned(), format!("{LABEL}  --"));
    };
    let done = progress.completed().min(total);
    let percent = done.saturating_mul(100).checked_div(total).unwrap_or(100);
    let remaining = step.remaining_estimate.remaining();
    (
        format!("{done}/{total}  {percent:>3}%"),
        remaining.map_or_else(
            || format!("{LABEL}  --"),
            |remaining| format!("{LABEL}  {:.1}s", remaining.as_secs_f64()),
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline::{StageDescriptor, StageId};
    use crate::reporter::StageProgress;

    const NO_PAUSE: Duration = Duration::ZERO;

    fn step_with_progress(progress: StageProgress, started: Instant) -> StepState {
        let mut step = StepState::new(StageDescriptor {
            id: StageId::DeltaShBake,
            label: StageId::DeltaShBake.label(),
            predicted_present: true,
        });
        step.progress = Some(progress);
        step.started = Some(started);
        step
    }

    fn observe(step: &mut StepState, at: Instant, paused: Duration) {
        let counts = step.progress.as_ref().unwrap().counts();
        let started = step.started.unwrap();
        step.remaining_estimate.observe(at, started, counts, paused);
    }

    #[test]
    fn the_estimate_follows_the_fresh_rate_not_the_cached_burst() {
        let started = Instant::now();
        let progress = StageProgress::with_total(100);
        let mut step = step_with_progress(progress.clone(), started);
        // 90 hits land in the first second; then one fresh unit takes 2 s.
        progress.advance_cached(90);
        observe(&mut step, started + Duration::from_secs(1), NO_PAUSE);
        assert_eq!(progress_text(&step).1, "Est. remaining  --");
        progress.advance_fresh(1);
        observe(&mut step, started + Duration::from_secs(3), NO_PAUSE);
        // 9 pending at 2 s each.
        assert_eq!(progress_text(&step).1, "Est. remaining  18.0s");
    }

    #[test]
    fn time_spent_paused_never_counts_as_fresh_time() {
        let started = Instant::now();
        let progress = StageProgress::with_total(4);
        let mut step = step_with_progress(progress.clone(), started);
        observe(&mut step, started, NO_PAUSE);
        progress.advance_fresh(2);
        // 12 s of wall time, 10 of them paused: 1 s per fresh unit.
        observe(
            &mut step,
            started + Duration::from_secs(12),
            Duration::from_secs(10),
        );
        assert_eq!(progress_text(&step).1, "Est. remaining  2.0s");
    }

    #[test]
    fn an_all_cached_stage_shows_no_estimate() {
        let started = Instant::now();
        let progress = StageProgress::with_total(10);
        let mut step = step_with_progress(progress.clone(), started);
        progress.advance_cached(10);
        observe(&mut step, started + Duration::from_secs(1), NO_PAUSE);
        assert_eq!(
            progress_text(&step),
            ("10/10  100%".to_owned(), "Est. remaining  --".to_owned())
        );
    }

    #[test]
    fn stalled_counter_keeps_estimated_remaining_frozen() {
        let started = Instant::now();
        let progress = StageProgress::with_total(10);
        progress.advance_fresh(5);
        let mut step = step_with_progress(progress, started);
        observe(&mut step, started + Duration::from_secs(10), NO_PAUSE);
        assert_eq!(progress_text(&step).1, "Est. remaining  10.0s");
        observe(&mut step, started + Duration::from_secs(40), NO_PAUSE);
        assert_eq!(progress_text(&step).1, "Est. remaining  10.0s");
    }

    #[test]
    fn indeterminate_progress_has_no_estimated_remaining() {
        let started = Instant::now();
        let progress = StageProgress::indeterminate();
        let mut step = step_with_progress(progress, started);
        observe(&mut step, started, NO_PAUSE);

        assert_eq!(
            progress_text(&step),
            ("working  --%".to_owned(), "Est. remaining  --".to_owned())
        );
    }

    #[test]
    fn progress_is_indeterminate_until_late_total_arrives() {
        let progress = StageProgress::indeterminate();
        let step = step_with_progress(progress.clone(), Instant::now());
        assert_eq!(progress_text(&step).0, "working  --%");
        progress.advance_fresh(2);
        progress.publish_total(8);
        assert_eq!(progress_text(&step).0, "2/8   25%");
    }

    #[test]
    fn published_zero_work_is_complete_with_no_estimate() {
        let started = Instant::now();
        let progress = StageProgress::with_total(0);
        let mut step = step_with_progress(progress, started);
        observe(&mut step, started, NO_PAUSE);

        assert_eq!(
            progress_text(&step),
            ("0/0  100%".to_owned(), "Est. remaining  --".to_owned())
        );
    }
}
