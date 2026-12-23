//! Session-owned lightmap streaming glue: controller, route, completions, and
//! the renderer handoff seam. See: context/lib/rendering_pipeline.md §4

use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use postretro_level_format::cell_residency_set::CellResidencySetSection;
use postretro_level_loader::{
    LevelWorld, LightmapDrainBatch, LightmapDrainOutcome, LightmapStreamManifest, PrlReadCounters,
};
use postretro_memory::Pool;
use postretro_renderer::{
    LightmapResidencyDrainError, LightmapStreamCounters, LightmapStreamingLiveDiagnostics,
};

use super::lightmap_streaming_diagnostics::{
    LightmapStreamingLogWindow, SectionReadBytes, assemble_live_diagnostics,
};
use crate::lightmap_streaming::block_map::LevelBlockMap;
use crate::lightmap_streaming::controller::{LightmapPreloadReads, LightmapResidencyController};
use crate::lightmap_streaming::demand::DemandFrame;
use crate::lightmap_streaming::route::{
    LightmapCompletion, LightmapRouteLedger, PendingLightmapRoute, lightmap_route,
};
use crate::lightmap_streaming::source::{LightmapBlockSource, ManifestBlockSource};
use crate::streaming::cluster_hints::ClusterHints;
use crate::streaming::decode_pool::DecodeQueue;
use crate::streaming::issuer::{ReadIssuer, ReadRoute};
use crate::streaming::shared_drain::SharedDrain;

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) mod walk_measurement;

/// The loaded level's streamed-lightmap inputs. Present only when the level's
/// `LightmapStorage` is `Streaming`, which the loader selects only with a
/// usable id-51 set and portals. The level's id-49 hints are decoded once at
/// level scope and passed beside it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LightmapLevelView<'a> {
    pub(crate) manifest: &'a Arc<LightmapStreamManifest>,
    pub(crate) residency_set: &'a CellResidencySetSection,
}

impl<'a> LightmapLevelView<'a> {
    pub(crate) fn of(world: &'a LevelWorld) -> Option<Self> {
        Some(Self {
            manifest: world.lightmap_stream_manifest()?,
            residency_set: world.cell_residency_set.as_ref()?,
        })
    }
}

/// What a renderer lightmap-drain error means for the level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RendererDrainFailure {
    /// The renderer holds no streamed pool: it fell back to the placeholder
    /// lightmap (device limits). The level stops streaming its lightmap.
    NotStreaming,
    /// The set the batch named is gone, whose session its owner retires. Says
    /// nothing of the level's lightmap, so the session neither declines nor
    /// counts a failed drain.
    SetGone,
    /// A GPU-side failure the renderer rolled back whole. The pairs return
    /// to Absent and are read again, until the failure recurs on too many
    /// drains in a row and the level stops streaming its lightmap.
    RolledBack,
    /// The batch broke the drain contract (identity, ids, generation), a bug,
    /// or the renderer's stream failed, after which nothing lands. Fatal.
    Fatal,
}

impl RendererDrainFailure {
    pub(crate) fn of(error: &LightmapResidencyDrainError) -> Self {
        match error {
            LightmapResidencyDrainError::NotStreaming => Self::NotStreaming,
            LightmapResidencyDrainError::UnknownSet(_) => Self::SetGone,
            LightmapResidencyDrainError::InvalidBatch(_)
            | LightmapResidencyDrainError::StaleGeneration { .. }
            | LightmapResidencyDrainError::GenerationResetRequired { .. }
            | LightmapResidencyDrainError::Stream(_) => Self::Fatal,
            LightmapResidencyDrainError::GpuCapacity { .. } => Self::RolledBack,
        }
    }
}

/// What a synchronous preload read and the renderer installed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[cfg_attr(
    not(feature = "capture"),
    allow(dead_code, reason = "capture and tests preload synchronously")
)]
pub(crate) struct LightmapPreloadSummary {
    pub(crate) reads: LightmapPreloadReads,
    pub(crate) installed: u32,
    /// Pairs the renderer handed back unplaced, a level hold's aside: the
    /// preload drives a hold to its end, and its waiters install. A preload
    /// into a fresh pool cannot defer; a nonzero count is a contract break.
    pub(crate) deferred: u32,
    /// Pairs whose payload could not fill their block.
    pub(crate) failed_installs: u32,
    /// Drains the preload took: one, plus a level hold's slices and the
    /// batch carrying its waiters.
    pub(crate) drains: u32,
    pub(crate) elapsed: Duration,
}

/// Drains a preload takes before it gives up on a level hold ending: far
/// past any hold's slices.
const MAX_PRELOAD_DRAINS: u32 = 4096;

/// Lightmap residency for one loaded level generation. Its reads go through
/// the level-scope issuer, which owns the route once it spawns.
pub(crate) struct LightmapStreamingSession {
    /// The loaded manifest this session streams. Weak, so session identity
    /// neither extends the manifest's life nor shows in its strong count;
    /// `source` keeps the allocation alive, so the address cannot be reused.
    manifest: Option<Weak<LightmapStreamManifest>>,
    source: Arc<dyn LightmapBlockSource>,
    controller: LightmapResidencyController,
    ledger: Arc<LightmapRouteLedger>,
    completions: Receiver<LightmapCompletion>,
    /// Handed to the level-scope issuer, over its decode pool, when it
    /// spawns.
    route: Option<PendingLightmapRoute>,
    /// The latest batch, waiting for the renderer's lightmap drain. While it
    /// waits, the controller builds no further batch.
    awaiting_renderer: Option<LightmapDrainBatch>,
    /// The level file's per-section read counters; `None` for a test source.
    read_counters: Option<Arc<PrlReadCounters>>,
    /// Renderer drains that failed and were rolled back; the first warns.
    rolled_back_drains: u64,
    /// Rolled-back drains since the renderer last returned an outcome.
    consecutive_rolled_back_drains: u32,
    /// The level declined this lightmap while the issuer still delivers into
    /// this session. It stays parked for the rest of the level, untargeted,
    /// holding no payload and only draining its completion queue, until the
    /// level unloads or changes.
    declined: bool,
    live: LightmapStreamingLiveDiagnostics,
    log_window: LightmapStreamingLogWindow,
}

impl std::fmt::Debug for LightmapStreamingSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LightmapStreamingSession")
            .field("controller", &self.controller)
            .field("route_spawned", &self.route.is_none())
            .finish_non_exhaustive()
    }
}

impl LightmapStreamingSession {
    /// `hints` is the level's id 49, decoded once at level scope; `None`
    /// without id 49.
    pub(crate) fn new(view: LightmapLevelView<'_>, hints: Option<&ClusterHints>) -> Result<Self> {
        let mut session = Self::with_source(
            Arc::new(ManifestBlockSource::new(Arc::clone(view.manifest))),
            view.residency_set,
            hints,
        )?;
        session.manifest = Some(Arc::downgrade(view.manifest));
        session.read_counters = Some(Arc::clone(view.manifest.read_counters()));
        Ok(session)
    }

    /// As [`Self::new`], over the block map the level's load already built
    /// and checked from `view` (`level_streaming::decode_streaming_level_data`).
    pub(crate) fn with_block_map(view: LightmapLevelView<'_>, map: LevelBlockMap) -> Result<Self> {
        let source: Arc<dyn LightmapBlockSource> =
            Arc::new(ManifestBlockSource::new(Arc::clone(view.manifest)));
        let controller = LightmapResidencyController::with_block_map(
            Arc::clone(&source),
            view.residency_set,
            map,
        )?;
        let mut session = Self::over_controller(source, controller);
        session.manifest = Some(Arc::downgrade(view.manifest));
        session.read_counters = Some(Arc::clone(view.manifest.read_counters()));
        Ok(session)
    }

    pub(in crate::session) fn with_source(
        source: Arc<dyn LightmapBlockSource>,
        residency_set: &CellResidencySetSection,
        hints: Option<&ClusterHints>,
    ) -> Result<Self> {
        let controller =
            LightmapResidencyController::new(Arc::clone(&source), residency_set, hints)?;
        Ok(Self::over_controller(source, controller))
    }

    fn over_controller(
        source: Arc<dyn LightmapBlockSource>,
        controller: LightmapResidencyController,
    ) -> Self {
        let ledger = Arc::new(LightmapRouteLedger::default());
        let (route, completions) = lightmap_route(
            Arc::clone(&source),
            Arc::clone(controller.target_set()),
            Arc::clone(&ledger),
        );
        Self {
            manifest: None,
            source,
            controller,
            ledger,
            completions,
            route: Some(route),
            awaiting_renderer: None,
            read_counters: None,
            rolled_back_drains: 0,
            consecutive_rolled_back_drains: 0,
            declined: false,
            live: LightmapStreamingLiveDiagnostics::default(),
            log_window: LightmapStreamingLogWindow::default(),
        }
    }

    pub(crate) fn is_for(&self, manifest: &Arc<LightmapStreamManifest>) -> bool {
        self.manifest
            .as_ref()
            .is_some_and(|streamed| std::ptr::eq(streamed.as_ptr(), Arc::as_ptr(manifest)))
    }

    /// The streamed manifest's identity, without keeping it alive; `None`
    /// for a test source.
    pub(in crate::session) fn manifest_identity(&self) -> Option<Weak<LightmapStreamManifest>> {
        self.manifest.clone()
    }

    /// Demand from the camera cell's baked set and the pins alone. Test-only:
    /// a level entry demands through Settling's frames instead.
    #[cfg(test)]
    pub(crate) fn update_camera_set(
        &mut self,
        residency_set: &CellResidencySetSection,
        camera_cell: u32,
    ) {
        self.controller
            .update_camera_set(residency_set, camera_cell);
    }

    /// Capture's fixed view: its camera cell's baked set plus every drawn
    /// cell's blocks as visible, whatever the visibility path, without
    /// draining. See [`LightmapResidencyController::update_capture_view`].
    #[cfg_attr(
        not(feature = "capture"),
        allow(dead_code, reason = "capture's preload reads its view's demand")
    )]
    pub(crate) fn update_capture_demand(&mut self, frame: DemandFrame<'_>) {
        self.controller.update_capture_view(frame);
    }

    /// Makes the current mandatory and visible targets resident before a
    /// first frame: reads them synchronously through the level's positional
    /// reader, hands them to `install` (the renderer's lightmap drain) as one
    /// batch, and applies its outcome. Blocks in `keep_missing` stay
    /// targeted but unread. Call after a demand update and before this
    /// session's first drain or read.
    ///
    /// A renderer error is returned as the typed
    /// [`LightmapResidencyDrainError`] (see [`RendererDrainFailure::of`]),
    /// after the controller has taken the batch's pairs back.
    #[cfg_attr(
        not(feature = "capture"),
        allow(dead_code, reason = "capture and tests preload synchronously")
    )]
    pub(crate) fn preload(
        &mut self,
        keep_missing: &[u32],
        mut install: impl FnMut(
            LightmapDrainBatch,
        ) -> Result<LightmapDrainOutcome, LightmapResidencyDrainError>,
    ) -> Result<LightmapPreloadSummary> {
        if self.awaiting_renderer.is_some() {
            bail!("[Lightmap streaming] preload found a parked drain batch");
        }
        let started = Instant::now();
        let (batch, reads) = self.controller.preload_batch(keep_missing)?;
        let mut summary = LightmapPreloadSummary {
            reads,
            ..LightmapPreloadSummary::default()
        };
        let mut next = Some(batch);
        while let Some(batch) = next {
            // A hold ends within its slices: one drain each, then the
            // waiters' batch. Past that bound the hold is not ending.
            if summary.drains > MAX_PRELOAD_DRAINS {
                bail!(
                    "[Lightmap streaming] preload's level hold did not end within \
                     {MAX_PRELOAD_DRAINS} drains"
                );
            }
            let outcome = match install(batch) {
                Ok(outcome) => outcome,
                Err(error) => {
                    self.controller.abort_drain();
                    return Err(error.into());
                }
            };
            summary.drains += 1;
            summary.installed += outcome.installed.len() as u32;
            if !outcome.held {
                summary.deferred += outcome.deferred.len() as u32;
            }
            summary.failed_installs += outcome.failed.len() as u32;
            self.controller.apply_outcome(outcome)?;
            next = self.controller.preload_followup()?;
        }
        summary.elapsed = started.elapsed();
        Ok(summary)
    }

    /// Settle-set blocks not installed; `None` before the first demand
    /// update. See [`LightmapResidencyController::unsettled_blocks`].
    pub(crate) fn unsettled_blocks(&self) -> Option<usize> {
        self.controller.unsettled_blocks()
    }

    /// Settle-set blocks, installed or not; `None` before the first demand
    /// update. See [`LightmapResidencyController::settle_set_blocks`].
    pub(crate) fn settle_set_blocks(&self) -> Option<usize> {
        self.controller.settle_set_blocks()
    }

    /// Blocks of `cells` outside the camera cell's baked set and the pins;
    /// `None` before the first demand update. See
    /// [`LightmapResidencyController::blocks_outside_camera_set`].
    pub(crate) fn blocks_outside_camera_set(
        &self,
        cells: impl IntoIterator<Item = u32>,
    ) -> Option<usize> {
        self.controller.blocks_outside_camera_set(cells)
    }

    /// Blocks the latest counted frame drew while not installed, whatever
    /// their class: the gauge behind the `not resident` visible-miss bucket.
    pub(crate) fn last_frame_drawn_not_resident(&self) -> u32 {
        self.controller.counters().last_frame_drawn_not_resident
    }

    /// Whether the camera cell's mandatory set is resident, as of the latest
    /// demand update. See [`LightmapResidencyController::settled`].
    #[cfg(test)]
    pub(crate) fn settled(&self) -> bool {
        self.controller.settled()
    }

    /// The route for the level-scope issuer, handing read pairs to the
    /// level's decode pool through `decode`; `None` once taken.
    pub(in crate::session) fn take_route(
        &mut self,
        decode: &DecodeQueue,
    ) -> Option<Box<dyn ReadRoute>> {
        self.route
            .take()
            .map(|route| Box::new(route.attach(decode.clone())) as Box<dyn ReadRoute>)
    }

    /// Whether this session still waits for an issuer to read through.
    pub(in crate::session) fn has_route(&self) -> bool {
        self.route.is_some()
    }

    /// The level-scope issuer is being replaced while this session lives on
    /// (only SH changed). A fresh route waits for the next issuer; every read
    /// in flight on the old one returns to Absent, to be read again, while
    /// ready, drained and resident pairs stay. Returns the old completion
    /// queue: the retiring issuer may still deliver into it, and whatever it
    /// delivers must release its bytes once that thread has joined.
    pub(in crate::session) fn detach_from_issuer(&mut self) -> Receiver<LightmapCompletion> {
        let (route, completions) = lightmap_route(
            Arc::clone(&self.source),
            Arc::clone(self.controller.target_set()),
            Arc::clone(&self.ledger),
        );
        self.route = Some(route);
        self.controller.cancel_in_flight();
        std::mem::replace(&mut self.completions, completions)
    }

    /// First half of this frame's drain: demand from this frame's visibility,
    /// completed reads admitted, and ready pairs offered to `drain`.
    /// A settling frame demands every block its view draws, on any
    /// visibility path, as capture does: the entry's first frame waits on
    /// them, where play only holds them.
    pub(in crate::session) fn begin_drain(
        &mut self,
        frame: DemandFrame<'_>,
        settling: bool,
        drain: &mut SharedDrain,
    ) -> Result<()> {
        if settling {
            self.controller.update_capture_view(frame);
            // Nothing is presented while settling, so nothing counts as missed.
            self.controller.discard_frame_misses();
        } else {
            self.controller.update(frame);
        }
        loop {
            match self.completions.try_recv() {
                Ok(completion) => {
                    let charged_bytes = completion.charged_bytes;
                    let admitted = self.controller.admit_completion(completion);
                    // Consumed: kept as a ready payload or dropped.
                    self.ledger.release(charged_bytes);
                    admitted?;
                }
                Err(TryRecvError::Empty) => break,
                // The route holds the sender until the issuer exits; only a
                // spawned route can disconnect.
                Err(TryRecvError::Disconnected) if self.route.is_none() => {
                    bail!("[Lightmap streaming] completion queue disconnected")
                }
                Err(TryRecvError::Disconnected) => break,
            }
        }
        self.controller.offer_ready(drain, settling)?;
        Ok(())
    }

    /// Second half: the admitted pairs and target deltas become this drain's
    /// batch, parked for the renderer, then new reads go to the issuer. A
    /// `settling` drain sends the target reset whole.
    pub(in crate::session) fn finish_drain(
        &mut self,
        drain: &SharedDrain,
        issuer: Option<&ReadIssuer>,
        settling: bool,
    ) -> Result<()> {
        if let Some(batch) = self.controller.finish_drain(drain, settling)? {
            debug_assert!(
                self.awaiting_renderer.is_none(),
                "the controller holds batches while an outcome is outstanding"
            );
            self.awaiting_renderer = Some(batch);
        }
        if let Some(issuer) = issuer {
            self.controller
                .take_requests(&mut |request| issuer.submit(request))?;
        }
        Ok(())
    }

    /// The renderer's lightmap drain takes the parked batch, installs it, and
    /// returns its outcome through [`Self::apply_outcome`] before the next
    /// frame prepares another.
    pub(crate) fn take_drain_batch_for_renderer(&mut self) -> Option<LightmapDrainBatch> {
        self.awaiting_renderer.take()
    }

    pub(crate) fn apply_outcome(&mut self, outcome: LightmapDrainOutcome) -> Result<()> {
        self.consecutive_rolled_back_drains = 0;
        self.controller.apply_outcome(outcome).map_err(Into::into)
    }

    /// The renderer failed the parked batch. The controller takes its pairs
    /// back (they return to Absent and are read again) and sends the batch's
    /// target changes again in the next batch. A rolled-back drain warns once
    /// per session.
    pub(crate) fn renderer_drain_failed(
        &mut self,
        error: &LightmapResidencyDrainError,
    ) -> RendererDrainFailure {
        self.controller.abort_drain();
        let failure = RendererDrainFailure::of(error);
        if failure == RendererDrainFailure::RolledBack {
            self.rolled_back_drains += 1;
            self.consecutive_rolled_back_drains += 1;
            if self.rolled_back_drains == 1 {
                log::warn!(
                    "[Lightmap streaming] renderer drain failed and was rolled back: {error}; \
                     its pairs will be read again"
                );
            }
        }
        failure
    }

    /// Rolled-back drains since the renderer last returned an outcome.
    pub(crate) fn consecutive_rolled_back_drains(&self) -> u32 {
        self.consecutive_rolled_back_drains
    }

    /// The level declined this lightmap, but the running issuer still
    /// delivers into this session's queue: it stays parked, inert, for the
    /// rest of the level, and retires when the level unloads or changes. Its
    /// parked batch is dropped unsent, and the caller drops the renderer's
    /// batches out. The controller never admits another completion or
    /// outcome, so every pair in hand, in flight, ready, drained or placed,
    /// releases its payload, permit and in-hand bytes.
    pub(in crate::session) fn park_declined(&mut self) {
        self.declined = true;
        self.awaiting_renderer = None;
        self.controller.abort_drain();
        self.controller.release_ready();
        self.controller.release_placed();
        self.controller.cancel_in_flight();
        // Untarget every block so the shared issuer cancels this session's
        // pending reads at once instead of reading them for nothing.
        self.controller.target_set().publish([]);
    }

    /// A parked, declined session is an inert sink for the rest of the level:
    /// the shared issuer SH reads through keeps running and may still deliver
    /// cancelled or finished lightmap reads into this queue. Each frame this
    /// releases their bytes so the queue never fills and the ledger stays
    /// exact.
    pub(in crate::session) fn drain_declined_completions(&mut self) {
        while let Ok(completion) = self.completions.try_recv() {
            self.ledger.release(completion.charged_bytes);
        }
    }

    /// Whether the level declined this lightmap; see [`Self::park_declined`].
    pub(in crate::session) fn is_declined(&self) -> bool {
        self.declined
    }

    /// Closes the frame after its drain outcome: counts the frame's visible
    /// misses, reassembles the live diagnostics from the controller, the
    /// route, the level's read counters and `renderer`, and offers them to
    /// the periodic log. A window that closes reads its pool figures through
    /// `pools`: the lightmap and mask pools' ledger rows after this drain.
    /// Allocation-free unless a log line is due.
    pub(crate) fn finish_frame(
        &mut self,
        renderer: Option<&LightmapStreamCounters>,
        pools: impl FnOnce() -> Option<Vec<Pool>>,
        now_seconds: f64,
    ) {
        self.refresh_diagnostics(renderer);
        self.log_window.observe(now_seconds, &self.live, pools);
    }

    /// Counts the latest frame's visible misses and reassembles the live
    /// diagnostics, without the log: capture's fixed view after its preload.
    pub(crate) fn refresh_diagnostics(&mut self, renderer: Option<&LightmapStreamCounters>) {
        self.controller.count_visible_misses();
        assemble_live_diagnostics(
            &mut self.live,
            &self.controller,
            &self.ledger,
            renderer,
            self.read_counters
                .as_deref()
                .map(|counters| counters as &dyn SectionReadBytes),
        );
    }

    /// The latest assembled view, for the Streaming tab and the capture report.
    #[cfg(any(feature = "capture", feature = "dev-tools"))]
    pub(crate) fn live_diagnostics(&self) -> &LightmapStreamingLiveDiagnostics {
        &self.live
    }

    #[cfg(test)]
    pub(crate) fn controller(&self) -> &LightmapResidencyController {
        &self.controller
    }

    #[cfg(test)]
    pub(crate) fn controller_mut(&mut self) -> &mut LightmapResidencyController {
        &mut self.controller
    }

    /// Drops everything but the source, which the retiring issuer's route may
    /// still read through until its thread joins.
    pub(in crate::session) fn into_retained_source(self) -> Arc<dyn LightmapBlockSource> {
        self.source
    }

    pub(in crate::session) fn ledger(&self) -> &Arc<LightmapRouteLedger> {
        &self.ledger
    }

    #[cfg(test)]
    pub(in crate::session) fn parked_batch(&self) -> Option<&LightmapDrainBatch> {
        self.awaiting_renderer.as_ref()
    }
}
