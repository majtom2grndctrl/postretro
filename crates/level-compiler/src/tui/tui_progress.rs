//! Terminal-free formatting and timing for the active stage's progress footer.
//! See: `context/lib/build_pipeline.md`.

use std::time::{Duration, Instant};

use super::StepState;
use crate::reporter::{FreshEta, ProgressCounts, SiCount};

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

const ETA_LABEL: &str = "Est. remaining";
const ETA_SHORT: &str = "ETA";

/// How much of the progress readout a width holds, richest first. Narrow
/// widths drop labels first, then counts, then percent; the bar goes last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Detail {
    /// Counts with their labels: `12.3k cached  870 fresh  of 13.1k  97%`.
    Labelled,
    /// Bare counts, cached/fresh/total: `12.3k/870/13.1k  97%`.
    Bare,
    /// The percent alone.
    Percent,
    /// No text; the bar alone.
    BarOnly,
    /// Nothing fits.
    Nothing,
}

/// Where the readout goes: the full layout's footer gives the counts two
/// rows and the ETA its own; the compact layout gives them one line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ReadoutShape {
    Footer,
    Line,
}

/// The readout's text rows at one width, and how much they hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ReadoutText {
    pub(super) lines: Vec<String>,
    pub(super) detail: Detail,
}

/// What the active step's readout says.
enum Subject {
    /// No published total yet.
    Working,
    /// A published total of zero: nothing to do, never a 100% bar.
    NothingToDo,
    Counts {
        cached: SiCount,
        fresh: SiCount,
        total: SiCount,
        percent: usize,
    },
}

fn subject(step: &StepState) -> Subject {
    let Some(counts) = step.progress.as_ref().map(|progress| progress.counts()) else {
        return Subject::Working;
    };
    match counts.total {
        None => Subject::Working,
        Some(0) => Subject::NothingToDo,
        Some(total) => Subject::Counts {
            cached: SiCount::of(counts.cached),
            fresh: SiCount::of(counts.fresh),
            total: SiCount::of(total),
            percent: counts.done().min(total).saturating_mul(100) / total,
        },
    }
}

/// The estimate's value, `4.1s`, or `--` with none.
fn eta_value(step: &StepState) -> String {
    step.remaining_estimate.remaining().map_or_else(
        || "--".to_owned(),
        |eta| format!("{:.1}s", eta.as_secs_f64()),
    )
}

/// Every form the readout can take, richest first.
fn candidates(step: &StepState, shape: ReadoutShape) -> Vec<(Detail, Vec<String>)> {
    let eta = eta_value(step);
    let long_eta = format!("{ETA_LABEL}  {eta}");
    let short_eta = format!("{ETA_SHORT} {eta}");
    match (subject(step), shape) {
        (Subject::NothingToDo, _) => vec![(Detail::Labelled, vec!["nothing to do".to_owned()])],
        (Subject::Working, ReadoutShape::Footer) => vec![
            (Detail::Labelled, vec!["working  --%".to_owned()]),
            (Detail::Percent, vec!["--%".to_owned()]),
        ],
        (Subject::Working, ReadoutShape::Line) => vec![
            (Detail::Labelled, vec![format!("working  --%  {long_eta}")]),
            (Detail::Labelled, vec![format!("working  --%  {short_eta}")]),
            (Detail::Labelled, vec!["working  --%".to_owned()]),
            (Detail::Percent, vec!["--%".to_owned()]),
        ],
        (
            Subject::Counts {
                cached,
                fresh,
                total,
                percent,
            },
            shape,
        ) => {
            let split = format!("{cached} cached  {fresh} fresh");
            let of = format!("of {total}  {percent}%");
            let bare = format!("{cached}/{fresh}/{total}  {percent}%");
            let percent = format!("{percent}%");
            match shape {
                ReadoutShape::Footer => vec![
                    (Detail::Labelled, vec![split, of]),
                    (Detail::Bare, vec![bare]),
                    (Detail::Percent, vec![percent]),
                ],
                ReadoutShape::Line => vec![
                    (Detail::Labelled, vec![format!("{split}  {of}  {long_eta}")]),
                    (
                        Detail::Labelled,
                        vec![format!("{split}  {of}  {short_eta}")],
                    ),
                    (Detail::Bare, vec![format!("{bare}  {short_eta}")]),
                    (Detail::Bare, vec![bare]),
                    (Detail::Percent, vec![percent]),
                ],
            }
        }
    }
}

/// The active step's readout at `width` cells: the richest form whose
/// every row fits. Counts read in SI ([`SiCount`]).
pub(super) fn readout_text(step: &StepState, width: usize, shape: ReadoutShape) -> ReadoutText {
    for (detail, lines) in candidates(step, shape) {
        if lines.iter().all(|line| line.chars().count() <= width) {
            return ReadoutText { lines, detail };
        }
    }
    let detail = if super::tui_bar::bar_fits(step, width) {
        Detail::BarOnly
    } else {
        Detail::Nothing
    };
    ReadoutText {
        lines: Vec::new(),
        detail,
    }
}

/// The full layout footer's estimate row at `width` cells: its label
/// shortens, then it goes. A stage with nothing to do has none.
pub(super) fn eta_text(step: &StepState, width: usize) -> Option<String> {
    if matches!(subject(step), Subject::NothingToDo) {
        return None;
    }
    let eta = eta_value(step);
    [format!("{ETA_LABEL}  {eta}"), format!("{ETA_SHORT} {eta}")]
        .into_iter()
        .find(|text| text.chars().count() <= width)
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

    fn eta(step: &StepState) -> String {
        eta_text(step, 40).expect("an estimate row fits 40 cells")
    }

    fn footer(step: &StepState) -> Vec<String> {
        readout_text(step, 40, ReadoutShape::Footer).lines
    }

    #[test]
    fn the_estimate_follows_the_fresh_rate_not_the_cached_burst() {
        let started = Instant::now();
        let progress = StageProgress::with_total(100);
        let mut step = step_with_progress(progress.clone(), started);
        // 90 hits land in the first second; then one fresh unit takes 2 s.
        progress.advance_cached(90);
        observe(&mut step, started + Duration::from_secs(1), NO_PAUSE);
        assert_eq!(eta(&step), "Est. remaining  --");
        progress.advance_fresh(1);
        observe(&mut step, started + Duration::from_secs(3), NO_PAUSE);
        // 9 pending at 2 s each.
        assert_eq!(eta(&step), "Est. remaining  18.0s");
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
        assert_eq!(eta(&step), "Est. remaining  2.0s");
    }

    #[test]
    fn an_all_cached_stage_shows_no_estimate() {
        let started = Instant::now();
        let progress = StageProgress::with_total(10);
        let mut step = step_with_progress(progress.clone(), started);
        progress.advance_cached(10);
        observe(&mut step, started + Duration::from_secs(1), NO_PAUSE);
        assert_eq!(footer(&step), ["10 cached  0 fresh", "of 10  100%"]);
        assert_eq!(eta(&step), "Est. remaining  --");
    }

    #[test]
    fn stalled_counter_keeps_estimated_remaining_frozen() {
        let started = Instant::now();
        let progress = StageProgress::with_total(10);
        progress.advance_fresh(5);
        let mut step = step_with_progress(progress, started);
        observe(&mut step, started + Duration::from_secs(10), NO_PAUSE);
        assert_eq!(eta(&step), "Est. remaining  10.0s");
        observe(&mut step, started + Duration::from_secs(40), NO_PAUSE);
        assert_eq!(eta(&step), "Est. remaining  10.0s");
    }

    #[test]
    fn indeterminate_progress_has_no_estimated_remaining() {
        let started = Instant::now();
        let progress = StageProgress::indeterminate();
        let mut step = step_with_progress(progress, started);
        observe(&mut step, started, NO_PAUSE);

        assert_eq!(footer(&step), ["working  --%"]);
        assert_eq!(eta(&step), "Est. remaining  --");
    }

    #[test]
    fn progress_is_indeterminate_until_late_total_arrives() {
        let progress = StageProgress::indeterminate();
        let step = step_with_progress(progress.clone(), Instant::now());
        assert_eq!(footer(&step), ["working  --%"]);
        progress.advance_fresh(2);
        progress.publish_total(8);
        assert_eq!(footer(&step), ["0 cached  2 fresh", "of 8  25%"]);
    }

    // A published zero total reads as nothing to do, never as 100%, and
    // carries no estimate.
    #[test]
    fn published_zero_work_reads_nothing_to_do_with_no_estimate() {
        let started = Instant::now();
        let progress = StageProgress::with_total(0);
        let mut step = step_with_progress(progress, started);
        observe(&mut step, started, NO_PAUSE);

        for shape in [ReadoutShape::Footer, ReadoutShape::Line] {
            assert_eq!(readout_text(&step, 40, shape).lines, ["nothing to do"]);
        }
        assert_eq!(eta_text(&step, 40), None);
    }

    // S3 in the TUI: counts read in SI.
    #[test]
    fn readout_counts_read_in_si() {
        let progress = StageProgress::with_total(1_000_000);
        progress.advance_cached(998_999);
        progress.advance_fresh(1);
        let step = step_with_progress(progress, Instant::now());
        assert_eq!(footer(&step), ["999k cached  1 fresh", "of 1.00M  99%"]);
        assert_eq!(
            readout_text(&step, 80, ReadoutShape::Line).lines,
            ["999k cached  1 fresh  of 1.00M  99%  Est. remaining  --"]
        );
    }

    // Narrow widths drop labels first, then counts, then percent; the bar
    // goes last. Each shape's detail only ever thins as the width shrinks,
    // and passes through every level.
    #[test]
    fn narrowing_drops_labels_then_counts_then_percent_then_the_bar() {
        // A finished stage, so the percent takes its widest form.
        let progress = StageProgress::with_total(13_100);
        progress.advance_cached(12_430);
        progress.advance_fresh(670);
        let step = step_with_progress(progress, Instant::now());
        for shape in [ReadoutShape::Footer, ReadoutShape::Line] {
            let mut seen = Vec::new();
            let mut last = Detail::Labelled;
            for width in (0..=80).rev() {
                let readout = readout_text(&step, width, shape);
                assert!(readout.detail >= last, "{shape:?} at {width}: {readout:?}");
                assert!(
                    readout
                        .lines
                        .iter()
                        .all(|line| line.chars().count() <= width)
                );
                if seen.last() != Some(&readout.detail) {
                    seen.push(readout.detail);
                }
                last = readout.detail;
            }
            assert_eq!(
                seen,
                [
                    Detail::Labelled,
                    Detail::Bare,
                    Detail::Percent,
                    Detail::BarOnly,
                    Detail::Nothing
                ],
                "{shape:?}"
            );
            assert_eq!(readout_text(&step, 3, shape).detail, Detail::BarOnly);
            assert_eq!(readout_text(&step, 2, shape).detail, Detail::Nothing);
        }
        for (width, lines) in [
            (27, vec!["12.4k cached  670 fresh", "of 13.1k  100%"]),
            (23, vec!["12.4k cached  670 fresh", "of 13.1k  100%"]),
            (22, vec!["12.4k/670/13.1k  100%"]),
            (20, vec!["100%"]),
            (3, vec![]),
        ] {
            assert_eq!(
                readout_text(&step, width, ReadoutShape::Footer).lines,
                lines,
                "footer at {width}"
            );
        }
        for (width, line) in [
            (
                80,
                "12.4k cached  670 fresh  of 13.1k  100%  Est. remaining  --",
            ),
            (50, "12.4k cached  670 fresh  of 13.1k  100%  ETA --"),
            (40, "12.4k/670/13.1k  100%  ETA --"),
            (21, "12.4k/670/13.1k  100%"),
            (20, "100%"),
        ] {
            assert_eq!(
                readout_text(&step, width, ReadoutShape::Line).lines,
                [line],
                "line at {width}"
            );
        }
    }
}
