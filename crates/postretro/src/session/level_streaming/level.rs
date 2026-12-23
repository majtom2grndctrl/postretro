//! One load's streaming state: its sessions, its key on the shared issuer, and
//! its halves of the frame's drain step.
//! See: context/lib/rendering_pipeline.md §4

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Weak};

use anyhow::Result;
use postretro_level_loader::{LightmapStreamManifest, ReflectionProbeStreamSource, ShDrainBatch};
use postretro_renderer::LevelSetId;

use super::{LoadFrame, StreamingFrame};
use crate::cpu_timing::StreamingStage;
use crate::probe_streaming::controller::ProbeDemandFrame;
use crate::session::lightmap_residency::LightmapStreamingSession;
use crate::session::probe_residency::ProbeStreamingSession;
use crate::session::sh_residency::{PendingShDrain, ShStreamingSession};
use crate::streaming::cell_demand::CellDemand;
use crate::streaming::cluster_hints::ClusterHints;
use crate::streaming::load::{LoadRank, StreamLoad};
use crate::streaming::request::StreamResource;
use crate::streaming::shared_drain::{LoadOffers, LoadShare};
use crate::streaming::stream_io::StreamIo;

/// One loaded level's streaming state. Everything here ends with the load;
/// what outlives it is [`super::SessionStreaming`]'s. Each session owns its
/// route on the shared issuer, so dropping one, or the whole load, retires its
/// reads and decodes without waiting on any in flight and touches no other's.
#[derive(Debug)]
pub(crate) struct LevelStreaming {
    /// The renderer set the sessions stream into, which every drain names.
    set: LevelSetId,
    /// The key the load's routes register under, with its live rank.
    load: Arc<StreamLoad>,
    /// Outlives SH controller generations.
    pub(super) sh_device_limit_warned: Arc<AtomicBool>,
    pub(super) sh: Option<ShStreamingSession>,
    pub(super) lightmap: Option<LightmapStreamingSession>,
    /// The reflection-probe session, when the load chose to stream probes.
    /// Its pools are the load's own.
    pub(super) probe: Option<ProbeStreamingSession>,
    /// The cell-demand stage (lead L over id 51); `None` without a usable
    /// id 51. It outlives a lightmap decline and a session replaced within
    /// the level.
    pub(super) cell_demand: Option<CellDemand>,
    /// The level's id 49, decoded once for every resource.
    pub(super) hints: Option<Arc<ClusterHints>>,
    /// A lightmap the renderer does not stream (it fell back to the
    /// placeholder). Its level runs without lightmap streaming. Weak, so it
    /// keeps the manifest's allocation, never the manifest.
    pub(super) declined_lightmap: Option<Weak<LightmapStreamManifest>>,
    /// A probe source the level stopped streaming; weak, as the lightmap's.
    pub(super) declined_probe: Option<Weak<ReflectionProbeStreamSource>>,
}

/// What a load began this frame, for [`LevelStreaming::finish_drains`].
#[derive(Debug)]
pub(super) struct BegunDrains {
    sh: Option<PendingShDrain>,
    lightmap: bool,
    probe: bool,
}

impl LevelStreaming {
    /// A load that streams nothing yet.
    pub(super) fn new(set: LevelSetId, load: Arc<StreamLoad>) -> Self {
        Self {
            set,
            load,
            sh_device_limit_warned: Arc::default(),
            sh: None,
            lightmap: None,
            probe: None,
            cell_demand: None,
            hints: None,
            declined_lightmap: None,
            declined_probe: None,
        }
    }

    pub(crate) fn set(&self) -> LevelSetId {
        self.set
    }

    /// Moves the load's reads and decodes in flight and to come to `rank`.
    pub(super) fn set_rank(&self, rank: LoadRank) {
        self.load.set_rank(rank);
    }

    /// The SH session; `None` for a level that streams none.
    pub(crate) fn sh(&self) -> Option<&ShStreamingSession> {
        self.sh.as_ref()
    }

    pub(crate) fn sh_mut(&mut self) -> Option<&mut ShStreamingSession> {
        self.sh.as_mut()
    }

    /// The lightmap session; `None` once the level declined it.
    pub(crate) fn lightmap(&self) -> Option<&LightmapStreamingSession> {
        self.lightmap.as_ref()
    }

    pub(crate) fn lightmap_mut(&mut self) -> Option<&mut LightmapStreamingSession> {
        self.lightmap.as_mut()
    }

    /// The cell-demand stage, which owns lead L.
    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub(crate) fn cell_demand(&self) -> Option<&CellDemand> {
        self.cell_demand.as_ref()
    }

    /// The dev-tools lead slider and the walk measurement set L here.
    #[cfg(feature = "dev-tools")]
    pub(crate) fn cell_demand_mut(&mut self) -> Option<&mut CellDemand> {
        self.cell_demand.as_mut()
    }

    /// Registers a route for each session that has none yet, under the load's
    /// one key. A load that streams nothing async starts no thread.
    pub(super) fn open_reads(&mut self, io: &mut StreamIo) -> Result<()> {
        if let Some(sh) = &mut self.sh {
            sh.open_reads(io, &self.load)?;
        }
        if let Some(lightmap) = &mut self.lightmap {
            lightmap.open_reads(io, &self.load)?;
        }
        if let Some(probe) = &mut self.probe {
            probe.open_reads(io, &self.load)?;
        }
        Ok(())
    }

    /// Each resource, in [`StreamResource::ALL`] order, updates its demand,
    /// admits completions, and offers its ready items.
    pub(super) fn begin_drains(
        &mut self,
        load: &LoadFrame<'_>,
        frame: &StreamingFrame<'_>,
        offers: &mut LoadOffers<'_>,
    ) -> Result<BegunDrains> {
        let view = &load.view;
        // One cell-demand frame for every resource: one L, one reach.
        let demand_frame = load
            .residency_set
            .zip(self.cell_demand.as_ref())
            .zip(view.camera_cell)
            .map(|((residency_set, stage), camera_cell)| {
                stage.frame(
                    residency_set,
                    camera_cell as u32,
                    view.path,
                    view.visible_cells,
                )
            });
        let mut begun = BegunDrains {
            sh: None,
            lightmap: false,
            probe: false,
        };
        for resource in StreamResource::ALL {
            match resource {
                StreamResource::Sh => {
                    if let Some(sh) = self.sh.as_mut() {
                        begun.sh = Some(sh.begin_drain(
                            view.sh_visible_cells,
                            demand_frame,
                            load.settling,
                            frame.monotonic_seconds,
                            offers,
                        )?);
                    }
                }
                StreamResource::LightmapBlock => {
                    if let (Some(lightmap), Some(lightmap_frame)) =
                        (self.lightmap.as_mut(), demand_frame)
                    {
                        let _scope = frame.cpu.scope(StreamingStage::LightmapResidency);
                        lightmap.begin_drain(lightmap_frame, load.settling, offers)?;
                        begun.lightmap = true;
                    }
                }
                StreamResource::ReflectionProbe => {
                    let probe_frame = demand_frame.map(|cells| ProbeDemandFrame {
                        cells,
                        main_view_cells: view.main_visible_cells,
                    });
                    begun.probe = self.begin_probe_drain(
                        probe_frame,
                        load.settling,
                        frame.monotonic_seconds,
                        offers,
                    )?;
                }
            }
        }
        Ok(begun)
    }

    /// Each resource takes its admitted prefix into its batch and submits
    /// reads. Returns SH's batch; the lightmap and probe batches wait in their
    /// sessions for the renderer's drains.
    pub(super) fn finish_drains(
        &mut self,
        mut begun: BegunDrains,
        settling: bool,
        frame: &StreamingFrame<'_>,
        share: LoadShare<'_>,
    ) -> Result<Option<ShDrainBatch>> {
        let mut sh_batch = None;
        for resource in StreamResource::ALL {
            match resource {
                StreamResource::Sh => {
                    if let (Some(sh), Some(pending)) = (self.sh.as_mut(), begun.sh.take()) {
                        let mut batch = sh.finish_drain(pending, share)?;
                        batch.settling = settling;
                        sh_batch = Some(batch);
                    }
                }
                StreamResource::LightmapBlock => {
                    if let Some(lightmap) = self.lightmap.as_mut().filter(|_| begun.lightmap) {
                        let _scope = frame.cpu.scope(StreamingStage::LightmapResidency);
                        lightmap.finish_drain(share, settling)?;
                    }
                }
                StreamResource::ReflectionProbe => {
                    if begun.probe {
                        self.finish_probe_drain(settling, frame.cpu, share)?;
                    }
                }
            }
        }
        Ok(sh_batch)
    }
}
