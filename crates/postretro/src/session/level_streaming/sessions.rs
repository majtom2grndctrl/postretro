//! Which streaming sessions a level needs, their replacement, and the
//! renderer's lightmap drain result.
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

/// What the loaded level streams, compared against the live sessions.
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
    /// The renderer set that holds the level, whose pools its sessions fill;
    /// read when the level's first session is made.
    pub(crate) set: Option<LevelSetId>,
}

impl LevelStreaming {
    /// Replace every session with the ones a level install built for its
    /// level ([`super::PreparedLevelStreaming`]): the previous level's
    /// sessions retire, and the level's hints
    /// and cell-demand stage (over `residency_set`, its id 51) restart. A
    /// level that streams nothing releases everything, as
    /// [`Self::ensure_sessions`] does. Fails on nothing: every fallible step
    /// ran when the sessions were built.
    pub(crate) fn install_prepared(
        &mut self,
        sh: &mut Option<ShStreamingSession>,
        residency_set: Option<&CellResidencySetSection>,
        prepared: super::PreparedLevelStreaming,
    ) {
        let super::PreparedLevelStreaming {
            set,
            hints,
            sh: sh_session,
            lightmap,
            probe,
        } = prepared;
        if sh_session.is_none() && lightmap.is_none() && probe.is_none() {
            self.clear(sh);
            return;
        }
        self.retire(sh);
        // Hints, the cell-demand stage and the device-limit warning belong
        // to the level, and this is a new one.
        self.set = set;
        self.hints = hints;
        self.cell_demand = residency_set.map(|set| CellDemand::new(set.max_lead));
        self.sh_device_limit_warned = Arc::default();
        if let Some(mut streaming) = sh_session {
            streaming.share_device_limit_warning(Arc::clone(&self.sh_device_limit_warned));
            *sh = Some(streaming);
        }
        if let Some(session) = lightmap {
            self.install_lightmap(session);
        }
        if let Some(session) = probe {
            self.install_probe(session);
        }
    }

    /// Makes the sessions match the loaded level. Returns whether anything
    /// streams; when nothing does, every session is released. `make_sh`
    /// builds a fresh SH session from its manifest, its mode, and the
    /// level's shared hints.
    ///
    /// Within a level only a session whose identity changed is replaced (SH
    /// when its mode changes): the others keep their controllers, resident
    /// sets and reads in flight. A fresh controller would know none of the
    /// blocks the renderer's pool still holds. A new level replaces all.
    pub(crate) fn ensure_sessions(
        &mut self,
        sh: &mut Option<ShStreamingSession>,
        wanted: WantedStreaming<'_>,
        make_sh: impl FnOnce(
            Arc<ShStreamManifest>,
            ShStreamingMode,
            Option<Arc<ClusterHints>>,
            Option<LevelSetId>,
        ) -> Result<ShStreamingSession>,
    ) -> Result<bool> {
        let lightmap = wanted.lightmap.filter(|view| !self.declined(view.manifest));
        let probe = wanted
            .probe
            .filter(|view| !self.probe_declined(view.source));
        if wanted.sh.is_none() && lightmap.is_none() && probe.is_none() {
            self.clear(sh);
            return Ok(false);
        }
        let sh_current = match (wanted.sh, sh.as_ref()) {
            (Some((manifest, mode)), Some(streaming)) => streaming.is_for(manifest, mode),
            (None, None) => true,
            _ => false,
        };
        let lightmap_current = match (&lightmap, &self.lightmap) {
            (Some(view), Some(streaming)) => streaming.is_for(view.manifest),
            (None, None) => true,
            _ => false,
        };
        let probe_current = match (&probe, &self.probe) {
            (Some(view), Some(streaming)) => streaming.is_for(view.source),
            (None, None) => true,
            _ => false,
        };
        if sh_current && lightmap_current && probe_current {
            return Ok(true);
        }
        // SH in another mode is still the same level, so its manifest alone
        // is compared. Without a session nothing shows the level is the one
        // before.
        let same_level = (sh.is_some() || self.lightmap.is_some() || self.probe.is_some())
            && sh.as_ref().is_none_or(|streaming| {
                wanted
                    .sh
                    .is_some_and(|(manifest, _)| streaming.is_for_manifest(manifest))
            })
            && (self.lightmap.is_none() || lightmap_current)
            && (self.probe.is_none() || probe_current);
        // Hints, the cell-demand stage and the renderer set belong to the
        // level: a session replaced within it keeps them, and a new manifest
        // invalidates them.
        if same_level {
            if !sh_current {
                *sh = None;
            }
        } else {
            self.retire(sh);
            self.set = None;
            self.hints = None;
            self.cell_demand = None;
            self.sh_device_limit_warned = Arc::default();
        }
        self.set = self.set.or(wanted.set);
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
        if let Some((manifest, mode)) = wanted.sh
            && sh.is_none()
        {
            let mut streaming = make_sh(Arc::clone(manifest), mode, self.hints.clone(), self.set)?;
            streaming.share_device_limit_warning(Arc::clone(&self.sh_device_limit_warned));
            *sh = Some(streaming);
        }
        if let Some(view) = lightmap
            && self.lightmap.is_none()
        {
            let session = LightmapStreamingSession::new(view, self.hints.as_deref())?;
            self.install_lightmap(session);
        }
        if let Some(view) = probe
            && self.probe.is_none()
        {
            let data = ProbeLevelData::build(view, self.hints.as_deref())?;
            let session = ProbeStreamingSession::new(data, view.section, self.set)?;
            self.install_probe(session);
        }
        Ok(true)
    }

    /// Releases every session, the level's hints, and its cell-demand stage:
    /// level unload, or a frame with nothing to stream. The shared threads
    /// stay, for the next level.
    pub(crate) fn clear(&mut self, sh: &mut Option<ShStreamingSession>) {
        self.retire(sh);
        self.set = None;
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
