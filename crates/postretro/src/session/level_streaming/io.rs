//! The level's one read issuer and decode pool, and the retirement of a replaced level's I/O.
//! See: context/lib/rendering_pipeline.md §4

use std::fmt::Debug;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::thread::JoinHandle;

use crate::lightmap_streaming::controller::{LIGHTMAP_QUEUE_CAPACITY, MAX_LIGHTMAP_PERMITS};
use crate::lightmap_streaming::route::{LightmapCompletion, LightmapRouteLedger};
use crate::probe_streaming::MAX_PROBE_STREAM_PERMITS;
use crate::probe_streaming::route::{ProbeCompletion, ProbeRouteLedger};
use crate::session::sh_async_workers::ShWorkerRetirement;
use crate::sh_streaming::controller::MAX_STREAM_PERMITS;
use crate::streaming::decode_pool::{DecodePool, DecodeQueue, decode_pool_size};
use crate::streaming::issuer::{ReadIssuer, ReadRoute, ReadRoutes};
use crate::streaming::issuer_busy::IssuerBusyLog;
use crate::streaming::request::{PerResource, StreamResource};

/// Jobs the decode pool can hold at once. A job is a delivered read, and each
/// read holds one of its resource's permits until the frame admits its
/// completion, so neither decoding resource ever has more jobs queued than
/// permits. Probe tiles are stored raw and never reach the pool.
const DECODE_QUEUE_CAPACITY: usize = MAX_STREAM_PERMITS + MAX_LIGHTMAP_PERMITS;

/// Requests `resource` can have in the issuer's queue: one per permit, since
/// each submission holds a permit until the frame admits its completion.
const fn read_queue_capacity(resource: StreamResource) -> usize {
    match resource {
        StreamResource::Sh => MAX_STREAM_PERMITS,
        StreamResource::LightmapBlock => LIGHTMAP_QUEUE_CAPACITY,
        StreamResource::ReflectionProbe => MAX_PROBE_STREAM_PERMITS,
    }
}

/// Each resource's route on a level's issuer; `None` where the resource does
/// not read.
pub(crate) type LevelRoutes = PerResource<Option<Box<dyn ReadRoute>>>;

/// The level's decode pool before its issuer: routes are built over its
/// queue, then [`LevelReadIssuer::spawn`] takes both. The pool lives and
/// retires with the issuer, so it starts whenever an issuer does, whichever
/// resources it serves: every route decodes.
pub(crate) fn spawn_decode_pool() -> std::io::Result<(DecodePool, DecodeQueue)> {
    let pool = DecodePool::spawn(
        decode_pool_size(crate::parallelism::available_parallelism()),
        DECODE_QUEUE_CAPACITY,
    )?;
    let queue = pool.queue();
    Ok((pool, queue))
}

/// Owns the one issuer thread every streamed resource of a level reads
/// through, and the one decode pool both resources decode on. The issuer
/// only reads; its routes hand read bytes to the pool. SH's workers hold a
/// clone of the issuer handle to submit; lightmap submits through
/// [`Self::issuer`].
///
/// Teardown order: every clone must be dropped before this owner joins,
/// because the thread exits only when its last handle is gone. The session
/// drops SH (and its clone) before this owner; [`Self::begin_retirement`]
/// never joins.
#[derive(Debug)]
pub(crate) struct LevelReadIssuer {
    issuer: Option<ReadIssuer>,
    handle: Option<JoinHandle<()>>,
    decode: Option<DecodePool>,
}

impl LevelReadIssuer {
    /// Spawns one issuer over the routes present, beside `decode`, the pool
    /// their routes were built over. Its queue holds one submission per
    /// permit of each routed resource: every submission is a read that holds
    /// a permit until the frame admits its completion, and tier changes
    /// travel through the target sets, never the queue. So a submission
    /// never finds it full. `busy`, when present, receives the issuer's busy
    /// time per physical read.
    pub(crate) fn spawn(
        decode: DecodePool,
        routes: LevelRoutes,
        busy: Option<Arc<IssuerBusyLog>>,
    ) -> std::io::Result<Self> {
        let mut issuer_routes = ReadRoutes::default().with_busy_log(busy);
        let mut queue_capacity = 0;
        for (resource, route) in StreamResource::ALL.into_iter().zip(routes.0) {
            if let Some(route) = route {
                issuer_routes = issuer_routes.with(resource, route);
                queue_capacity += read_queue_capacity(resource);
            }
        }
        let (issuer, handle) = ReadIssuer::spawn(issuer_routes, queue_capacity)?;
        Ok(Self {
            issuer: Some(issuer),
            handle: Some(handle),
            decode: Some(decode),
        })
    }

    pub(crate) fn issuer(&self) -> &ReadIssuer {
        self.issuer
            .as_ref()
            .expect("the issuer handle lives until retirement")
    }

    /// Stops the issuer before its next read and drops this handle, and
    /// retires the decode pool: queued decodes are released, a running one
    /// releases rather than delivers. Waits on neither an in-flight
    /// positional read nor a running decode; the caller polls the returned
    /// threads and joins them only once finished.
    pub(crate) fn begin_retirement(mut self) -> Vec<JoinHandle<()>> {
        self.cancel_and_release();
        let mut threads = vec![self.handle.take().expect("spawned issuer has a thread")];
        if let Some(decode) = self.decode.take() {
            threads.extend(decode.begin_retirement());
        }
        threads
    }

    fn cancel_and_release(&mut self) {
        if let Some(issuer) = self.issuer.take() {
            issuer.cancel();
        }
    }
}

impl Drop for LevelReadIssuer {
    fn drop(&mut self) {
        self.cancel_and_release();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        drop(self.decode.take());
    }
}

/// A completion queue a retiring issuer may still deliver into, with the
/// ledger its deliveries were charged to: what a kept session leaves behind
/// when its issuer is replaced.
pub(crate) trait RetiredCompletions: Debug + Send {
    /// Releases every delivery waiting in the queue, keeping the kept
    /// session's in-memory byte figure exact.
    fn release_delivered(&self);
}

impl RetiredCompletions for (Receiver<LightmapCompletion>, Arc<LightmapRouteLedger>) {
    fn release_delivered(&self) {
        while let Ok(completion) = self.0.try_recv() {
            self.1.release(completion.charged_bytes);
        }
    }
}

impl RetiredCompletions for (Receiver<ProbeCompletion>, Arc<ProbeRouteLedger>) {
    fn release_delivered(&self) {
        while let Ok(completion) = self.0.try_recv() {
            self.1.release(completion.charged_bytes);
        }
    }
}

/// A replaced level's cancelled I/O: SH worker threads, the issuer and decode
/// pool threads, each resource's source its route and decodes may still read
/// through, and the completion queues they may still deliver into. The frame
/// path polls it and never joins a live positional read or decode; teardown
/// joins.
#[derive(Debug, Default)]
pub(crate) struct StreamingRetirement {
    sh: Vec<ShWorkerRetirement>,
    /// Issuer and decode pool threads.
    threads: Vec<JoinHandle<()>>,
    /// Any resource's source (lightmap block source, probe tile source),
    /// dropped only once the threads that may read through it have joined.
    retained: Vec<Box<dyn Debug + Send>>,
    /// Kept sessions' old completion queues.
    completions: Vec<Box<dyn RetiredCompletions>>,
}

impl StreamingRetirement {
    pub(crate) fn add_sh(&mut self, retirement: ShWorkerRetirement) {
        self.sh.push(retirement);
    }

    /// The threads of a retiring [`LevelReadIssuer`].
    pub(crate) fn add_threads(&mut self, threads: Vec<JoinHandle<()>>) {
        self.threads.extend(threads);
    }

    /// Keeps a retired session's source until the threads join.
    pub(crate) fn retain_source(&mut self, source: Box<dyn Debug + Send>) {
        self.retained.push(source);
    }

    /// Takes a kept session's old completion queue, emptied every poll.
    pub(crate) fn drain_completions(&mut self, completions: Box<dyn RetiredCompletions>) {
        self.completions.push(completions);
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.sh.is_empty()
            && self.threads.is_empty()
            && self.retained.is_empty()
            && self.completions.is_empty()
    }

    /// Joins and releases everything once every thread has finished. Every
    /// poll first empties the old completion queues: a retiring issuer
    /// blocked delivering into a full one could otherwise never see its
    /// cancel and finish.
    pub(crate) fn try_finish(&mut self) -> bool {
        self.sh.retain_mut(|retirement| !retirement.try_finish());
        self.release_completions();
        if !self.sh.is_empty() || !self.threads.iter().all(JoinHandle::is_finished) {
            return false;
        }
        self.join_and_release();
        true
    }

    fn release_completions(&self) {
        for completions in &self.completions {
            completions.release_delivered();
        }
    }

    /// Releases the old completion queues, then joins the issuer and decode
    /// threads, then drops what they could still reach. A delivery into a
    /// dropped queue fails, wakes a blocked issuer, and releases its own
    /// bytes, so neither the join nor the byte figure waits on the frame.
    fn join_and_release(&mut self) {
        self.release_completions();
        self.completions.clear();
        for handle in self.threads.drain(..) {
            let _ = handle.join();
        }
        self.retained.clear();
    }
}

impl Drop for StreamingRetirement {
    fn drop(&mut self) {
        self.sh.clear();
        self.join_and_release();
    }
}
