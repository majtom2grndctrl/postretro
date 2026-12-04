//! `prl-build` telemetry: the run's hub, bake stage transitions through a
//! decorator around whichever reporter the mode picks, and the bake summary.
//! See: context/lib/development_guide.md §6.5 · context/lib/build_pipeline.md §Progress reporting, controls, and logging

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use postretro_telemetry::{ExitReason, Hub, HubConfig, Kind, ProducerEntry, Source};
use serde::Serialize;

use crate::pipeline::{ORDERED_STAGES, StageId};
use crate::reporter::{BuildSummary, CostCauses, ProgressCounts, Reporter, StageProgress};

const PRODUCER_BAKE_STAGES: &str = "bake_stages";
const PRODUCER_BAKE_SUMMARY: &str = "bake_summary";
const PRODUCER_LOG: &str = "log";

/// Start the run once arguments parse, so `--help` and a rejected argument
/// write nothing. The hub exists only with the sink variable: `prl-build`
/// keeps no live ring. Returns whether a consumer exists.
pub(crate) fn start(argv: Vec<String>) -> bool {
    let Some(sink) = postretro_telemetry::sink_from_env() else {
        return false;
    };
    postretro_telemetry::install(Hub::start(HubConfig {
        argv,
        producers: vec![
            ProducerEntry::enabled(PRODUCER_BAKE_STAGES),
            ProducerEntry::enabled(PRODUCER_BAKE_SUMMARY),
            ProducerEntry::enabled(PRODUCER_LOG),
        ],
        sink: Some(sink),
        ..HubConfig::new(Source::PrlBuild, env!("CARGO_PKG_VERSION"))
    }));
    true
}

/// Log a sink warning the hub could not log before the logger existed.
pub(crate) fn log_startup_warning() {
    if let Some(warning) = postretro_telemetry::global().and_then(Hub::take_startup_warning) {
        log::warn!("{warning}");
    }
}

/// One bake's event state, shared by the TUI's early Parsing begin, the
/// reporter decorator and the run's end.
pub(crate) struct BakeEvents {
    source: PathBuf,
    output: PathBuf,
    /// Each stage begun, with whether it began in the background: a stage
    /// begins once, and its finish or skip carries the same flag.
    begun: Mutex<Vec<(StageId, bool)>>,
    /// The run's one summary is written: a later failure writes no second.
    summary_written: AtomicBool,
}

impl BakeEvents {
    pub(crate) fn new(source: &Path, output: &Path) -> Arc<Self> {
        Arc::new(Self {
            source: source.to_path_buf(),
            output: output.to_path_buf(),
            begun: Mutex::new(Vec::new()),
            summary_written: AtomicBool::new(false),
        })
    }

    /// A stage begins, once: a second begin of the same stage writes nothing.
    pub(crate) fn begin(&self, id: StageId, background: bool) {
        if !postretro_telemetry::active() {
            return;
        }
        {
            let mut begun = self.begun.lock().unwrap_or_else(|p| p.into_inner());
            if begun.iter().any(|(known, _)| *known == id) {
                return;
            }
            begun.push((id, background));
        }
        emit_stage_with(id, Transition::Begin, background, StageCounts::NULL);
    }

    fn end_stage(&self, id: StageId, transition: Transition, counts: ProgressCounts) {
        let background = self
            .begun
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .find(|(known, _)| *known == id)
            .is_some_and(|(_, background)| *background);
        emit_stage_with(id, transition, background, StageCounts::of(counts));
    }

    fn summary(&self, event: &BakeSummaryEvent) {
        if !self.summary_written.swap(true, Ordering::AcqRel) {
            postretro_telemetry::emit(Kind::BakeSummary, event);
        }
    }

    /// `run_end` for a main body that returned. A bake that failed after a
    /// stage began, and wrote no summary, writes its unsuccessful one first;
    /// one that ended before any stage writes none.
    pub(crate) fn end(&self, result: &anyhow::Result<()>) {
        match result {
            Ok(()) => postretro_telemetry::end_run(ExitReason::Clean, None),
            Err(error) => {
                let began = !self
                    .begun
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .is_empty();
                if began {
                    self.summary(&BakeSummaryEvent::failed(&self.source, &self.output));
                }
                postretro_telemetry::end_run(ExitReason::Error, Some(&format!("{error:#}")));
            }
        }
    }
}

fn emit_stage_with(id: StageId, transition: Transition, background: bool, counts: StageCounts) {
    postretro_telemetry::emit(
        Kind::BakeStage,
        &BakeStageEvent {
            stage: id.label(),
            transition,
            background,
            counts,
        },
    );
}

/// A stage's unit counts as the reporters show them: all three null until
/// the stage publishes a total, so an unknown count never reads as zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub(crate) struct StageCounts {
    pub(crate) cached: Option<usize>,
    pub(crate) fresh: Option<usize>,
    pub(crate) total: Option<usize>,
}

impl StageCounts {
    const NULL: Self = Self {
        cached: None,
        fresh: None,
        total: None,
    };

    fn of(counts: ProgressCounts) -> Self {
        match counts.total {
            Some(total) => Self {
                cached: Some(counts.cached),
                fresh: Some(counts.fresh),
                total: Some(total),
            },
            None => Self::NULL,
        }
    }
}

/// `bake_stage`: one reporter transition. Order only: durations come from
/// the summary, because transitions overlap or begin late under the TUI.
/// A finish or skip carries the stage's final counts; a begin carries none.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct BakeStageEvent {
    pub(crate) stage: &'static str,
    pub(crate) transition: Transition,
    pub(crate) background: bool,
    #[serde(flatten)]
    pub(crate) counts: StageCounts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Transition {
    Begin,
    Finish,
    /// The stage produced no output.
    Skip,
}

/// One Build Summary row; `stage` is false for the rows that name no stage.
/// A stage row carries the stage's final counts, null without a total.
/// `parent` names the top-level row a sub-row details, null on a top-level
/// row; the top-level rows partition `total_ms`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct SummaryRow {
    pub(crate) name: &'static str,
    pub(crate) parent: Option<&'static str>,
    pub(crate) ms: f64,
    pub(crate) stage: bool,
    #[serde(flatten)]
    pub(crate) counts: StageCounts,
}

/// `bake_summary`: the source map and output `.prl` as absolute paths, so a
/// reducer joins an engine load to its bake. A failed bake carries no
/// durations.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct BakeSummaryEvent {
    pub(crate) success: bool,
    pub(crate) source: String,
    pub(crate) output: String,
    pub(crate) timings: Option<Vec<SummaryRow>>,
    pub(crate) total_ms: Option<f64>,
    /// Stages whose every unit was cached, in summary order.
    pub(crate) fully_cached_stages: Option<Vec<&'static str>>,
    /// The summed time of the stages that computed a fresh unit.
    pub(crate) fresh_compute_ms: Option<f64>,
    /// What made the re-tracing stages re-trace.
    pub(crate) cost_causes: Option<CostCauses>,
}

impl BakeSummaryEvent {
    pub(crate) fn succeeded(summary: &BuildSummary, source: &Path, output: &Path) -> Self {
        Self {
            success: true,
            source: absolute(source),
            output: absolute(output),
            timings: Some(
                summary
                    .timings
                    .iter()
                    .map(|row| SummaryRow {
                        name: row.label,
                        parent: row.parent,
                        ms: row.duration.as_secs_f64() * 1000.0,
                        stage: ORDERED_STAGES.iter().any(|id| id.label() == row.label),
                        counts: summary
                            .counts_of(row.label)
                            .map_or(StageCounts::NULL, StageCounts::of),
                    })
                    .collect(),
            ),
            total_ms: Some(summary.total.as_secs_f64() * 1000.0),
            fully_cached_stages: Some(summary.fully_cached_stages()),
            fresh_compute_ms: Some(summary.fresh_compute().as_secs_f64() * 1000.0),
            cost_causes: Some(summary.cost_causes.clone()),
        }
    }

    fn failed(source: &Path, output: &Path) -> Self {
        Self {
            success: false,
            source: absolute(source),
            output: absolute(output),
            timings: None,
            total_ms: None,
            fully_cached_stages: None,
            fresh_compute_ms: None,
            cost_causes: None,
        }
    }
}

/// The path as an absolute string: canonical when it exists (the output
/// does once written), else joined to the working directory.
fn absolute(path: &Path) -> String {
    std::fs::canonicalize(path)
        .unwrap_or_else(|_| {
            std::env::current_dir()
                .map(|cwd| cwd.join(path))
                .unwrap_or_else(|_| path.to_path_buf())
        })
        .display()
        .to_string()
}

/// Wraps the reporter a mode picked: every transition and the success
/// summary also become events. The wrapped reporter's output is unchanged.
pub(crate) struct TelemetryReporter {
    inner: Arc<dyn Reporter>,
    events: Arc<BakeEvents>,
    /// Each stage's declared progress, read for its finish event's counts.
    declared: Mutex<Vec<(StageId, StageProgress)>>,
}

impl TelemetryReporter {
    /// `inner` unwrapped when no hub exists, so a plain bake pays nothing.
    /// Each mode wraps the reporter it builds, where it builds it.
    pub(crate) fn wrap(inner: Arc<dyn Reporter>, events: &Arc<BakeEvents>) -> Arc<dyn Reporter> {
        if !postretro_telemetry::active() {
            return inner;
        }
        Arc::new(Self {
            inner,
            events: Arc::clone(events),
            declared: Mutex::new(Vec::new()),
        })
    }

    /// The stage's counts as it ends: null when it declared no progress.
    fn final_counts(&self, id: StageId) -> ProgressCounts {
        self.declared
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .find(|(known, _)| *known == id)
            .map_or_else(ProgressCounts::default, |(_, progress)| progress.counts())
    }
}

impl Reporter for TelemetryReporter {
    fn begin_stage(&self, id: StageId) {
        self.events.begin(id, false);
        self.inner.begin_stage(id);
    }

    fn begin_background_stage(&self, id: StageId) {
        self.events.begin(id, true);
        self.inner.begin_background_stage(id);
    }

    fn declare_progress(&self, id: StageId, progress: StageProgress) {
        {
            let mut declared = self.declared.lock().unwrap_or_else(|p| p.into_inner());
            declared.retain(|(known, _)| *known != id);
            declared.push((id, progress.clone()));
        }
        self.inner.declare_progress(id, progress);
    }

    fn finish_stage(&self, id: StageId) {
        self.inner.finish_stage(id);
        self.events
            .end_stage(id, Transition::Finish, self.final_counts(id));
    }

    fn skip_stage(&self, id: StageId) {
        self.inner.skip_stage(id);
        self.events
            .end_stage(id, Transition::Skip, self.final_counts(id));
    }

    fn finalize(&self, summary: BuildSummary) {
        self.events.summary(&BakeSummaryEvent::succeeded(
            &summary,
            &self.events.source,
            &self.events.output,
        ));
        self.inner.finalize(summary);
    }

    fn finalize_failure(&self) {
        self.inner.finalize_failure();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reporter::TimingRow;
    use std::sync::Mutex;
    use std::time::Duration;

    /// Records the calls it receives, to prove the decorator forwards each.
    #[derive(Default)]
    struct Recording(Mutex<Vec<String>>);

    impl Reporter for Recording {
        fn begin_stage(&self, id: StageId) {
            self.0.lock().unwrap().push(format!("begin {}", id.label()));
        }
        fn begin_background_stage(&self, id: StageId) {
            self.0
                .lock()
                .unwrap()
                .push(format!("background {}", id.label()));
        }
        fn declare_progress(&self, id: StageId, _: StageProgress) {
            self.0
                .lock()
                .unwrap()
                .push(format!("progress {}", id.label()));
        }
        fn finish_stage(&self, id: StageId) {
            self.0
                .lock()
                .unwrap()
                .push(format!("finish {}", id.label()));
        }
        fn skip_stage(&self, id: StageId) {
            self.0.lock().unwrap().push(format!("skip {}", id.label()));
        }
        fn finalize(&self, summary: BuildSummary) {
            self.0
                .lock()
                .unwrap()
                .push(format!("finalize {}", summary.timings.len()));
        }
        fn finalize_failure(&self) {
            self.0.lock().unwrap().push(String::from("failure"));
        }
    }

    fn hub() -> (Arc<Hub>, postretro_telemetry::scoped::ScopedHub) {
        let hub = Arc::new(Hub::start(HubConfig {
            memory: true,
            ..HubConfig::new(Source::PrlBuild, "t")
        }));
        let scope = postretro_telemetry::scoped::install(Arc::clone(&hub));
        (hub, scope)
    }

    fn payloads(hub: &Hub, kind: Kind) -> Vec<serde_json::Value> {
        hub.lines()
            .iter()
            .map(|line| postretro_telemetry::Envelope::parse_line(line).unwrap())
            .filter(|event| event.kind == kind)
            .map(|event| event.payload)
            .collect()
    }

    #[test]
    fn the_decorator_forwards_every_call_and_emits_each_transition() {
        let (hub, _scope) = hub();
        let inner = Arc::new(Recording::default());
        let events = BakeEvents::new(Path::new("a.map"), Path::new("a.prl"));
        let reporter = TelemetryReporter::wrap(inner.clone(), &events);
        reporter.begin_stage(StageId::Parsing);
        reporter.declare_progress(StageId::Parsing, StageProgress::indeterminate());
        reporter.finish_stage(StageId::Parsing);
        reporter.begin_background_stage(StageId::ShadowmaskAtlas);
        reporter.skip_stage(StageId::NavMesh);
        reporter.finalize_failure();
        assert_eq!(
            *inner.0.lock().unwrap(),
            [
                "begin Parsing",
                "progress Parsing",
                "finish Parsing",
                "background ShadowmaskAtlas",
                "skip NavMesh",
                "failure"
            ]
        );
        let stages: Vec<(String, String)> = payloads(&hub, Kind::BakeStage)
            .into_iter()
            .map(|p| {
                (
                    p["stage"].as_str().unwrap().to_string(),
                    p["transition"].as_str().unwrap().to_string(),
                )
            })
            .collect();
        assert_eq!(
            stages,
            [
                ("Parsing".into(), "begin".into()),
                ("Parsing".into(), "finish".into()),
                ("ShadowmaskAtlas".into(), "begin".into()),
                ("NavMesh".into(), "skip".into()),
            ]
        );
    }

    #[test]
    fn the_summary_event_marks_stage_rows_and_keeps_the_summary_durations() {
        let (hub, _scope) = hub();
        let inner = Arc::new(Recording::default());
        let events = BakeEvents::new(Path::new("a.map"), Path::new("a.prl"));
        let reporter = TelemetryReporter::wrap(inner, &events);
        reporter.finalize(BuildSummary::new(
            vec![
                TimingRow::top("Parsing", Duration::from_millis(1500)),
                TimingRow::sub("Parsing", "TexelSteps", Duration::from_millis(250)),
                TimingRow::top("Packing", Duration::from_millis(5)),
                TimingRow::sub("Packing", "SH bound", Duration::from_millis(5)),
            ],
            Duration::from_millis(1755),
            Vec::new(),
        ));
        let summary = &payloads(&hub, Kind::BakeSummary)[0];
        assert_eq!(summary["success"], true);
        let rows = summary["timings"].as_array().unwrap();
        assert_eq!(rows[0]["stage"], true);
        assert_eq!(rows[0]["ms"], 1500.0);
        assert!(rows[0]["parent"].is_null());
        assert_eq!(rows[1]["stage"], false);
        assert_eq!(rows[1]["name"], "TexelSteps");
        assert_eq!(rows[1]["parent"], "Parsing");
        assert_eq!(rows[2]["stage"], true);
        assert_eq!(rows[3]["stage"], false);
        assert_eq!(rows[3]["parent"], "Packing");
        assert_eq!(summary["total_ms"], 1755.0);
        assert!(Path::new(summary["output"].as_str().unwrap()).is_absolute());
    }

    #[test]
    fn a_failed_summary_carries_no_durations() {
        let event = BakeSummaryEvent::failed(Path::new("a.map"), Path::new("a.prl"));
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["success"], false);
        assert!(json["timings"].is_null());
        assert!(json["total_ms"].is_null());
    }

    // A TUI bake that succeeded and then lost its terminal returns an error:
    // its run still holds the one success summary, never a second.
    #[test]
    fn an_error_after_a_written_summary_writes_no_second_summary() {
        let (hub, _scope) = hub();
        let events = BakeEvents::new(Path::new("a.map"), Path::new("a.prl"));
        let reporter = TelemetryReporter::wrap(Arc::new(Recording::default()), &events);
        reporter.begin_stage(StageId::Parsing);
        reporter.finalize(BuildSummary::new(
            vec![TimingRow::top("Parsing", Duration::from_millis(3))],
            Duration::from_millis(3),
            Vec::new(),
        ));
        events.end(&Err(anyhow::anyhow!("terminal gone")));
        let summaries = payloads(&hub, Kind::BakeSummary);
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0]["success"], true);
    }

    #[test]
    fn a_stage_begins_once_and_its_finish_keeps_the_background_flag() {
        let (hub, _scope) = hub();
        let events = BakeEvents::new(Path::new("a.map"), Path::new("a.prl"));
        let reporter = TelemetryReporter::wrap(Arc::new(Recording::default()), &events);
        events.begin(StageId::Parsing, false);
        reporter.begin_stage(StageId::Parsing);
        reporter.begin_background_stage(StageId::ShadowmaskAtlas);
        reporter.finish_stage(StageId::ShadowmaskAtlas);
        let stages = payloads(&hub, Kind::BakeStage);
        assert_eq!(stages.len(), 3, "{stages:?}");
        assert_eq!(stages[2]["transition"], "finish");
        assert_eq!(stages[2]["background"], true);
    }

    #[test]
    fn without_a_hub_the_reporter_is_returned_unwrapped() {
        let inner: Arc<dyn Reporter> = Arc::new(Recording::default());
        let events = BakeEvents::new(Path::new("a"), Path::new("b"));
        let wrapped = TelemetryReporter::wrap(Arc::clone(&inner), &events);
        assert!(Arc::ptr_eq(&inner, &wrapped));
    }

    fn stage_order(hub: &Hub) -> Vec<String> {
        // Each stage once, at its begin (or at a skip that had no begin), in
        // event order.
        let mut order: Vec<String> = Vec::new();
        for event in payloads(hub, Kind::BakeStage) {
            let stage = event["stage"].as_str().unwrap().to_string();
            if event["transition"] != "finish" && !order.contains(&stage) {
                order.push(stage);
            }
        }
        order
    }

    fn summary_stage_rows(hub: &Hub) -> (Vec<String>, serde_json::Value) {
        let summary = payloads(hub, Kind::BakeSummary).pop().expect("a summary");
        let rows = summary["timings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["stage"] == true)
            .map(|row| row["name"].as_str().unwrap().to_string())
            .collect();
        (rows, summary)
    }

    fn lit_map_args(out: &Path) -> crate::Args {
        let map = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../content/dev/maps/sdf-shadow-test.map");
        crate::parse_args_from(
            [
                map.to_string_lossy().into_owned(),
                "-o".to_owned(),
                out.to_string_lossy().into_owned(),
                "--no-cache".to_owned(),
            ]
            .into_iter(),
        )
        .unwrap()
    }

    // P7: under both reporters, the stage events list the Build Summary's
    // stages, minus its non-stage rows, in summary order; the summary event's
    // durations are the Build Summary's own.
    #[test]
    fn stage_events_follow_the_build_summary_under_the_plain_and_tui_reporters() {
        for tui in [false, true] {
            let (hub, _scope) = hub();
            let root = tempfile::tempdir().unwrap();
            let out = root.path().join("out.prl");
            let args = lit_map_args(&out);
            let governor = Arc::new(crate::governor::Governor::new(2, false));
            let started = std::time::Instant::now();
            let logs = crate::logger::LogSink::default();
            let events = BakeEvents::new(&args.input, &args.output);
            if tui {
                let prepared = crate::pipeline::prepare(&args).unwrap();
                let planned = crate::pipeline::planned_stages(&prepared.map_data);
                let inner: Arc<dyn Reporter> =
                    Arc::new(crate::tui::TuiReporter::new(&planned, logs));
                let reporter = TelemetryReporter::wrap(inner, &events);
                crate::pipeline::run_prepared(&args, None, started, reporter, governor, prepared)
                    .unwrap();
            } else {
                let inner: Arc<dyn Reporter> =
                    Arc::new(crate::reporter::PlainReporter::new(started, logs));
                let reporter = TelemetryReporter::wrap(inner, &events);
                crate::pipeline::run(&args, None, started, reporter, governor).unwrap();
            }
            let (rows, summary) = summary_stage_rows(&hub);
            assert!(
                rows.len() > 20,
                "the fixture runs the whole pipeline: {rows:?}"
            );
            assert_eq!(stage_order(&hub), rows, "tui: {tui}");
            assert!(
                payloads(&hub, Kind::BakeStage)
                    .iter()
                    .any(|event| event["background"] == true),
                "a background stage overlaps the lightmap bake"
            );
            assert_eq!(summary["success"], true);
            assert_eq!(
                summary["output"].as_str(),
                Some(
                    std::fs::canonicalize(&out)
                        .unwrap()
                        .to_string_lossy()
                        .as_ref()
                )
            );
        }
    }
}
