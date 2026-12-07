// The playback record: a header, one row per recorded frame filled without
// per-frame allocation, and the run's memory windows; published once, by
// staged rename, when the run ends.
// See: context/lib/rendering_pipeline.md §12

mod header;
mod row;

use std::io::Write as _;
use std::path::{Path, PathBuf};

use postretro_camera_route::PoseFile;
use postretro_renderer::{GpuTimingSupport, PlaybackGpuSample};
use serde::Serialize;

use super::args::{Pacing, PlaybackArgs};
use super::marks::{ChangeSet, LifeKey};
use super::memory::PlaybackMemoryWindowEvent;
use super::route::Identity;
use super::run::{FramePlan, RowKind};
pub(crate) use header::{
    AdapterReport, CapReport, DisplayModeReport, LifeStateEntry, PawnHold, RunContext,
    WindowModeReport,
};
use header::{LevelReport, ProjectionReport, RecordHeader, TimingState};
pub(crate) use row::{RowCpu, RowDrain, RowFill, RowGpu};

pub(crate) const SCHEMA: &str = "postretro.camera_route_playback.v2";

/// Rows reserved past the planned ones, so no-draw rows still fill without
/// allocating. A run that outgrows the reservation still records: the push
/// that grows it gap-marks the next row (`push_row`).
const ROW_SLACK: usize = 256;

/// Wall-clock route rows are planned at this frame rate over the route's
/// duration; a faster run grows the row store rarely, never per frame.
const WALL_CLOCK_PLANNED_HZ: f64 = 240.0;

/// The most rows reserved at launch, whatever the pose file plans: a row is
/// about half a kilobyte, so this bounds the launch reservation near half a
/// gigabyte, where a huge pose file would otherwise ask for several. It
/// covers a 600-frame hold plus a 100,000-pose route under wall-clock
/// pacing: at the files' 60 Hz cadence that is about 28 minutes, so about
/// 400,000 rows planned at 240 Hz. A longer run still records: growth past
/// it is gap-marked (`push_row`).
const MAX_RESERVED_ROWS: usize = 1_000_000;

/// Life-state entries reserved: a run logs one per death, respawn or
/// teleport, so the steady state never allocates.
const LIFE_STATE_SLACK: usize = 32;

#[derive(Debug, Clone, Serialize)]
pub(crate) struct PlaybackRecord {
    header: RecordHeader,
    rows: Vec<Row>,
    /// Local pawn life-state changes, each on the first row written from the
    /// frame that saw it on; one seen before the first row names no row.
    life_states: Vec<LifeStateEntry>,
    /// Every `playback_memory_window` event the run emitted, in order: the
    /// span before the first row, then one per window.
    memory_windows: Vec<PlaybackMemoryWindowEvent>,
    /// The previous push grew `rows`: the next row's interval spans the copy.
    #[serde(skip)]
    gap_next: bool,
    /// `life_states[unstamped_life..]` wait for the next row to name.
    #[serde(skip)]
    unstamped_life: usize,
}

/// One recorded frame. Plain data, so filling one allocates nothing.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub(crate) struct Row {
    /// The record's frame index, and the frame mark's `k`.
    pub(crate) frame: u64,
    pub(crate) phase: RowKind,
    /// The pose drawn; under wall-clock pacing, the pose the frame's route
    /// time falls after.
    pub(crate) pose: usize,
    /// Wall-clock route and no-draw rows: seconds since route frame 0 began.
    pub(crate) route_time_s: Option<f64>,
    /// Microseconds from the previous world frame's start to this frame's
    /// start, so it measures the previous frame's work, while the CPU split,
    /// drain counts and GPU fields are this frame's own; `null` for the
    /// first, which has no previous frame.
    pub(crate) interval_us: Option<u64>,
    /// Every mid-run change from the first row it touched on.
    pub(crate) changes: ChangeSet,
    /// The interval spans a hidden window, a frame that presented nothing,
    /// or the record's own row store growing past its reservation.
    pub(crate) gap: bool,
    #[serde(flatten)]
    pub(crate) fill: RowFill,
    /// The frame's GPU times, once its readback lands; `null` with GPU
    /// timing off, for a no-draw frame, and for one whose readback never
    /// returned.
    pub(crate) gpu: Option<RowGpu>,
}

impl PlaybackRecord {
    pub(crate) fn new(args: &PlaybackArgs, file: &PoseFile) -> Self {
        Self {
            header: RecordHeader::new(args, file),
            rows: Vec::with_capacity(reserved_rows(args, file)),
            life_states: Vec::with_capacity(LIFE_STATE_SLACK),
            memory_windows: Vec::new(),
            gap_next: false,
            unstamped_life: 0,
        }
    }

    pub(crate) fn set_settle(&mut self, timed_out: bool) {
        self.header.settle = Some(if timed_out { "timed_out" } else { "settled" });
    }

    /// Marks the record aborted with `reason`.
    pub(crate) fn set_aborted(&mut self, reason: String) {
        self.header.outcome = Some("aborted");
        self.header.abort_reason = Some(reason);
    }

    pub(crate) fn set_complete(&mut self) {
        self.header.outcome = Some("complete");
    }

    /// Logs a life-state change the current frame saw. The next row written
    /// names it: this frame's own, or, when this frame writes none, the
    /// first later one, so the entry never names a row the record lacks.
    pub(crate) fn push_life_state(
        &mut self,
        now: Option<LifeKey>,
        name: Option<String>,
        previous: Option<LifeKey>,
    ) {
        self.life_states.push(LifeStateEntry {
            frame: None,
            changes: life_changes(previous, now),
            pawn: now.map(|key| key.pawn),
            life_state: now.map(|key| key.life_state),
            life_state_name: name,
            life_state_entry: now.map(|key| key.life_state_entry),
            teleport_generation: now.map(|key| key.teleport_generation),
            table_revision: now.map(|key| key.table_revision),
            previous_life_state: previous.map(|key| key.life_state),
        });
    }

    /// Logs a life-state change the first planned frame saw against the
    /// pawn the run armed with: it came before the route started, so no row
    /// names it and its `frame` stays `null`. The span before the first row
    /// carries it instead.
    pub(crate) fn push_life_state_before_first_row(
        &mut self,
        now: Option<LifeKey>,
        name: Option<String>,
        previous: Option<LifeKey>,
    ) {
        debug_assert!(
            self.rows.is_empty(),
            "a change before the first row is logged before any row"
        );
        self.push_life_state(now, name, previous);
        self.unstamped_life = self.life_states.len();
    }

    pub(crate) fn set_level(&mut self, bake: String, identity: Identity) {
        self.header.level = Some(LevelReport {
            bake,
            identity: identity.key(),
        });
    }

    /// Whether CPU stage timing runs, and the GPU timing gate's state, as
    /// the run arms.
    pub(crate) fn set_timing(&mut self, cpu_enabled: bool, gpu: GpuTimingSupport) {
        self.header.cpu_timing = TimingState::cpu(cpu_enabled);
        self.header.gpu_timing.state = TimingState::gpu(gpu);
    }

    pub(crate) fn gpu_timing_enabled(&self) -> bool {
        self.header.gpu_timing.state.enabled()
    }

    /// The run's machine state as its first row records: adapter, extents,
    /// window mode and present mode.
    pub(crate) fn set_context(&mut self, context: RunContext) {
        self.header.machine = Some(context);
    }

    pub(crate) fn has_context(&self) -> bool {
        self.header.machine.is_some()
    }

    /// Route frame 0's projection: the file's horizontal FOV at the
    /// window's aspect.
    pub(crate) fn set_rendered(&mut self, hfov_degrees: f32, aspect: f32) {
        self.header.rendered_projection = Some(ProjectionReport {
            hfov_degrees,
            aspect,
        });
    }

    /// The play drain cap in force as a row is written: the header keeps the
    /// latest, so a run aborted during the hold still names a seeded cap. A
    /// slider move mid-run also marks every later row `drain_cap`.
    pub(crate) fn set_cap(&mut self, cap: CapReport) {
        self.header.cap = cap;
    }

    pub(crate) fn has_rendered(&self) -> bool {
        self.header.rendered_projection.is_some()
    }

    /// The index the next row takes: the frame mark of the frame recording.
    pub(crate) fn next_frame(&self) -> u64 {
        self.rows.len() as u64
    }

    pub(crate) fn push_row(
        &mut self,
        plan: FramePlan,
        interval_us: Option<u64>,
        (changes, gap): (ChangeSet, bool),
        fill: RowFill,
    ) {
        let frame = self.next_frame();
        for entry in &mut self.life_states[self.unstamped_life..] {
            entry.frame = Some(frame);
        }
        self.unstamped_life = self.life_states.len();
        // A push past the reservation reallocates and copies every row so
        // far, inside this frame's end. The next row's interval runs from
        // this frame's start, so it spans the copy: it is gap-marked like a
        // hidden-window stretch, and the per-run figures leave it out rather
        // than read the copy as a stutter. The mark goes on the next row
        // written, not the next frame: when the next frame writes no row, a
        // later clean row takes it and leaves the figures too. Growth is rare
        // and that errs toward excluding, so it stays.
        let grows = self.rows.len() == self.rows.capacity();
        let spans_growth = std::mem::replace(&mut self.gap_next, grows);
        self.rows.push(Row {
            frame,
            phase: plan.kind,
            pose: plan.pose,
            route_time_s: plan.route_time_s,
            interval_us,
            changes,
            gap: gap || spans_growth,
            fill,
            gpu: None,
        });
    }

    /// A frame's GPU times landed: they go on the row its frame mark names.
    /// A sample for no row (its frame wrote none) is counted, never placed.
    pub(crate) fn patch_gpu(&mut self, sample: PlaybackGpuSample) {
        let report = &mut self.header.gpu_timing;
        let Some(row) = usize::try_from(sample.frame)
            .ok()
            .and_then(|index| self.rows.get_mut(index))
            .filter(|row| row.frame == sample.frame && row.phase != RowKind::NoDraw)
        else {
            report.unmatched_samples += 1;
            return;
        };
        let gpu = RowGpu::from(sample);
        report.malformed_spans += u64::from(gpu.malformed);
        row.gpu = Some(gpu);
    }

    /// The run's end: every hold and route row still without GPU times
    /// never got its readback. `outstanding` readbacks were still in flight
    /// at the bounded wait; `untimed` marked frames found the ring full.
    pub(crate) fn finish_gpu(&mut self, outstanding: usize, untimed: u64) {
        let report = &mut self.header.gpu_timing;
        if !report.state.enabled() {
            return;
        }
        report.rows_missing = Some(
            self.rows
                .iter()
                .filter(|row| row.phase != RowKind::NoDraw && row.gpu.is_none())
                .count() as u64,
        );
        report.readbacks_outstanding = outstanding as u64;
        report.untimed_frames = untimed;
    }

    pub(crate) fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// Every life-state change so far, in the order the frames saw them.
    pub(crate) fn life_states(&self) -> &[LifeStateEntry] {
        &self.life_states
    }

    pub(crate) fn set_pawn_hold(&mut self, hold: PawnHold) {
        self.header.pawn_hold = hold;
    }

    pub(crate) fn set_telemetry_run(&mut self, run: Option<String>) {
        self.header.telemetry_run = run;
    }

    /// Copies a memory window event the run emitted.
    pub(crate) fn push_memory_window(&mut self, event: PlaybackMemoryWindowEvent) {
        self.memory_windows.push(event);
    }

    #[cfg(test)]
    pub(crate) fn header_json(&self) -> serde_json::Value {
        serde_json::to_value(&self.header).expect("the header serializes")
    }

    /// The record's one write, by staged rename: a kill before the rename
    /// leaves no partial file at `path`, and any record already there stays.
    pub(crate) fn write(&self, path: &Path) -> Result<(), String> {
        self.stage(path)?.publish()
    }

    /// Writes the whole record beside `path` and flushes it to disk; nothing
    /// at `path` changes until [`StagedRecord::publish`].
    pub(crate) fn stage(&self, path: &Path) -> Result<StagedRecord, String> {
        let text = serde_json::to_vec_pretty(self)
            .map_err(|err| format!("serializing the playback record: {err}"))?;
        let staged = staging_path(path);
        let written = std::fs::File::create(&staged).and_then(|mut file| {
            file.write_all(&text)?;
            file.sync_all()
        });
        match written {
            Ok(()) => Ok(StagedRecord {
                staged,
                target: path.to_path_buf(),
            }),
            Err(err) => {
                let _ = std::fs::remove_file(&staged);
                Err(format!(
                    "writing the playback record {}: {err}",
                    path.display()
                ))
            }
        }
    }
}

/// A whole record written beside its path, not yet in place.
#[derive(Debug)]
pub(crate) struct StagedRecord {
    staged: PathBuf,
    target: PathBuf,
}

impl StagedRecord {
    /// Renames the staged file over the record path, replacing any record
    /// there in one step. A failed rename keeps the staged file: it is the
    /// whole record, flushed, and a run may have taken many minutes, so the
    /// error names where it stays rather than deleting it.
    pub(crate) fn publish(self) -> Result<(), String> {
        std::fs::rename(&self.staged, &self.target).map_err(|err| {
            format!(
                "writing the playback record {}: {err}; the whole record stays at {}",
                self.target.display(),
                self.staged.display()
            )
        })
    }

    #[cfg(test)]
    pub(crate) fn staged_path(&self) -> &Path {
        &self.staged
    }
}

/// The staging file: beside the record, so the rename never crosses a
/// volume, and named for this process so two runs never share one.
fn staging_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.partial", std::process::id()));
    path.with_file_name(name)
}

/// What differs between the life-state identity two frames saw, by name.
fn life_changes(previous: Option<LifeKey>, now: Option<LifeKey>) -> Vec<&'static str> {
    let (Some(previous), Some(now)) = (previous, now) else {
        return vec!["pawn"];
    };
    let mut changes = Vec::new();
    if previous.pawn != now.pawn {
        changes.push("pawn");
    }
    if (previous.life_state, previous.life_state_entry) != (now.life_state, now.life_state_entry) {
        changes.push("life_state");
    }
    if previous.teleport_generation != now.teleport_generation {
        changes.push("teleport");
    }
    if previous.table_revision != now.table_revision {
        changes.push("life_state_table");
    }
    changes
}

/// Rows reserved at launch: the hold, the planned route rows and the slack,
/// capped at [`MAX_RESERVED_ROWS`].
fn reserved_rows(args: &PlaybackArgs, file: &PoseFile) -> usize {
    (args.hold as usize)
        .saturating_add(planned_route_rows(args, file))
        .saturating_add(ROW_SLACK)
        .min(MAX_RESERVED_ROWS)
}

/// Route rows a run plans: one per pose frame-locked; the route's duration
/// at [`WALL_CLOCK_PLANNED_HZ`] under wall-clock pacing.
fn planned_route_rows(args: &PlaybackArgs, file: &PoseFile) -> usize {
    match args.pacing {
        Pacing::FrameLocked => file.poses.len(),
        Pacing::WallClock => {
            let seconds = file.poses.len() as f64 / f64::from(file.header.cadence_hz.max(1));
            (seconds * WALL_CLOCK_PLANNED_HZ).ceil() as usize + 1
        }
    }
}

#[cfg(test)]
mod tests;
