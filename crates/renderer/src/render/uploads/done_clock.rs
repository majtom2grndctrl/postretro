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

/// One frame's answer: how long the GPU had its work in hand. Each submission
/// counts from its start, or from the end of the one before it where that came
/// later, to its own end; the time between them with none in hand does not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DoneSample {
    pub(crate) frame: u64,
    pub(crate) nanos: u64,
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
    let mut free_from: Option<Instant> = None;
    // The frame at work, and its time so far.
    let mut so_far = (0, Duration::ZERO);
    for made in work {
        match made {
            Made::Submission { frame, at, index } => {
                if !wait_until_done(device, &index) {
                    return;
                }
                let done = Instant::now();
                let from = free_from.replace(done).map_or(at, |free| free.max(at));
                if so_far.0 != frame {
                    so_far = (frame, Duration::ZERO);
                }
                so_far.1 += done.saturating_duration_since(from);
            }
            Made::End { frame } => {
                let nanos = u64::try_from(so_far.1.as_nanos()).unwrap_or(u64::MAX);
                let sample = DoneSample { frame, nanos };
                if let Err(TrySendError::Disconnected(_)) = answers.try_send(sample) {
                    return;
                }
            }
        }
    }
}

/// False once the device is gone: no later frame has an answer either.
fn wait_until_done(device: &GpuDevice, index: &wgpu::SubmissionIndex) -> bool {
    loop {
        match device.poll(wgpu::PollType::Wait {
            submission_index: Some(index.clone()),
            timeout: Some(Duration::ZERO),
        }) {
            Ok(_) => return true,
            Err(wgpu::PollError::Timeout) => std::thread::sleep(ASK_EVERY),
            Err(_) => return false,
        }
    }
}

#[cfg(test)]
#[path = "done_clock_tests.rs"]
mod tests;
