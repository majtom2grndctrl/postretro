//! The renderer's entry points into streamed SH residency: the drain, capture's
//! synchronous landing, and what a level set reports before it publishes.
//! See: context/lib/rendering_pipeline.md §4

#[cfg(test)]
use postretro_level_format::cluster_sh_payloads::DecodedClusterShPayload;
use postretro_level_loader::{ShDrainBatch, ShDrainOutcome};

use super::{
    ShDrainMeter, ShDrainPhase, ShResidencyDrainError, ShResidencySnapshot, ShResidencyState,
    chunk_check,
};
use crate::render::Renderer;
use crate::render::level_resource_set::{LevelResourceSet, LevelSetId};

impl Renderer {
    /// Drain the loader-owned batch at the single pre-compose boundary.  The
    /// application/controller remains responsible for applying the returned
    /// permit and ready-byte outcome; it never observes renderer pool slots.
    ///
    /// Then, on any level, bring the mover depth live tiles to this frame's
    /// mover state: every frame entry drains once before it records, so the
    /// tiles, their references and the compose passes share one t′.
    pub fn drain_sh_residency(
        &mut self,
        batch: ShDrainBatch,
    ) -> Result<ShDrainOutcome, ShResidencyDrainError> {
        let timed = self.cpu_frame.gate().is_enabled();
        let earlier_spend = self.streaming_spend.take();
        let outcome = self.drain_streamed_sh(batch, timed, earlier_spend)?;
        // The mover flush is frame work, apart from the streaming phases.
        if let Some(meter) = self.sh_drain_meter() {
            meter.pin(ShDrainPhase::MoverDepthTiles);
        }
        let written = self.write_mover_depth_tiles();
        if let Some(meter) = self.sh_drain_meter() {
            meter.close();
        }
        written?;
        Ok(outcome)
    }

    fn sh_drain_meter(&mut self) -> Option<&mut ShDrainMeter> {
        let level = self.full.as_mut()?.level.as_mut()?;
        level.sh_streaming.as_mut().map(|state| &mut state.meter)
    }

    fn drain_streamed_sh(
        &mut self,
        batch: ShDrainBatch,
        timed: bool,
        earlier_spend: std::time::Duration,
    ) -> Result<ShDrainOutcome, ShResidencyDrainError> {
        let Self {
            device,
            queue,
            full,
            ..
        } = self;
        let full = full
            .as_mut()
            .expect("renderer full-init must complete before full-ready paths run");
        let stream_thread = &full.stream_thread;
        let uploads = &full.upload_thread;
        let Some((state, level)) = full.level.as_mut().and_then(|level| {
            let LevelResourceSet {
                sh_streaming,
                sh_volume_resources,
                promoted_static_weight_buffer,
                ..
            } = level;
            sh_streaming.as_mut().map(|state| {
                (
                    state,
                    (sh_volume_resources, &*promoted_static_weight_buffer),
                )
            })
        }) else {
            return Ok(ShDrainOutcome {
                dropped: batch
                    .ready
                    .into_iter()
                    .map(|ready| ready.chunk.cluster_id)
                    .collect(),
                ..ShDrainOutcome::default()
            });
        };
        state.attach_stream(stream_thread);
        // A growth's generation builds on the renderer's upload thread, ahead
        // of any level load queued there.
        if state.growth_needs_uploads()
            && let Some(uploads) = uploads.submitter()
        {
            state.attach_growth_uploads(uploads);
        }
        state.meter.open(timed);
        state.set_earlier_spend(earlier_spend);
        state.drain(device, queue, level.0, level.1, batch)
    }

    /// Land every SH batch before the drain that asks for it returns:
    /// capture's synchronous path. Play lands bounded and never waits.
    pub(in crate::render) fn land_sh_synchronously(&mut self) {
        if let Some(state) = self
            .full
            .as_mut()
            .and_then(|full| full.level.as_mut())
            .and_then(|level| level.sh_streaming.as_mut())
        {
            state.set_landing_policy(
                crate::render::uploads::stream_landing::LandingPolicy::Synchronous,
            );
            state.limits_off = true;
        }
    }

    pub fn sh_residency_snapshot(&self) -> Option<ShResidencySnapshot> {
        self.full()
            .level
            .as_ref()?
            .sh_streaming
            .as_ref()
            .map(ShResidencyState::snapshot)
    }

    /// [`Self::sh_residency_snapshot`] for the built set `id`, active or
    /// resident and unpublished: what a level's commit checks its streaming
    /// sessions against before it publishes the set. `None` for an unknown
    /// set or one that streams no SH.
    pub fn level_set_sh_residency_snapshot(&self, id: LevelSetId) -> Option<ShResidencySnapshot> {
        let full = self.full.as_ref()?;
        full.level
            .iter()
            .chain(&full.resident_levels)
            .find(|level| level.id == id)?
            .sh_streaming
            .as_ref()
            .map(ShResidencyState::snapshot)
    }

    /// The content checks the active level's streamed SH chunks need, for
    /// whatever decodes them to run beside the decode: every chunk handed to
    /// [`Self::drain_sh_residency`] carries its verdict. `None` when the
    /// level streams nothing the renderer checks.
    pub fn sh_chunk_checker(
        &self,
    ) -> Option<std::sync::Arc<dyn postretro_level_loader::ShChunkChecker>> {
        let level = self.full().level.as_ref()?;
        level.sh_streaming.as_ref()?;
        chunk_check::ShChunkChecks::for_level(&level.sh_volume_resources.mover_channel)
    }

    /// [`Self::sh_chunk_checker`] for the built set `id`, active or resident
    /// and unpublished.
    pub fn level_set_sh_chunk_checker(
        &self,
        id: LevelSetId,
    ) -> Option<std::sync::Arc<dyn postretro_level_loader::ShChunkChecker>> {
        let full = self.full.as_ref()?;
        let level = full
            .level
            .iter()
            .chain(&full.resident_levels)
            .find(|level| level.id == id)?;
        level.sh_streaming.as_ref()?;
        chunk_check::ShChunkChecks::for_level(&level.sh_volume_resources.mover_channel)
    }

    /// [`Self::sh_chunk_checker`]'s verdict on `chunk` (tests that hand the
    /// renderer chunks they decoded themselves).
    #[cfg(test)]
    pub(crate) fn check_sh_chunk(
        &self,
        chunk: &DecodedClusterShPayload,
    ) -> postretro_level_loader::ShChunkVerdict {
        postretro_level_loader::check_sh_chunk(self.sh_chunk_checker().as_deref(), chunk)
    }
}
