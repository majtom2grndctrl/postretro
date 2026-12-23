//! Level streaming: SH, lightmap blocks and reflection probes, over the
//! session's one read issuer and one drain step.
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
#[cfg(test)]
mod route_tests;
mod sessions;
pub(crate) mod settle;
#[cfg(test)]
mod tests;

use std::sync::{Arc, Weak};

use anyhow::Result;
use postretro_level_format::cell_residency_set::CellResidencySetSection;
use postretro_level_loader::{LightmapStreamManifest, ShDrainBatch};
use postretro_renderer::LevelSetId;
use postretro_stage_timing::StageFrame;
use postretro_visibility::{VisibilityPath, VisibleCells};

#[cfg(test)]
pub(crate) use drain_cap::{PLAY_DRAIN_CAP_SEED_ENV, parse_cap_mib};
#[cfg(any(test, feature = "dev-tools"))]
pub(crate) use drain_cap::{PlayDrainCap, PlayDrainCapSource};
pub(crate) use hooks::{PreparedLevelStreaming, prepare_level_streaming};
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
use crate::streaming::load::StreamLoad;
use crate::streaming::request::{PerResource, StreamResource};
use crate::streaming::shared_drain::{ResourceAdmission, SharedDrain};
use crate::streaming::stream_io::StreamIo;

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

/// One frame's streaming step: SH's batch, for
/// [`crate::session::Session::drain_sh_streaming`] next, and what the step
/// admitted.
#[derive(Debug, Default)]
pub(crate) struct LevelStreamingStep {
    pub(crate) sh_batch: ShDrainBatch,
    /// Read by camera-route playback's rows.
    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub(crate) admission: DrainAdmission,
}

/// The loaded level's streaming state, over the threads and the merged drain
/// every level reuses. SH's session stays on `Session` (it is read by
/// diagnostics and outcome hooks) and is passed in. Each session owns its
/// route on the shared issuer, so dropping one retires its reads and
/// decodes and touches no other's.
#[derive(Debug, Default)]
pub(crate) struct LevelStreaming {
    /// The read issuer and decode pool. Outlives every level.
    io: StreamIo,
    /// The key the level's routes register under; `None` before its first
    /// drain.
    load: Option<Arc<StreamLoad>>,
    /// The renderer set the sessions stream into, which every drain names;
    /// `None` while nothing streams, or before a renderer holds the level.
    set: Option<LevelSetId>,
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
    drain: SharedDrain,
    /// The sessions' level's id 49, decoded once for every resource.
    hints: Option<Arc<ClusterHints>>,
    /// A lightmap the renderer does not stream (it fell back to the
    /// placeholder). Its level runs without lightmap streaming. Weak, so it
    /// keeps the manifest's allocation, never the manifest.
    declined_lightmap: Option<Weak<LightmapStreamManifest>>,
    /// A probe source the level stopped streaming; weak, as the lightmap's.
    declined_probe: Option<Weak<postretro_level_loader::ReflectionProbeStreamSource>>,
    /// Where each load from now on has its issuer busy time logged; `None`
    /// (play) times nothing. The walk measurement installs one.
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
    pub(crate) fn set(&self) -> Option<LevelSetId> {
        self.set
    }

    /// The level's lightmap session; `None` once the level declined it.
    pub(crate) fn lightmap(&self) -> Option<&LightmapStreamingSession> {
        self.lightmap.as_ref()
    }

    pub(crate) fn lightmap_mut(&mut self) -> Option<&mut LightmapStreamingSession> {
        self.lightmap.as_mut()
    }

    /// Installs a fresh lightmap session, retiring any the level had.
    pub(crate) fn install_lightmap(&mut self, session: LightmapStreamingSession) {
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

    /// Drops the level's sessions, and with them their routes, without
    /// waiting on a read or a decode in flight: nothing of theirs starts
    /// afterwards, and nothing already running reaches another load's pools.
    pub(crate) fn retire(&mut self, sh: &mut Option<ShStreamingSession>) {
        *sh = None;
        self.lightmap = None;
        self.probe = None;
        self.load = None;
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

    /// Every load from now on has its issuer busy time logged into `busy`.
    #[cfg(test)]
    pub(crate) fn install_issuer_busy_log(&mut self, busy: Arc<IssuerBusyLog>) {
        self.issuer_busy = Some(busy);
    }

    /// One frame's streaming work for every resource:
    ///
    /// 1. each session without one registers its route on the shared issuer;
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
        self.open_reads(sh)?;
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
                StreamResource::LightmapBlock => match (self.lightmap.as_mut(), demand_frame) {
                    (Some(lightmap), Some(lightmap_frame)) => {
                        let _scope = frame.cpu.scope(StreamingStage::LightmapResidency);
                        lightmap.begin_drain(lightmap_frame, frame.settling, &mut self.drain)?;
                        true
                    }
                    _ => false,
                },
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
                        lightmap.finish_drain(&self.drain, frame.settling)?;
                    }
                }
                StreamResource::ReflectionProbe => self.finish_probe_drain(&frame)?,
            }
        }
        Ok(batch)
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
