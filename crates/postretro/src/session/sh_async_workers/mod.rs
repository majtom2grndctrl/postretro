//! Session-owned SH worker set: SH's route on the shared read issuer, its
//! decode jobs on the shared decode pool, and its completions.
//! See: context/lib/rendering_pipeline.md §"Cluster SH residency".

mod decode_job;
#[cfg(test)]
mod issuer_trace_tests;
#[cfg(test)]
mod ledger_tests;
mod route;
mod stats;
#[cfg(test)]
mod tests;

use std::ops::Range;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use postretro_level_format::cluster_sh_payloads::DecodedClusterShPayload;
use postretro_level_loader::{
    PrlLoadError, ShChunkChecker, ShChunkVerdict, ShStreamManifest, check_sh_chunk,
};

use crate::sh_streaming::budget::CpuPhaseLedger;
use crate::sh_streaming::controller::{MAX_STREAM_PERMITS, ShClusterRequest};
use crate::streaming::drain_budget::DrainClass;
use crate::streaming::held_bytes::{ByteLedger, HeldBytes};
use crate::streaming::issuer::ReadRouteHandle;
use crate::streaming::load::StreamLoad;
use crate::streaming::request::StreamResource;
use crate::streaming::stream_io::StreamIo;
use crate::streaming::target_set::TargetSet;

pub(crate) use stats::ShWorkerStats;

/// Everything the SH route and decode pool need from a level. Production
/// reads the retained manifest; tests inject sources that record offsets and
/// threads.
pub(in crate::session) trait ShWorkerSource: Send + Sync {
    fn cluster_count(&self) -> u32;
    /// Absolute file range of one chunk; empty for a canonical empty cluster.
    fn chunk_file_range(&self, cluster_id: u32) -> Result<Range<u64>, PrlLoadError>;
    /// A chunk's decoded length: its charge from the moment it is queued for
    /// decode until the frame takes its completion.
    fn decoded_bytes(&self, cluster_id: u32) -> u64;
    /// One physical positional read. Must return exactly the span's length.
    fn read_file_span(&self, range: Range<u64>) -> Result<Vec<u8>, PrlLoadError>;
    fn decode(
        &self,
        cluster_id: u32,
        bytes: Vec<u8>,
    ) -> Result<DecodedClusterShPayload, PrlLoadError>;
    /// The renderer's content checks of a decoded chunk, on the decode
    /// worker: none when the level's renderer names no checker.
    fn check(&self, _chunk: &DecodedClusterShPayload) -> ShChunkVerdict {
        ShChunkVerdict::Unchecked
    }
}

struct ManifestWorkerSource {
    manifest: Arc<ShStreamManifest>,
    checker: Option<Arc<dyn ShChunkChecker>>,
}

impl ShWorkerSource for ManifestWorkerSource {
    fn cluster_count(&self) -> u32 {
        self.manifest.cluster_count()
    }

    fn chunk_file_range(&self, cluster_id: u32) -> Result<Range<u64>, PrlLoadError> {
        self.manifest.chunk_file_range(cluster_id)
    }

    fn decoded_bytes(&self, cluster_id: u32) -> u64 {
        self.manifest.decoded_chunk_len(cluster_id)
    }

    fn read_file_span(&self, range: Range<u64>) -> Result<Vec<u8>, PrlLoadError> {
        self.manifest.read_file_span(range)
    }

    fn decode(
        &self,
        cluster_id: u32,
        bytes: Vec<u8>,
    ) -> Result<DecodedClusterShPayload, PrlLoadError> {
        self.manifest.decode_encoded_cluster(cluster_id, bytes)
    }

    fn check(&self, chunk: &DecodedClusterShPayload) -> ShChunkVerdict {
        check_sh_chunk(self.checker.as_deref(), chunk)
    }
}

/// State shared by the frame thread, SH's issuer route, and its decode jobs.
/// Locks are held only for counter updates, never across a read, a decode, or
/// a send, and nothing panics while holding one. A
/// poisoned lock is recovered: every update under it checks all it changes
/// before changing anything, so its data is whole.
struct WorkerShared {
    phases: Mutex<CpuPhaseLedger>,
    /// The host row for `phases`: chunks read, decoding or decoded and not
    /// yet taken by the controller. Written under the phases lock as each
    /// change commits.
    phase_row: postretro_memory::HostRow,
    stats: Mutex<ShWorkerStats>,
    /// Targets with their live classes: the issuer cancels by membership,
    /// and a pending read or queued decode takes its tier and rank from its
    /// cluster's class.
    targets: TargetSet,
}

/// The workers' phases under their lock. Dropping it writes the held bytes
/// to the host row while the lock is still held, so two changes can never
/// write their totals out of order.
struct PhasesGuard<'a> {
    phases: MutexGuard<'a, CpuPhaseLedger>,
    row: &'a postretro_memory::HostRow,
}

impl std::ops::Deref for PhasesGuard<'_> {
    type Target = CpuPhaseLedger;

    fn deref(&self) -> &CpuPhaseLedger {
        &self.phases
    }
}

impl std::ops::DerefMut for PhasesGuard<'_> {
    fn deref_mut(&mut self) -> &mut CpuPhaseLedger {
        &mut self.phases
    }
}

impl Drop for PhasesGuard<'_> {
    fn drop(&mut self) {
        self.row.set_reserved(self.phases.held_bytes());
    }
}

impl WorkerShared {
    /// The phases, locked; the host row takes their held bytes as the lock
    /// ends, so every change any path makes reaches it.
    fn phases(&self) -> PhasesGuard<'_> {
        PhasesGuard {
            phases: self.phases.lock().unwrap_or_else(PoisonError::into_inner),
            row: &self.phase_row,
        }
    }

    fn stats(&self) -> MutexGuard<'_, ShWorkerStats> {
        self.stats.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The ready phase, as a delivered chunk's charge returns to it.
impl ByteLedger for WorkerShared {
    fn take_back(&self, bytes: u64) {
        let returned = self.phases().ready.remove(bytes, "worker completion bytes");
        if let Err(error) = returned {
            log::error!("[SH streaming] a delivered chunk's bytes were not returned: {error}");
        }
    }
}

#[derive(Debug)]
pub(super) enum ShWorkerResult {
    /// The decoded chunk and the renderer's verdict on it.
    Prepared(DecodedClusterShPayload, ShChunkVerdict),
    Failed(PrlLoadError),
    /// The cluster left the target set before its read or its decode;
    /// nothing was decoded.
    Cancelled,
}

pub(super) struct ShWorkerCompletion {
    pub(super) request: ShClusterRequest,
    pub(super) result: ShWorkerResult,
    /// The ready phase's charge for a decoded chunk, until it is taken or
    /// dropped.
    pub(super) held: HeldBytes,
}

pub(super) struct ShAsyncWorkers {
    /// Resolves a request's chunk range at submission, on the frame thread.
    source: Arc<dyn ShWorkerSource>,
    /// Completes a request whose range cannot be resolved, without a read.
    unresolved: SyncSender<ShWorkerCompletion>,
    completed: Receiver<ShWorkerCompletion>,
    shared: Arc<WorkerShared>,
    /// The registered route: dropping it retires SH's reads and decodes.
    /// After `source`, so the source itself drops off the frame thread.
    reads: ReadRouteHandle,
    /// A test worker set's own threads; production's belong to the session.
    #[cfg(test)]
    _own_io: Option<StreamIo>,
}

impl std::fmt::Debug for ShAsyncWorkers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShAsyncWorkers")
            .field("reads", &self.reads)
            .finish_non_exhaustive()
    }
}

impl ShAsyncWorkers {
    /// A worker set with its own issuer and decode pool. Production uses
    /// [`Self::open`] instead, on the threads every resource shares.
    #[cfg(test)]
    pub(super) fn new(manifest: Arc<ShStreamManifest>) -> std::io::Result<Self> {
        let source = Arc::new(ManifestWorkerSource {
            manifest,
            checker: None,
        });
        Self::over_own_io(source, StreamIo::default())
    }

    /// SH's workers for `load`, over the shared issuer and decode pool.
    pub(in crate::session) fn open(
        manifest: Arc<ShStreamManifest>,
        checker: Option<Arc<dyn ShChunkChecker>>,
        io: &mut StreamIo,
        load: &Arc<StreamLoad>,
    ) -> std::io::Result<Self> {
        let source = Arc::new(ManifestWorkerSource { manifest, checker });
        Self::open_with_source(source, io, load)
    }

    /// A worker set with its own issuer and a `decode_threads` pool.
    #[cfg(test)]
    fn with_source(
        source: Arc<dyn ShWorkerSource>,
        decode_threads: usize,
    ) -> std::io::Result<Self> {
        let io = StreamIo::with_decode_threads(decode_threads);
        Self::over_own_io(source, io)
    }

    #[cfg(test)]
    fn over_own_io(source: Arc<dyn ShWorkerSource>, mut io: StreamIo) -> std::io::Result<Self> {
        let load = StreamLoad::new(crate::streaming::load::LoadRank::Running, None);
        let mut workers = Self::open_with_source(source, &mut io, &load)?;
        workers._own_io = Some(io);
        Ok(workers)
    }

    pub(in crate::session) fn open_with_source(
        source: Arc<dyn ShWorkerSource>,
        io: &mut StreamIo,
        load: &Arc<StreamLoad>,
    ) -> std::io::Result<Self> {
        // Controller permits bound every outstanding request, so the
        // completion channel cannot fill and block a sender.
        let (completed_sender, completed) = sync_channel(MAX_STREAM_PERMITS);
        let shared = Arc::new(WorkerShared {
            phases: Mutex::new(CpuPhaseLedger::default()),
            phase_row: postretro_memory::HostRow::new("sh streaming workers", "payloads in flight"),
            stats: Mutex::new(ShWorkerStats::default()),
            targets: TargetSet::new(source.cluster_count()),
        });
        let reads = io.open_route(load, StreamResource::Sh, MAX_STREAM_PERMITS, |decode| {
            Box::new(route::ShReadRoute {
                source: Arc::clone(&source),
                shared: Arc::clone(&shared),
                completed: completed_sender.clone(),
                decode,
            })
        })?;
        Ok(Self {
            source,
            unresolved: completed_sender,
            completed,
            shared,
            reads,
            #[cfg(test)]
            _own_io: None,
        })
    }

    /// Fails once SH's route stopped by itself, its reads never to complete.
    pub(super) fn check(&self) -> Result<(), &'static str> {
        self.reads.check()
    }

    pub(super) fn submit(&self, request: ShClusterRequest) -> Result<(), &'static str> {
        match self.source.chunk_file_range(request.cluster_id) {
            Ok(range) => self.reads.submit(route::read_request(request, range)),
            Err(error) => self
                .unresolved
                .try_send(ShWorkerCompletion {
                    request,
                    result: ShWorkerResult::Failed(error),
                    held: HeldBytes::default(),
                })
                .map_err(|_| "SH worker completion queue full or disconnected"),
        }
    }

    /// Publishes the controller's current targets and their classes, for
    /// pre-read cancellation and for the tier and rank of each pending read
    /// and queued decode. Call after each target update, before new
    /// submissions.
    pub(super) fn publish_targets(&self, targets: impl IntoIterator<Item = (u32, DrainClass)>) {
        self.shared.targets.publish(targets);
    }

    /// Applies target changes in place: each key takes its new class, or
    /// leaves with `None`; no other key is touched. Same call point as
    /// [`Self::publish_targets`].
    pub(super) fn apply_target_changes(
        &self,
        changes: impl IntoIterator<Item = (u32, Option<DrainClass>)>,
    ) {
        for (key, class) in changes {
            self.shared.targets.set(key, class);
        }
    }

    /// Every key the table holds, with its class: what the issuer and the
    /// decode pool read, for tests to compare with the controller's targets.
    #[cfg(test)]
    pub(super) fn published_targets(&self) -> Vec<(u32, DrainClass)> {
        (0..self.source.cluster_count())
            .filter_map(|key| self.shared.targets.class(key).map(|class| (key, class)))
            .collect()
    }

    /// Publishes membership only: each pending read and queued decode keeps
    /// the class it was requested at.
    #[cfg(test)]
    pub(super) fn publish_target_keys(&self, targets: &std::collections::BTreeSet<u32>) {
        self.shared.targets.publish_keys(targets);
    }

    /// The next completion, its bytes no longer the workers'.
    pub(super) fn try_completion(&self) -> Option<ShWorkerCompletion> {
        let mut completion = self.completed.try_recv().ok()?;
        completion.held.release();
        Some(completion)
    }

    /// Makes `forward` the queue completions are taken from, and returns the
    /// queue the workers deliver into: a measurement gate sits between them.
    #[cfg(test)]
    pub(super) fn interpose_completions(
        &mut self,
        forward: Receiver<ShWorkerCompletion>,
    ) -> Receiver<ShWorkerCompletion> {
        std::mem::replace(&mut self.completed, forward)
    }

    #[cfg(feature = "capture")]
    pub(super) fn phase_snapshot(&self) -> CpuPhaseLedger {
        *self.shared.phases()
    }

    pub(super) fn stats(&self) -> ShWorkerStats {
        *self.shared.stats()
    }
}
