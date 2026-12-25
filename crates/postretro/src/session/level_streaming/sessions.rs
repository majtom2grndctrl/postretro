//! Which streaming sessions a load needs, their replacement within its level,
//! and the renderer's lightmap drain result.
//! See: context/lib/rendering_pipeline.md §4

use crate::streaming::cell_demand::CellDemand;
use postretro_level_format::cell_residency_set::CellResidencySetSection;
use std::sync::Arc;

use anyhow::{Context, Result};
use postretro_level_format::cluster_directory::ClusterDirectorySection;
use postretro_level_loader::{
    LightmapDrainOutcome, LightmapStreamManifest, ShStreamManifest, ShStreamingMode,
};
use postretro_renderer::{LevelSetId, LightmapResidencyDrainError};

use super::LevelStreaming;
use crate::session::lightmap_residency::{
    LightmapLevelView, LightmapStreamingSession, RendererDrainFailure,
};
use crate::session::probe_residency::{ProbeLevelData, ProbeLevelView, ProbeStreamingSession};
use crate::session::sh_residency::ShStreamingSession;
use crate::streaming::cluster_hints::{ClusterHints, decode_level_hints};

/// What a loaded level streams, compared against its load's live sessions.
#[derive(Debug, Clone, Copy)]
pub(crate) struct WantedStreaming<'a> {
    /// SH's manifest and the mode it streams in.
    pub(crate) sh: Option<(&'a Arc<ShStreamManifest>, ShStreamingMode)>,
    pub(crate) lightmap: Option<LightmapLevelView<'a>>,
    /// The level's id 49: both sessions share the hints decoded from it.
    pub(crate) cluster_directory: Option<&'a ClusterDirectorySection>,
    /// The level's id 51, read directly from the level so a level that
    /// streams SH alone, or declines its lightmap, still has its reach.
    pub(crate) residency_set: Option<&'a CellResidencySetSection>,
    /// The level's streamed probes, when its load chose to stream them.
    pub(crate) probe: Option<ProbeLevelView<'a>>,
}

impl LevelStreaming {
    /// Takes the sessions a level install built for this load
    /// ([`super::PreparedLevelStreaming`]) over `residency_set`, its id 51. A
    /// level that streams nothing keeps no hints and no cell-demand stage.
    pub(super) fn install_prepared(
        &mut self,
        residency_set: Option<&CellResidencySetSection>,
        prepared: super::PreparedLevelStreaming,
    ) {
        let super::PreparedLevelStreaming {
            set: _,
            hints,
            sh,
            lightmap,
            probe,
        } = prepared;
        if sh.is_none() && lightmap.is_none() && probe.is_none() {
            return;
        }
        self.hints = hints;
        self.cell_demand = residency_set.map(|set| CellDemand::new(set.max_lead));
        self.sh = sh;
        if let Some(sh) = &mut self.sh {
            sh.share_device_limit_warning(Arc::clone(&self.sh_device_limit_warned));
        }
        self.lightmap = lightmap;
        self.probe = probe;
    }

    /// Makes the load's sessions match its level. Returns whether anything
    /// streams; when nothing does, every session is released. `make_sh`
    /// builds a fresh SH session from its manifest, its mode, the level's
    /// shared hints and the load's set.
    ///
    /// Only a session whose identity changed is replaced (SH when its mode
    /// changes): the others keep their controllers, resident sets and reads
    /// in flight. A fresh controller would know none of the blocks the
    /// renderer's pool still holds.
    pub(crate) fn ensure_sessions(
        &mut self,
        wanted: WantedStreaming<'_>,
        make_sh: impl FnOnce(
            Arc<ShStreamManifest>,
            ShStreamingMode,
            Option<Arc<ClusterHints>>,
            LevelSetId,
        ) -> Result<ShStreamingSession>,
    ) -> Result<bool> {
        let lightmap = wanted.lightmap.filter(|view| !self.declined(view.manifest));
        let probe = wanted
            .probe
            .filter(|view| !self.probe_declined(view.source));
        if wanted.sh.is_none() && lightmap.is_none() && probe.is_none() {
            self.stop();
            return Ok(false);
        }
        self.sh.take_if(|streaming| {
            !wanted
                .sh
                .is_some_and(|(manifest, mode)| streaming.is_for(manifest, mode))
        });
        self.lightmap
            .take_if(|streaming| !lightmap.is_some_and(|view| streaming.is_for(view.manifest)));
        self.probe
            .take_if(|streaming| !probe.is_some_and(|view| streaming.is_for(view.source)));
        let new_sh = wanted.sh.filter(|_| self.sh.is_none());
        let new_lightmap = lightmap.filter(|_| self.lightmap.is_none());
        let new_probe = probe.filter(|_| self.probe.is_none());
        if new_sh.is_none() && new_lightmap.is_none() && new_probe.is_none() {
            return Ok(true);
        }
        if self.cell_demand.is_none() {
            self.cell_demand = wanted
                .residency_set
                .map(|set| CellDemand::new(set.max_lead));
        }
        if self.hints.is_none() {
            // Tagged for the shared layer: the hints serve both resources.
            self.hints = decode_level_hints(wanted.cluster_directory)
                .context("[Streaming] id-49 cluster hints")?;
        }
        if let Some((manifest, mode)) = new_sh {
            let mut sh = make_sh(Arc::clone(manifest), mode, self.hints.clone(), self.set())?;
            sh.share_device_limit_warning(Arc::clone(&self.sh_device_limit_warned));
            self.sh = Some(sh);
        }
        if let Some(view) = new_lightmap {
            self.lightmap = Some(LightmapStreamingSession::new(view, self.hints.as_deref())?);
        }
        if let Some(view) = new_probe {
            let data = ProbeLevelData::build(view, self.hints.as_deref())?;
            self.probe = Some(ProbeStreamingSession::new(data, view.section, self.set())?);
        }
        Ok(true)
    }

    /// The level streams nothing any more: every session goes, with the hints
    /// and cell-demand stage they shared.
    fn stop(&mut self) {
        self.sh = None;
        self.lightmap = None;
        self.probe = None;
        self.hints = None;
        self.cell_demand = None;
        self.sh_device_limit_warned = Arc::default();
    }

    /// The level stops streaming its lightmap: the session and its reads go,
    /// and its manifest is declined, so no later frame recreates it. The
    /// caller logs why, and drops the renderer's batches out. SH and probes
    /// are untouched: this may run between SH's drain batch and its outcome.
    pub(crate) fn decline_lightmap(&mut self) {
        if let Some(lightmap) = self.lightmap.take() {
            self.declined_lightmap = lightmap.manifest_identity();
        }
    }

    fn declined(&self, manifest: &Arc<LightmapStreamManifest>) -> bool {
        self.declined_lightmap
            .as_ref()
            .is_some_and(|declined| std::ptr::eq(declined.as_ptr(), Arc::as_ptr(manifest)))
    }

    /// Applies the renderer's result for the parked lightmap batch. An
    /// outcome goes to the controller. An error returns the batch's pairs
    /// to the controller; then a renderer that does not stream the lightmap
    /// declines it for the level, a rolled-back drain or a level set that is
    /// gone carries on, and a drain-contract violation is fatal. A rollback
    /// that recurs on [`MAX_CONSECUTIVE_ROLLED_BACK_DRAINS`] drains in a row
    /// declines the lightmap too, with one error, rather than re-reading
    /// every pair forever. Declining leaves SH's session, and its pending outcome,
    /// alone.
    pub(crate) fn apply_lightmap_drain(
        &mut self,
        result: Result<LightmapDrainOutcome, LightmapResidencyDrainError>,
    ) -> Result<()> {
        let Some(lightmap) = self.lightmap_mut() else {
            return Ok(());
        };
        let error = match result {
            Ok(outcome) => return lightmap.apply_outcome(outcome),
            Err(error) => error,
        };
        match lightmap.renderer_drain_failed(&error) {
            RendererDrainFailure::NotStreaming => {
                warn_not_streaming();
                self.decline_lightmap();
                Ok(())
            }
            RendererDrainFailure::SetGone => Ok(()),
            RendererDrainFailure::RolledBack => {
                if lightmap.consecutive_rolled_back_drains() >= MAX_CONSECUTIVE_ROLLED_BACK_DRAINS {
                    log::error!(
                        "[Lightmap streaming] {MAX_CONSECUTIVE_ROLLED_BACK_DRAINS} renderer drains \
                         in a row failed and were rolled back (last: {error}); lightmap \
                         streaming stops for this level, and blocks not yet resident render \
                         without static light"
                    );
                    self.decline_lightmap();
                }
                Ok(())
            }
            RendererDrainFailure::Fatal => {
                Err(anyhow::Error::new(error).context("[Lightmap streaming] renderer drain"))
            }
        }
    }
}

/// Renderer drains that fail and roll back, in a row, before the level stops
/// streaming its lightmap. A transient failure clears within a drain or two;
/// eight in a row (about 0.13 s at 60 fps) means the failure recurs every
/// drain, and each one re-reads every pair it carried.
pub(crate) const MAX_CONSECUTIVE_ROLLED_BACK_DRAINS: u32 = 8;

fn warn_not_streaming() {
    log::warn!(
        "[Lightmap streaming] the renderer does not stream this level's lightmap; the level \
         renders with the placeholder lightmap"
    );
}
