// The stream thread's loop, its lanes, and each batch's build into slices.
// See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds)

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread::Thread;
use std::time::Instant;

use super::{BuildClock, BuiltBatch, StreamJob};
use crate::render::uploads::{SliceBound, StagingCounts, StagingPool};
use crate::render::{GpuBuffer, GpuDevice};

/// Largest lane scratch kept between builds; a larger batch's is released.
const MAX_RETAINED_SCRATCH_BYTES: usize = 16 * 1024 * 1024;

type Leftovers = Box<dyn Send>;

enum Command {
    Open {
        lane: u64,
        pool: StagingPool,
        bound: SliceBound,
        label: &'static str,
        out: mpsc::Sender<LaneMessage>,
        cancel: Arc<AtomicU64>,
        scratch_row: postretro_memory::HostRow,
        clock: BuildClock,
    },
    Job {
        lane: u64,
        ticket: u64,
        job: Box<dyn StreamJob>,
    },
    /// A landed slice's staging, recycled once its submission completes.
    Recycle { lane: u64, staging: GpuBuffer },
    /// Anything the frame thread hands back to drop here.
    Discard(Leftovers),
    /// The lane's owner is gone: drop its pool, scratch and everything out.
    Close { lane: u64, leftovers: Leftovers },
    /// CPU work the frame thread hands off, run in order with the jobs (a
    /// replacement clear's fresh session), and test handshakes (`lane`
    /// `None`). A panic in it fails its lane, as a failed build does.
    Run {
        lane: Option<u64>,
        work: Box<dyn FnOnce() + Send>,
    },
    /// Test only: end the thread as if it had died.
    #[cfg(test)]
    Exit,
}

/// One finished slice of a batch: commands the frame thread submits, and the
/// staging they read, which goes back to the thread once submitted.
pub(crate) struct BuiltSlice {
    pub(crate) ticket: u64,
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) index: u32,
    /// The batch's last slice: once it is submitted, the batch has landed.
    pub(crate) last: bool,
    /// `None` only for an empty batch's one marker slice.
    pub(crate) commands: Option<wgpu::CommandBuffer>,
    pub(crate) staging: Option<GpuBuffer>,
    pub(crate) bytes: u64,
    pub(crate) copies: u32,
    /// On the last slice: the whole batch's build time on the stream thread.
    pub(crate) build_nanos: u64,
    /// On the last slice of a batch packed by hand (tests): its byte vector.
    pub(crate) scratch: Option<Vec<u8>>,
    /// The batch records this slice lands (test slice log).
    #[cfg(test)]
    pub(crate) records: std::ops::Range<usize>,
}

/// What a lane receives, in request order.
pub(crate) enum LaneMessage {
    Slice(BuiltSlice),
    /// A build failed (`ticket`), or work handed to the lane panicked
    /// (`None`): either is fatal to the lane.
    Failed {
        ticket: Option<u64>,
        reason: String,
    },
}

/// The renderer's one stream thread. Cheap to clone: every clone and every
/// lane holds the thread's command channel, and the thread ends once all of
/// them are gone. Dropping never joins.
#[derive(Clone)]
pub(crate) struct StreamThread {
    commands: CommandSender,
    next_lane: Arc<AtomicU64>,
}

/// Work picked up ahead of every queued job, a growth's sizing, with the
/// lane a panic in it fails.
type RunAhead = (u64, Box<dyn FnOnce() + Send>);

/// The thread's command channels and its wake. The thread parks, never
/// blocks on a channel, because surplus staging must wake it too, from a map
/// callback that may not allocate, as a channel send does
/// (`uploads::surplus_staging`).
#[derive(Clone)]
struct CommandSender {
    commands: mpsc::Sender<Command>,
    ahead: mpsc::Sender<RunAhead>,
    // Drops after the channels: the last sender's drop ends the thread.
    thread: WakeOnDrop,
}

#[derive(Clone)]
struct WakeOnDrop(Thread);

impl Drop for WakeOnDrop {
    fn drop(&mut self) {
        self.0.unpark();
    }
}

impl CommandSender {
    /// `Err` when the thread is gone: the command drops here.
    fn send(&self, command: Command) -> Result<(), ThreadGone> {
        self.commands.send(command).map_err(|_| ThreadGone)?;
        self.thread.0.unpark();
        Ok(())
    }

    fn send_ahead(&self, work: RunAhead) -> Result<(), ThreadGone> {
        self.ahead.send(work).map_err(|_| ThreadGone)?;
        self.thread.0.unpark();
        Ok(())
    }
}

impl StreamThread {
    pub(crate) fn spawn(device: GpuDevice) -> std::io::Result<Self> {
        let (commands, receiver) = mpsc::channel();
        let (ahead, ahead_receiver) = mpsc::channel();
        let handle = std::thread::Builder::new()
            .name("render-stream".into())
            .spawn(move || run(device, receiver, ahead_receiver))?;
        Ok(Self {
            commands: CommandSender {
                commands,
                ahead,
                thread: WakeOnDrop(handle.thread().clone()),
            },
            next_lane: Arc::new(AtomicU64::new(0)),
        })
    }

    /// Open a lane that builds with `pool` and cuts slices at `bound`, each
    /// slice's encoder labelled `label` (trace reducers group by it). The
    /// pool moves to the thread; `counts` still reads it. `scratch_row`
    /// reports the byte vector the lane keeps between builds.
    pub(crate) fn open_lane(
        &self,
        pool: StagingPool,
        bound: SliceBound,
        label: &'static str,
        scratch_row: postretro_memory::HostRow,
    ) -> StreamLane {
        let lane = self.next_lane.fetch_add(1, Ordering::Relaxed);
        let (out, slices) = mpsc::channel();
        let cancel = Arc::new(AtomicU64::new(0));
        let counts = pool.counts_reader();
        let clock = BuildClock::default();
        let opened = self
            .commands
            .send(Command::Open {
                lane,
                pool,
                bound,
                label,
                out,
                cancel: Arc::clone(&cancel),
                scratch_row,
                clock: clock.clone(),
            })
            .is_ok();
        StreamLane {
            id: lane,
            commands: self.commands.clone(),
            slices: Some(slices),
            cancel,
            next_ticket: 0,
            counts,
            clock,
            gone: !opened,
        }
    }

    /// Run `work` on the thread after everything sent before it (test
    /// handshakes: park, wait for idle).
    #[cfg(test)]
    pub(crate) fn run_on_thread(&self, work: impl FnOnce() + Send + 'static) {
        let _ = self.commands.send(Command::Run {
            lane: None,
            work: Box::new(work),
        });
    }

    /// Return once every job sent so far is built and its slices are on
    /// their lane (test only).
    #[cfg(test)]
    pub(crate) fn wait_idle(&self) {
        let (send, receive) = std::sync::mpsc::channel();
        self.run_on_thread(move || send.send(()).unwrap());
        receive.recv().expect("the stream thread answers");
    }

    /// Hold the thread until the sender is sent to or dropped (test only).
    #[cfg(test)]
    pub(crate) fn park(&self) -> std::sync::mpsc::Sender<()> {
        let (send, receive) = std::sync::mpsc::channel::<()>();
        self.run_on_thread(move || {
            let _ = receive.recv();
        });
        send
    }

    /// The thread's counted streaming work since the last read (test only).
    #[cfg(test)]
    pub(crate) fn take_work(&self) -> crate::render::uploads::work_counters::StreamWork {
        let (send, receive) = std::sync::mpsc::channel();
        self.run_on_thread(move || {
            send.send(crate::render::uploads::work_counters::take())
                .unwrap();
        });
        receive.recv().expect("the stream thread answers")
    }

    /// End the thread after everything sent before it (test only).
    #[cfg(test)]
    pub(crate) fn exit(&self) {
        let _ = self.commands.send(Command::Exit);
    }
}

/// The frame side of one consumer's lane: sends jobs, receives slices.
/// Dropping it closes the lane on the thread, which drops what is still out
/// there, off the frame thread.
pub(crate) struct StreamLane {
    id: u64,
    commands: CommandSender,
    slices: Option<mpsc::Receiver<LaneMessage>>,
    cancel: Arc<AtomicU64>,
    next_ticket: u64,
    #[cfg_attr(not(any(test, feature = "dev-tools")), allow(dead_code))]
    counts: StagingCounts,
    clock: BuildClock,
    gone: bool,
}

/// The stream thread is gone: nothing sent reaches it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ThreadGone;

impl StreamLane {
    /// Queue `job`; its slices come back under the returned ticket.
    pub(crate) fn send(&mut self, job: Box<dyn StreamJob>) -> Result<u64, ThreadGone> {
        let ticket = self.next_ticket;
        self.next_ticket += 1;
        if self.gone
            || self
                .commands
                .send(Command::Job {
                    lane: self.id,
                    ticket,
                    job,
                })
                .is_err()
        {
            self.gone = true;
            return Err(ThreadGone);
        }
        Ok(ticket)
    }

    /// The ticket the next job takes.
    pub(crate) fn next_ticket(&self) -> u64 {
        self.next_ticket
    }

    /// The next message if one has arrived.
    pub(crate) fn try_recv(&mut self) -> Result<Option<LaneMessage>, ThreadGone> {
        let Some(slices) = self.slices.as_ref() else {
            return Err(ThreadGone);
        };
        match slices.try_recv() {
            Ok(message) => Ok(Some(message)),
            Err(mpsc::TryRecvError::Empty) if !self.gone => Ok(None),
            Err(_) => {
                self.gone = true;
                Err(ThreadGone)
            }
        }
    }

    /// Wait for the next message: capture's synchronous path and the
    /// fixed-count landing of tests.
    pub(crate) fn recv(&mut self) -> Result<LaneMessage, ThreadGone> {
        let Some(slices) = self.slices.as_ref() else {
            return Err(ThreadGone);
        };
        slices.recv().map_err(|_| {
            self.gone = true;
            ThreadGone
        })
    }

    /// Return a submitted slice's staging, to recycle on the thread.
    pub(crate) fn recycle(&self, staging: GpuBuffer) {
        // With the thread gone nothing can drop it elsewhere.
        let _ = self.commands.send(Command::Recycle {
            lane: self.id,
            staging,
        });
    }

    /// Drop `leftovers` on the thread.
    pub(crate) fn discard(&self, leftovers: impl Send + 'static) {
        let _ = self.commands.send(Command::Discard(Box::new(leftovers)));
    }

    /// Run `work` on the thread after every job sent before it and before
    /// any sent after. `Err` when the thread is gone: the work drops unrun.
    pub(crate) fn run(&self, work: Box<dyn FnOnce() + Send>) -> Result<(), ThreadGone> {
        self.commands.send(Command::Run {
            lane: Some(self.id),
            work,
        })
    }

    /// Run `work` on the thread ahead of every job queued and not yet
    /// started: after the build running now, if any, and before the next.
    /// `Err` when the thread is gone: the work drops unrun.
    pub(crate) fn run_ahead(&self, work: Box<dyn FnOnce() + Send>) -> Result<(), ThreadGone> {
        self.commands.send_ahead((self.id, work))
    }

    /// The thread drops every job, and every slice it builds, with a ticket
    /// below `ticket`.
    pub(crate) fn cancel_below(&self, ticket: u64) {
        self.cancel.fetch_max(ticket, Ordering::AcqRel);
    }

    /// The lane's staging pool counts: acquired, created, live.
    #[cfg_attr(not(any(test, feature = "dev-tools")), allow(dead_code))]
    pub(crate) fn staging_counts(&self) -> (u64, u64, u64) {
        self.counts.counts()
    }

    /// The lane's build time on the stream thread so far, a running build's
    /// included.
    #[cfg_attr(not(any(test, feature = "dev-tools")), allow(dead_code))]
    pub(crate) fn build_clock(&self) -> &BuildClock {
        &self.clock
    }

    /// Bytes of the lane's recycled staging, free for its next build.
    #[cfg(test)]
    pub(crate) fn staging_free_bytes(&self) -> u64 {
        self.counts.free_bytes()
    }
}

impl Drop for StreamLane {
    fn drop(&mut self) {
        self.cancel_below(u64::MAX);
        // The receiver and whatever it buffers drop on the thread.
        let leftovers: Leftovers = Box::new(self.slices.take());
        let _ = self.commands.send(Command::Close {
            lane: self.id,
            leftovers,
        });
    }
}

struct LaneState {
    pool: StagingPool,
    bound: SliceBound,
    label: &'static str,
    out: mpsc::Sender<LaneMessage>,
    cancel: Arc<AtomicU64>,
    scratch: Vec<u8>,
    /// The kept scratch's capacity, on the lane owner's host row.
    scratch_row: postretro_memory::HostRow,
    clock: BuildClock,
}

fn run(device: GpuDevice, commands: mpsc::Receiver<Command>, ahead: mpsc::Receiver<RunAhead>) {
    // Dropped last, so it frees what the lanes' pools give up at the end.
    let surplus = device.surplus_staging().serve();
    let mut lanes: HashMap<u64, LaneState> = HashMap::new();
    loop {
        surplus.free_waiting();
        let next = commands.try_recv();
        // Run-ahead work goes before the next queued command, whatever it is.
        let mut ran_ahead = false;
        while let Ok((lane, work)) = ahead.try_recv() {
            run_handed_off(&lanes, Some(lane), work);
            ran_ahead = true;
        }
        let command = match next {
            Ok(command) => command,
            // Work may park for its own reasons and take a wake meant for
            // this loop, so look again after any before sleeping.
            Err(mpsc::TryRecvError::Empty) if ran_ahead => continue,
            Err(mpsc::TryRecvError::Empty) => {
                std::thread::park();
                continue;
            }
            Err(mpsc::TryRecvError::Disconnected) => break,
        };
        match command {
            Command::Open {
                lane,
                pool,
                bound,
                label,
                out,
                cancel,
                scratch_row,
                clock,
            } => {
                scratch_row.set_reserved(0);
                lanes.insert(
                    lane,
                    LaneState {
                        pool,
                        bound,
                        label,
                        out,
                        cancel,
                        scratch: Vec::new(),
                        scratch_row,
                        clock,
                    },
                );
            }
            Command::Job { lane, ticket, job } => match lanes.get_mut(&lane) {
                Some(state) if ticket >= state.cancel.load(Ordering::Acquire) => {
                    build(&device, state, ticket, job);
                }
                _ => drop(job),
            },
            Command::Recycle { lane, staging } => match lanes.get(&lane) {
                Some(state) => state.pool.recycle(staging),
                None => drop(staging),
            },
            Command::Discard(leftovers) => drop(leftovers),
            Command::Close { lane, leftovers } => {
                drop(leftovers);
                drop(lanes.remove(&lane));
            }
            Command::Run { lane, work } => run_handed_off(&lanes, lane, work),
            #[cfg(test)]
            Command::Exit => break,
        }
    }
    // The command channels close before any lane's: a lane that finds its
    // own closed knows nothing more it sends can reach the thread.
    drop((commands, ahead));
    drop(lanes);
}

/// Run work handed to the thread. A panic in it is caught, so the thread
/// lives on for every other lane, and fails `lane`, as a failed build does:
/// the frame thread reads it as a fatal stream error.
fn run_handed_off(
    lanes: &HashMap<u64, LaneState>,
    lane: Option<u64>,
    work: Box<dyn FnOnce() + Send>,
) {
    let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)) else {
        return;
    };
    let reason = format!(
        "work handed to the stream thread panicked: {}",
        crate::render::upload_thread::panic_message(payload.as_ref())
    );
    match lane.and_then(|lane| lanes.get(&lane)) {
        Some(state) => {
            let _ = state.out.send(LaneMessage::Failed {
                ticket: None,
                reason,
            });
        }
        None => log::error!("[Renderer] {reason}"),
    }
}

/// Build one batch under error scopes and send its slices, or its failure.
fn build(device: &GpuDevice, state: &mut LaneState, ticket: u64, job: Box<dyn StreamJob>) {
    let clock = state.clock.clone();
    let _running = clock.start();
    let started = Instant::now();
    #[cfg(test)]
    let _scope = crate::render::uploads::work_counters::scope();
    let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let out_of_memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let scratch = std::mem::take(&mut state.scratch);
    let built = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        build_slices(
            device,
            &mut state.pool,
            (state.bound, state.label),
            ticket,
            job,
            scratch,
        )
    }))
    .unwrap_or_else(|payload| {
        Err(format!(
            "stream build panicked: {}",
            crate::render::upload_thread::panic_message(payload.as_ref())
        ))
    });
    let out_of_memory = pollster::block_on(out_of_memory.pop());
    let validation = pollster::block_on(validation.pop());
    let built = match (built, validation.or(out_of_memory)) {
        (Ok(built), None) => Ok(built),
        (Ok(_), Some(error)) => Err(format!("stream build raised a wgpu error: {error}")),
        (Err(reason), _) => Err(reason),
    };
    let (mut slices, kept) = match built {
        Ok(built) => built,
        Err(reason) => {
            state.scratch_row.set_reserved(0);
            let _ = state.out.send(LaneMessage::Failed {
                ticket: Some(ticket),
                reason,
            });
            return;
        }
    };
    if let Some(kept) = kept
        && kept.capacity() <= MAX_RETAINED_SCRATCH_BYTES
    {
        state.scratch = kept;
    }
    state
        .scratch_row
        .set_reserved(state.scratch.capacity() as u64);
    if let Some(last) = slices.last_mut() {
        last.build_nanos = u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX);
    }
    // A reset or close that came while it built: drop it here.
    if ticket < state.cancel.load(Ordering::Acquire) {
        return;
    }
    for slice in slices {
        if let Err(mpsc::SendError(message)) = state.out.send(LaneMessage::Slice(slice)) {
            // The lane's receiver is gone; its slices drop here.
            drop(message);
            return;
        }
    }
}

/// The batch's slices, and the lane scratch to keep.
type Built = (Vec<BuiltSlice>, Option<Vec<u8>>);

fn build_slices(
    device: &GpuDevice,
    pool: &mut StagingPool,
    (bound, label): (SliceBound, &'static str),
    ticket: u64,
    job: Box<dyn StreamJob>,
    scratch: Vec<u8>,
) -> Result<Built, String> {
    let BuiltBatch {
        mut uploads,
        return_scratch,
    } = job.build(scratch)?;
    let plans = uploads.plan_slices(bound);
    let count = plans.len();
    let mut slices = Vec::with_capacity(count.max(1));
    for (index, plan) in plans.iter().enumerate() {
        let mut encoder =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some(label) });
        let staging = uploads.record_slice(plan, pool, device, &mut encoder);
        let commands = encoder.finish();
        #[cfg(test)]
        crate::render::uploads::work_counters::finished();
        let (bytes, copies) = uploads.slice_size(plan);
        slices.push(BuiltSlice {
            ticket,
            index: index as u32,
            last: index + 1 == count,
            commands: Some(commands),
            staging,
            bytes,
            copies,
            build_nanos: 0,
            scratch: None,
            #[cfg(test)]
            records: plan.records.clone(),
        });
    }
    if slices.is_empty() {
        // An empty batch still lands, in order: one marker slice.
        slices.push(BuiltSlice {
            ticket,
            index: 0,
            last: true,
            commands: None,
            staging: None,
            bytes: 0,
            copies: 0,
            build_nanos: 0,
            scratch: None,
            #[cfg(test)]
            records: 0..0,
        });
    }
    let bytes = uploads.into_scratch();
    if return_scratch {
        if let Some(last) = slices.last_mut() {
            last.scratch = Some(bytes);
        }
        Ok((slices, None))
    } else {
        Ok((slices, Some(bytes)))
    }
}

/// Fire `release` if `work` has not returned within a generous bound, and
/// report whether it had to: a drain that waits on a parked thread would
/// otherwise hang the test.
#[cfg(test)]
pub(crate) fn without_waiting<T>(
    release: std::sync::mpsc::Sender<()>,
    work: impl FnOnce() -> T,
) -> (T, bool) {
    let (done, finished) = std::sync::mpsc::channel::<()>();
    let watchdog = std::thread::spawn(move || {
        let fired = finished
            .recv_timeout(std::time::Duration::from_secs(20))
            .is_err();
        let _ = release.send(());
        fired
    });
    let value = work();
    let _ = done.send(());
    (value, watchdog.join().unwrap())
}
