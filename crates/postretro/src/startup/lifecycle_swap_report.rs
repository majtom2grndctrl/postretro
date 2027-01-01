//! What a swap says of itself: one line and one event as its commit ends, and a
//! warning for a frame that spent too long on it.
//! See: context/lib/boot_sequence.md §3 (The stepper) · context/lib/development_guide.md §6.5

use std::time::Duration;

use postretro_telemetry::Kind;
use serde::Serialize;

use super::lifecycle_commit_watch::{CommitWatch, StageTime, slower_of};
#[cfg(feature = "observe-live")]
use crate::observability::{LevelSwapDump, StageDump};
use crate::startup::timing_events::{MarkEvent, ms};

/// The longest a frame may spend on a swap's commit unremarked: one frame at
/// 60 Hz.
const COMMIT_WORK_LIMIT: Duration = Duration::from_micros(16_700);

/// Stages that round to nothing are left out of the line.
const SHOWN_FROM: Duration = Duration::from_micros(50);

/// A swap from its first frame on.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SwapReport {
    pub(crate) seam: String,
    /// The level left behind, by the name a peer knows it by.
    pub(crate) from: String,
    pub(crate) to: String,
    /// The load that brought the level entered.
    pub(crate) generation: u64,
    /// How long before the swap frame that load began. `None` for one no seam
    /// loaded ahead.
    pub(crate) since_dispatch: Option<Duration>,
    pub(crate) swap_frame: Duration,
    /// The swap frame's work, the unload of the level left behind first.
    pub(crate) swap_frame_stages: Vec<StageTime>,
    /// The frames that ran the rest.
    pub(crate) stepper_frames: usize,
    /// The longest any of them spent.
    pub(crate) slowest_frame: Duration,
    /// The longest any of them spent on one stage.
    pub(crate) slowest_stage: Option<StageTime>,
    /// What writing the save read on the swap frame took of the frame after it.
    pub(crate) owed_save: Duration,
    /// Placements whose cell a frame drew before it could draw them.
    pub(crate) late_spawns: usize,
    /// Times a player entered a cell still without something placed there.
    pub(crate) incomplete_entries: usize,
    /// What ended the swap before its commit was whole.
    pub(crate) stopped_by: Option<&'static str>,
}

/// `transition_swap`: a swap's commit ended, whole or not. The envelope names
/// the running level.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct TransitionSwapEvent {
    seam: String,
    from: String,
    to: String,
    generation: u64,
    /// Up to the swap frame, by the clock of `transition_prefetch`.
    since_dispatch_ms: Option<f64>,
    swap_frame_ms: f64,
    swap_frame: Vec<MarkEvent>,
    stepper_frames: usize,
    slowest_frame_ms: f64,
    slowest_stage: Option<MarkEvent>,
    late_spawns: usize,
    incomplete_entries: usize,
    stopped_by: Option<&'static str>,
}

impl SwapReport {
    /// The swap frame's work ended.
    pub(super) fn count_swap_frame(&mut self, watch: &CommitWatch) {
        self.swap_frame = watch.spent();
        self.swap_frame_stages = watch.stages().to_vec();
        self.warn_if_long(watch);
    }

    pub(super) fn count_stepper_frame(&mut self, watch: &CommitWatch) {
        self.stepper_frames += 1;
        self.slowest_frame = self.slowest_frame.max(watch.spent());
        self.slowest_stage = slower_of(self.slowest_stage.into_iter().chain(watch.slowest()));
        self.warn_if_long(watch);
    }

    fn warn_if_long(&self, watch: &CommitWatch) {
        let spent = watch.spent();
        if spent <= COMMIT_WORK_LIMIT {
            return;
        }
        let Some((stage, took)) = watch.slowest() else {
            return;
        };
        let (seam, to) = (&self.seam, &self.to);
        log::warn!(
            "[Loader] a frame spent {:.1}ms on the swap to `{to}` through seam `{seam}`, over \
             {:.1}ms; its slowest stage was `{stage}`, {:.1}ms",
            ms(spent),
            ms(COMMIT_WORK_LIMIT),
            ms(took),
        );
    }

    /// The commit's last stage ran; `stages` are all of its own.
    pub(super) fn log_line(&self, stages: &[StageTime]) {
        let Self {
            seam,
            from,
            to,
            generation,
            stepper_frames,
            late_spawns,
            incomplete_entries,
            ..
        } = self;
        log::info!(
            "[Swap] `{from}` to `{to}` through seam `{seam}`, load {generation}: \
             swap_frame={:.1}ms, stepper_frames={stepper_frames}, slowest_frame={:.1}ms, \
             slowest_stage={}, owed_save={:.1}ms, late_spawns={late_spawns}, \
             incomplete_entries={incomplete_entries}; stages: {}",
            ms(self.swap_frame),
            ms(self.slowest_frame),
            self.slowest_stage.map_or("none".to_string(), named),
            ms(self.owed_save),
            stage_summary(stages),
        );
    }

    pub(super) fn emit(&self) {
        postretro_telemetry::emit_with(Kind::TransitionSwap, || self.event());
    }

    /// The swap as it stands, with the rest of its commit ahead.
    #[cfg(feature = "observe-live")]
    pub(super) fn dump(&self, next_stage: Option<&str>, stages_left: usize) -> LevelSwapDump {
        LevelSwapDump {
            seam: self.seam.clone(),
            from: self.from.clone(),
            to: self.to.clone(),
            generation: self.generation,
            swap_frame_ms: ms(self.swap_frame),
            stepper_frames: self.stepper_frames,
            slowest_frame_ms: ms(self.slowest_frame),
            slowest_stage: self.slowest_stage.map(|(name, time)| StageDump {
                name: name.to_owned(),
                ms: ms(time),
            }),
            late_spawns: self.late_spawns,
            incomplete_entries: self.incomplete_entries,
            next_stage: next_stage.map(str::to_owned),
            stages_left,
        }
    }

    fn event(&self) -> TransitionSwapEvent {
        TransitionSwapEvent {
            seam: self.seam.clone(),
            from: self.from.clone(),
            to: self.to.clone(),
            generation: self.generation,
            since_dispatch_ms: self.since_dispatch.map(ms),
            swap_frame_ms: ms(self.swap_frame),
            swap_frame: self.swap_frame_stages.iter().copied().map(mark).collect(),
            stepper_frames: self.stepper_frames,
            slowest_frame_ms: ms(self.slowest_frame),
            slowest_stage: self.slowest_stage.map(mark),
            late_spawns: self.late_spawns,
            incomplete_entries: self.incomplete_entries,
            stopped_by: self.stopped_by,
        }
    }
}

fn mark((name, time): StageTime) -> MarkEvent {
    MarkEvent {
        name: name.to_string(),
        ms: ms(time),
    }
}

fn named((stage, time): StageTime) -> String {
    format!("{stage}={:.1}ms", ms(time))
}

/// Each stage once, in the order it first ran, with all its shares.
fn stage_summary(stages: &[StageTime]) -> String {
    let mut whole: Vec<StageTime> = Vec::with_capacity(stages.len());
    for &(stage, time) in stages {
        match whole.iter_mut().find(|(name, _)| *name == stage) {
            Some((_, sum)) => *sum += time,
            None => whole.push((stage, time)),
        }
    }
    let shown = whole.into_iter().filter(|(_, time)| *time >= SHOWN_FROM);
    shown.map(named).collect::<Vec<_>>().join(", ")
}
