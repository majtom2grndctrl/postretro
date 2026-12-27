// How a capture run's views find their streamed resources: settled before each
// draws, alone or on what the last left, or streamed as play streams them from
// a level entry on.
// See: context/lib/rendering_pipeline.md §4, §7.8

use std::sync::Arc;
use std::time::Instant;

use anyhow::{Context, Result, ensure};
use postretro_level_loader::{LevelWorld, ShStreamingMode};
use postretro_renderer::LevelSetId;
use postretro_stage_timing::{StageFrame, TimingGate};

use super::entry_hold::EntryHold;
use super::section::{CaptureMode, CaptureResidency};
use crate::capture::{
    CaptureFrameInputs, CaptureView, drain_capture_sh, open_capture_sh, preload_capture_probes,
    preload_capture_sh, preload_view_lightmap, submit_frame,
};
use crate::cpu_timing::StreamingStage;
use crate::render::{FrameScene, Renderer};
use crate::scene_presentation::BeforeDraws;
use crate::session::level_streaming::settle::SettleReport;
use crate::session::level_streaming::{
    LevelFrame, SessionStreaming, StreamingFrame, StreamingLevelParts, StreamingView,
    decode_streaming_level_data, prepare_level_streaming,
};
use crate::session::lightmap_residency::{LightmapLevelView, LightmapStreamingSession};
use crate::session::probe_residency::PreloadedProbes;
use crate::session::sh_residency::ShStreamingSession;
use crate::streaming::cluster_hints::{ClusterHints, decode_level_hints};

pub(super) enum RunResidency {
    /// Each view settles in new sessions and owes nothing to those before it.
    Alone(SettledViews),
    /// Each view settles on what the views before it left.
    Kept(SettledViews),
    /// The first view settles as a level entry of play does. Each then streams
    /// as a frame of play does, and draws what has landed.
    Streamed(Box<StreamedViews>),
}

impl RunResidency {
    /// For a run in `mode` over `level`, whose resources `renderer` holds.
    pub(super) fn open(
        mode: CaptureMode,
        level: &LevelWorld,
        renderer: &mut Renderer,
    ) -> Result<Self> {
        Ok(match mode {
            CaptureMode::Isolated => Self::Alone(SettledViews::new(level)?),
            CaptureMode::Continuous {
                residency: CaptureResidency::Settled,
            } => {
                let mut views = SettledViews::new(level)?;
                views.open_sessions(level, renderer)?;
                if let Some(sh) = views.sh.as_mut() {
                    sh.evict_departed();
                }
                Self::Kept(views)
            }
            CaptureMode::Continuous {
                residency: CaptureResidency::Streamed,
            } => {
                let set = renderer
                    .active_level_set()
                    .context("[Capture] no level set holds the run's level")?;
                Self::Streamed(Box::new(StreamedViews::new(set)))
            }
        })
    }

    /// Before a view's scene is collected: makes everything it settles on
    /// resident. The frames that takes draw at `script_time`, so none runs
    /// ahead of the view. A streamed run settles its first view alone. A view
    /// between two ticks leaves the held cell to the next tick's as it was.
    pub(super) fn settle(
        &mut self,
        level: &LevelWorld,
        renderer: &mut Renderer,
        view: CaptureView<'_>,
        script_time: f64,
        between_ticks: bool,
    ) -> Result<()> {
        match self {
            // New sessions hold nothing resident, over pools no earlier view's
            // growth shows in: where a block sits follows the pool's size.
            Self::Alone(views) => {
                renderer
                    .restore_streamed_pools()
                    .context("[Capture] empty the streamed pools for a view of its own")?;
                views.open_sessions(level, renderer)?;
                views.probes.hold_cell(None);
                views.preload(level, renderer, view, script_time as f32)
            }
            Self::Kept(views) => {
                let held_cell = views.probes.held_cell();
                views.preload(level, renderer, view, script_time as f32)?;
                if between_ticks {
                    views.probes.hold_cell(held_cell);
                }
                Ok(())
            }
            Self::Streamed(views) => views.enter_once(level, renderer, view, script_time),
        }
    }

    /// The streaming step between a view's billboards and its scene, SH's drain
    /// included. Streaming steps once a tick, so a view between two ticks draws
    /// what the last step left.
    pub(super) fn before_draws(
        &mut self,
        level: &LevelWorld,
        renderer: &mut Renderer,
        scene: BeforeDraws<'_>,
        between_ticks: bool,
    ) -> Result<()> {
        match self {
            Self::Alone(views) | Self::Kept(views) => drain_capture_sh(renderer, views.sh.as_mut()),
            Self::Streamed(_) if between_ticks => Ok(()),
            Self::Streamed(views) => {
                log::debug!(
                    "[Capture] streaming step at {:.3} s of the run",
                    scene.script_time
                );
                views.stream(level, renderer, scene, false)
            }
        }
    }

    /// Fails where the view just drawn lacks streamed light the device cannot
    /// hold. Only a streamed run draws past that: the others' preloads fail.
    pub(super) fn require_whole_view(&self, renderer: &Renderer) -> Result<()> {
        let Self::Streamed(views) = self else {
            return Ok(());
        };
        let Some(load) = views.streaming.load(views.set) else {
            return Ok(());
        };
        if let Some(lightmap) = load.lightmap() {
            let missing = lightmap.last_frame_drawn_not_resident();
            ensure!(
                missing == 0 || !renderer.lightmap_past_device_limit(views.set)?,
                "the view lacks {missing} lightmap block(s), and this device has no room for more"
            );
        }
        let refused = load
            .sh()
            .map_or(0, ShStreamingSession::drawn_past_device_limit);
        ensure!(
            refused == 0,
            "this device's buffer limits leave {refused} drawn cluster(s) without baked indirect light"
        );
        Ok(())
    }

    /// Takes back the SH clusters a frame could not compose and so sampled
    /// none of, until a later drain lands them again.
    pub(super) fn withdraw(&mut self, clusters: &[u32]) -> Result<()> {
        if clusters.is_empty() {
            return Ok(());
        }
        match self {
            Self::Alone(views) | Self::Kept(views) => views
                .sh
                .as_mut()
                .context("[Capture] a frame withdrew SH that no session streams")?
                .withdraw_sampleable(clusters),
            Self::Streamed(views) => views.streaming.withdraw_sampled_sh(clusters),
        }
    }

    /// The streaming clock, which only a streamed run keeps.
    pub(super) fn advance_clock(&mut self, elapsed: f32) {
        if let Self::Streamed(views) = self {
            views.streaming.advance_clock(elapsed);
        }
    }
}

pub(super) struct SettledViews {
    /// The level's id 49, decoded once.
    hints: Option<Arc<ClusterHints>>,
    /// `None` where the level's lightmap does not stream.
    lightmap: Option<LightmapStreamingSession>,
    /// `None` where its SH does not stream.
    sh: Option<ShStreamingSession>,
    /// What the last preload left of the reflection probes.
    probes: PreloadedProbes,
}

impl SettledViews {
    fn new(level: &LevelWorld) -> Result<Self> {
        Ok(Self {
            hints: decode_level_hints(level.cluster_directory())
                .context("[Capture] id-49 cluster hints")?,
            lightmap: None,
            sh: None,
            probes: PreloadedProbes::default(),
        })
    }

    /// Opens the lightmap's and SH's sessions, in place of any before.
    fn open_sessions(&mut self, level: &LevelWorld, renderer: &mut Renderer) -> Result<()> {
        self.lightmap = LightmapLevelView::of(level)
            .map(|view| LightmapStreamingSession::new(view, self.hints.as_deref()))
            .transpose()?;
        self.sh = open_capture_sh(level, renderer, self.hints.as_ref())?;
        Ok(())
    }

    /// Reads whatever `view` settles on and does not find. Its probes come out
    /// alike whatever was resident: only its own are left. From inside a wall or
    /// outside the hull those are the ones of the last cell a view stood in.
    fn preload(
        &mut self,
        level: &LevelWorld,
        renderer: &mut Renderer,
        view: CaptureView<'_>,
        time_seconds: f32,
    ) -> Result<()> {
        if let (Some(session), Some(lightmap)) =
            (self.lightmap.as_mut(), LightmapLevelView::of(level))
        {
            preload_view_lightmap(
                session,
                lightmap,
                renderer,
                view.visible,
                view.planar.drawn_cells(&view.visible.visible_cells),
                &[],
            )?;
        }
        preload_capture_probes(
            level,
            renderer,
            view.visible,
            self.hints.as_deref(),
            &mut self.probes,
        )?;
        if let Some(sh) = self.sh.as_mut() {
            preload_capture_sh(level, renderer, sh, view, time_seconds)?;
        }
        Ok(())
    }
}

/// Play's own streaming, at the drain cap play ships with.
pub(super) struct StreamedViews {
    streaming: SessionStreaming,
    /// The level's resources in the renderer.
    set: LevelSetId,
    /// The level has settled for the first view.
    entered: bool,
}

impl StreamedViews {
    fn new(set: LevelSetId) -> Self {
        Self {
            streaming: SessionStreaming::with_sh_mode(ShStreamingMode::Async),
            set,
            entered: false,
        }
    }

    /// Holds the level at its entry as play does: streams for `view`, over
    /// empty frames nobody reads, until all it settles on is resident or the
    /// hold gives up on the rest. Then the level runs.
    fn enter_once(
        &mut self,
        level: &LevelWorld,
        renderer: &mut Renderer,
        view: CaptureView<'_>,
        script_time: f64,
    ) -> Result<()> {
        if self.entered {
            return Ok(());
        }
        let data = decode_streaming_level_data(StreamingLevelParts::of(level), || {
            Ok(ShStreamingMode::Async)
        })?;
        let prepared = prepare_level_streaming(level, data, renderer, self.set)?;
        self.streaming
            .install_prepared_level_streaming(level, prepared);
        let scene = BeforeDraws {
            planar: view.planar,
            visible: view.visible,
            script_time,
        };
        let inputs = CaptureFrameInputs {
            time_seconds: script_time as f32,
            ..CaptureFrameInputs::default()
        };
        let mut now = Instant::now();
        let mut hold = EntryHold::new(now);
        loop {
            self.stream(level, renderer, scene, true)?;
            submit_frame(renderer, view, inputs, FrameScene::Empty).frame?;
            let frame_start = std::mem::replace(&mut now, Instant::now());
            if hold.is_over(self.settle_report(), now) {
                self.streaming.promote(self.set);
                self.entered = true;
                return Ok(());
            }
            self.streaming
                .advance_clock((now - frame_start).as_secs_f32());
        }
    }

    fn settle_report(&self) -> SettleReport {
        SettleReport::of(self.streaming.load(self.set))
    }

    fn stream(
        &mut self,
        level: &LevelWorld,
        renderer: &mut Renderer,
        scene: BeforeDraws<'_>,
        settling: bool,
    ) -> Result<()> {
        let cpu = StageFrame::<StreamingStage>::new(TimingGate::OFF);
        let frame = StreamingFrame {
            scene_time: scene.script_time,
            cpu: &cpu,
        };
        let filled = LevelFrame {
            set: self.set,
            level,
            view: StreamingView::of(scene.planar, scene.visible),
            settling,
        };
        // Its one load is never beside another, so no second step follows.
        let step = self
            .streaming
            .run_level_streaming_step(renderer, frame, &[filled])?;
        self.streaming.drain_sh_streaming(renderer, step.sh)
    }
}

#[cfg(test)]
#[path = "residency_tests.rs"]
mod tests;
