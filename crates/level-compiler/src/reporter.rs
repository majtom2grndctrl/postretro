//! Compiler progress reporting independent of terminal presentation.
//! See: `context/lib/build_pipeline.md`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::governor::Governor;
use crate::logger::LogSink;
use crate::pipeline::StageId;

mod build_summary;
mod cost_causes;
mod fresh_eta;
mod progress_ledger;
mod si_count;
mod stage_progress;
mod timing_rows;

pub use build_summary::BuildSummary;
pub use cost_causes::{BakedWhole, BakedWholeReason, CostCauses, StageCost};
pub use fresh_eta::FreshEta;
pub(crate) use progress_ledger::ProgressLedger;
pub use si_count::SiCount;
pub use stage_progress::{ProgressCounts, StageProgress, UnitKind};
#[cfg(test)]
pub(crate) use timing_rows::{SUMMARY_RESIDUAL_BOUND, overlapping_rows};
pub use timing_rows::{TimingRow, Timings, WallSpan};

/// Presentation contract shared by plain and TUI compiler frontends.
///
/// Exactly one terminal method must win: `finalize` commits/records a complete
/// success summary for exactly-once presentation, while `finalize_failure`
/// prints warnings without a partial success table. Implementations make
/// repeated terminal calls no-ops. Stages may overlap when one fused operation
/// advances independently reported progress counters.
pub trait Reporter: Send + Sync {
    fn begin_stage(&self, id: StageId);
    /// Begin a stage whose progress is live while another stage remains the
    /// foreground work. Reporters without a foreground distinction use the
    /// same behavior as `begin_stage`.
    fn begin_background_stage(&self, id: StageId) {
        self.begin_stage(id);
    }
    fn declare_progress(&self, id: StageId, progress: StageProgress);
    fn finish_stage(&self, id: StageId);
    fn skip_stage(&self, id: StageId);
    fn finalize(&self, summary: BuildSummary);
    fn finalize_failure(&self);
}

/// A stage's plain progress lines: the counts and ETA, printed when the
/// counts change.
struct PlainProgress {
    label: &'static str,
    eta: FreshEta,
    printed: Option<ProgressCounts>,
}

impl PlainProgress {
    fn new(label: &'static str, started: Instant, paused: Duration) -> Self {
        Self {
            label,
            eta: FreshEta::start(started, paused),
            printed: None,
        }
    }

    /// Fold in a sample; the line to print when a published total's counts
    /// changed since the last line.
    fn sample(&mut self, now: Instant, counts: ProgressCounts, paused: Duration) -> Option<String> {
        self.eta.observe(now, counts, paused);
        if counts.total.is_none() || self.printed == Some(counts) {
            return None;
        }
        self.printed = Some(counts);
        progress_line(self.label, counts, self.eta.remaining())
    }
}

/// `  Label:  42%  12.0k cached, 3.00k fresh of 36.0k  ETA 4.1s`: one plain
/// progress line, counts in SI ([`SiCount`]), or `None` before a total is
/// published. A zero total reads `nothing to do`, never `100%`.
fn progress_line(label: &str, counts: ProgressCounts, eta: Option<Duration>) -> Option<String> {
    let total = counts.total?;
    if total == 0 {
        return Some(format!("  {label}: nothing to do"));
    }
    let done = counts.done().min(total);
    let percent = done.saturating_mul(100) / total;
    let eta = eta.map_or_else(
        || "--".to_owned(),
        |eta| format!("{:.1}s", eta.as_secs_f64()),
    );
    Some(format!(
        "  {label}: {percent:>3}%  {} cached, {} fresh of {}  ETA {eta}",
        SiCount::of(counts.cached),
        SiCount::of(counts.fresh),
        SiCount::of(total),
    ))
}

struct Monitor {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<PlainProgress>,
    progress: StageProgress,
    started: Instant,
    paused_at_start: Duration,
}

struct ActiveStage {
    id: StageId,
    monitor: Monitor,
}

#[derive(Default)]
struct PlainState {
    active: Vec<ActiveStage>,
}

/// Line-oriented reporter suitable for CI, pipes, and `xtask` output.
pub struct PlainReporter {
    started: Instant,
    logs: LogSink,
    state: Mutex<PlainState>,
    finalized: AtomicBool,
    /// The build's pause clock, so an ETA leaves paused time out.
    governor: Arc<Governor>,
}

impl PlainReporter {
    pub fn new(started: Instant, logs: LogSink) -> Self {
        Self {
            started,
            logs,
            state: Mutex::new(PlainState::default()),
            finalized: AtomicBool::new(false),
            governor: Arc::new(Governor::new(1, false)),
        }
    }

    /// Read paused time from the build's `governor`.
    pub fn with_governor(mut self, governor: Arc<Governor>) -> Self {
        self.governor = governor;
        self
    }

    fn drain_logs(&self) {
        for record in self.logs.drain() {
            eprintln!("{record}");
        }
    }

    /// Spawn the per-stage drain thread. Runs for every stage: it periodically
    /// drains the shared `LogSink` so records stay visible mid-stage, and
    /// renders a progress line only once `progress` publishes a total. A
    /// drain-only stage passes indeterminate progress and prints no percentage.
    /// The thread returns its line state so `stop_monitor` can avoid
    /// reprinting an identical final line.
    fn start_monitor(
        &self,
        label: &'static str,
        progress: StageProgress,
        started: Instant,
        paused_at_start: Duration,
    ) -> Monitor {
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);
        let worker_progress = progress.clone();
        let logs = self.logs.clone();
        let governor = Arc::clone(&self.governor);
        Monitor {
            stop,
            thread: thread::spawn(move || {
                let mut lines = PlainProgress::new(label, started, paused_at_start);
                while !worker_stop.load(Ordering::Acquire) {
                    for record in logs.drain() {
                        eprintln!("{record}");
                    }
                    let now = Instant::now();
                    if let Some(line) =
                        lines.sample(now, worker_progress.counts(), governor.paused_time(now))
                    {
                        eprintln!("{line}");
                    }
                    thread::park_timeout(Duration::from_millis(500));
                }
                lines
            }),
            progress,
            started,
            paused_at_start,
        }
    }

    fn stop_monitor(&self, monitor: Monitor) {
        monitor.stop.store(true, Ordering::Release);
        monitor.thread.thread().unpark();
        // Final line catches progress advanced since the last poll, but only
        // when it differs from what the loop already rendered.
        if let Ok(mut lines) = monitor.thread.join() {
            let now = Instant::now();
            if let Some(line) = lines.sample(
                now,
                monitor.progress.counts(),
                self.governor.paused_time(now),
            ) {
                eprintln!("{line}");
            }
        }
    }

    fn stop_all_monitors(&self, state: &mut PlainState) {
        for active in state.active.drain(..) {
            self.stop_monitor(active.monitor);
        }
    }
}

impl Drop for PlainReporter {
    fn drop(&mut self) {
        let needs_failure_summary = !self.finalized.swap(true, Ordering::AcqRel);
        let mut state = std::mem::take(
            self.state
                .get_mut()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        );
        self.stop_all_monitors(&mut state);
        self.drain_logs();
        if needs_failure_summary {
            self.logs.print_warning_summary();
        }
    }
}

impl Reporter for PlainReporter {
    fn begin_stage(&self, id: StageId) {
        self.drain_logs();
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let started = Instant::now();
        let paused = self.governor.paused_time(started);
        eprintln!(
            "{:>6.2}s  {}",
            self.started.elapsed().as_secs_f32(),
            id.progress_label()
        );
        // Always-on drain: every stage gets a thread so buffered records surface
        // mid-stage, not only at the next stage boundary. Indeterminate progress
        // means no percentage line until `declare_progress` publishes a total.
        state.active.push(ActiveStage {
            id,
            monitor: self.start_monitor(
                id.label(),
                StageProgress::indeterminate(),
                started,
                paused,
            ),
        });
    }

    fn declare_progress(&self, id: StageId, progress: StageProgress) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(index) = state.active.iter().position(|active| active.id == id) else {
            return;
        };
        // Swap the stage's drain-only monitor for one that also renders progress.
        let active = state.active.remove(index);
        let (stage_started, paused) = (active.monitor.started, active.monitor.paused_at_start);
        self.stop_monitor(active.monitor);
        state.active.insert(
            index,
            ActiveStage {
                id,
                monitor: self.start_monitor(id.label(), progress, stage_started, paused),
            },
        );
    }

    fn finish_stage(&self, id: StageId) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(index) = state.active.iter().position(|active| active.id == id) {
            let active = state.active.remove(index);
            self.stop_monitor(active.monitor);
        }
        drop(state);
        self.drain_logs();
    }

    fn skip_stage(&self, id: StageId) {
        self.finish_stage(id);
        eprintln!("  {}: skipped", id.label());
    }

    fn finalize(&self, summary: BuildSummary) {
        if self.finalized.swap(true, Ordering::AcqRel) {
            return;
        }
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        self.stop_all_monitors(&mut state);
        drop(state);
        self.drain_logs();

        summary.print();

        self.logs.print_warning_summary();
    }

    fn finalize_failure(&self) {
        if self.finalized.swap(true, Ordering::AcqRel) {
            return;
        }
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        self.stop_all_monitors(&mut state);
        drop(state);
        self.drain_logs();
        self.logs.print_warning_summary();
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

    // P4 (plain): a line carries the counts, and its ETA is pending units at
    // the fresh rate: the cached burst before the first fresh unit is not
    // fresh time, and nothing fresh yet shows none.
    #[test]
    fn plain_lines_carry_counts_and_project_from_the_fresh_rate() {
        let start = Instant::now();
        let mut lines = PlainProgress::new("Lightmap Bake", start, Duration::ZERO);
        let at = |secs| start + Duration::from_secs(secs);
        assert_eq!(
            lines.sample(at(1), counts(90, 0, 100), Duration::ZERO),
            Some("  Lightmap Bake:  90%  90 cached, 0 fresh of 100  ETA --".to_owned())
        );
        assert_eq!(
            lines.sample(at(3), counts(90, 1, 100), Duration::ZERO),
            Some("  Lightmap Bake:  91%  90 cached, 1 fresh of 100  ETA 18.0s".to_owned())
        );
        assert_eq!(
            lines.sample(at(4), counts(90, 1, 100), Duration::ZERO),
            None,
            "unchanged counts print nothing"
        );
    }

    // P4 (plain): paused time is no fresh time.
    #[test]
    fn plain_eta_leaves_paused_time_out() {
        let start = Instant::now();
        let mut lines = PlainProgress::new("SH Bake", start, Duration::from_secs(2));
        // 20 s of wall time, 16 paused since the stage began: 4 s for 2 units.
        let line = lines
            .sample(
                start + Duration::from_secs(20),
                counts(0, 2, 6),
                Duration::from_secs(18),
            )
            .unwrap();
        assert!(line.ends_with("ETA 8.0s"), "{line}");
    }

    // P4 (plain): an all-cached stage shows no ETA, finished or not.
    #[test]
    fn plain_all_cached_stage_shows_no_eta() {
        let start = Instant::now();
        let mut lines = PlainProgress::new("Cell Residency Set", start, Duration::ZERO);
        let line = lines
            .sample(
                start + Duration::from_secs(1),
                counts(40, 0, 40),
                Duration::ZERO,
            )
            .unwrap();
        assert_eq!(
            line,
            "  Cell Residency Set: 100%  40 cached, 0 fresh of 40  ETA --"
        );
    }

    // S6 (plain): counts read in the same SI form the TUI shows, and a
    // zero total reads as nothing to do, never as 100%.
    #[test]
    fn plain_lines_show_si_counts_and_a_zero_total_as_nothing_to_do() {
        assert_eq!(
            progress_line("SH Bake", counts(24_422, 13_346, 40_000), None).as_deref(),
            Some("  SH Bake:  94%  24.4k cached, 13.3k fresh of 40.0k  ETA --")
        );
        assert_eq!(
            progress_line("SH Bake", counts(999_999, 0, 1_000_000), None).as_deref(),
            Some("  SH Bake:  99%  1.00M cached, 0 fresh of 1.00M  ETA --"),
            "a percent never rounds up to 100% while a unit is pending"
        );
        assert_eq!(
            progress_line("NavMesh", counts(0, 0, 0), None).as_deref(),
            Some("  NavMesh: nothing to do")
        );
        assert_eq!(
            progress_line(
                "NavMesh",
                ProgressCounts {
                    total: None,
                    ..ProgressCounts::default()
                },
                None
            ),
            None
        );
    }

    #[test]
    fn failure_finalization_is_idempotent() {
        let reporter = PlainReporter::new(Instant::now(), LogSink::default());
        reporter.finalize_failure();
        reporter.finalize_failure();

        assert!(reporter.finalized.load(Ordering::Acquire));
        assert!(reporter.logs.summary_printed());
    }

    #[test]
    fn skipped_stage_clears_active_state() {
        let reporter = PlainReporter::new(Instant::now(), LogSink::default());
        reporter.begin_stage(StageId::NavMesh);
        reporter.skip_stage(StageId::NavMesh);
        assert!(
            reporter
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .active
                .is_empty()
        );
    }

    #[test]
    fn overlapping_stages_keep_both_progress_monitors_live() {
        let reporter = PlainReporter::new(Instant::now(), LogSink::default());
        reporter.begin_stage(StageId::LightmapBake);
        reporter.declare_progress(StageId::LightmapBake, StageProgress::with_total(4));
        reporter.begin_background_stage(StageId::ShadowmaskAtlas);
        reporter.declare_progress(StageId::ShadowmaskAtlas, StageProgress::with_total(2));

        let active_ids = reporter
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .active
            .iter()
            .map(|active| active.id)
            .collect::<Vec<_>>();
        assert_eq!(
            active_ids,
            vec![StageId::LightmapBake, StageId::ShadowmaskAtlas]
        );

        reporter.finish_stage(StageId::LightmapBake);
        reporter.finish_stage(StageId::ShadowmaskAtlas);
    }
}
