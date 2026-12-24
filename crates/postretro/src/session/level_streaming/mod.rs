//! Level-scope streaming: one read issuer and one drain step for SH, lightmap
//! blocks and reflection probes.
//! See: context/lib/rendering_pipeline.md §4

#[cfg(test)]
mod budget_gate_tests;
mod drain_cap;
#[cfg(test)]
mod drain_cap_seed_tests;
#[cfg(test)]
pub(crate) mod drain_cap_tests;
mod hooks;
mod io;
mod level_data;
mod probe;
mod sessions;
pub(crate) mod settle;
#[cfg(test)]
mod tests;

use std::sync::{Arc, Weak};

use anyhow::Result;
use postretro_level_format::cell_residency_set::CellResidencySetSection;
use postretro_level_loader::{LightmapStreamManifest, ShDrainBatch, ShStreamingMode};
use postretro_stage_timing::StageFrame;
use postretro_visibility::{VisibilityPath, VisibleCells};

#[cfg(test)]
pub(crate) use drain_cap::parse_cap_mib;
#[cfg(any(test, feature = "dev-tools"))]
pub(crate) use drain_cap::{PlayDrainCap, PlayDrainCapSource};
pub(crate) use hooks::{PreparedLevelStreaming, prepare_level_streaming};
pub(crate) use io::{LevelReadIssuer, LevelRoutes, StreamingRetirement, spawn_decode_pool};
pub(crate) use level_data::{StreamingLevelData, StreamingLevelParts, decode_streaming_level_data};
#[cfg(test)]
pub(crate) use sessions::MAX_CONSECUTIVE_ROLLED_BACK_DRAINS;
pub(crate) use sessions::WantedStreaming;

use super::lightmap_residency::LightmapStreamingSession;
use super::probe_residency::ProbeStreamingSession;
use super::sh_residency::ShStreamingSession;
use crate::cpu_timing::StreamingStage;
use crate::probe_streaming::controller::ProbeDemandFrame;
use crate::streaming::cell_demand::CellDemand;
use crate::streaming::cluster_hints::ClusterHints;
use crate::streaming::issuer_busy::IssuerBusyLog;
use crate::streaming::request::{PerResource, StreamResource};
use crate::streaming::shared_drain::{ResourceAdmission, SharedDrain};

/// The dev-tools slider's launch seed, in decoded MiB: the slider's unit. A
/// capture run names it in every build, to say that it is not read, so the
/// name lives outside `drain_cap`, which a build without dev-tools keeps free
/// of it.
#[cfg(any(
    test,
    feature = "dev-tools",
    all(feature = "capture", feature = "observability")
))]
pub(crate) const PLAY_DRAIN_CAP_SEED_ENV: &str = "POSTRETRO_PLAY_DRAIN_CAP_MIB";

/// One frame's visibility, as every streamed resource reads it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct StreamingFrame<'a> {
    /// Every cell the frame draws, the planar mirror's included. Lightmap
    /// demand reads it under the visibility path's rules.
    pub(crate) visible_cells: &'a VisibleCells,
    /// The cells the main view draws, never the planar mirror's: probe
    /// demand reads these alone, so a cell only the mirror reaches adds no
    /// probe.
    pub(crate) main_visible_cells: &'a VisibleCells,
    /// The cells SH visible targeting reads. SH reads every visible cluster on
    /// any path, so the mirror's cells join only where they may add reads
    /// (`PlanarRenderPreparation::sh_visible_cells`); otherwise the same set as
    /// `visible_cells`.
    pub(crate) sh_visible_cells: &'a VisibleCells,
    /// The locator's camera cell; `None` without a level.
    pub(crate) camera_cell: Option<usize>,
    pub(crate) path: VisibilityPath,
    pub(crate) monotonic_seconds: f64,
    /// A Settling frame: the level is held behind the loading tree until its
    /// settle set is resident.
    pub(crate) settling: bool,
    /// This frame's streaming CPU stages; the binary folds them under
    /// `render_prep`.
    pub(crate) cpu: &'a StageFrame<StreamingStage>,
}

/// What one frame's streaming step admitted against the shared per-drain
/// budget, per resource: the items each takes into its batch and their
/// decoded bytes.
pub(crate) type DrainAdmission = PerResource<ResourceAdmission>;

/// One frame's streaming step: SH's batch for the renderer's pre-compose
/// drain, and what the step admitted.
#[derive(Debug, Default)]
pub(crate) struct LevelStreamingStep {
    pub(crate) sh_batch: ShDrainBatch,
    /// Read by camera-route playback's rows.
    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub(crate) admission: DrainAdmission,
}

/// Streaming state whose lifetime is one loaded level: the lightmap session,
/// the one issuer both resources read through, the level's id-49 hints
/// decoded once for both, the level's cell-demand stage, a cancelled
/// predecessor's retirement, and the reused merged drain. SH's session stays
/// on `Session` (it is read by diagnostics and outcome hooks) and is passed
/// in; this owner retires the
/// issuer whenever either session is replaced, so no session outlives the
/// issuer it reads through.
#[derive(Debug, Default)]
pub(crate) struct LevelStreaming {
    /// Outlives SH controller generations and resets only with the level.
    sh_device_limit_warned: Arc<std::sync::atomic::AtomicBool>,
    lightmap: Option<LightmapStreamingSession>,
    /// The level's reflection-probe session, when its load chose to stream
    /// probes. Its pools are the load's own.
    probe: Option<ProbeStreamingSession>,
    /// The level's cell-demand stage (lead L over id 51); `None` without a
    /// usable id 51. Level-scoped like the hints: it outlives a lightmap
    /// decline and a session replaced within the level.
    cell_demand: Option<CellDemand>,
    reads: Option<LevelReadIssuer>,
    retirement: Option<StreamingRetirement>,
    drain: SharedDrain,
    /// The sessions' level's id 49, decoded once for every resource.
    hints: Option<Arc<ClusterHints>>,
    /// A lightmap the renderer does not stream (it fell back to the
    /// placeholder). Its level runs without lightmap streaming. Weak, so it
    /// keeps the manifest's allocation, never the manifest.
    declined_lightmap: Option<Weak<LightmapStreamManifest>>,
    /// A probe source the level stopped streaming; weak, as the lightmap's.
    declined_probe: Option<Weak<postretro_level_loader::ReflectionProbeStreamSource>>,
    /// How SH streams; `None` (play) is what the environment asks for.
    sh_mode: Option<ShStreamingMode>,
    /// Where each issuer this owner spawns logs its busy time; `None` (play)
    /// times nothing. The walk measurement installs one.
    issuer_busy: Option<Arc<IssuerBusyLog>>,
    /// The dev-tools slider's or the walk measurement's play drain cap;
    /// `None` is the production cap. Outlives the level, as a developer
    /// lever, until set back.
    #[cfg(any(test, feature = "dev-tools"))]
    play_drain_cap_override: Option<std::num::NonZeroU64>,
    /// Who set the override: the launch seed or a lever.
    #[cfg(any(test, feature = "dev-tools"))]
    play_drain_cap_source: PlayDrainCapSource,
}

impl LevelStreaming {
    /// Streams SH in `mode` whatever the environment asks for, and everything
    /// under production's play drain cap.
    #[cfg(all(feature = "capture", feature = "observability"))]
    pub(crate) fn with_sh_mode(mode: ShStreamingMode) -> Self {
        Self {
            sh_mode: Some(mode),
            ..Self::default()
        }
    }

    /// The level's lightmap session; `None` once the level declined it, even
    /// while the declined session stays parked for the rest of the level.
    pub(crate) fn lightmap(&self) -> Option<&LightmapStreamingSession> {
        self.lightmap
            .as_ref()
            .filter(|session| !session.is_declined())
    }

    pub(crate) fn lightmap_mut(&mut self) -> Option<&mut LightmapStreamingSession> {
        self.lightmap
            .as_mut()
            .filter(|session| !session.is_declined())
    }

    /// Installs a fresh lightmap session. Call only after [`Self::retire`],
    /// so the previous generation's I/O is already cancelled.
    pub(crate) fn install_lightmap(&mut self, session: LightmapStreamingSession) {
        debug_assert!(
            self.lightmap.is_none() && self.reads.is_none(),
            "a lightmap session is installed only after retirement"
        );
        self.lightmap = Some(session);
    }

    /// What the latest drain admitted, per resource; nothing after
    /// [`Self::clear_admission`].
    pub(crate) fn admission(&self) -> DrainAdmission {
        PerResource::from_fn(|resource| self.drain.admission(resource))
    }

    /// A frame that streams nothing admits nothing: the previous drain's
    /// list must not read as this frame's.
    pub(crate) fn clear_admission(&mut self) {
        self.drain.begin();
    }

    /// Joins a predecessor's threads once they have all finished.
    pub(crate) fn poll_retirement(&mut self) {
        if self
            .retirement
            .as_mut()
            .is_some_and(StreamingRetirement::try_finish)
        {
            self.retirement = None;
        }
    }

    /// Cancels this level's I/O without joining: SH's workers, the lightmap
    /// and probe sessions, and the issuer, in that order, so the issuer's
    /// last handle drops last. Their threads retire off the frame path; the
    /// next generation's issuer starts only after they have joined. Releases
    /// the sessions' sources once those threads are gone. A probe read in
    /// flight is dropped with its session: its completion queue goes, so
    /// nothing it read reaches another load's pools.
    pub(crate) fn retire(&mut self, sh: &mut Option<ShStreamingSession>) {
        let mut retirement = self.retirement.take().unwrap_or_default();
        if let Some(mut streaming) = sh.take()
            && let Some(workers) = streaming.begin_worker_retirement()
        {
            retirement.add_sh(workers);
        }
        if let Some(lightmap) = self.lightmap.take() {
            retirement.retain_source(Box::new(lightmap.into_retained_source()));
        }
        if let Some(probe) = self.probe.take() {
            retirement.retain_source(Box::new(probe.into_retained_source()));
        }
        if let Some(reads) = self.reads.take() {
            retirement.add_threads(reads.begin_retirement());
        }
        if !retirement.is_empty() {
            self.retirement = Some(retirement);
        }
    }

    /// The level's cell-demand stage, which owns lead L.
    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub(crate) fn cell_demand(&self) -> Option<&CellDemand> {
        self.cell_demand.as_ref()
    }

    /// The dev-tools lead slider and the walk measurement set L here.
    #[cfg(feature = "dev-tools")]
    pub(crate) fn cell_demand_mut(&mut self) -> Option<&mut CellDemand> {
        self.cell_demand.as_mut()
    }

    /// A level owner without sessions (the walk measurement) installs the
    /// stage itself.
    #[cfg(test)]
    pub(crate) fn install_cell_demand(&mut self, stage: CellDemand) {
        self.cell_demand = Some(stage);
    }

    /// Every issuer spawned from now on logs its busy time into `busy`.
    #[cfg(test)]
    pub(crate) fn install_issuer_busy_log(&mut self, busy: Arc<IssuerBusyLog>) {
        self.issuer_busy = Some(busy);
    }

    /// One frame's streaming work for every resource:
    ///
    /// 1. start this level's issuer if no predecessor is still retiring;
    /// 2. each resource, in [`StreamResource::ALL`] order, updates demand,
    ///    admits completions, and offers ready items to one merged list;
    /// 3. the list is admitted once against the shared per-drain budget;
    /// 4. each takes its admitted prefix into its batch and submits reads.
    ///
    /// Returns SH's batch; the lightmap and probe batches wait in their
    /// sessions for the renderer's drains. `residency_set` is the level's id
    /// 51, present whenever the level carries one, whether or not its
    /// lightmap streams.
    pub(crate) fn prepare_drains(
        &mut self,
        sh: &mut Option<ShStreamingSession>,
        residency_set: Option<&CellResidencySetSection>,
        frame: StreamingFrame<'_>,
    ) -> Result<ShDrainBatch> {
        self.poll_retirement();
        self.start_reads(sh)?;
        self.drain.begin();
        // One cell-demand frame for every resource: one L, one reach.
        let demand_frame = residency_set
            .zip(self.cell_demand.as_ref())
            .zip(frame.camera_cell)
            .map(|((residency_set, stage), camera_cell)| {
                stage.frame(
                    residency_set,
                    camera_cell as u32,
                    frame.path,
                    frame.visible_cells,
                )
            });
        let mut sh_pending = None;
        let mut began = PerResource::<bool>::default();
        for resource in StreamResource::ALL {
            began[resource] = match resource {
                StreamResource::Sh => {
                    if let Some(streaming) = sh.as_mut() {
                        sh_pending = Some(streaming.begin_drain(
                            frame.sh_visible_cells,
                            demand_frame,
                            frame.settling,
                            frame.monotonic_seconds,
                            &mut self.drain,
                        )?);
                    }
                    sh_pending.is_some()
                }
                StreamResource::LightmapBlock => {
                    if let Some(parked) = self
                        .lightmap
                        .as_mut()
                        .filter(|session| session.is_declined())
                    {
                        parked.drain_declined_completions();
                    }
                    let lightmap = self
                        .lightmap
                        .as_mut()
                        .filter(|session| !session.is_declined());
                    match (lightmap, demand_frame) {
                        (Some(lightmap), Some(lightmap_frame)) => {
                            let _scope = frame.cpu.scope(StreamingStage::LightmapResidency);
                            lightmap.begin_drain(
                                lightmap_frame,
                                frame.settling,
                                &mut self.drain,
                            )?;
                            true
                        }
                        _ => false,
                    }
                }
                StreamResource::ReflectionProbe => {
                    let probe_frame = demand_frame.map(|cells| ProbeDemandFrame {
                        cells,
                        main_view_cells: frame.main_visible_cells,
                    });
                    self.begin_probe_drain(probe_frame, &frame)?
                }
            };
        }
        self.admit_offered(frame.settling)?;
        let mut batch = ShDrainBatch::default();
        for resource in StreamResource::ALL.into_iter().filter(|&r| began[r]) {
            match resource {
                StreamResource::Sh => {
                    if let (Some(streaming), Some(pending)) = (sh.as_mut(), sh_pending.take()) {
                        batch = streaming.finish_drain(pending, &self.drain)?;
                        batch.settling = frame.settling;
                    }
                }
                StreamResource::LightmapBlock => {
                    if let Some(lightmap) = self.lightmap.as_mut() {
                        let _scope = frame.cpu.scope(StreamingStage::LightmapResidency);
                        lightmap.finish_drain(
                            &self.drain,
                            self.reads.as_ref().map(LevelReadIssuer::issuer),
                            frame.settling,
                        )?;
                    }
                }
                StreamResource::ReflectionProbe => self.finish_probe_drain(&frame)?,
            }
        }
        Ok(batch)
    }

    /// Spawns the level's one issuer, and the decode pool beside it, over
    /// every route that needs it (SH's in async mode, the lightmap and probe
    /// sessions'), once no predecessor is retiring. The pool starts whenever
    /// the issuer does: lightmap decode never waits on SH streaming async.
    /// Probe tiles are raw and go from the issuer straight to their session.
    fn start_reads(&mut self, sh: &mut Option<ShStreamingSession>) -> Result<()> {
        if self.reads.is_some() || self.retirement.is_some() {
            return Ok(());
        }
        let sh_routed = sh
            .as_ref()
            .is_some_and(ShStreamingSession::wants_async_workers);
        // A declined session reads nothing: the new issuer gets no route for it.
        let lightmap_routed = self
            .lightmap
            .as_ref()
            .is_some_and(|session| !session.is_declined() && session.has_route());
        let probe_routed = self
            .probe
            .as_ref()
            .is_some_and(|session| !session.is_declined() && session.has_route());
        if !sh_routed && !lightmap_routed && !probe_routed {
            return Ok(());
        }
        let (decode, queue) = spawn_decode_pool()?;
        let sh_prepared = match sh.as_ref() {
            Some(streaming) => streaming.prepare_async_workers(&queue)?,
            None => None,
        };
        let (sh_workers, sh_route) = sh_prepared.unzip();
        let mut routes = LevelRoutes::default();
        routes[StreamResource::Sh] = sh_route;
        routes[StreamResource::LightmapBlock] = self
            .lightmap
            .as_mut()
            .filter(|session| !session.is_declined())
            .and_then(|session| session.take_route(&queue));
        routes[StreamResource::ReflectionProbe] = self
            .probe
            .as_mut()
            .filter(|session| !session.is_declined())
            .and_then(ProbeStreamingSession::take_route);
        let reads = LevelReadIssuer::spawn(decode, routes, self.issuer_busy.clone())?;
        if let (Some(mut workers), Some(streaming)) = (sh_workers, sh.as_mut()) {
            workers.attach_issuer(reads.issuer().clone());
            streaming.attach_workers(workers);
        }
        self.reads = Some(reads);
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn is_retiring(&self) -> bool {
        self.retirement.is_some()
    }

    /// The latest drain's merged list after admission: the walk
    /// measurement reads each drain's cut and admitted bytes here.
    #[cfg(test)]
    pub(crate) fn shared_drain(&self) -> &SharedDrain {
        &self.drain
    }

    #[cfg(test)]
    pub(crate) fn drain_capacity(&self) -> usize {
        self.drain.capacity()
    }
}
