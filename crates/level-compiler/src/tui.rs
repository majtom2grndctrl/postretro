//! TUI state model and the reporter that feeds compiler progress into it.
//! See: `context/lib/build_pipeline.md`.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::logger::{CapturedRecord, LogSink};
use crate::pipeline::{StageDescriptor, StageId};
use crate::reporter::{BuildSummary, Reporter, StageProgress};

mod tui_bar;
mod tui_config;
mod tui_controls;
mod tui_logs;
mod tui_progress;
mod tui_render;
mod tui_steps;
mod tui_terminal;
mod tui_theme;
mod tui_worker;

use tui_progress::RemainingEstimate;

pub(crate) use tui_config::{ConfigOutcome, run_config_screen};
pub(crate) use tui_worker::{run_tui, run_tui_after_config};

const MAX_LOG_RECORDS: usize = 500;
const ACTIVITY_FRAMES: [&str; 4] = [
    "\u{00b7}  ",
    "\u{00b7}\u{00b7} ",
    "\u{00b7}\u{00b7}\u{00b7}",
    "\u{00b7}\u{00b7} ",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StepStatus {
    Pending,
    Active,
    Done,
    Skipped,
    Failed,
}

#[derive(Clone, Debug)]
struct StepState {
    id: StageId,
    label: &'static str,
    status: StepStatus,
    progress: Option<StageProgress>,
    started: Option<Instant>,
    last_completed: usize,
    activity_index: usize,
    remaining_estimate: RemainingEstimate,
    // Monotonic order in which this step most recently became foreground.
    // Lets nested foreground stages temporarily take focus from outer stages.
    begin_seq: u64,
    // Background stages retain lifecycle and progress state without competing
    // for the single foreground marker and progress readout.
    background: bool,
}

impl StepState {
    fn new(descriptor: StageDescriptor) -> Self {
        Self {
            id: descriptor.id,
            label: descriptor.label,
            status: StepStatus::Pending,
            progress: None,
            started: None,
            last_completed: 0,
            activity_index: 0,
            remaining_estimate: RemainingEstimate::default(),
            begin_seq: 0,
            background: false,
        }
    }

    /// Whether the step published a zero total: it has nothing to do, and
    /// reads as skipped rather than as a full bar.
    fn nothing_to_do(&self) -> bool {
        self.progress
            .as_ref()
            .is_some_and(|progress| progress.total() == Some(0))
    }

    /// Whether every unit of the step's non-empty total was cached: a
    /// whole-stage hit, or every entry a hit.
    fn fully_cached(&self) -> bool {
        self.progress
            .as_ref()
            .is_some_and(|progress| progress.counts().fully_cached())
    }

    /// Sample the step's progress at `now`, when the build had spent
    /// `paused` paused in all.
    fn observe_liveness(&mut self, now: Instant, paused: Duration) {
        let Some(progress) = &self.progress else {
            return;
        };
        let counts = progress.counts();
        let completed = counts.done();
        if completed != self.last_completed {
            self.last_completed = completed;
            self.activity_index = (self.activity_index + 1) % ACTIVITY_FRAMES.len();
        }
        if let Some(started) = self.started {
            self.remaining_estimate
                .observe(now, started, counts, paused);
        }
    }
}

struct TuiState {
    steps: Vec<StepState>,
    logs: Vec<CapturedRecord>,
    log_revision: usize,
    log_scroll: LogScroll,
    /// Set by `finalize`; printed once the terminal is restored.
    final_summary: Option<BuildSummary>,
    next_begin_seq: u64,
}

#[derive(Default)]
struct LogScroll {
    lines_from_tail: usize,
    max_lines_from_tail: usize,
    page_size: usize,
    last_line_count: usize,
    last_revision: usize,
}

impl LogScroll {
    fn scroll(&mut self, action: LogScrollAction) {
        match action {
            LogScrollAction::PageUp => {
                self.lines_from_tail = self
                    .lines_from_tail
                    .saturating_add(self.page_size.max(1))
                    .min(self.max_lines_from_tail);
            }
            LogScrollAction::PageDown => {
                self.lines_from_tail = self.lines_from_tail.saturating_sub(self.page_size.max(1));
            }
            LogScrollAction::Home => self.lines_from_tail = self.max_lines_from_tail,
            LogScrollAction::End => self.lines_from_tail = 0,
        }
    }

    fn paragraph_offset(
        &mut self,
        line_count: usize,
        viewport_height: usize,
        revision: usize,
    ) -> u16 {
        let max_offset = line_count.saturating_sub(viewport_height);
        if self.lines_from_tail > 0 && revision != self.last_revision {
            self.lines_from_tail = self
                .lines_from_tail
                .saturating_add(line_count.saturating_sub(self.last_line_count));
        }
        self.lines_from_tail = self.lines_from_tail.min(max_offset);
        self.max_lines_from_tail = max_offset;
        self.page_size = viewport_height.max(1);
        self.last_line_count = line_count;
        self.last_revision = revision;

        max_offset
            .saturating_sub(self.lines_from_tail)
            .min(u16::MAX as usize) as u16
    }
}

#[derive(Clone, Copy)]
enum LogScrollAction {
    PageUp,
    PageDown,
    Home,
    End,
}

impl TuiState {
    fn new(planned: &[StageDescriptor]) -> Self {
        Self {
            steps: planned
                .iter()
                .copied()
                .filter(|stage| stage.predicted_present)
                .map(StepState::new)
                .collect(),
            logs: Vec::new(),
            log_revision: 0,
            log_scroll: LogScroll::default(),
            final_summary: None,
            next_begin_seq: 0,
        }
    }

    fn step_mut(&mut self, id: StageId) -> Option<&mut StepState> {
        self.steps.iter_mut().find(|step| step.id == id)
    }

    fn begin_step(&mut self, id: StageId) {
        self.begin_step_with_role(id, false);
    }

    fn begin_background_step(&mut self, id: StageId) {
        self.begin_step_with_role(id, true);
    }

    /// Mark a stage live and stamp it with the next begin sequence. Foreground
    /// stages compete for focus by sequence; background stages never do.
    fn begin_step_with_role(&mut self, id: StageId, background: bool) {
        let seq = self.next_begin_seq;
        let mut began_foreground = false;
        if let Some(step) = self.step_mut(id) {
            step.status = StepStatus::Active;
            step.started = Some(Instant::now());
            step.activity_index = 0;
            step.last_completed = 0;
            step.remaining_estimate = RemainingEstimate::default();
            step.background = background;
            if !background {
                step.begin_seq = seq;
                began_foreground = true;
            }
        }
        if began_foreground {
            self.next_begin_seq += 1;
        }
    }

    /// The foreground step the progress readout follows. A nested foreground
    /// stage temporarily takes focus from its still-open outer stage, while a
    /// background stage remains live without taking focus.
    fn active_index(&self) -> Option<usize> {
        self.steps
            .iter()
            .enumerate()
            .filter(|(_, step)| step.status == StepStatus::Active && !step.background)
            .max_by_key(|(_, step)| step.begin_seq)
            .map(|(index, _)| index)
    }

    fn append_logs(&mut self, records: Vec<CapturedRecord>) {
        self.logs.extend(records);
        let overflow = self.logs.len().saturating_sub(MAX_LOG_RECORDS);
        if overflow > 0 {
            self.logs.drain(..overflow);
        }
        self.log_revision = self.log_revision.wrapping_add(1);
    }
}

/// Reporter shared by the bake worker and the terminal render thread.
pub struct TuiReporter {
    state: Mutex<TuiState>,
    logs: LogSink,
    finalized: AtomicBool,
    summary_printed: AtomicBool,
}

impl TuiReporter {
    pub fn new(planned: &[StageDescriptor], logs: LogSink) -> Self {
        Self {
            state: Mutex::new(TuiState::new(planned)),
            logs,
            finalized: AtomicBool::new(false),
            summary_printed: AtomicBool::new(false),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, TuiState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn drain_logs(&self) {
        let records = self.logs.drain();
        if !records.is_empty() {
            self.lock().append_logs(records);
        }
    }

    fn print_final_summary(&self) {
        if self.summary_printed.swap(true, Ordering::AcqRel) {
            return;
        }
        self.drain_logs();
        let state = self.lock();
        if let Some(summary) = &state.final_summary {
            summary.print();
        }
        drop(state);

        self.logs.print_warning_summary();
    }
}

impl Reporter for TuiReporter {
    fn begin_stage(&self, id: StageId) {
        self.lock().begin_step(id);
    }

    fn begin_background_stage(&self, id: StageId) {
        self.lock().begin_background_step(id);
    }

    fn declare_progress(&self, id: StageId, progress: StageProgress) {
        if let Some(step) = self.lock().step_mut(id) {
            step.last_completed = progress.completed();
            step.remaining_estimate = RemainingEstimate::default();
            step.progress = Some(progress);
        }
    }

    fn finish_stage(&self, id: StageId) {
        if let Some(step) = self.lock().step_mut(id) {
            step.status = StepStatus::Done;
        }
        self.drain_logs();
    }

    fn skip_stage(&self, id: StageId) {
        if let Some(step) = self.lock().step_mut(id) {
            step.status = StepStatus::Skipped;
        }
        self.drain_logs();
    }

    fn finalize(&self, summary: BuildSummary) {
        if self.finalized.swap(true, Ordering::AcqRel) {
            return;
        }
        self.drain_logs();
        self.lock().final_summary = Some(summary);
    }

    fn finalize_failure(&self) {
        if self.finalized.swap(true, Ordering::AcqRel) {
            return;
        }
        self.drain_logs();
        let mut state = self.lock();
        // Resolve every still-Active step so none render as a live spinner
        // under a FAILED banner. Any Active stage -- the one that actually
        // failed, or an outer stage left open around it -- didn't complete,
        // so all of them are marked Failed rather than left spinning.
        for step in state.steps.iter_mut() {
            if step.status == StepStatus::Active {
                step.status = StepStatus::Failed;
            }
        }
        state.final_summary = None;
    }
}

impl Drop for TuiReporter {
    /// Backstop mirroring `PlainReporter`'s: if a panic or early return
    /// unwinds past `run_tui_session` without ever reaching `finalize` /
    /// `finalize_failure` + the worker's `print_final_summary()` call, make
    /// sure the warning tally still gets printed. `print_final_summary`
    /// self-guards on `summary_printed`, so this is a no-op on the normal
    /// path where the summary was already printed.
    fn drop(&mut self) {
        self.print_final_summary();
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn descriptor(id: StageId) -> StageDescriptor {
        StageDescriptor {
            id,
            label: id.label(),
            predicted_present: true,
        }
    }

    #[test]
    fn absent_predicted_stages_are_omitted() {
        let mut absent = descriptor(StageId::SdfAtlasBake);
        absent.predicted_present = false;
        let state = TuiState::new(&[descriptor(StageId::Parsing), absent]);
        assert_eq!(state.steps.len(), 1);
        assert_eq!(state.steps[0].id, StageId::Parsing);
    }

    #[test]
    fn reporter_tracks_active_done_and_skipped_steps() {
        let reporter = TuiReporter::new(
            &[
                descriptor(StageId::Parsing),
                descriptor(StageId::DataScript),
            ],
            LogSink::default(),
        );
        reporter.begin_stage(StageId::Parsing);
        reporter.finish_stage(StageId::Parsing);
        reporter.begin_stage(StageId::DataScript);
        reporter.skip_stage(StageId::DataScript);

        let state = reporter.lock();
        assert_eq!(state.steps[0].status, StepStatus::Done);
        assert_eq!(state.steps[1].status, StepStatus::Skipped);
    }

    #[test]
    fn active_readout_follows_the_most_recently_begun_overlapping_stage() {
        let reporter = TuiReporter::new(
            &[
                descriptor(StageId::EntityShadowLights),
                descriptor(StageId::DirectShDeltaBake),
            ],
            LogSink::default(),
        );
        // The outer selection stage stays open while the inner delta bake runs.
        reporter.begin_stage(StageId::EntityShadowLights);
        reporter.begin_stage(StageId::DirectShDeltaBake);

        let state = reporter.lock();
        let active = state.active_index().expect("an active step");
        assert_eq!(state.steps[active].id, StageId::DirectShDeltaBake);
    }

    #[test]
    fn fused_lighting_tracks_background_progress_without_stealing_foreground() {
        let reporter = TuiReporter::new(
            &[
                descriptor(StageId::LightmapBake),
                descriptor(StageId::ShadowmaskAtlas),
            ],
            LogSink::default(),
        );
        let lightmap = StageProgress::with_total(8);
        let shadowmask = StageProgress::with_total(5);
        reporter.begin_stage(StageId::LightmapBake);
        reporter.declare_progress(StageId::LightmapBake, lightmap.clone());
        reporter.begin_background_stage(StageId::ShadowmaskAtlas);
        reporter.declare_progress(StageId::ShadowmaskAtlas, shadowmask.clone());
        lightmap.advance_fresh(3);
        shadowmask.advance_cached(2);

        let state = reporter.lock();
        assert_eq!(state.steps[0].status, StepStatus::Active);
        assert_eq!(state.steps[0].progress.as_ref().unwrap().total(), Some(8));
        assert_eq!(state.steps[0].progress.as_ref().unwrap().completed(), 3);
        assert_eq!(state.steps[1].status, StepStatus::Active);
        assert!(state.steps[1].background);
        assert_eq!(state.steps[1].progress.as_ref().unwrap().total(), Some(5));
        assert_eq!(state.steps[1].progress.as_ref().unwrap().completed(), 2);
        assert_eq!(
            super::tui_progress::readout_text(
                &state.steps[0],
                40,
                super::tui_progress::ReadoutShape::Footer
            )
            .lines,
            ["0 cached  3 fresh", "of 8  37%"]
        );
        assert_eq!(
            state.steps[state.active_index().unwrap()].id,
            StageId::LightmapBake,
            "background progress must not take foreground focus"
        );
    }

    #[test]
    fn failure_resolves_foreground_and_background_stages() {
        let reporter = TuiReporter::new(
            &[
                descriptor(StageId::LightmapBake),
                descriptor(StageId::ShadowmaskAtlas),
            ],
            LogSink::default(),
        );
        reporter.begin_stage(StageId::LightmapBake);
        reporter.begin_background_stage(StageId::ShadowmaskAtlas);

        reporter.finalize_failure();

        let state = reporter.lock();
        assert!(state.active_index().is_none());
        assert!(
            state
                .steps
                .iter()
                .all(|step| step.status == StepStatus::Failed)
        );
    }

    #[test]
    fn log_scroll_pages_and_clamps_at_both_ends() {
        let mut scroll = LogScroll::default();
        assert_eq!(scroll.paragraph_offset(30, 5, 0), 25);

        scroll.scroll(LogScrollAction::PageUp);
        assert_eq!(scroll.lines_from_tail, 5);
        assert_eq!(scroll.paragraph_offset(30, 5, 0), 20);

        for _ in 0..10 {
            scroll.scroll(LogScrollAction::PageUp);
        }
        assert_eq!(scroll.lines_from_tail, 25);
        assert_eq!(scroll.paragraph_offset(30, 5, 0), 0);

        for _ in 0..10 {
            scroll.scroll(LogScrollAction::PageDown);
        }
        assert_eq!(scroll.lines_from_tail, 0);
        assert_eq!(scroll.paragraph_offset(30, 5, 0), 25);
    }

    #[test]
    fn first_terminal_finalization_wins() {
        let reporter = TuiReporter::new(&[], LogSink::default());
        let summary = || {
            BuildSummary::new(
                vec![crate::reporter::TimingRow::top(
                    "parse",
                    Duration::from_secs(1),
                )],
                Duration::from_secs(1),
                vec!["Mover lighting: 0 movers".to_string()],
            )
        };
        reporter.finalize(summary());
        reporter.finalize_failure();
        reporter.finalize_failure();

        assert!(reporter.finalized.load(Ordering::Acquire));
        assert_eq!(
            reporter
                .lock()
                .final_summary
                .as_ref()
                .map(|summary| (summary.total, summary.details.clone())),
            Some((
                Duration::from_secs(1),
                vec!["Mover lighting: 0 movers".to_string()]
            ))
        );

        let failed = TuiReporter::new(&[], LogSink::default());
        failed.finalize_failure();
        failed.finalize(summary());
        assert!(failed.lock().final_summary.is_none());
    }
}
