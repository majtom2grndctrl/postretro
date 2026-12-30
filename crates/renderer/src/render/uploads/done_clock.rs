// When each marked frame's GPU work was done, on an adapter without timestamps:
// a callback of each of its submissions says so, and a thread of the clock's own
// polls for it, so no frame waits for its own answer.
// See: context/lib/rendering_pipeline.md §12

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{
    Receiver, RecvTimeoutError, SyncSender, TryRecvError, TrySendError, sync_channel,
};
use std::sync::{Arc, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::render::GpuDevice;
use crate::render::gpu_callbacks::CallbackRuns;
use crate::render::gpu_wait::{Patience, RETURN_LIMIT};
use crate::render::upload_thread::panic_message;

/// Submissions and frames' ends out at once, and answers not yet taken. A frame
/// with one past them goes untimed; the frame thread never waits for room.
const OUT: usize = 256;
/// How often the thread polls: the clock's grain. Each poll holds the device's
/// locks for an instant, where a wait would hold them until the work is done.
/// A wait with a time limit may also panic inside wgpu once another thread's
/// poll has emptied the queue.
const ASK_EVERY: Duration = Duration::from_micros(200);

/// What a marked frame did.
#[derive(Debug)]
enum Made {
    Submission {
        frame: u64,
        made: Submission,
    },
    /// It made its last.
    End {
        frame: u64,
    },
}

/// A submission, and its callback's word.
#[derive(Debug)]
struct Submission {
    /// It began here.
    at: Instant,
    /// No other thread submitted between it and the asking for its callback. wgpu
    /// hangs a callback on the newest submission, so otherwise it may be a later
    /// one's.
    alone: bool,
    ran: Word,
}

/// What became of a submission's callback; `None` for one dropped unrun.
type Word = Arc<OnceLock<Option<Ran>>>;

/// The callback's end of its [`Word`].
struct Telling(Word);

impl Telling {
    fn ran(&self) {
        let _ = self.0.set(Some(Ran {
            at: Instant::now(),
            call_began: CallbackRuns::began(),
        }));
    }
}

impl Drop for Telling {
    /// The first word stands.
    fn drop(&mut self) {
        let _ = self.0.set(None);
    }
}

/// A submission's callback ran, in whichever thread's poll or submit first
/// found the work done.
#[derive(Debug, Clone, Copy)]
struct Ran {
    at: Instant,
    /// When that call began. `None` in one that does not say.
    call_began: Option<Instant>,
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

/// How far a reading may be out. A callback that is held up, or that a poll
/// finds late, tells of an end long after it came: that frame reads long, and
/// the next one, which counts from the same end, short.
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
    /// It ends with why it stopped, or `None` once the clock hung up.
    thread: Option<JoinHandle<Option<String>>>,
    /// Ends the thread's wait for a callback that may never come.
    over: Arc<AtomicBool>,
    callbacks: CallbackRuns,
    /// The marked frame. `None` too once it goes untimed.
    open: Option<OpenFrame>,
}

#[derive(Clone, Copy)]
struct OpenFrame {
    frame: u64,
    /// The submission the queue has in hand began here.
    submitting: Option<Submitting>,
    submitted: bool,
}

#[derive(Clone, Copy)]
struct Submitting {
    at: Instant,
    /// The submits other threads had made; `None` with one under way.
    beside: Option<u64>,
}

impl DoneClock {
    pub(crate) fn start(device: &GpuDevice) -> std::io::Result<Self> {
        let (made, work) = sync_channel(OUT);
        let (answers, done) = sync_channel(OUT);
        let callbacks = device.callbacks().clone();
        callbacks.watch();
        let over = Arc::<AtomicBool>::default();
        let is_over = Arc::clone(&over);
        let device = device.clone();
        let thread = std::thread::Builder::new()
            .name("gpu-done-clock".to_string())
            .spawn(move || watch(&device, &work, &answers, &is_over))?;
        Ok(Self {
            made: Some(made),
            done,
            thread: Some(thread),
            over,
            callbacks,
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
            open.submitting = Some(Submitting {
                at: Instant::now(),
                beside: self.callbacks.submits_beside(),
            });
        }
    }

    /// `queue` took it, just now.
    pub(crate) fn submitted(&mut self, queue: &wgpu::Queue) {
        let Some(open) = self.open.as_mut() else {
            return;
        };
        let Some(Submitting { at, beside }) = open.submitting.take() else {
            return;
        };
        open.submitted = true;
        let ran = Word::default();
        let telling = Telling(Arc::clone(&ran));
        queue.on_submitted_work_done(move || telling.ran());
        let alone = beside.is_some() && self.callbacks.submits_beside() == beside;
        let submission = Made::Submission {
            frame: open.frame,
            made: Submission { at, alone, ran },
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

    /// Hands over what has come back. `Some` why, if the clock stopped by itself:
    /// nothing comes after.
    pub(crate) fn take(&mut self, sink: &mut impl FnMut(DoneSample)) -> Option<String> {
        loop {
            match self.done.try_recv() {
                Ok(sample) => sink(sample),
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => {
                    let why = self.why_it_stopped();
                    return Some(why.unwrap_or_else(|| "its thread ended".to_string()));
                }
            }
        }
    }

    /// Hands over what comes back within `timeout`, and stops the clock. `Some`
    /// why, if it had stopped by itself.
    pub(crate) fn finish(
        mut self,
        timeout: Duration,
        sink: &mut impl FnMut(DoneSample),
    ) -> Option<String> {
        self.made = None;
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.done.recv_timeout(left) {
                Ok(sample) => sink(sample),
                Err(RecvTimeoutError::Timeout) => return None,
                Err(RecvTimeoutError::Disconnected) => return self.why_it_stopped(),
            }
        }
    }

    /// Its thread's last word. The thread has hung up, so it is at its end.
    fn why_it_stopped(&mut self) -> Option<String> {
        let ended = self.thread.take()?.join();
        ended.unwrap_or_else(|panic| Some(panic_message(&*panic)))
    }
}

impl Drop for DoneClock {
    fn drop(&mut self) {
        self.made = None;
        self.over.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The thread's work. It ends once the clock hangs up, or with why it cannot
/// go on.
fn watch(
    device: &GpuDevice,
    work: &Receiver<Made>,
    answers: &SyncSender<DoneSample>,
    is_over: &AtomicBool,
) -> Option<String> {
    let mut busy = BusyTime::default();
    for made in work {
        match made {
            Made::Submission { frame, made } => {
                match wait_until_done(device, &made, is_over, RETURN_LIMIT) {
                    Ok(Some(end)) => busy.add(frame, made.at, end),
                    Ok(None) => return None,
                    Err(why) => return Some(why),
                }
            }
            Made::End { frame } => {
                if let Err(TrySendError::Disconnected(_)) = answers.try_send(busy.sample(frame)) {
                    return None;
                }
            }
        }
    }
    None
}

/// When `made` was done, or `None` if the clock is over first. An error once
/// nothing will say, or nothing has within `limit`: no later frame has an
/// answer either.
fn wait_until_done(
    device: &GpuDevice,
    made: &Submission,
    is_over: &AtomicBool,
    limit: Duration,
) -> Result<Option<End>, String> {
    let mut polls = Vec::new();
    let mut patience = Patience(limit);
    let mut last = Instant::now();
    while !is_over.load(Ordering::Relaxed) {
        if let Some(word) = made.ran.get() {
            let dropped = || "wgpu dropped a submission's callback".to_string();
            let ran = word.ok_or_else(dropped)?;
            return Ok(Some(made.end(ran, &polls)));
        }
        let began = Instant::now();
        let polled = device.poll(wgpu::PollType::Poll);
        polled.map_err(|error| format!("polling failed: {error}"))?;
        let ended = Instant::now();
        if made.ran.get().is_none() {
            polls.push(EmptyPoll { began, ended });
            if !patience.outlasts(ended - std::mem::replace(&mut last, ended)) {
                return Err(format!("no word of a submission came within {limit:?}"));
            }
            std::thread::sleep(ASK_EVERY);
        }
    }
    Ok(None)
}

/// A submission's end: when its callback told of it, and the earliest it can
/// have come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct End {
    first: Instant,
    seen: Instant,
}

/// A poll of the clock's own that a submission's callback had not run by the end
/// of.
#[derive(Debug, Clone, Copy)]
struct EmptyPoll {
    began: Instant,
    ended: Instant,
}

impl Submission {
    /// Its end, by its callback and the clock's `polls` until then.
    ///
    /// An empty poll does not say by itself that the work still ran: another
    /// thread's call may have found it done, and be yet to run the callback. One
    /// that ended before that call began does, and the work ran on past its start.
    fn end(&self, ran: Ran, polls: &[EmptyPoll]) -> End {
        let still_ran = ran.call_began.filter(|_| self.alone).and_then(|began| {
            let before = polls.partition_point(|poll| poll.ended <= began);
            polls[..before].last()
        });
        End {
            first: still_ran.map_or(self.at, |poll| poll.began),
            seen: ran.at,
        }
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
