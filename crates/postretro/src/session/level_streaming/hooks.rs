//! `Session` entry points for level-scope streaming: replacement, the frame's
//! drain step, and the lightmap renderer seam.
//! See: context/lib/rendering_pipeline.md §4

use std::sync::Arc;

use anyhow::{Context, Result};
use postretro_level_loader::{
    LevelWorld, ShDrainBatch, ShStreamManifest, requested_streaming_mode,
};
use postretro_memory::HighWaterRead;
use postretro_render_cpu::reflection_probe_pool::ProbeInstallMode;
use postretro_renderer::{
    LevelSetId, LevelSetMiss, LightmapResidencyDrainError, Renderer, ShSetDrainError,
};
use postretro_stage_timing::StageFrame;

use super::{LevelStreamingStep, StreamingFrame, StreamingLevelData, WantedStreaming};
use crate::cpu_timing::StreamingStage;
use crate::session::lightmap_residency::{LightmapLevelView, LightmapStreamingSession};
use crate::session::probe_residency::{ProbeLevelView, ProbeStreamingSession, landing_mode};
use crate::session::sh_residency::{ShStreamingSession, require_loaded_streaming_mode};
use crate::streaming::cluster_hints::ClusterHints;

impl crate::session::Session {
    /// Releases every streaming session, the level's issuer, and their
    /// manifest clones: at level unload, and on every legacy frame or
    /// world-less frame that holds no level (never Settling's held frames).
    /// A following streamed level always gets fresh nonzero generations,
    /// even when its content bytes match the prior map.
    pub(crate) fn clear_level_streaming(&mut self) {
        self.level_streaming.clear(&mut self.sh_streaming);
    }

    /// Creates or replaces the level's streaming sessions, updates them from
    /// this frame's visibility, and returns SH's one bounded batch. The
    /// lightmap batch waits in its session for
    /// [`Self::drain_lightmap_streaming`].
    ///
    /// SH streams when `sh_manifest` is present; lightmaps when the level's
    /// storage is streaming. `level` supplies id 49 and id 51, both from the
    /// same load as `sh_manifest`.
    pub(crate) fn prepare_streaming_drains(
        &mut self,
        sh_manifest: Option<&Arc<ShStreamManifest>>,
        level: Option<&LevelWorld>,
        renderer: &Renderer,
        frame: StreamingFrame<'_>,
    ) -> Result<ShDrainBatch> {
        self.level_streaming.poll_retirement();
        if !self.ensure_level_streaming_sessions(sh_manifest, level, renderer)? {
            self.level_streaming.clear_admission();
            return Ok(ShDrainBatch::default());
        }
        // Id 51 straight from the level: SH reads the reach whether or not
        // the lightmap streams.
        let residency_set = level.and_then(|world| world.cell_residency_set.as_ref());
        self.level_streaming
            .prepare_drains(&mut self.sh_streaming, residency_set, frame)
    }

    /// The frame's whole streaming step, shared by every frame that holds a
    /// level: [`Self::prepare_streaming_drains`], then
    /// [`Self::drain_lightmap_streaming`] and [`Self::drain_probe_streaming`].
    /// Returns SH's batch, which the caller hands to
    /// [`Self::drain_sh_streaming`] next, and what the step admitted per
    /// resource. A Running frame draws what they made resident; a held frame
    /// (Settling) composes it without drawing.
    pub(crate) fn run_level_streaming_step(
        &mut self,
        sh_manifest: Option<&Arc<ShStreamManifest>>,
        level: Option<&LevelWorld>,
        renderer: &mut Renderer,
        frame: StreamingFrame<'_>,
    ) -> Result<LevelStreamingStep> {
        let cpu = frame.cpu;
        let now_seconds = frame.monotonic_seconds;
        renderer.begin_streaming_drains();
        let probe_mode = landing_mode(frame.settling, now_seconds);
        let sh_batch = self.prepare_streaming_drains(sh_manifest, level, renderer, frame)?;
        let admission = self.level_streaming.admission();
        // The lightmap and probe drains run before the frame records its
        // passes, so the frame samples what they made resident.
        self.drain_lightmap_streaming(renderer, cpu, now_seconds)?;
        self.drain_probe_streaming(renderer, level, cpu, probe_mode)?;
        Ok(LevelStreamingStep {
            sh_batch,
            admission,
        })
    }

    /// Level install: creates the level's streaming sessions, so the settle
    /// chokepoint reads a missing session as "not streamed". Reads nothing:
    /// Settling's drains make the presented pose's set resident.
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
        let prepared = prepare_level_streaming(level, data, renderer, renderer.active_level_set())?;
        self.install_prepared_level_streaming(level, prepared);
        Ok(())
    }

    /// Level install's second half: replace every streaming session with the
    /// ones [`prepare_level_streaming`] built for `level`. Fails on nothing:
    /// whatever session creation can fail on already ran there.
    pub(crate) fn install_prepared_level_streaming(
        &mut self,
        level: &LevelWorld,
        prepared: PreparedLevelStreaming,
    ) {
        self.level_streaming.poll_retirement();
        self.level_streaming.install_prepared(
            &mut self.sh_streaming,
            level.cell_residency_set.as_ref(),
            prepared,
        );
    }

    /// Makes the streaming sessions match the loaded level (see
    /// [`super::LevelStreaming::ensure_sessions`]); a new SH session reads
    /// its budget from the renderer. Returns whether anything streams.
    fn ensure_level_streaming_sessions(
        &mut self,
        sh_manifest: Option<&Arc<ShStreamManifest>>,
        level: Option<&LevelWorld>,
        renderer: &Renderer,
    ) -> Result<bool> {
        let sh = match sh_manifest {
            Some(manifest) => {
                let mode = requested_streaming_mode()?;
                require_loaded_streaming_mode(mode)?;
                Some((manifest, mode))
            }
            None => None,
        };
        self.level_streaming.ensure_sessions(
            &mut self.sh_streaming,
            WantedStreaming {
                sh,
                lightmap: level.and_then(LightmapLevelView::of),
                cluster_directory: level.and_then(LevelWorld::cluster_directory),
                residency_set: level.and_then(|world| world.cell_residency_set.as_ref()),
                probe: level.and_then(ProbeLevelView::of),
                set: renderer.active_level_set(),
            },
            |manifest, mode, hints, set| {
                let hints = hints.context("[SH streaming] a streamed level carries no id 49")?;
                let set = set.context("[SH streaming] no level set holds the streamed level")?;
                ShStreamingSession::from_renderer_with_mode(manifest, renderer, set, mode, hints)
            },
        )
    }

    /// Runs the renderer's probe drain for the level's load, every frame:
    /// it lands what earlier frames asked for, their fade starting as `mode`
    /// says, and takes this frame's plan, if one is parked. Applies its
    /// answer: refused installs and refused batches are taken back, and a
    /// renderer without streamed pools, or one refusing drains again and
    /// again, declines probe streaming for the level, dropping its batches
    /// out. A failed probe stream is fatal. Call after
    /// [`Self::prepare_streaming_drains`] and before the frame records its
    /// passes.
    pub(crate) fn drain_probe_streaming(
        &mut self,
        renderer: &mut Renderer,
        level: Option<&LevelWorld>,
        cpu: &StageFrame<StreamingStage>,
        mode: ProbeInstallMode,
    ) -> Result<()> {
        let Some(probe) = self.level_streaming.probe_mut() else {
            return Ok(());
        };
        let _scope = cpu.scope(StreamingStage::ProbeDrain);
        let planned = probe.take_plan_time();
        let started = std::time::Instant::now();
        let records = level
            .and_then(|world| world.reflection_probes.as_ref())
            .map_or(&[][..], |section| section.probes.as_slice());
        let result = probe.drain_to_renderer(records, mode, |batch| {
            renderer.drain_reflection_probe_residency(batch)
        });
        self.level_streaming.apply_probe_drain(result)?;
        // The drain above may have declined the probes for the level. A set
        // that is gone, or streams none, has no batch out to drop.
        if self.level_streaming.probe().is_none()
            && let Some(set) = self.level_streaming.set()
        {
            let _ = renderer.drop_reflection_probe_batches(set);
        }
        // The plan ran earlier in this step, outside the renderer. The SH
        // drain's leftover of the one streaming ceiling counts it too.
        renderer.add_streaming_drain_time(planned + started.elapsed());
        Ok(())
    }

    /// Hands this frame's lightmap batch to the renderer's lightmap drain and
    /// applies its result, then closes the lightmap frame: visible misses,
    /// diagnostics, and the periodic `[Lightmap streaming]` log line. Call
    /// once per frame after [`Self::prepare_streaming_drains`] and before the
    /// frame records the forward pass, so the frame samples what this drain
    /// made resident. Without a streamed lightmap it does nothing.
    ///
    /// `cpu` times the renderer drain and the controller's share apart;
    /// `now_seconds` is the monotonic time the log window throttles on.
    pub(crate) fn drain_lightmap_streaming(
        &mut self,
        renderer: &mut Renderer,
        cpu: &StageFrame<StreamingStage>,
        now_seconds: f64,
    ) -> Result<()> {
        let set = self.level_streaming.set();
        let Some(lightmap) = self.level_streaming.lightmap_mut() else {
            return Ok(());
        };
        if let Some(batch) = lightmap.take_drain_batch_for_renderer() {
            let result = {
                let _scope = cpu.scope(StreamingStage::LightmapDrain);
                match set {
                    Some(set) => renderer.drain_lightmap_residency(set, batch),
                    None => Err(LightmapResidencyDrainError::NotStreaming),
                }
            };
            let _scope = cpu.scope(StreamingStage::LightmapResidency);
            self.level_streaming.apply_lightmap_drain(result)?;
        }
        // The drain above may have declined the lightmap for the level. A set
        // that is gone, or streams none, has no batch out to drop.
        let Some(lightmap) = self.level_streaming.lightmap_mut() else {
            if let Some(set) = set {
                let _ = renderer.drop_lightmap_batches(set);
            }
            return Ok(());
        };
        let _scope = cpu.scope(StreamingStage::LightmapResidency);
        let renderer = &*renderer;
        // A closing window reads the pools' ledger rows after this drain,
        // high-water peeked so it moves no playback window's baseline; each
        // pool's `high_water_since` names the baseline it read from.
        lightmap.finish_frame(
            set.and_then(|set| renderer.lightmap_stream_counters(set).ok())
                .as_ref(),
            || Some(renderer.lightmap_pool_rows(HighWaterRead::Peek)),
            now_seconds,
        );
        Ok(())
    }

    /// Runs the renderer's SH drain on the level's set with the batch
    /// [`Self::run_level_streaming_step`] returned, and applies its outcome:
    /// the one place an outcome reaches the controller, so a frame that then
    /// fails or acquires no surface cannot lose it. Call right after that
    /// step, whose drains' time bounds a raised SH budget, and before the
    /// frame records. Without a streamed SH level it does nothing.
    pub(crate) fn drain_sh_streaming(
        &mut self,
        renderer: &mut Renderer,
        batch: ShDrainBatch,
    ) -> Result<()> {
        let Some(streaming) = self.sh_streaming.as_mut() else {
            anyhow::ensure!(
                batch.ready.is_empty(),
                "[SH streaming] a drain batch carries clusters without a session controller"
            );
            return Ok(());
        };
        let set = self
            .level_streaming
            .set()
            .context("[SH streaming] no level set holds the streamed level")?;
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
}

/// A level's streaming sessions, built for the level an install is about to
/// make current and not yet installed: SH's session over the residency
/// snapshot of the renderer set that holds the level, the lightmap session
/// over its block map, and the id-49 hints both share. Building them is
/// everything session creation can fail on; installing them
/// ([`crate::session::Session::install_prepared_level_streaming`]) fails on
/// nothing.
#[derive(Debug, Default)]
pub(crate) struct PreparedLevelStreaming {
    pub(super) set: Option<LevelSetId>,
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
    set: Option<LevelSetId>,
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
            let set = set.context("[SH streaming] no level set holds the streamed level")?;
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
