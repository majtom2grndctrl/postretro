// Renderer-owned upload thread: off-main GPU creation with per-job error scopes, and an in-play lane whose jobs run, in their own order, ahead of every job queued behind the one running.
// See: context/lib/boot_sequence.md §2 · context/lib/rendering_pipeline.md §1, §4 (Bounded lightmap pool)

use crate::render::GpuDevice;
use crate::render::level_work::LevelWork;
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;

use super::upload_writes::ChunkedWrites;
#[cfg(feature = "test-seams")]
use super::upload_writes::{UploadWriteLedger, UploadWrites};

/// How long the thread waits for another job before it drops its staging:
/// past any gap between one load's jobs, so a load builds the set once. A
/// pool growing in play makes one block again, for its small tables.
const STAGING_IDLE: Duration = Duration::from_secs(1);

/// What a job sees on the upload thread: a clone of the renderer's device,
/// and the staging writer every write goes through (the raw queue stays
/// inside it). Nothing a job creates is reachable from the frame path until
/// the main thread installs its result.
pub struct UploadContext {
    pub device: GpuDevice,
    /// The upload thread's writes, submitted in bounded batches.
    pub(crate) writes: ChunkedWrites,
}

/// Why an upload job produced no result.
#[derive(Debug)]
pub enum UploadError {
    /// A wgpu validation or out-of-memory error raised inside the job,
    /// captured by the job's error scope instead of wgpu's panicking default.
    Wgpu(String),
    /// A write could not be staged: it broke a rule of the queue method it
    /// stands in for, a staging block failed to map again, or the GPU
    /// stopped giving them back.
    Staging(String),
    /// The job panicked; the thread caught it and keeps serving.
    Panicked(String),
    /// The upload thread is gone, so the job's result will never arrive.
    ThreadGone,
}

impl std::fmt::Display for UploadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Wgpu(error) => write!(f, "upload job raised a wgpu error: {error}"),
            Self::Staging(error) => write!(f, "upload job could not stage a write: {error}"),
            Self::Panicked(message) => write!(f, "upload job panicked: {message}"),
            Self::ThreadGone => write!(f, "upload thread is gone"),
        }
    }
}

impl std::error::Error for UploadError {}

type Job = Box<dyn FnOnce(&UploadContext) + Send + 'static>;

/// Jobs for the level in play, run ahead of every queued job: a growing
/// lightmap pool's generation never waits behind a level load's build.
type InPlayLane = std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<Job>>>;

/// Run every in-play job queued so far, oldest first.
fn run_in_play(lane: &InPlayLane, context: &UploadContext) {
    loop {
        let next = lane
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .pop_front();
        let Some(job) = next else {
            return;
        };
        job(context);
    }
}

/// The next queued job, or `None` once the owner dropped the channel. A
/// thread left without one for [`STAGING_IDLE`] drops the staging it holds,
/// so the load that needed it is over, cancelled or not.
fn next_job(jobs: &mpsc::Receiver<Job>, writes: &ChunkedWrites) -> Option<Job> {
    while writes.holds_staging() {
        match jobs.recv_timeout(STAGING_IDLE) {
            Ok(job) => return Some(job),
            Err(mpsc::RecvTimeoutError::Timeout) => writes.release_staging(),
            Err(mpsc::RecvTimeoutError::Disconnected) => return None,
        }
    }
    jobs.recv().ok()
}

/// One thread that runs GPU creation jobs in submission order, the in-play
/// lane's ahead of the rest.
pub struct UploadThread {
    jobs: Option<mpsc::Sender<Job>>,
    in_play: InPlayLane,
    level_work: std::sync::Arc<LevelWork>,
    // Kept, not joined: see `Drop`. Handed off by `take_retirement`.
    handle: Option<JoinHandle<()>>,
    #[cfg(feature = "test-seams")]
    ledger: std::sync::Arc<UploadWriteLedger>,
}

impl UploadThread {
    pub fn spawn(device: GpuDevice, queue: wgpu::Queue) -> std::io::Result<Self> {
        let (jobs, receiver) = mpsc::channel::<Job>();
        let in_play = InPlayLane::default();
        let thread_in_play = std::sync::Arc::clone(&in_play);
        let level_work = std::sync::Arc::clone(device.level_work());
        #[cfg(feature = "test-seams")]
        let ledger = std::sync::Arc::<UploadWriteLedger>::default();
        #[cfg(feature = "test-seams")]
        let thread_ledger = std::sync::Arc::clone(&ledger);
        let handle = std::thread::Builder::new()
            .name("render-upload".into())
            .spawn(move || {
                let writes = ChunkedWrites::new(
                    device.clone(),
                    queue,
                    #[cfg(feature = "test-seams")]
                    thread_ledger,
                );
                let context = UploadContext { device, writes };
                // Buffers created with contents on this thread stage them
                // through the jobs' own writer.
                let _thread_writes = context.writes.install_on_thread();
                // A closed channel (the owner dropped) ends the thread. Each
                // in-play job sends a wake after it is queued, so none waits
                // on a later job to run.
                while let Some(job) = next_job(&receiver, &context.writes) {
                    run_in_play(&thread_in_play, &context);
                    job(&context);
                }
            })?;
        Ok(Self {
            jobs: Some(jobs),
            in_play,
            level_work,
            handle: Some(handle),
            #[cfg(feature = "test-seams")]
            ledger,
        })
    }

    /// This thread's write counts (test seam, pin P13).
    #[cfg(feature = "test-seams")]
    pub fn writes(&self) -> UploadWrites {
        self.ledger.read()
    }

    /// Queue `job` and return a handle the caller polls. The job's GPU writes
    /// are submitted before its result is sent, so a result in hand means its
    /// writes precede any later submit on any thread. Tests' polling form of
    /// [`Self::submit_then`]; production jobs deliver through that.
    #[cfg(test)]
    pub(crate) fn submit<T: Send + 'static>(
        &self,
        job: impl FnOnce(&UploadContext) -> Result<T, UploadError> + Send + 'static,
    ) -> PendingUpload<T> {
        let (result_tx, result_rx) = mpsc::channel();
        // The receiver may be gone (a cancelled load); nothing waits then. A
        // send failure in `submit_then` drops this sender, so the pending
        // handle reads `ThreadGone`.
        self.submit_then(job, move |result| {
            let _ = result_tx.send(result);
        });
        PendingUpload { result: result_rx }
    }

    /// Queue `job`, then hand its result to `deliver` on the upload thread,
    /// after the job's flush and error scopes, before the next job starts. A
    /// later job therefore observes everything `deliver` published. If the
    /// thread is gone, both closures drop unrun. A panic in `deliver` is
    /// contained and logged, so the thread keeps serving later jobs; turning
    /// it into the job's own failure is the deliverer's (a level build's
    /// does).
    pub(crate) fn submit_then<T: 'static>(
        &self,
        job: impl FnOnce(&UploadContext) -> Result<T, UploadError> + Send + 'static,
        deliver: impl FnOnce(Result<T, UploadError>) + Send + 'static,
    ) {
        if let Some(submitter) = self.submitter() {
            submitter.submit_then(job, deliver);
        }
    }

    /// A handle that queues jobs on this thread from any thread; `None` once
    /// the thread is retired.
    pub(crate) fn submitter(&self) -> Option<UploadSubmitter> {
        self.jobs.clone().map(|jobs| UploadSubmitter {
            jobs,
            in_play: std::sync::Arc::clone(&self.in_play),
            level_work: std::sync::Arc::clone(&self.level_work),
        })
    }

    /// Close the job queue and hand off the thread for a poll-and-join
    /// retirement. Jobs already queued still run (on this device; their
    /// results reach dropped receivers), then the thread ends. Later
    /// submissions read `ThreadGone`. `None` once taken.
    pub(crate) fn take_retirement(&mut self) -> Option<UploadRetirement> {
        self.jobs.take();
        self.handle.take().map(UploadRetirement::from_thread)
    }
}

/// Queues jobs on one upload thread from any thread. Cloned into a level
/// build's builder, so pool tasks queue their parts directly.
#[derive(Clone)]
pub(crate) struct UploadSubmitter {
    jobs: mpsc::Sender<Job>,
    in_play: InPlayLane,
    level_work: std::sync::Arc<LevelWork>,
}

impl UploadSubmitter {
    /// [`UploadThread::submit_then`] from any thread. Returns `false`, with
    /// both closures dropped unrun, when the thread is gone.
    pub(crate) fn submit_then<T: 'static>(
        &self,
        job: impl FnOnce(&UploadContext) -> Result<T, UploadError> + Send + 'static,
        deliver: impl FnOnce(Result<T, UploadError>) + Send + 'static,
    ) -> bool {
        self.jobs.send(self.wrap_job(job, deliver)).is_ok()
    }

    /// [`Self::submit_then`] on the in-play lane: the job runs after the one
    /// running now and ahead of every job queued through `submit_then`, in
    /// order with the lane's others. For the level in play's own work, which
    /// must not wait behind a level load's build. Returns `false`, with both
    /// closures dropped unrun, when the thread is gone.
    pub(crate) fn submit_in_play<T: 'static>(
        &self,
        job: impl FnOnce(&UploadContext) -> Result<T, UploadError> + Send + 'static,
        deliver: impl FnOnce(Result<T, UploadError>) + Send + 'static,
    ) -> bool {
        let job = self.wrap_job(job, deliver);
        self.in_play
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push_back(job);
        // The wake runs the lane before itself, whatever is queued ahead.
        let woken = self.jobs.send(Box::new(|_| {})).is_ok();
        if !woken {
            // Nothing will run the lane again: its jobs drop unrun here.
            drop(std::mem::take(
                &mut *self
                    .in_play
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
            ));
        }
        woken
    }

    /// `job` under its error scopes and the submitter's claim, then `deliver`.
    /// The claim's level counts the job as open work from here until it ends,
    /// run or dropped unrun.
    fn wrap_job<T: 'static>(
        &self,
        job: impl FnOnce(&UploadContext) -> Result<T, UploadError> + Send + 'static,
        deliver: impl FnOnce(Result<T, UploadError>) + Send + 'static,
    ) -> Job {
        // Claims are per thread, so the job carries the submitter's family and
        // lifetime and reopens them on the upload thread: what it creates there
        // reads in the submitter's row from creation, never in `unclaimed`.
        let claim = postretro_memory::current_claim();
        let level_work = claim.and_then(|claim| self.level_work.begin(claim.lifetime));
        Box::new(move |context| {
            // Dropped last: what the job made is on the ledger by then.
            let _level_work = level_work;
            let _claim = claim.map(postretro_memory::scope_claim);
            let result = run_job(context, job);
            // Delivery runs outside the job's `catch_unwind`; a panic here
            // must not end the thread every later job (other loads') needs.
            if let Err(payload) =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| deliver(result)))
            {
                log::error!(
                    "[Renderer] upload job delivery panicked: {}",
                    panic_message(payload.as_ref())
                );
            }
        })
    }
}

/// A torn-down renderer's upload thread, joined only once it has finished.
/// Dropping it detaches the thread: nothing here ever blocks.
#[derive(Debug)]
pub struct UploadRetirement {
    handle: Option<JoinHandle<()>>,
}

impl UploadRetirement {
    /// Retire any finished-or-finishing thread; the app's tests build one
    /// from a plain thread, since a real upload thread needs a device.
    pub fn from_thread(handle: JoinHandle<()>) -> Self {
        Self {
            handle: Some(handle),
        }
    }

    /// `true` once the thread has finished and been joined. Joins only when
    /// `is_finished`, so the join returns at once; never waits.
    pub fn try_finish(&mut self) -> bool {
        match &self.handle {
            Some(handle) if !handle.is_finished() => false,
            Some(_) => {
                if let Some(handle) = self.handle.take() {
                    // A job panic was caught inside the thread; a join error
                    // here would mean the loop itself panicked, with nothing
                    // left to recover.
                    let _ = handle.join();
                }
                true
            }
            None => true,
        }
    }
}

/// One job under its error scopes, then the flush, then the scopes' verdict.
fn run_job<T>(
    context: &UploadContext,
    job: impl FnOnce(&UploadContext) -> Result<T, UploadError>,
) -> Result<T, UploadError> {
    // The job records GPU work that only its flush below submits. A resource
    // the job drops in between may still be used by that work, and the main
    // thread can close and complete a memory-ledger epoch meanwhile, which
    // would free the row early. The recording span parks this thread's drops
    // until it ends, just after the flush.
    let recording = context.device.ledger().recording();
    // Error scopes are per thread, so these see only this job's errors.
    let validation = context
        .device
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let out_of_memory = context
        .device
        .push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job(context)))
        .unwrap_or_else(|payload| Err(UploadError::Panicked(panic_message(payload.as_ref()))));
    // Submit every write the job staged before the result can be handed back,
    // so the hand-back never precedes the flush (pin P13). It may poll, which
    // panics on a lost device: that too is the job's failure, for a dead
    // thread would leave every later job's owner waiting for its result.
    let flushed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        context.writes.flush();
    }));
    let result = match flushed {
        Ok(()) => result,
        Err(payload) => {
            context.writes.abandon();
            result.and(Err(UploadError::Panicked(panic_message(payload.as_ref()))))
        }
    };
    drop(recording);
    // Scopes pop in reverse push order.
    let out_of_memory = pollster::block_on(out_of_memory.pop());
    let validation = pollster::block_on(validation.pop());
    // Taken whatever the job's outcome, so it never reads as the next job's.
    let staging = context.writes.take_failure();
    // A wgpu error explains a staging failure it caused, so it reports first.
    let result = result.and_then(|value| match (validation.or(out_of_memory), staging) {
        (Some(error), _) => Err(UploadError::Wgpu(error.to_string())),
        (None, Some(error)) => Err(UploadError::Staging(error)),
        (None, None) => Ok(value),
    });
    if result.is_err() {
        context.writes.release_zero_source();
    }
    result
}

/// A caught panic's message, for an [`UploadError::Panicked`].
pub(in crate::render) fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|message| message.to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "non-string panic payload".to_string())
}

impl Drop for UploadThread {
    fn drop(&mut self) {
        // Closing the job channel ends the thread after its current job. No
        // join: this runs on the event-loop thread, which must never wait on a
        // stage thread; retirement polls and joins elsewhere.
        self.jobs.take();
    }
}

/// A job's result, polled without blocking (tests).
#[cfg(test)]
pub(crate) struct PendingUpload<T> {
    result: mpsc::Receiver<Result<T, UploadError>>,
}

#[cfg(test)]
impl<T> PendingUpload<T> {
    /// `None` while the job runs. Never blocks.
    pub fn try_take(&mut self) -> Option<Result<T, UploadError>> {
        match self.result.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err(UploadError::ThreadGone)),
        }
    }
}

#[cfg(test)]
#[path = "upload_thread_tests.rs"]
pub(super) mod tests;
