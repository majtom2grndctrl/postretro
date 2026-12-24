// A capture run's streamed resources: the level's sessions, and the
// synchronous preload that makes one view's set resident before it draws.
// See: context/lib/rendering_pipeline.md §4, §7.8

use std::sync::Arc;

use anyhow::{Context, Result};
use postretro_level_loader::LevelWorld;

use crate::capture::{
    CaptureView, open_capture_sh, preload_capture_probes, preload_capture_sh, preload_view_lightmap,
};
use crate::probe_streaming::tables::PerClass;
use crate::render::Renderer;
use crate::session::lightmap_residency::{LightmapLevelView, LightmapStreamingSession};
use crate::session::sh_residency::ShStreamingSession;
use crate::streaming::cluster_hints::{ClusterHints, decode_level_hints};

/// Kept for the whole run: a view preloads through the sessions the views
/// before it used, so what they left resident is known, not read again.
pub(super) struct ViewResidency {
    /// The level's id 49, decoded once.
    hints: Option<Arc<ClusterHints>>,
    /// `None` where the level's lightmap does not stream.
    lightmap: Option<LightmapStreamingSession>,
    /// `None` where its SH does not stream.
    pub(super) sh: Option<ShStreamingSession>,
    /// What the last preload left in the reflection-probe pools.
    probes: PerClass<Vec<u32>>,
}

impl ViewResidency {
    /// Opens the sessions of `level`, whose resources `renderer` holds.
    pub(super) fn open(level: &LevelWorld, renderer: &Renderer) -> Result<Self> {
        let hints = decode_level_hints(level.cluster_directory())
            .context("[Capture] id-49 cluster hints")?;
        let lightmap = LightmapLevelView::of(level)
            .map(|view| LightmapStreamingSession::new(view, hints.as_deref()))
            .transpose()?;
        let sh = open_capture_sh(level, renderer, hints.as_ref())?;
        Ok(Self {
            hints,
            lightmap,
            sh,
            probes: PerClass::default(),
        })
    }

    /// Makes everything `view` settles on resident. The frames the SH preload
    /// submits draw at `time_seconds`, so none runs ahead of the capture.
    pub(super) fn preload(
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
