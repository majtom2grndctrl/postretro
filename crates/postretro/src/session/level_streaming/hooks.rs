//! `Session` entry points for level-scope streaming: install, the frame's
//! drain step, and each load's renderer drains.
//! See: context/lib/rendering_pipeline.md §4

use std::sync::Arc;

use anyhow::{Context, Result};
use postretro_level_loader::{LevelWorld, requested_streaming_mode};
use postretro_memory::HighWaterRead;
use postretro_render_cpu::reflection_probe_pool::ProbeInstallMode;
use postretro_render_cpu::streaming_ledger::DrainSpend;
use postretro_renderer::{LevelSetId, LevelSetMiss, Renderer, ShSetDrainError};
use postretro_stage_timing::StageFrame;

use super::beside::BesideLoad;
use super::{
    BesideStep, LevelFrame, LevelStreamingStep, PreparedDrains, ShLoadBatch, StreamingFrame,
    StreamingLevelData, WantedStreaming,
};
use crate::cpu_timing::StreamingStage;
use crate::session::lightmap_residency::{LightmapLevelView, LightmapStreamingSession};
use crate::session::probe_residency::{
    ProbeLevelView, ProbePlanRun, ProbeStreamingSession, landing_mode,
};
use crate::session::sh_residency::{ShStreamingSession, require_loaded_streaming_mode};
use crate::streaming::cluster_hints::ClusterHints;
use crate::streaming::load::LoadRank;

impl crate::session::Session {
    /// Creates or replaces each named load's streaming sessions, updates them
    /// from its visibility this frame, and returns what the frame's drains take
    /// ([`super::SessionStreaming::prepare_drains`]).
    ///
    /// A load's SH streams when its level carries a stream manifest; its
    /// lightmap when the level's storage is streaming.
    pub(crate) fn prepare_streaming_drains(
        &mut self,
        renderer: &Renderer,
        cpu: &StageFrame<StreamingStage>,
        levels: &[LevelFrame<'_>],
    ) -> Result<PreparedDrains> {
        for level in levels {
            self.ensure_level_streaming_sessions(renderer, level)?;
        }
        self.streaming
            .prepare_drains(cpu, levels.iter().map(LevelFrame::load))
    }

    /// The frame's streaming step, shared by every frame that holds a level:
    /// [`Self::prepare_streaming_drains`] once for every load `levels` names,
    /// then the running load's [`Self::drain_lightmap_streaming`] and
    /// [`Self::drain_probe_streaming`]. The caller hands the returned step's
    /// parts on, in order: its SH batch to [`Self::drain_sh_streaming`], then a
    /// load beside to [`Self::run_beside_streaming_step`], so all of the
    /// running load's drains go before any of the other's. A Running frame
    /// draws what the running load made resident. A held load is never composed:
    /// its settle set's SH turns sampleable as its words land, and the first
    /// frame that draws the level composes it.
    pub(crate) fn run_level_streaming_step<'a>(
        &mut self,
        renderer: &mut Renderer,
        frame: StreamingFrame<'_>,
        levels: &[LevelFrame<'a>],
    ) -> Result<LevelStreamingStep<'a>> {
        let StreamingFrame { scene_time, cpu } = frame;
        let now_seconds = self.streaming.clock_seconds();
        renderer.begin_streaming_drains();
        let prepared = self.prepare_streaming_drains(renderer, cpu, levels)?;
        let admission = self.streaming.admission();
        let beside = prepared.beside.and_then(|(set, begun)| {
            let frame = levels.iter().find(|frame| frame.set == set)?;
            Some(BesideLoad {
                set,
                level: frame.level,
                settling: frame.settling,
                begun,
            })
        });
        // The lightmap and probe drains run before the frame records its
        // passes, so the frame samples what they made resident.
        for rank in LoadRank::ALL {
            let Some(set) = self.streaming.at(rank).map(super::LevelStreaming::set) else {
                continue;
            };
            if beside.as_ref().is_some_and(|beside| beside.set == set) {
                continue;
            }
            let Some(frame) = levels.iter().find(|frame| frame.set == set) else {
                continue;
            };
            let probe_mode = landing_mode(rank, frame.settling, scene_time);
            self.drain_lightmap_streaming(renderer, set, cpu, now_seconds)?;
            self.drain_probe_streaming(renderer, set, frame.level, cpu, probe_mode)?;
        }
        Ok(LevelStreamingStep {
            sh: prepared.sh,
            beside: BesideStep(beside),
            admission,
        })
    }

    /// Level install: creates the level's streaming sessions, so the settle
    /// chokepoint reads a missing session as "not streamed". Reads nothing:
    /// the held frames' drains make the presented pose's set resident.
    ///
    /// `data` is the level's decoded streaming data
    /// ([`super::decode_streaming_level_data`] on this `level`), so every
    /// level-data check has already passed; what can fail here is the
    /// renderer's residency snapshot of the published set, the budget it
    /// yields, and the generation clocks, all in
    /// [`prepare_level_streaming`], before any session changes.
    // Reached only from the main-thread oracle's streaming install, so
    // compiled for tests only.
    #[cfg(test)]
    pub(crate) fn install_level_streaming(
        &mut self,
        level: &LevelWorld,
        renderer: &Renderer,
        data: StreamingLevelData,
    ) -> Result<()> {
        let set = renderer
            .active_level_set()
            .context("[Streaming] no level set holds the installed level")?;
        let prepared = prepare_level_streaming(level, data, renderer, set)?;
        self.install_prepared_level_streaming(level, prepared);
        self.streaming.promote(set);
        Ok(())
    }

    /// `level`, whose load is not committed yet, streams from here on, through
    /// the sessions [`prepare_level_streaming`] built for it, once a frame names
    /// its cells. Its commit promotes it
    /// ([`super::SessionStreaming::promote`]). Fails on nothing: whatever
    /// session creation can fail on already ran there. No other uncommitted
    /// load may still stream.
    pub(crate) fn install_prepared_level_streaming(
        &mut self,
        level: &LevelWorld,
        prepared: PreparedLevelStreaming,
    ) {
        self.streaming.install(
            LoadRank::Beside,
            level.cell_residency_set.as_ref(),
            prepared,
        );
    }

    /// Makes one load's streaming sessions match its level (see
    /// [`super::LevelStreaming::ensure_sessions`]); a new SH session reads
    /// its budget from the renderer.
    fn ensure_level_streaming_sessions(
        &mut self,
        renderer: &Renderer,
        frame: &LevelFrame<'_>,
    ) -> Result<()> {
        let &LevelFrame { set, level, .. } = frame;
        let sh = match level.sh_stream_manifest() {
            Some(manifest) => {
                let mode = requested_streaming_mode()?;
                require_loaded_streaming_mode(mode)?;
                Some((manifest, mode))
            }
            None => None,
        };
        let streaming = self
            .streaming
            .load_mut(set)
            .with_context(|| format!("[Streaming] no installed load fills {set:?}"))?;
        streaming.ensure_sessions(
            WantedStreaming {
                sh,
                lightmap: LightmapLevelView::of(level),
                cluster_directory: level.cluster_directory(),
                residency_set: level.cell_residency_set.as_ref(),
                probe: ProbeLevelView::of(level),
            },
            |manifest, mode, hints, set| {
                let hints = hints.context("[SH streaming] a streamed level carries no id 49")?;
                ShStreamingSession::from_renderer_with_mode(manifest, renderer, set, mode, hints)
            },
        )?;
        Ok(())
    }

    /// Runs the renderer's probe drain for the load that fills `set`, every
    /// frame its level is stepped: it lands what earlier frames asked for,
    /// their fade starting as `mode` says, and takes this frame's plan, if one
    /// is parked. Applies its answer: refused installs and refused batches are taken back, and a
    /// renderer without streamed pools, or one refusing drains again and
    /// again, declines probe streaming for the level, dropping its batches
    /// out. A failed probe stream is fatal. Call after
    /// [`Self::prepare_streaming_drains`] and before the frame records its
    /// passes.
    pub(crate) fn drain_probe_streaming(
        &mut self,
        renderer: &mut Renderer,
        set: LevelSetId,
        level: &LevelWorld,
        cpu: &StageFrame<StreamingStage>,
        mode: ProbeInstallMode,
    ) -> Result<()> {
        let Some(streaming) = self.streaming.load_mut(set) else {
            return Ok(());
        };
        let Some(probe) = streaming.probe_mut() else {
            return Ok(());
        };
        let _scope = cpu.scope(StreamingStage::ProbeDrain);
        let ProbePlanRun {
            bounds,
            spend: planned,
        } = probe.take_plan_run();
        let started = std::time::Instant::now();
        let records = level
            .reflection_probes
            .as_ref()
            .map_or(&[][..], |section| section.probes.as_slice());
        let result = probe.drain_to_renderer(records, mode, bounds, |batch| {
            renderer.drain_reflection_probe_residency(batch)
        });
        streaming.apply_probe_drain(result)?;
        // The drain above may have declined the probes for the level. A set
        // that is gone, or streams none, has no batch out to drop.
        if streaming.probe().is_none() {
            let _ = renderer.drop_reflection_probe_batches(set);
        }
        // The plan ran earlier in this step, outside the renderer, and spends
        // the probes' share too.
        let total = planned.total + started.elapsed();
        renderer.record_probe_drain(set, &bounds, DrainSpend { total, ..planned });
        Ok(())
    }

    /// Hands the lightmap batch of the load that fills `set` to the renderer's
    /// lightmap drain and applies its result, then closes the lightmap frame:
    /// visible misses, diagnostics, and the periodic `[Lightmap streaming]`
    /// log line. Call once per frame and load after
    /// [`Self::prepare_streaming_drains`] and before the frame records the
    /// forward pass, so the frame samples what this drain made resident.
    /// Without a streamed lightmap it does nothing.
    ///
    /// `cpu` times the renderer drain and the controller's share apart;
    /// `now_seconds` is streaming's clock, which the log window throttles on.
    pub(crate) fn drain_lightmap_streaming(
        &mut self,
        renderer: &mut Renderer,
        set: LevelSetId,
        cpu: &StageFrame<StreamingStage>,
        now_seconds: f64,
    ) -> Result<()> {
        let Some(streaming) = self.streaming.load_mut(set) else {
            return Ok(());
        };
        let Some(lightmap) = streaming.lightmap_mut() else {
            return Ok(());
        };
        if let Some(batch) = lightmap.take_drain_batch_for_renderer() {
            let result = {
                let _scope = cpu.scope(StreamingStage::LightmapDrain);
                renderer.drain_lightmap_residency(set, batch)
            };
            let _scope = cpu.scope(StreamingStage::LightmapResidency);
            streaming.apply_lightmap_drain(result)?;
        }
        // The drain above may have declined the lightmap for the level. A set
        // that is gone, or streams none, has no batch out to drop.
        let Some(lightmap) = streaming.lightmap_mut() else {
            let _ = renderer.drop_lightmap_batches(set);
            return Ok(());
        };
        let _scope = cpu.scope(StreamingStage::LightmapResidency);
        let renderer = &*renderer;
        // A closing window reads the pools' ledger rows after this drain,
        // high-water peeked so it moves no playback window's baseline; each
        // pool's `high_water_since` names the baseline it read from.
        lightmap.finish_frame(
            renderer.lightmap_stream_counters(set).ok().as_ref(),
            || Some(renderer.lightmap_pool_rows(HighWaterRead::Peek)),
            now_seconds,
        );
        Ok(())
    }

    /// Runs the renderer's SH drain for one load's batch, on the set the batch
    /// names, and applies its outcome: the one place an outcome reaches a
    /// controller, so a frame that then fails or acquires no surface cannot
    /// lose it. Call right after [`Self::run_level_streaming_step`], whose
    /// drains' time bounds a raised SH budget, and before the frame records.
    /// Without a batch it does nothing.
    pub(crate) fn drain_sh_streaming(
        &mut self,
        renderer: &mut Renderer,
        batch: Option<ShLoadBatch>,
    ) -> Result<()> {
        let Some(ShLoadBatch { set, batch }) = batch else {
            return Ok(());
        };
        let streaming = self
            .streaming
            .load_mut(set)
            .and_then(super::LevelStreaming::sh_mut)
            .with_context(|| {
                format!("[SH streaming] a drain batch for {set:?} has no session controller")
            })?;
        match renderer.drain_sh_residency(set, batch) {
            Ok(outcome) => streaming.apply_outcome(outcome, renderer, set),
            // Its owner retires the session of a set that is gone.
            Err(ShSetDrainError::Missed {
                miss: LevelSetMiss::UnknownSet(_),
                ready,
            }) => streaming.take_back_ready(ready),
            Err(error) => Err(anyhow::Error::new(error).context("[SH streaming] renderer drain")),
        }
    }

    /// Hands the running level's controller the clusters its frame took back
    /// from sampling (`FrameResult::sh_withdrawn`). Call right after the frame
    /// records: they are that frame's misses.
    pub(crate) fn withdraw_sampled_sh(&mut self, withdrawn: &[u32]) -> Result<()> {
        if withdrawn.is_empty() {
            return Ok(());
        }
        self.streaming
            .running_mut()
            .and_then(super::LevelStreaming::sh_mut)
            .context("[SH streaming] a frame withdrew clusters no running session holds")?
            .withdraw_sampleable(withdrawn)
    }
}

/// A level's streaming sessions, built and not yet installed: SH's session over
/// the residency snapshot of the renderer set that holds the level, the lightmap
/// session over its block map, and the id-49 hints both share. Building them is
/// everything session creation can fail on; installing them
/// ([`crate::session::Session::install_prepared_level_streaming`]) fails on
/// nothing.
#[derive(Debug)]
pub(crate) struct PreparedLevelStreaming {
    pub(super) set: LevelSetId,
    pub(super) hints: Option<Arc<ClusterHints>>,
    pub(super) sh: Option<ShStreamingSession>,
    pub(super) lightmap: Option<LightmapStreamingSession>,
    pub(super) probe: Option<ProbeStreamingSession>,
}

/// Build `level`'s streaming sessions from its decoded streaming data (`data`,
/// from this `level`, every level-data check passed) for `set`, the set
/// `renderer` built for it, published or not: SH's session needs that set's
/// residency snapshot and content checks, and every drain fills that set's
/// pools and no other.
///
/// Fails only on what is not level data, each before anything else is
/// built: no snapshot for a streamed-SH level, the SH controller refusing
/// the budget the snapshot yields or its topology, a generation clock, and
/// decoded data that is not this level's. Touches no session state, so a
/// failure leaves every running session as it was; it may only have spent
/// a controller generation, which no session ever reuses. A level that
/// streams nothing builds nothing.
pub(crate) fn prepare_level_streaming(
    level: &LevelWorld,
    data: StreamingLevelData,
    renderer: &Renderer,
    set: LevelSetId,
) -> Result<PreparedLevelStreaming> {
    let StreamingLevelData {
        hints,
        sh,
        lightmap,
        probe,
    } = data;
    let sh = match sh {
        Some(sh) => {
            anyhow::ensure!(
                level
                    .sh_stream_manifest()
                    .is_some_and(|manifest| Arc::ptr_eq(manifest, &sh.manifest)),
                "[SH streaming] the decoded streaming data is not this level's"
            );
            Some(ShStreamingSession::with_topology(
                sh.manifest,
                renderer,
                set,
                sh.mode,
                sh.topology,
            )?)
        }
        None => None,
    };
    let lightmap = match lightmap {
        Some(data) => {
            let view = LightmapLevelView::of(level)
                .filter(|view| Arc::ptr_eq(view.manifest, &data.manifest))
                .context("[Lightmap streaming] the decoded streaming data is not this level's")?;
            Some(LightmapStreamingSession::with_block_map(view, data.blocks)?)
        }
        None => None,
    };
    let probe = match probe {
        Some(data) => {
            let view = ProbeLevelView::of(level)
                .filter(|view| Arc::ptr_eq(view.source, &data.source))
                .context("[Probe streaming] the decoded streaming data is not this level's")?;
            Some(ProbeStreamingSession::new(*data, view.section, set)?)
        }
        None => None,
    };
    Ok(PreparedLevelStreaming {
        set,
        hints,
        sh,
        lightmap,
        probe,
    })
}
