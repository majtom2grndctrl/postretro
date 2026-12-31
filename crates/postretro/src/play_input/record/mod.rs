// `--play-input-report`: a line for every frame of an input timeline's run, in
// play and through a level change, with what the frame cost and what it was.
// See: context/lib/development_guide.md §6.4

mod row;
mod split;
mod writer;

use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use postretro_renderer::{FrameCounts, FrameGpuClock, SurfaceWait, TimedCall, TimedCalls};

use crate::App;
use crate::startup::cli_flags::PLAY_INPUT_REPORT_FLAG;
use crate::startup::level_loads::ActivePhase;
use crate::startup::{BootState, LevelSource};
use row::{FrameKind, FrameRow, LoadPhase, SwapSeen, ms, ms_from};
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
    /// The long GPU calls other threads make, from the timeline's start.
    calls: Option<TimedCalls>,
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
    acquire: Option<Wait>,
    present: Option<Wait>,
}

/// One wait for the display.
#[derive(Clone, Copy)]
struct Wait {
    start: Instant,
    time: Duration,
}

impl OpenFrame {
    fn waited(&self) -> Duration {
        let waits = [self.acquire, self.present].into_iter().flatten();
        waits.map(|wait| wait.time).sum()
    }

    fn presented_at(&self) -> Option<Instant> {
        self.present.map(|present| present.start + present.time)
    }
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
            calls: None,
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

    /// The GPU clock stopped by itself, if `stopped` says why.
    fn note_clock(&mut self, stopped: Option<String>) {
        if let Some(why) = stopped {
            log::error!("[Play] the GPU clock stopped, and later frames go untimed: {why}");
            self.writer.send(Message::ClockStopped(why));
        }
    }

    /// Every long call told since the last frame goes to the writer, once a
    /// first frame has set the clock they are told by.
    fn send_calls(&mut self) {
        let Some(first) = self.first else {
            return;
        };
        let Some(calls) = self.calls.take() else {
            return;
        };
        calls.take(|call| self.write_call(first, call));
        self.calls = Some(calls);
    }

    fn write_call(&mut self, first: Instant, call: TimedCall) {
        self.writer.send(Message::Call {
            start_ms: ms_from(first, call.start),
            end_ms: ms_from(first, call.end),
            call,
        });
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
        let presented_at = open.presented_at();
        let last_present = match presented_at {
            Some(at) => self.last_present.replace(at),
            None => None,
        };
        let interval = presented_at.zip(last_present);
        let first = *self.first.get_or_insert(open.start);
        let waited = open.waited();
        let work = (end - open.start).saturating_sub(waited);
        let time = |wait: Option<Wait>| wait.filter(|_| in_play).map(|wait| ms(wait.time));
        let from = |wait: Option<Wait>| {
            let wait = wait.filter(|_| in_play);
            wait.map(|wait| ms_from(first, wait.start))
        };
        let frame = self.next;
        self.next += 1;
        FrameRow {
            frame,
            at_ms: ms(open.start - first),
            kind,
            load: ended.load,
            ticks: open.ticks,
            presented: open.present.is_some(),
            interval_ms: interval.map(|(at, last)| ms(at - last)),
            work_ms: in_play.then_some(ms(work)),
            wait_ms: in_play.then_some(ms(waited)),
            acquire_ms: time(open.acquire),
            acquire_at_ms: from(open.acquire),
            present_ms: time(open.present),
            present_at_ms: from(open.present),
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
    /// The frame waited for the display to give it a surface.
    pub(crate) fn note_surface_wait(&mut self, wait: Option<SurfaceWait>) {
        let open = self.record.as_mut().and_then(|record| record.open.as_mut());
        if let Some(open) = open {
            open.acquire = wait.map(|wait| Wait {
                start: wait.start,
                time: Duration::from_nanos(wait.nanos),
            });
        }
    }

    /// The frame was handed to the display, from `start` until now.
    pub(crate) fn note_present(&mut self, start: Instant) {
        let open = self.record.as_mut().and_then(|record| record.open.as_mut());
        if let Some(open) = open {
            let time = start.elapsed();
            open.present = Some(Wait { start, time });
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
        let renderer = self.renderer.as_ref();
        record.calls = renderer.and_then(|renderer| renderer.listen_to_calls());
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
            acquire: None,
            present: None,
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
            let sink = |time| record.writer.send(Message::Gpu(time));
            let stopped = renderer.take_frame_gpu_times(sink);
            record.note_clock(stopped);
        }
        record.send_calls();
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
            let sink = |time| record.writer.send(Message::Gpu(time));
            let stopped = renderer.finish_frame_gpu_clock(GPU_TIMES_END_WAIT, sink);
            record.note_clock(stopped);
        }
        record.send_calls();
        if let Some(calls) = record.calls.as_ref() {
            record.writer.lose(calls.lost());
        }
        let path = record.path.display().to_string();
        let written = record.writer.finish();
        let written = written.map_err(|err| format!("the frame record {path}: {err}"))?;
        log::info!(
            "[Play] {} frames in {path}, {} of them with no GPU time{}; {} long GPU calls",
            written.frames,
            written.without_gpu_time,
            if written.clock_stopped {
                " (its clock stopped)"
            } else {
                ""
            },
            written.calls,
        );
        Ok(())
    }

    fn beside_load_phase(&self) -> Option<LoadPhase> {
        let load = self.level_loads.active()?;
        load.is_beside().then(|| match &load.phase {
            ActivePhase::Queued => LoadPhase::Queued,
            ActivePhase::Staged(_) => LoadPhase::Loading,
            ActivePhase::Ready(_) if self.held_level_has_settled() && load.script_vm_is_built() => {
                LoadPhase::Held
            }
            ActivePhase::Ready(_) => LoadPhase::Settling,
        })
    }
}

#[cfg(test)]
pub(crate) mod tests;
