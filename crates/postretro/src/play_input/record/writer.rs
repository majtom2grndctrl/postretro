// Writes a windowed run's frames, one JSON line each, on its own thread. A
// frame's GPU time comes back frames later, so its line waits here for it.
// See: context/lib/development_guide.md §6.4

use std::collections::VecDeque;
use std::io::{self, Write};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread::JoinHandle;

use postretro_renderer::FrameGpuClock;
use serde::Serialize;

use super::row::FrameRow;
use super::split::{CpuSplit, StageTime};

/// Room for half a minute of messages at 60 Hz, reserved up front.
const MESSAGES: usize = 4096;
/// Frames a line waits for its GPU time: far past the renderer's own, which
/// come back within a few frames or never.
const LATEST_GPU_TIME: u64 = 240;

/// Why a line has no GPU time.
const OFF: &str = "off";
const NOT_DRAWN: &str = "not_drawn";
const NEVER_CAME: &str = "never_came";

pub(super) enum Message {
    /// The level every later frame ran in.
    Level(String),
    /// Where every later frame's GPU time comes from.
    Clock(FrameGpuClock),
    Frame {
        row: FrameRow,
        split: CpuSplit,
    },
    Gpu {
        frame: u64,
        nanos: u64,
    },
}

/// What a finished record holds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Written {
    pub(super) frames: u64,
    pub(super) without_gpu_time: u64,
}

pub(super) struct RecordWriter {
    messages: SyncSender<Message>,
    thread: JoinHandle<io::Result<Written>>,
    /// Messages the writer had no room for. The frame thread never waits.
    lost: u64,
}

impl RecordWriter {
    pub(super) fn writing_to(out: impl Write + Send + 'static) -> io::Result<Self> {
        let (messages, sent) = sync_channel(MESSAGES);
        let thread = std::thread::Builder::new()
            .name("frame-record".to_string())
            .spawn(move || write_all(out, &sent))?;
        Ok(Self {
            messages,
            thread,
            lost: 0,
        })
    }

    pub(super) fn send(&mut self, message: Message) {
        if self.messages.try_send(message).is_err() {
            self.lost += 1;
        }
    }

    /// Waits until every line is written. A record that misses a frame is an
    /// error: nothing may read it as whole.
    pub(super) fn finish(self) -> io::Result<Written> {
        drop(self.messages);
        let panicked = |_| Err(io::Error::other("its writer panicked"));
        let written = self.thread.join().unwrap_or_else(panicked)?;
        match self.lost {
            0 => Ok(written),
            lost => Err(io::Error::other(format!(
                "its writer fell behind and lost {lost} messages"
            ))),
        }
    }
}

#[derive(Serialize)]
struct Line<'a> {
    level: &'a str,
    #[serde(flatten)]
    row: FrameRow,
    gpu_ms: Option<f64>,
    /// The clock that timed it, or why none did.
    gpu: &'static str,
    /// On a frame over the limit alone: whether its stages follow, or why not.
    #[serde(skip_serializing_if = "Option::is_none")]
    cpu: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cpu_stages: Option<&'a [StageTime]>,
}

struct Waiting {
    level: usize,
    row: FrameRow,
    split: CpuSplit,
    clock: FrameGpuClock,
    nanos: Option<u64>,
}

impl Waiting {
    /// Its GPU time, or the word that none will come.
    fn is_settled(&self, newest: u64) -> bool {
        self.nanos.is_some()
            || self.why_untimed() != NEVER_CAME
            || newest - self.row.frame > LATEST_GPU_TIME
    }

    fn why_untimed(&self) -> &'static str {
        match self.clock {
            FrameGpuClock::Off => OFF,
            _ if !self.row.presented => NOT_DRAWN,
            _ => NEVER_CAME,
        }
    }

    fn source(&self) -> &'static str {
        match (self.nanos, self.clock) {
            (Some(_), FrameGpuClock::Timestamps) => "timestamps",
            (Some(_), _) => "submit_to_done",
            (None, _) => self.why_untimed(),
        }
    }
}

fn write_all(out: impl Write, sent: &Receiver<Message>) -> io::Result<Written> {
    let mut out = io::BufWriter::new(out);
    let mut levels: Vec<String> = vec![String::new()];
    let mut clock = FrameGpuClock::Off;
    let mut waiting: VecDeque<Waiting> = VecDeque::new();
    let mut written = Written::default();
    let mut newest = 0;
    for message in sent {
        match message {
            Message::Level(level) => levels.push(level),
            Message::Clock(started) => clock = started,
            Message::Frame { row, split } => {
                newest = row.frame;
                waiting.push_back(Waiting {
                    level: levels.len() - 1,
                    row,
                    split,
                    clock,
                    nanos: None,
                });
            }
            Message::Gpu { frame, nanos } => {
                if let Some(timed) = waiting.iter_mut().find(|line| line.row.frame == frame) {
                    timed.nanos = Some(nanos);
                }
            }
        }
        while let Some(line) = waiting.pop_front_if(|line| line.is_settled(newest)) {
            write_line(&mut out, &levels, &line, &mut written)?;
        }
    }
    for line in &waiting {
        write_line(&mut out, &levels, line, &mut written)?;
    }
    out.flush()?;
    Ok(written)
}

fn write_line(
    out: &mut impl Write,
    levels: &[String],
    line: &Waiting,
    written: &mut Written,
) -> io::Result<()> {
    written.frames += 1;
    written.without_gpu_time += u64::from(line.nanos.is_none());
    let text = Line {
        level: &levels[line.level],
        row: line.row,
        gpu_ms: line.nanos.map(|nanos| nanos as f64 / 1.0e6),
        gpu: line.source(),
        cpu: line.split.word(),
        cpu_stages: line.split.stages(),
    };
    serde_json::to_writer(&mut *out, &text)?;
    out.write_all(b"\n")
}
