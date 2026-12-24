//! Session-owned SH streaming lifecycle glue: controller, workers, and the
//! loader-to-renderer drain handoff. See: context/lib/rendering_pipeline.md §4

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Instant;

use anyhow::{Context, Result, bail};
#[cfg(any(test, feature = "capture"))]
use postretro_level_loader::ShDrainBatch;
use postretro_level_loader::{ShChunkChecker, ShDrainOutcome, ShStreamManifest, ShStreamingMode};
use postretro_memory::{HighWaterRead, Pool};
use postretro_renderer::{MemoryReads, Renderer, ShResidencySnapshot, ShStreamingLiveDiagnostics};
use postretro_visibility::VisibleCells;

use super::sh_async_workers::{ShAsyncWorkers, ShWorkerRetirement, ShWorkerStats};
use super::sh_streaming_diagnostics::{ShStreamingLogWindow, assemble_live_diagnostics};
use crate::sh_streaming::controller::{ShLevelTopology, ShResidencyController, SyncReadResult};
use crate::streaming::cell_demand::DemandFrame;
use crate::streaming::cluster_hints::ClusterHints;
use crate::streaming::decode_pool::DecodeQueue;
use crate::streaming::issuer::ReadRoute;

#[cfg(feature = "capture")]
mod capture_summary;
#[cfg(test)]
mod corrupt_chunk_tests;
#[cfg(test)]
mod device_limit_tests;
mod frame_drain;
mod session_hooks;
#[cfg(test)]
mod tests;

#[cfg(test)]
pub(in crate::session) use crate::sh_streaming::sync_manifest_test_fixture;

/// Controller state whose lifetime belongs to one loaded session, never to the
/// renderer. A distinct loaded manifest replaces this object before any new
/// frame can issue a batch for the next map.
#[derive(Debug)]
pub(crate) struct ShStreamingSession {
    /// Retained separately for session identity. Two distinct level loads can
    /// have identical bytes/content tags yet must receive distinct nonzero
    /// controller generations.
    manifest: Arc<ShStreamManifest>,
    mode: ShStreamingMode,
    controller: ShResidencyController,
    workers: Option<ShAsyncWorkers>,
    /// The renderer's content checks for this level's chunks, run wherever
    /// a chunk is decoded: the workers, or the sync-proof read.
    checker: Option<Arc<dyn ShChunkChecker>>,
    /// Monotonic render time of the latest target update; paces the log.
    monotonic_seconds: f64,
    live: ShStreamingLiveDiagnostics,
    log_window: ShStreamingLogWindow,
    /// Read counters for the sync-proof path, which reads on the frame thread
    /// without workers. Capture runs in that mode, so its report needs them.
    sync_stats: ShWorkerStats,
    /// Whether a sync-proof drain evicts as an async one does.
    #[cfg(feature = "capture")]
    sync_evicts: bool,
    /// Shared by replacements within the loaded level, including mode changes.
    device_limit_warned: Arc<AtomicBool>,
}

impl ShStreamingSession {
    /// Builds a controller for a level the renderer has streamed pools for.
    /// `hints` is the level's id 49, decoded once for every streamed resource.
    #[cfg(feature = "capture")]
    pub(crate) fn from_renderer(
        manifest: Arc<ShStreamManifest>,
        renderer: &Renderer,
        hints: Arc<ClusterHints>,
    ) -> Result<Self> {
        Self::from_renderer_with_mode(manifest, renderer, ShStreamingMode::SyncProof, hints)
    }

    pub(in crate::session) fn from_renderer_with_mode(
        manifest: Arc<ShStreamManifest>,
        renderer: &Renderer,
        mode: ShStreamingMode,
        hints: Arc<ClusterHints>,
    ) -> Result<Self> {
        renderer.sh_residency_snapshot().with_context(
            || "[SH streaming] renderer has no residency snapshot for a streamed level",
        )?;
        let mut session = Self::from_manifest(manifest.clone(), hints)?;
        session.mode = mode;
        session.checker = renderer.sh_chunk_checker();
        Ok(session)
    }

    /// Capture-specific spelling of [`Self::from_renderer`]. It deliberately
    /// has no mode selection; the capture caller applies the sync-proof mode
    /// gate (`require_sync_proof_mode`) before it creates this proof
    /// controller.
    #[cfg(feature = "capture")]
    pub(crate) fn for_capture(
        manifest: Arc<ShStreamManifest>,
        renderer: &Renderer,
        hints: Arc<ClusterHints>,
    ) -> Result<Self> {
        Self::from_renderer(manifest, renderer, hints)
    }

    /// As [`Self::from_renderer_with_mode`], over the planner topology the
    /// level's load already derived and checked for `manifest`
    /// (`level_streaming::decode_streaming_level_data`) and the residency
    /// snapshot of the renderer set that holds the level, which need not be
    /// published yet, with that set's content checker. What can still fail
    /// is not level data: the snapshot's absence, and the generation clock.
    pub(in crate::session) fn from_snapshot_with_topology(
        manifest: Arc<ShStreamManifest>,
        snapshot: Option<ShResidencySnapshot>,
        checker: Option<Arc<dyn ShChunkChecker>>,
        mode: ShStreamingMode,
        topology: ShLevelTopology,
    ) -> Result<Self> {
        snapshot.with_context(
            || "[SH streaming] renderer has no residency snapshot for a streamed level",
        )?;
        let controller = ShResidencyController::with_topology(manifest.clone(), topology)?;
        let mut session = Self::over_controller(manifest, controller);
        session.mode = mode;
        session.checker = checker;
        Ok(session)
    }

    pub(crate) fn from_manifest(
        manifest: Arc<ShStreamManifest>,
        hints: Arc<ClusterHints>,
    ) -> Result<Self> {
        let controller = ShResidencyController::new(manifest.clone(), hints)?;
        Ok(Self::over_controller(manifest, controller))
    }

    fn over_controller(manifest: Arc<ShStreamManifest>, controller: ShResidencyController) -> Self {
        Self {
            manifest,
            mode: ShStreamingMode::SyncProof,
            controller,
            workers: None,
            checker: None,
            monotonic_seconds: 0.0,
            live: ShStreamingLiveDiagnostics::default(),
            log_window: ShStreamingLogWindow::default(),
            sync_stats: ShWorkerStats::default(),
            #[cfg(feature = "capture")]
            sync_evicts: false,
            device_limit_warned: Arc::new(AtomicBool::new(false)),
        }
    }

    pub(in crate::session) fn is_for(
        &self,
        manifest: &Arc<ShStreamManifest>,
        mode: ShStreamingMode,
    ) -> bool {
        self.is_for_manifest(manifest) && self.mode == mode
    }

    /// Whether this session streams `manifest`, in whatever mode.
    pub(in crate::session) fn is_for_manifest(&self, manifest: &Arc<ShStreamManifest>) -> bool {
        Arc::ptr_eq(&self.manifest, manifest)
    }

    /// Starts SH-only workers with their own issuer. Production shares one
    /// level-scope issuer instead ([`Self::prepare_async_workers`]).
    #[cfg(test)]
    fn start_async_workers(&mut self) -> Result<()> {
        if self.mode == ShStreamingMode::Async && self.workers.is_none() {
            self.workers = Some(ShAsyncWorkers::new(self.manifest.clone())?);
            self.controller.republish_worker_targets();
        }
        Ok(())
    }

    /// Whether this async session still needs its workers and route.
    pub(in crate::session) fn wants_async_workers(&self) -> bool {
        self.mode == ShStreamingMode::Async && self.workers.is_none()
    }

    /// SH's workers and issuer route for the level-scope issuer, decoding on
    /// the level's pool through `decode`, when this async session has no
    /// workers yet. The workers join the session once the owner has spawned
    /// the issuer ([`Self::attach_workers`]).
    pub(in crate::session) fn prepare_async_workers(
        &self,
        decode: &DecodeQueue,
    ) -> Result<Option<(ShAsyncWorkers, Box<dyn ReadRoute>)>> {
        if !self.wants_async_workers() {
            return Ok(None);
        }
        Ok(Some(ShAsyncWorkers::prepare(
            self.manifest.clone(),
            self.checker.clone(),
            decode.clone(),
        )))
    }

    pub(in crate::session) fn attach_workers(&mut self, workers: ShAsyncWorkers) {
        debug_assert!(self.workers.is_none(), "one worker set per SH session");
        self.workers = Some(workers);
        // A new table: its first publish sends every target, once.
        self.controller.republish_worker_targets();
    }

    /// The controller's residency generation: a recreated session gets a new
    /// one, so tests can tell a kept session from a replaced one.
    #[cfg(test)]
    pub(crate) fn generation(&self) -> u64 {
        self.controller.generation()
    }

    pub(in crate::session) fn begin_worker_retirement(&mut self) -> Option<ShWorkerRetirement> {
        self.workers.as_mut().map(ShAsyncWorkers::begin_retirement)
    }

    /// Updates the controller from one real visibility result and the
    /// cell-demand stage's reach (`None` without a usable id 51). Capture
    /// uses the same method with its deterministic fixed cell set.
    pub(crate) fn update_targets(
        &mut self,
        visible_cells: &VisibleCells,
        reach: Option<DemandFrame<'_>>,
        monotonic_seconds: f64,
    ) -> Result<()> {
        self.controller
            .update_targets(visible_cells, reach, monotonic_seconds)?;
        self.monotonic_seconds = monotonic_seconds;
        Ok(())
    }

    /// Reads one target through the proof-only synchronous path.
    pub(crate) fn read_one_sync(&mut self) -> Result<SyncReadResult> {
        let started = Instant::now();
        let result = self
            .controller
            .read_one_sync_at_target_time(self.checker.as_deref())?;
        if let SyncReadResult::Prepared(cluster_id) = result {
            // One uncoalesced read per chunk. Its latency spans read and
            // decode, which the synchronous path performs as one call.
            let encoded_bytes = self.manifest.payloads().index[cluster_id as usize].payload_len;
            self.sync_stats.record_read(encoded_bytes, 1, 0);
            self.sync_stats.read_latency.record(started.elapsed());
        }
        Ok(result)
    }

    /// Read counters for the active mode: the async workers', or the
    /// session's own when sync-proof reads on the frame thread.
    pub(in crate::session) fn read_stats(&self) -> Option<ShWorkerStats> {
        match self.mode {
            ShStreamingMode::SyncProof => Some(self.sync_stats),
            _ => self.workers.as_ref().map(ShAsyncWorkers::stats),
        }
    }

    /// From here on what has left the view leaves the pool, as in play. One
    /// view never needs it: a sync-proof pool otherwise only grows, which over
    /// a run of many views ends at the device's limit.
    #[cfg(all(feature = "capture", any(test, feature = "observability")))]
    pub(crate) fn evict_departed(&mut self) {
        self.sync_evicts = true;
    }

    /// Prepares the bounded loader-to-renderer hand-off after target and read
    /// work, through the controller's drain for the session's mode.
    #[cfg(feature = "capture")]
    pub(crate) fn prepare_batch(&mut self) -> Result<ShDrainBatch> {
        match self.mode {
            ShStreamingMode::SyncProof if !self.sync_evicts => {
                self.controller.take_drain_batch().map_err(Into::into)
            }
            ShStreamingMode::SyncProof | ShStreamingMode::Async => {
                self.controller.take_async_drain_batch().map_err(Into::into)
            }
            ShStreamingMode::Off => unreachable!("a loaded streaming session cannot be off"),
        }
    }

    /// Applies the renderer's drain outcome before the caller inspects or
    /// propagates a later scene or surface failure. A cluster becomes
    /// sampleable only when an outcome says its promotion landed. The
    /// current snapshot feeds the diagnostics only after the outcome's
    /// placed, installed, waiting, refused and evicted clusters apply.
    pub(crate) fn apply_outcome(
        &mut self,
        outcome: ShDrainOutcome,
        renderer: &Renderer,
    ) -> Result<()> {
        self.apply_controller_outcome(outcome)?;
        let snapshot = renderer.sh_residency_snapshot().with_context(
            || "[SH streaming] renderer lost its residency snapshot before outcome accounting",
        )?;
        self.refresh_diagnostics(Some(&snapshot), Some(renderer))
    }

    /// Warn only after the controller has validated and applied the complete
    /// outcome. Invalid renderer handoffs must not spend the level's warning.
    pub(crate) fn apply_controller_outcome(&mut self, outcome: ShDrainOutcome) -> Result<()> {
        let first_refused = outcome.refused.first().copied();
        self.controller.apply_drain_outcome(outcome)?;
        warn_device_limit_once(&self.device_limit_warned, first_refused);
        Ok(())
    }

    pub(in crate::session) fn share_device_limit_warning(&mut self, warned: Arc<AtomicBool>) {
        self.device_limit_warned = warned;
    }

    /// Reassembles the live diagnostics after the renderer has reported this
    /// frame's installs, then offers them to the periodic log. A window that
    /// closes reads its pool figures from `pools`, the renderer whose drain
    /// just ran: the SH pools' ledger rows, high-water peeked, mandatory
    /// priced at the controller's mandatory targets.
    fn refresh_diagnostics(
        &mut self,
        snapshot: Option<&ShResidencySnapshot>,
        pools: Option<&Renderer>,
    ) -> Result<()> {
        let worker = self.read_stats();
        assemble_live_diagnostics(
            &mut self.live,
            &self.controller.report_snapshot(),
            worker.as_ref(),
            snapshot,
        );
        let controller = &self.controller;
        self.log_window
            .observe(self.monotonic_seconds, &self.live, || {
                pools.map(|renderer| sh_pool_rows(renderer, controller))
            });
        Ok(())
    }

    /// The latest assembled view, for the dev-tools Streaming tab.
    #[cfg(feature = "dev-tools")]
    pub(crate) fn live_diagnostics(&self) -> &ShStreamingLiveDiagnostics {
        &self.live
    }

    /// Tests and the residency walk, standing in for the renderer: every
    /// installed cluster's promotion has landed.
    #[cfg(test)]
    pub(crate) fn promote_composed_for_test(&mut self) {
        self.controller.promote_composed_clusters();
    }

    /// Every current target, optional classes included, is sampleable.
    #[cfg(test)]
    pub(crate) fn all_targets_sampleable(&self) -> bool {
        self.controller.all_targets_sampleable()
    }

    /// While true, no frame holds and target updates count no visible miss.
    /// Settling sets it per drain; capture's preload sets it around its settle.
    pub(crate) fn set_full_demand(&mut self, full_demand: bool) {
        self.controller.set_full_demand(full_demand);
    }

    /// Settle-set targets (the mandatory tier: Visible, Pinned, Lead) not yet
    /// sampleable; `None` before the first target update. See the
    /// controller's `unsettled_targets`.
    pub(crate) fn unsettled_targets(&self) -> Option<usize> {
        self.controller.unsettled_targets()
    }

    /// Settle-set targets, Sampleable or not; `None` before the first target
    /// update. See the controller's `settle_set_targets`.
    pub(crate) fn settle_set_targets(&self) -> Option<usize> {
        self.controller.settle_set_targets()
    }

    /// Every mandatory target (Visible, Pinned, Lead), sorted: the set a
    /// memory snapshot prices the SH pools' mandatory rows by. Allocates;
    /// for snapshot readers, never per frame.
    /// Its readers are the capture block, playback's memory windows and the
    /// dev panel (`dev-tools`), and the live section (`observe-live`).
    #[cfg_attr(
        not(any(feature = "capture", feature = "dev-tools", feature = "observe-live")),
        allow(dead_code)
    )]
    pub(crate) fn mandatory_targets(&self) -> Vec<u32> {
        self.controller.mandatory_targets()
    }

    /// Clusters the latest frame drew while not Sampleable.
    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub(crate) fn last_frame_drawn_not_resident(&self) -> u32 {
        self.controller.last_frame_drawn_not_resident()
    }

    /// The write stream after the latest drain.
    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub(crate) fn stream_facts(&self) -> crate::sh_streaming::controller::ShStreamFacts {
        self.controller.stream_facts()
    }

    /// The controller, read by the walk measurement's completion gate and
    /// report.
    #[cfg(test)]
    pub(in crate::session) fn controller(&self) -> &ShResidencyController {
        &self.controller
    }

    /// As [`ShAsyncWorkers::interpose_completions`]; `None` before the
    /// workers attach.
    #[cfg(test)]
    pub(in crate::session) fn interpose_worker_completions(
        &mut self,
        forward: std::sync::mpsc::Receiver<super::sh_async_workers::ShWorkerCompletion>,
    ) -> Option<std::sync::mpsc::Receiver<super::sh_async_workers::ShWorkerCompletion>> {
        self.workers
            .as_mut()
            .map(|workers| workers.interpose_completions(forward))
    }

    #[cfg(test)]
    pub(in crate::session) fn set_mode_for_test(&mut self, mode: ShStreamingMode) {
        self.mode = mode;
    }

    /// A renderer that accepts every ready cluster, composes and promotes it.
    #[cfg(test)]
    pub(in crate::session) fn accept_drain_for_test(&mut self, batch: &ShDrainBatch) -> Result<()> {
        // Placed and landed at once.
        let placed: Vec<u32> = batch
            .ready
            .iter()
            .map(|prepared| prepared.chunk.cluster_id)
            .collect();
        self.controller.apply_drain_outcome(ShDrainOutcome {
            placed: placed.clone(),
            installed: placed,
            ..ShDrainOutcome::default()
        })?;
        // Its compose ran and its promotion landed at once.
        self.controller.promote_composed_clusters();
        Ok(())
    }
}

/// The SH pools' ledger rows as an SH window reads them: the same rows a
/// memory snapshot lists, mandatory priced at `controller`'s targets. The
/// high-water is peeked, so a streaming window never shortens a playback
/// memory window's peak; each pool's `high_water_since` names the baseline
/// it read from.
fn sh_pool_rows(renderer: &Renderer, controller: &ShResidencyController) -> Vec<Pool> {
    let mandatory = controller.mandatory_targets();
    renderer.sh_pool_rows(MemoryReads {
        sh_mandatory_clusters: Some(&mandatory),
        high_water: HighWaterRead::Peek,
    })
}

fn warn_device_limit_once(warned: &AtomicBool, first_refused: Option<u32>) {
    if let Some(cluster_id) = first_refused
        && !warned.swap(true, Ordering::Relaxed)
    {
        log::warn!(
            "[SH streaming] device limit refused cluster {cluster_id}; \
             unavailable lighting uses the miss fallback for this level"
        );
    }
}

impl Drop for ShStreamingSession {
    fn drop(&mut self) {
        // Every path that ends a session ends its telemetry window: unload,
        // replacement within a level, a world-less clear, the run's end.
        self.log_window.finish(self.monotonic_seconds, &self.live);
        // Stopping cancels the workers' handle on the level-scope issuer,
        // whose thread the level owner joins, and joins the decode threads
        // while this session still retains the manifest and its file.
        // Cancellation never bypasses completion identity.
        if let Some(mut workers) = self.workers.take() {
            workers.stop();
        }
    }
}

/// Applies the sync-proof mode gate after the loader has already validated a
/// streamed manifest: static capture streams SH only in sync-proof mode.
/// `explicit` is the mode `POSTRETRO_SH_STREAMING` names; unset (`None`) is
/// capture's default, sync-proof, never the player default. Legacy/off never
/// has a manifest to reach it.
#[cfg(any(test, feature = "capture"))]
pub(crate) fn require_sync_proof_mode(explicit: Option<ShStreamingMode>) -> Result<()> {
    match explicit {
        None | Some(ShStreamingMode::SyncProof) => Ok(()),
        Some(ShStreamingMode::Async) => {
            bail!(
                "[SH streaming] static capture runs sync-proof; unset POSTRETRO_SH_STREAMING \
                 or set it to sync-proof"
            )
        }
        // The loader yields a legacy `ShStorage` for `off`, so reaching this
        // branch means the environment changed after the map load.
        Some(ShStreamingMode::Off) => bail!(
            "[SH streaming] mode changed to off after this streamed map was loaded; reload the map"
        ),
    }
}

pub(in crate::session) fn require_loaded_streaming_mode(mode: ShStreamingMode) -> Result<()> {
    if mode == ShStreamingMode::Off {
        bail!(
            "[SH streaming] mode changed to off after this streamed map was loaded; reload the map"
        );
    }
    Ok(())
}
