// When each marked frame's GPU work was done, on an adapter without timestamps:
// a thread asks the device about each of its submissions, so no frame waits
// for its own answer.
// See: context/lib/rendering_pipeline.md §12

use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::render::GpuDevice;

/// Submissions and frames' ends out at once, and answers not yet taken. A frame
/// with one past them goes untimed; the frame thread never waits for room.
const OUT: usize = 256;
/// How often the thread asks again: the clock's grain. Each ask holds the
/// device's locks for an instant, where a wait would hold them until the work
/// is done.
const ASK_EVERY: Duration = Duration::from_micros(200);

/// What a marked frame did.
#[derive(Debug)]
enum Made {
    /// A submission, begun `at`.
    Submission {
        frame: u64,
        at: Instant,
        index: wgpu::SubmissionIndex,
    },
    /// It made its last.
    End { frame: u64 },
}

/// How far past or short of the reading a frame's true time may be before the
/// reading is in doubt: several of the clock's grains.
const DOUBT_FROM: Duration = Duration::from_millis(1);

/// One frame's answer: how long the GPU had its work in hand. Each submission
/// counts from its start, or from the end of the one before it where that came
/// later, to its own end; the time between them with none in hand does not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DoneSample {
    pub(crate) frame: u64,
    pub(crate) nanos: u64,
    /// `None` for a reading good to [`DOUBT_FROM`].
    pub(crate) doubt: Option<ClockDoubt>,
}

/// How far a reading may be out. An ask that is held up, or that comes late,
/// sees an end long after it came: that frame reads long, and the next one,
/// which counts from the same end, short.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockDoubt {
    /// The most the frame's own end can have come before it was seen.
    pub late: u64,
    /// The true time is no less than this, and no more than `most`.
    pub least: u64,
    pub most: u64,
}

pub(crate) struct DoneClock {
    /// `None` once the clock stops: the thread ends when it hangs up.
    made: Option<SyncSender<Made>>,
    done: Receiver<DoneSample>,
    thread: Option<JoinHandle<()>>,
    /// The marked frame. `None` too once it goes untimed.
    open: Option<OpenFrame>,
}

#[derive(Clone, Copy)]
struct OpenFrame {
    frame: u64,
    /// The submission the queue has in hand began here.
    submitting: Option<Instant>,
    submitted: bool,
}

impl DoneClock {
    pub(crate) fn start(device: &GpuDevice) -> std::io::Result<Self> {
        let (made, work) = sync_channel(OUT);
        let (answers, done) = sync_channel(OUT);
        let device = device.clone();
        let thread = std::thread::Builder::new()
            .name("gpu-done-clock".to_string())
            .spawn(move || watch(&device, &work, &answers))?;
        Ok(Self {
            made: Some(made),
            done,
            thread: Some(thread),
            open: None,
        })
    }

    /// `Some` frame's submissions come next; `None` ends the marks.
    pub(crate) fn mark(&mut self, frame: Option<u64>) {
        self.open = frame.map(|frame| OpenFrame {
            frame,
            submitting: None,
            submitted: false,
        });
    }

    /// The queue is about to take a submission.
    pub(crate) fn submitting(&mut self) {
        if let Some(open) = self.open.as_mut() {
            open.submitting = Some(Instant::now());
        }
    }

    pub(crate) fn submitted(&mut self, index: &wgpu::SubmissionIndex) {
        let Some(open) = self.open.as_mut() else {
            return;
        };
        let Some(at) = open.submitting.take() else {
            return;
        };
        open.submitted = true;
        let submission = Made::Submission {
            frame: open.frame,
            at,
            index: index.clone(),
        };
        if !self.tell(submission) {
            self.open = None;
        }
    }

    /// The marked frame made its last submission.
    pub(crate) fn close_frame(&mut self) {
        if let Some(open) = self.open.take()
            && open.submitted
        {
            self.tell(Made::End { frame: open.frame });
        }
    }

    /// Whether there was room.
    fn tell(&self, made: Made) -> bool {
        let out = self.made.as_ref();
        out.is_some_and(|out| out.try_send(made).is_ok())
    }

    pub(crate) fn take(&mut self, sink: &mut impl FnMut(DoneSample)) {
        self.done.try_iter().for_each(sink);
    }

    /// Hands over what comes back within `timeout`, and stops the clock.
    pub(crate) fn finish(mut self, timeout: Duration, sink: &mut impl FnMut(DoneSample)) {
        self.made = None;
        let deadline = Instant::now() + timeout;
        while let Ok(sample) = self
            .done
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            sink(sample);
        }
    }
}

impl Drop for DoneClock {
    fn drop(&mut self) {
        self.made = None;
        // An answer nobody takes: the thread stops at its next one.
        self.done = sync_channel(0).1;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn watch(device: &GpuDevice, work: &Receiver<Made>, answers: &SyncSender<DoneSample>) {
    let mut busy = BusyTime::default();
    for made in work {
        match made {
            Made::Submission { frame, at, index } => {
                let Some(end) = wait_until_done(device, at, &index) else {
                    return;
                };
                busy.add(frame, at, end);
            }
            Made::End { frame } => {
                if let Err(TrySendError::Disconnected(_)) = answers.try_send(busy.sample(frame)) {
                    return;
                }
            }
        }
    }
}

/// When a submission begun `at` was done. `None` once the device is gone: no
/// later frame has an answer either.
fn wait_until_done(device: &GpuDevice, at: Instant, index: &wgpu::SubmissionIndex) -> Option<End> {
    let mut asks = Asks::from(at);
    loop {
        let asked = Instant::now();
        let is_done = match device.poll(wgpu::PollType::Wait {
            submission_index: Some(index.clone()),
            timeout: Some(Duration::ZERO),
        }) {
            Ok(_) => true,
            Err(wgpu::PollError::Timeout) => false,
            Err(_) => return None,
        };
        if let Some(end) = asks.answered(asked, Instant::now(), is_done) {
            return Some(end);
        }
        std::thread::sleep(ASK_EVERY);
    }
}

/// A submission's end: when the clock saw it, and the earliest it can have come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct End {
    first: Instant,
    seen: Instant,
}

/// The asks about one submission.
struct Asks {
    /// It was not done yet here.
    running: Instant,
}

impl Asks {
    fn from(at: Instant) -> Self {
        Self { running: at }
    }

    /// The device answered at `answered` what it was asked at `asked`. Its look
    /// at the GPU lies somewhere between, so "not done" holds for `asked` alone.
    fn answered(&mut self, asked: Instant, answered: Instant, is_done: bool) -> Option<End> {
        if is_done {
            return Some(End {
                first: self.running,
                seen: answered,
            });
        }
        self.running = asked;
        None
    }
}

/// The frame at work: its time as read, and the least and the most it can be.
#[derive(Debug, Default)]
struct BusyTime {
    frame: Option<u64>,
    read: Duration,
    least: Duration,
    most: Duration,
    /// The last submission's end, of whichever frame.
    last: Option<End>,
    /// That end, as the least and the most of this frame count from it.
    least_from: Option<Instant>,
    most_from: Option<Instant>,
}

impl BusyTime {
    /// `frame` made a submission `at`, which came to `end`.
    fn add(&mut self, frame: u64, at: Instant, end: End) {
        let last = self.last;
        if self.frame != Some(frame) {
            *self = Self {
                frame: Some(frame),
                last,
                least_from: last.map(|last| last.seen),
                most_from: last.map(|last| last.first),
                ..Self::default()
            };
        }
        // The queue runs in order: no end comes before the last one's.
        let first = last.map_or(end.first, |last| last.first.max(end.first));
        let since = |from: Option<Instant>, until: Instant| {
            until.saturating_duration_since(from.map_or(at, |from| from.max(at)))
        };
        self.read += since(last.map(|last| last.seen), end.seen);
        self.least += since(self.least_from, first);
        self.most += since(self.most_from, end.seen);
        self.least_from = self.least_from.max(Some(first));
        self.most_from = Some(end.seen);
        self.last = Some(End { first, ..end });
    }

    /// The answer for `frame`, which made its last submission.
    fn sample(&self, frame: u64) -> DoneSample {
        let nanos = |time: Duration| u64::try_from(time.as_nanos()).unwrap_or(u64::MAX);
        let late = self.last.map(|last| last.seen - last.first);
        let doubt = ClockDoubt {
            late: nanos(late.unwrap_or_default()),
            least: nanos(self.least),
            most: nanos(self.most),
        };
        let out = (self.read - self.least).max(self.most - self.read);
        DoneSample {
            frame,
            nanos: nanos(self.read),
            doubt: (out >= DOUBT_FROM).then_some(doubt),
        }
    }
}

#[cfg(test)]
#[path = "done_clock_tests.rs"]
mod tests;
