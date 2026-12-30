// `--play-input-report`: a line for every frame of an input timeline's run, in
// play and through a level change, with what the frame cost and what it was.
// See: context/lib/development_guide.md §6.4

mod row;
mod split;
mod writer;

use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use postretro_renderer::{FrameCounts, FrameGpuClock};

use crate::App;
use crate::startup::cli_flags::PLAY_INPUT_REPORT_FLAG;
use crate::startup::level_loads::ActivePhase;
use crate::startup::{BootState, LevelSource};
use row::{FrameKind, FrameRow, LoadPhase, SwapSeen, ms};
use split::CpuSplit;
use writer::{Message, RecordWriter};

/// How long the record's end waits, once, for GPU times still out.
const GPU_TIMES_END_WAIT: Duration = Duration::from_secs(2);

/// The record of one run. It opens with the timeline: from the frame after the
/// timeline starts, every frame has a line.
pub(super) struct FrameRecord {
    path: PathBuf,
    writer: RecordWriter,
    /// `None` before the timeline starts.
    clock: Option<FrameGpuClock>,
    open: Option<OpenFrame>,
    /// When the first frame began.
    first: Option<Instant>,
    next: u64,
    last_kind: Option<FrameKind>,
    last_present: Option<Instant>,
    /// The level the writer was last told of.
    level: Option<LevelSource>,
}

/// A frame from its first step to its last.
struct OpenFrame {
    start: Instant,
    swap_before: Option<u64>,
    in_play: bool,
    ticks: u32,
    waited: Duration,
    presented_at: Option<Instant>,
}

impl FrameRecord {
    /// Makes the file. One that is there already stays as it is, and is refused.
    pub(super) fn at(path: &Path) -> Result<Self, String> {
        let file = OpenOptions::new().write(true).create_new(true).open(path);
        let writer = file.and_then(RecordWriter::writing_to);
        let writer =
            writer.map_err(|err| format!("{PLAY_INPUT_REPORT_FLAG} {}: {err}", path.display()))?;
        Ok(Self::new(path.to_path_buf(), writer))
    }

    fn new(path: PathBuf, writer: RecordWriter) -> Self {
        Self {
            path,
            writer,
            clock: None,
            open: None,
            first: None,
            next: 0,
            last_kind: None,
            last_present: None,
            level: None,
        }
    }

    pub(super) fn tick_ran(&mut self) {
        if let Some(open) = self.open.as_mut() {
            open.ticks += 1;
        }
    }

    /// The open frame's line, ended at `end`.
    fn close(&mut self, open: &OpenFrame, end: Instant, ended: FrameEnd) -> FrameRow {
        let in_play = open.in_play && ended.in_play;
        let swap = SwapSeen {
            before: open.swap_before,
            after: ended.swap,
        };
        let kind = FrameKind::of(swap, ended.load, self.last_kind, in_play);
        self.last_kind = Some(kind);
        let last_present = match open.presented_at {
            Some(at) => self.last_present.replace(at),
            None => None,
        };
        let interval = open.presented_at.zip(last_present);
        let first = *self.first.get_or_insert(open.start);
        let work = (end - open.start).saturating_sub(open.waited);
        let frame = self.next;
        self.next += 1;
        FrameRow {
            frame,
            at_ms: ms(open.start - first),
            kind,
            load: ended.load,
            ticks: open.ticks,
            presented: open.presented_at.is_some(),
            interval_ms: interval.map(|(at, last)| ms(at - last)),
            work_ms: in_play.then_some(ms(work)),
            wait_ms: in_play.then_some(ms(open.waited)),
            rows_composed: ended.counts.rows_composed,
            held_rows_composed: ended.counts.held_rows_composed,
            lights_promoted: ended.counts.lights_promoted,
        }
    }
}

/// What the App says of a frame as it ends.
struct FrameEnd {
    in_play: bool,
    swap: Option<u64>,
    load: Option<LoadPhase>,
    counts: FrameCounts,
}

impl super::PlayInput {
    /// The frame waited `nanos` for the display to give it a surface.
    pub(crate) fn note_surface_wait(&mut self, nanos: Option<u64>) {
        let open = self.record.as_mut().and_then(|record| record.open.as_mut());
        if let (Some(open), Some(nanos)) = (open, nanos) {
            open.waited += Duration::from_nanos(nanos);
        }
    }

    /// The frame was handed to the display, from `start` until now.
    pub(crate) fn note_present(&mut self, start: Instant) {
        let open = self.record.as_mut().and_then(|record| record.open.as_mut());
        if let Some(open) = open {
            let at = Instant::now();
            open.waited += at - start;
            open.presented_at = Some(at);
        }
    }
}

impl App {
    /// The timeline starts, and its record with the next frame.
    pub(super) fn start_frame_record(&mut self) {
        let Some(record) = self.play_input.record.as_mut() else {
            return;
        };
        let renderer = self.renderer.as_mut();
        let clock = renderer.map_or(FrameGpuClock::Off, |renderer| {
            renderer.enable_frame_gpu_clock()
        });
        record.clock = Some(clock);
        record.writer.send(Message::Clock(clock));
        log::info!(
            "[Play] a line for every frame goes to {}; GPU times: {clock:?}",
            record.path.display()
        );
    }

    /// A redraw began at `start`.
    pub(crate) fn open_recorded_frame(&mut self, start: Instant) {
        let swap_before = self.swap_under_way();
        let in_play = self.boot_state == BootState::Running;
        let Some(record) = self.play_input.record.as_mut() else {
            return;
        };
        let Some(clock) = record.clock else {
            return;
        };
        if clock != FrameGpuClock::Off
            && let Some(renderer) = self.renderer.as_mut()
        {
            renderer.set_frame_mark(Some(record.next));
        }
        record.open = Some(OpenFrame {
            start,
            swap_before,
            in_play,
            ticks: 0,
            waited: Duration::ZERO,
            presented_at: None,
        });
    }

    /// The redraw ended, wherever it returned. Its line goes to the writer, and
    /// after it every GPU time that has come back.
    pub(crate) fn close_recorded_frame(&mut self) {
        let record = self.play_input.record.as_mut();
        let Some(open) = record.and_then(|record| record.open.take()) else {
            return;
        };
        let end = Instant::now();
        let renderer = self.renderer.as_ref();
        let ended = FrameEnd {
            in_play: self.boot_state == BootState::Running,
            swap: self.swap_under_way(),
            load: self.beside_load_phase(),
            counts: renderer.map_or_else(FrameCounts::default, |renderer| renderer.frame_counts()),
        };
        let record = self.play_input.record.as_ref();
        let moved = record.is_some_and(|record| record.level != self.active_level_source);
        let level = moved.then(|| self.running_level_identity());
        let Some(record) = self.play_input.record.as_mut() else {
            return;
        };
        if let Some(level) = level {
            record.level.clone_from(&self.active_level_source);
            record.writer.send(Message::Level(level));
        }
        let row = record.close(&open, end, ended);
        let split = CpuSplit::of(row.work_ms, &self.cpu_timer);
        record.writer.send(Message::Frame { row, split });
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.take_frame_gpu_times(|frame, nanos| {
                record.writer.send(Message::Gpu { frame, nanos });
            });
        }
        if self.play_input.is_done()
            && let Err(reason) = self.finish_frame_record()
        {
            log::error!("[Play] {reason}");
        }
    }

    /// Writes what is left of the record, if there is one.
    pub(super) fn finish_frame_record(&mut self) -> Result<(), String> {
        let Some(mut record) = self.play_input.record.take() else {
            return Ok(());
        };
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.finish_frame_gpu_clock(GPU_TIMES_END_WAIT, |frame, nanos| {
                record.writer.send(Message::Gpu { frame, nanos });
            });
        }
        let path = record.path.display().to_string();
        let written = record.writer.finish();
        let written = written.map_err(|err| format!("the frame record {path}: {err}"))?;
        log::info!(
            "[Play] {} frames in {path}, {} of them with no GPU time",
            written.frames,
            written.without_gpu_time,
        );
        Ok(())
    }

    fn beside_load_phase(&self) -> Option<LoadPhase> {
        let load = self.level_loads.active()?;
        load.is_beside().then(|| match &load.phase {
            ActivePhase::Queued => LoadPhase::Queued,
            ActivePhase::Staged(_) => LoadPhase::Loading,
            ActivePhase::Ready(_) if self.held_level_has_settled() => LoadPhase::Held,
            ActivePhase::Ready(_) => LoadPhase::Settling,
        })
    }
}

#[cfg(test)]
pub(crate) mod tests;
