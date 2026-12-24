// How a capture run's views find their streamed resources: settled before each
// draws, alone or on what the last left, or streamed as play streams them from
// a level entry on.
// See: context/lib/rendering_pipeline.md §4, §7.8

use std::sync::Arc;
use std::time::Instant;

use anyhow::{Context, Result};
use postretro_level_loader::{LevelWorld, ShDrainBatch, ShStreamingMode};
use postretro_stage_timing::{StageFrame, TimingGate};

use super::entry_hold::EntryHold;
use super::section::{CaptureMode, CaptureResidency};
use crate::capture::{
    CaptureFrameInputs, CaptureView, open_capture_sh, preload_capture_probes, preload_capture_sh,
    preload_view_lightmap, submit_frame, take_sh_drain_batch,
};
use crate::cpu_timing::StreamingStage;
use crate::frame_loop::{StreamingView, stream_level};
use crate::probe_streaming::tables::PerClass;
use crate::render::{Renderer, ShLanding};
use crate::scene_presentation::BeforeDraws;
use crate::session::level_streaming::LevelStreaming;
use crate::session::lightmap_residency::{LightmapLevelView, LightmapStreamingSession};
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
    pub(super) fn open(mode: CaptureMode, level: &LevelWorld, renderer: &Renderer) -> Result<Self> {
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
            } => Self::Streamed(Box::new(StreamedViews::new())),
        })
    }

    /// Before a view's scene is collected: makes everything it settles on
    /// resident. The frames that takes draw at `script_time`, so none runs
    /// ahead of the view. A streamed run settles its first view alone.
    pub(super) fn settle(
        &mut self,
        level: &LevelWorld,
        renderer: &mut Renderer,
        view: CaptureView<'_>,
        script_time: f64,
    ) -> Result<()> {
        match self {
            // New sessions hold nothing resident, over pools no earlier view's
            // growth shows in: where a block sits follows the pool's size.
            Self::Alone(views) => {
                renderer
                    .restore_streamed_pools()
                    .context("[Capture] empty the streamed pools for a view of its own")?;
                views.open_sessions(level, renderer)?;
                views.preload(level, renderer, view, script_time as f32)
            }
            Self::Kept(views) => views.preload(level, renderer, view, script_time as f32),
            Self::Streamed(views) => views.enter_once(level, renderer, view, script_time),
        }
    }

    /// The streaming step between a view's billboards and its scene. Answers
    /// SH's drain for the view's frame.
    pub(super) fn before_draws(
        &mut self,
        level: &LevelWorld,
        renderer: &mut Renderer,
        scene: BeforeDraws<'_>,
    ) -> Result<ShDrainBatch> {
        match self {
            Self::Alone(views) | Self::Kept(views) => take_sh_drain_batch(views.sh.as_mut()),
            Self::Streamed(views) => views.stream(level, renderer, scene, false),
        }
    }

    /// How the view's frame lands the SH it drains.
    pub(super) fn sh_landing(&self) -> ShLanding {
        match self {
            Self::Alone(_) | Self::Kept(_) => ShLanding::Whole,
            Self::Streamed(_) => ShLanding::AsPlay,
        }
    }

    /// The session the view's frame reports its SH drain to.
    pub(super) fn sh_mut(&mut self) -> Option<&mut ShStreamingSession> {
        match self {
            Self::Alone(views) | Self::Kept(views) => views.sh.as_mut(),
            Self::Streamed(views) => views.sh.as_mut(),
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
    /// What the last preload left in the reflection-probe pools.
    probes: PerClass<Vec<u32>>,
}

impl SettledViews {
    fn new(level: &LevelWorld) -> Result<Self> {
        Ok(Self {
            hints: decode_level_hints(level.cluster_directory())
                .context("[Capture] id-49 cluster hints")?,
            lightmap: None,
            sh: None,
            probes: PerClass::default(),
        })
    }

    /// Opens the lightmap's and SH's sessions, in place of any before.
    fn open_sessions(&mut self, level: &LevelWorld, renderer: &Renderer) -> Result<()> {
        self.lightmap = LightmapLevelView::of(level)
            .map(|view| LightmapStreamingSession::new(view, self.hints.as_deref()))
            .transpose()?;
        self.sh = open_capture_sh(level, renderer, self.hints.as_ref())?;
        Ok(())
    }

    /// Reads whatever `view` settles on and does not find. Its probes come out
    /// alike whatever was resident: only its own are left.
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
    level: LevelStreaming,
    sh: Option<ShStreamingSession>,
    /// The level has settled for the first view.
    entered: bool,
}

impl StreamedViews {
    fn new() -> Self {
        Self {
            level: LevelStreaming::with_sh_mode(ShStreamingMode::Async),
            sh: None,
            entered: false,
        }
    }

    /// Holds the level at its entry as play does: streams for `view`, over
    /// frames nobody reads, until all it settles on is resident or the hold
    /// gives up on the rest.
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
        let scene = BeforeDraws {
            planar: view.planar,
            visible: view.visible,
            script_time,
        };
        let inputs = CaptureFrameInputs {
            time_seconds: script_time as f32,
            ..CaptureFrameInputs::default()
        };
        let mut hold = EntryHold::new(Instant::now());
        loop {
            let sh_drain_batch = self.stream(level, renderer, scene, true)?;
            // As play asks: after the step, before the frame that lands SH.
            let report = self.level.settle_report(self.sh.as_ref());
            submit_frame(
                renderer,
                self.sh.as_mut(),
                sh_drain_batch,
                view,
                inputs,
                ShLanding::AsPlay,
            )?;
            if hold.is_over(report, Instant::now()) {
                self.entered = true;
                return Ok(());
            }
        }
    }

    fn stream(
        &mut self,
        level: &LevelWorld,
        renderer: &mut Renderer,
        scene: BeforeDraws<'_>,
        settling: bool,
    ) -> Result<ShDrainBatch> {
        let cpu = StageFrame::<StreamingStage>::new(TimingGate::OFF);
        let step = stream_level(
            &mut self.level,
            &mut self.sh,
            Some(level),
            renderer,
            StreamingView {
                scene,
                settling,
                cpu: &cpu,
            },
        )?;
        Ok(step.sh_batch)
    }
}

impl Drop for StreamedViews {
    /// Stops the read threads in the order a level unload does.
    fn drop(&mut self) {
        self.level.clear(&mut self.sh);
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::session::level_streaming::PlayDrainCapSource;

    // A developer's launch can seed another cap from the environment, or move
    // it later. That reader never runs in a test whose environment sets
    // nothing, so what shows a capture run never reaches it is the source.
    #[test]
    fn streamed_views_drain_under_the_production_cap() {
        let cap = StreamedViews::new().level.play_drain_cap_in_force();
        assert_eq!(cap.source, PlayDrainCapSource::Production);

        let crate_src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let owner =
            std::fs::read_to_string(crate_src.join("session/level_streaming/mod.rs")).unwrap();
        let (_, constructor) = owner
            .split_once("fn with_sh_mode(")
            .expect("a capture run's streaming owner");
        let (constructor, _) = constructor.split_once("\n    }\n").unwrap();
        let mut sources = vec![("with_sh_mode".to_owned(), constructor.to_owned())];
        for entry in std::fs::read_dir(crate_src.join("observability/capture_run")).unwrap() {
            let path = entry.unwrap().path();
            let source = std::fs::read_to_string(&path).unwrap();
            let production = source.split("#[cfg(test)]\nmod tests {").next().unwrap();
            sources.push((path.display().to_string(), production.to_owned()));
        }
        assert!(sources.len() > 1);
        for (name, source) in sources {
            for reader in [
                "at_launch",
                "seed_play_drain_cap",
                "play_drain_cap_override",
            ] {
                assert!(!source.contains(reader), "{name} reaches `{reader}`");
            }
        }
    }

    // Growth an earlier view caused must not decide where this one's blocks sit.
    #[test]
    fn a_view_of_its_own_empties_the_pools_before_its_sessions_open() {
        let source = include_str!("residency.rs");
        let (_, alone) = source.split_once("Self::Alone(views) => {").unwrap();
        let (alone, _) = alone.split_once("Self::Kept(views) =>").unwrap();
        let restore = alone.find(".restore_streamed_pools()").expect("restores");
        let open = alone.find(".open_sessions(").expect("opens sessions");
        assert!(restore < open);
    }

    // Only a streamed run's bytes may depend on when a batch happens to land.
    #[test]
    fn residency_lands_sh_whole_unless_it_streams() {
        let settled = || SettledViews {
            hints: None,
            lightmap: None,
            sh: None,
            probes: PerClass::default(),
        };
        let streamed = RunResidency::Streamed(Box::new(StreamedViews::new()));
        assert_eq!(
            RunResidency::Alone(settled()).sh_landing(),
            ShLanding::Whole
        );
        assert_eq!(RunResidency::Kept(settled()).sh_landing(), ShLanding::Whole);
        assert_eq!(streamed.sh_landing(), ShLanding::AsPlay);
    }
}
