//! One load's streaming state: its sessions, its key on the shared issuer, and
//! its halves of the frame's drain step.
//! See: context/lib/rendering_pipeline.md §4

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Weak};

use anyhow::Result;
use postretro_level_loader::{
    DrainBounds, LightmapStreamManifest, ReflectionProbeStreamSource, ShDrainBatch, ShLeft,
};
use postretro_renderer::LevelSetId;
use postretro_stage_timing::StageFrame;

use super::LoadFrame;
use crate::cpu_timing::StreamingStage;
use crate::probe_streaming::controller::ProbeDemandFrame;
use crate::session::lightmap_residency::LightmapStreamingSession;
use crate::session::probe_residency::ProbeStreamingSession;
use crate::session::sh_residency::{PendingShDrain, ShStreamingSession};
use crate::streaming::cell_demand::{CellDemand, DemandFrame};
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
    /// Routes a test scripts under the load's key, dropped as the sessions are.
    #[cfg(test)]
    pub(super) scripted: Vec<Box<dyn std::any::Any>>,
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
    /// Streaming's time at the load's first drain.
    first_drain: Option<f64>,
    /// Another load streamed in one of the load's frames before its commit.
    shared_a_frame: bool,
}

/// However a load ends, all its routes stop before the first one retires.
impl Drop for LevelStreaming {
    fn drop(&mut self) {
        self.retire();
    }
}

/// What a load began this frame, for its drains' second halves.
#[derive(Debug)]
pub(super) struct BegunDrains {
    pub(super) sh: Option<PendingShDrain>,
    pub(super) lightmap: bool,
    pub(super) probe: bool,
    /// The load settles alone behind a loading screen: no budget, landing
    /// limit or target slice bounds its drains.
    pub(super) lifted: bool,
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
            #[cfg(test)]
            scripted: Vec::new(),
            cell_demand: None,
            hints: None,
            declined_lightmap: None,
            declined_probe: None,
            first_drain: None,
            shared_a_frame: false,
        }
    }

    pub(crate) fn set(&self) -> LevelSetId {
        self.set
    }

    pub(crate) fn rank(&self) -> LoadRank {
        self.load.rank()
    }

    /// Stops every read and decode of the load that has not started.
    pub(super) fn retire(&self) {
        self.load.retire();
    }

    /// The load commits and becomes the running one at `now_seconds` on
    /// streaming's clock: its reads and decodes, in flight and to come, move
    /// to that rank, and its waits start here. So do its log windows, unless
    /// it had every frame to itself: then its first ones hold its settle.
    pub(super) fn promote(&mut self, now_seconds: f64) {
        self.load.set_rank(LoadRank::Running);
        let alone_since = self.first_drain.filter(|_| !self.shared_a_frame);
        if let Some(sh) = &mut self.sh {
            sh.promote(now_seconds, alone_since);
        }
        if let Some(lightmap) = &mut self.lightmap {
            lightmap.promote(now_seconds, alone_since);
        }
    }

    /// A load that is not the running level reports no wait, miss or window of
    /// its own. Told every frame, as a session may be made within the load.
    fn note_rank(&mut self, alone: bool, now_seconds: f64) {
        if self.rank() == LoadRank::Running {
            return;
        }
        self.first_drain.get_or_insert(now_seconds);
        self.shared_a_frame |= !alone;
        if let Some(sh) = &mut self.sh {
            sh.stream_beside();
        }
        if let Some(lightmap) = &mut self.lightmap {
            lightmap.stream_beside();
        }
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

    /// Each resource, in [`StreamResource::ALL`] order, updates its demand at
    /// `now_seconds` on streaming's clock, admits completions, and offers its
    /// ready items. `alone`: no other load streams.
    pub(super) fn begin_drains(
        &mut self,
        load: &LoadFrame<'_>,
        alone: bool,
        now_seconds: f64,
        cpu: &StageFrame<StreamingStage>,
        offers: &mut LoadOffers<'_>,
    ) -> Result<BegunDrains> {
        self.note_rank(alone, now_seconds);
        // A settle beside another load shares the running level's frame, so
        // only one behind a loading screen lifts the frame's bounds.
        let lifted = alone && load.settling;
        let view = &load.view;
        // One cell-demand frame for every resource: one L, one reach.
        let demand_frame = load
            .residency_set
            .zip(self.cell_demand.as_ref())
            .zip(view.camera_cell)
            .map(|((residency_set, stage), camera_cell)| DemandFrame {
                main_view_cells: load.optional_beyond(),
                ..stage.frame(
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
            lifted,
        };
        for resource in StreamResource::ALL {
            match resource {
                StreamResource::Sh => {
                    if let Some(sh) = self.sh.as_mut() {
                        begun.sh = Some(sh.begin_drain(
                            view.sh_visible_cells,
                            demand_frame,
                            load.settling,
                            now_seconds,
                            offers,
                        )?);
                    }
                }
                StreamResource::LightmapBlock => {
                    if let (Some(lightmap), Some(lightmap_frame)) =
                        (self.lightmap.as_mut(), demand_frame)
                    {
                        let _scope = cpu.scope(StreamingStage::LightmapResidency);
                        lightmap.begin_drain(lightmap_frame, load.settling, lifted, offers)?;
                        begun.lightmap = true;
                    }
                }
                StreamResource::ReflectionProbe => {
                    let probe_frame = demand_frame.map(|cells| ProbeDemandFrame {
                        cells,
                        main_view_cells: view.main_visible_cells,
                    });
                    begun.probe =
                        self.begin_probe_drain(probe_frame, load.settling, now_seconds, offers)?;
                }
            }
        }
        Ok(begun)
    }

    /// Each resource takes its admitted prefix into its batch and submits
    /// reads, for a load whose drains owe no other load room. Returns SH's
    /// batch; the lightmap and probe batches wait in their sessions for the
    /// renderer's drains.
    pub(super) fn finish_drains(
        &mut self,
        mut begun: BegunDrains,
        cpu: &StageFrame<StreamingStage>,
        share: LoadShare<'_>,
    ) -> Result<Option<ShDrainBatch>> {
        let mut sh_batch = None;
        for resource in StreamResource::ALL {
            match resource {
                StreamResource::Sh => {
                    if let Some(pending) = begun.sh.take() {
                        let bounds = own_bounds(begun.lifted);
                        sh_batch = self.finish_sh_drain(pending, Some(bounds), share)?;
                    }
                }
                StreamResource::LightmapBlock => {
                    if begun.lightmap {
                        self.finish_lightmap_drain(begun.lifted, cpu, share)?;
                    }
                }
                StreamResource::ReflectionProbe => {
                    if begun.probe {
                        let bounds = own_bounds(begun.lifted);
                        self.finish_probe_drain(Some(bounds), cpu, share)?;
                    }
                }
            }
        }
        Ok(sh_batch)
    }

    /// The lightmap half of a drain's second step: its batch, waiting in the
    /// session for the renderer, and the reads the permits allow.
    pub(super) fn finish_lightmap_drain(
        &mut self,
        lifted: bool,
        cpu: &StageFrame<StreamingStage>,
        share: LoadShare<'_>,
    ) -> Result<()> {
        let Some(lightmap) = self.lightmap.as_mut() else {
            return Ok(());
        };
        let _scope = cpu.scope(StreamingStage::LightmapResidency);
        lightmap.finish_drain(share, lifted)
    }

    /// The SH half of a drain's second step: its batch, within `bounds`, and
    /// the reads the permits allow. Without bounds the drain does not run:
    /// what was admitted waits, and the reads go on.
    pub(super) fn finish_sh_drain(
        &mut self,
        pending: PendingShDrain,
        bounds: Option<DrainBounds<ShLeft>>,
        share: LoadShare<'_>,
    ) -> Result<Option<ShDrainBatch>> {
        let Some(sh) = self.sh.as_mut() else {
            return Ok(None);
        };
        let Some(bounds) = bounds else {
            sh.park_drain(pending, share)?;
            return Ok(None);
        };
        let mut batch = sh.finish_drain(pending, share)?;
        batch.bounds = bounds;
        Ok(Some(batch))
    }
}

/// The bounds of a load that runs on no other's leftover.
fn own_bounds<L>(lifted: bool) -> DrainBounds<L> {
    if lifted {
        DrainBounds::Lifted
    } else {
        DrainBounds::Play
    }
}
