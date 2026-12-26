// Renderer entry points for streamed lightmap cell blocks: the per-frame
// drain and the pool counters.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)

mod diagnostics;
mod resize;

use postretro_level_loader::{DrainBounds, LightmapDrainBatch, LightmapDrainOutcome};
use postretro_render_cpu::lightmap_pool::GrowthHold;
use postretro_render_cpu::streaming_ledger::{DrainSpend, StreamedDrain};

use super::Renderer;
use super::level_resource_set::{LevelResourceSet, LevelSetId, LevelSetMiss, StreamingLevelSet};
use super::streaming_spend::record_drain;
use super::uploads::stream_landing::LandingPolicy;
use crate::lighting::lightmap::{
    LightmapResidencyDrainError, LightmapResources, LightmapStreamCounters,
};
pub use diagnostics::{LightmapMissBuckets, LightmapStreamingLiveDiagnostics, StreamingReachLever};

impl From<LevelSetMiss> for LightmapResidencyDrainError {
    fn from(miss: LevelSetMiss) -> Self {
        match miss {
            LevelSetMiss::UnknownSet(set) => Self::UnknownSet(set),
            LevelSetMiss::NotStreaming(_) => Self::NotStreaming,
        }
    }
}

impl Renderer {
    /// Execute the controller's lightmap drain batch on the built set `set`,
    /// published or not. Call once per frame, before `render_frame_indirect`
    /// or a capture frame records the forward pass, so the frame samples what
    /// this drain made resident.
    ///
    /// The batch is validated before anything changes. A batch from an
    /// earlier generation (including a previous level's, after a reload) is
    /// rejected. A later generation within the level means a new controller
    /// that holds nothing resident: its first drain frees every block the
    /// earlier one held, without reporting them evicted, and keeps the pool
    /// textures. Each drain lands at most one batch the stream thread built,
    /// every ready one while lifted, then places its own pairs and asks for
    /// theirs: a pair becomes sampleable in the drain that lands all of its
    /// planes with its table entry, never with half of them.
    ///
    /// Its frame-thread time and GPU work count in the frame's streaming
    /// ledger: a raised SH budget gets only what this drain and the probe
    /// drain left of the streaming drains' one ceiling, and a load beside the
    /// running level only what that level's drains left of the frame.
    pub fn drain_lightmap_residency(
        &mut self,
        set: LevelSetId,
        batch: LightmapDrainBatch,
    ) -> Result<LightmapDrainOutcome, LightmapResidencyDrainError> {
        let started = std::time::Instant::now();
        let bounds = batch.bounds;
        let drained = self.drain_lightmap_residency_untimed(set, batch);
        let work = self
            .level_set(set)
            .ok()
            .and_then(|level| level.lightmap_resources.last_drain_work())
            .unwrap_or_default();
        let ledger = &mut self.streaming_spend;
        if !matches!(bounds, DrainBounds::Left(_)) {
            ledger.record_lightmap_gpu(work.landed, work.repack_copies, work.growth_layers);
        }
        let spend = DrainSpend {
            total: started.elapsed(),
            budgeted: work.budgeted,
        };
        record_drain(ledger, set, StreamedDrain::Lightmap, &bounds, spend);
        drained
    }

    fn drain_lightmap_residency_untimed(
        &mut self,
        set: LevelSetId,
        batch: LightmapDrainBatch,
    ) -> Result<LightmapDrainOutcome, LightmapResidencyDrainError> {
        let Self {
            device,
            queue,
            full,
            ..
        } = self;
        let StreamingLevelSet {
            level,
            stream_thread,
            uploads,
        } = full
            .as_mut()
            .and_then(|full| full.streaming_level_set(set))
            .ok_or(LevelSetMiss::UnknownSet(set))?;
        // What the drain makes lives as long as the set, published or not.
        let _lifetime = postretro_memory::lifetime(set.lifetime());
        let LevelResourceSet {
            lane_rank,
            lightmap_resources,
            lightmap_residency_report,
            ..
        } = level;
        // Growth builds on the renderer's upload thread, ahead of any level
        // load queued there.
        if lightmap_resources.stream_needs_uploads()
            && let Some(uploads) = uploads.submitter()
        {
            lightmap_resources.attach_stream_uploads(uploads);
        }
        lightmap_resources.attach_stream(stream_thread, lane_rank);
        let drained = lightmap_resources.drain_streaming(device, queue, batch);
        let meter_changed = match &drained {
            Ok((_, meter_changed)) => *meter_changed,
            // A refused drain can still have landed an earlier batch and
            // released a retirement. Installs and table writes leave the
            // meter as it was; a landed generation swap or a release changes
            // the retiring bytes. The next drain that succeeds binds the new
            // generation and refreshes the live rows.
            Err(_) => {
                lightmap_residency_report.retiring_bytes != lightmap_resources.retiring_bytes()
            }
        };
        if meter_changed {
            *lightmap_residency_report = lightmap_residency_report.with_static_rows(
                lightmap_resources.residency.clone(),
                lightmap_resources.retiring_bytes(),
            );
        }
        drained.map(|(outcome, _)| outcome)
    }

    /// Land every lightmap batch of `set` before the drain that asks for it
    /// returns: capture's synchronous path. Play lands bounded and never
    /// waits.
    pub fn land_lightmap_synchronously(&mut self, set: LevelSetId) -> Result<(), LevelSetMiss> {
        self.streamed_lightmap(set)?
            .set_stream_landing_policy(LandingPolicy::Synchronous);
        Ok(())
    }

    /// How a size change of `set`'s lightmap pools holds its level from now
    /// on; one already open finishes as it began. A level alone keeps
    /// [`GrowthHold::ThroughSwap`]. One held beside another takes
    /// [`GrowthHold::OnceBegun`], under which a growth is sized before it
    /// begins and [`permit_lightmap_growth`](Self::permit_lightmap_growth)
    /// can make it wait.
    ///
    /// # Panics
    ///
    /// For [`GrowthHold::WhilePlanning`]: no upload job makes the second
    /// writes that installs beside a copy need.
    pub fn hold_lightmap_growth(
        &mut self,
        set: LevelSetId,
        hold: GrowthHold,
    ) -> Result<(), LevelSetMiss> {
        self.streamed_lightmap(set)?.hold_stream_growth(hold);
        Ok(())
    }

    /// Whether a growth of `set`'s lightmap pools that is sized may begin,
    /// from now on until said otherwise: permitted by default. One made to
    /// wait holds nothing, and its outcomes say
    /// [`growth_waits`](LightmapDrainOutcome::growth_waits). Permit it before
    /// going back to [`GrowthHold::ThroughSwap`], which it must begin to reach.
    pub fn permit_lightmap_growth(
        &mut self,
        set: LevelSetId,
        permitted: bool,
    ) -> Result<(), LevelSetMiss> {
        self.streamed_lightmap(set)?.permit_stream_growth(permitted);
        Ok(())
    }

    /// Drop every lightmap batch of `set` that is out, so none lands: its
    /// level's lightmap streaming declined, and drains no more. Batches land
    /// in order, so every entry still addresses its own texels. A generation
    /// its last growth replaced leaves too, or it would stay for the level.
    pub fn drop_lightmap_batches(&mut self, set: LevelSetId) -> Result<(), LevelSetMiss> {
        let Self { device, full, .. } = self;
        let StreamingLevelSet { level, .. } = full
            .as_mut()
            .and_then(|full| full.streaming_level_set(set))
            .ok_or(LevelSetMiss::UnknownSet(set))?;
        let lightmap = &mut level.lightmap_resources;
        if !lightmap.streams() {
            return Err(LevelSetMiss::NotStreaming(set));
        }
        lightmap.drop_stream_batches(device);
        level.lightmap_residency_report = level
            .lightmap_residency_report
            .with_static_rows(lightmap.residency.clone(), lightmap.retiring_bytes());
        Ok(())
    }

    /// Wait for `set`'s lightmap repack chain, if one is out on its planning
    /// worker, so the next drain may land it, and for any pool growth job out
    /// on the upload thread. Only the synchronous preload and test harnesses
    /// call this: no frame waits on either. Returns whether anything came in.
    pub fn settle_lightmap_plan(&mut self, set: LevelSetId) -> Result<bool, LevelSetMiss> {
        Ok(self.streamed_lightmap(set)?.settle_stream_plan())
    }

    /// Counters of `set`'s streamed lightmap pool.
    pub fn lightmap_stream_counters(
        &self,
        set: LevelSetId,
    ) -> Result<LightmapStreamCounters, LevelSetMiss> {
        self.level_set(set)?
            .lightmap_resources
            .stream_counters()
            .ok_or(LevelSetMiss::NotStreaming(set))
    }

    /// Whether a lightmap pool of `set` leaves wanted blocks out for want of
    /// device room.
    pub fn lightmap_past_device_limit(&self, set: LevelSetId) -> Result<bool, LevelSetMiss> {
        self.level_set(set)?
            .lightmap_resources
            .stream_past_device_limit()
            .ok_or(LevelSetMiss::NotStreaming(set))
    }

    fn streamed_lightmap(
        &mut self,
        set: LevelSetId,
    ) -> Result<&mut LightmapResources, LevelSetMiss> {
        let lightmap = &mut self.level_set_mut(set)?.lightmap_resources;
        if lightmap.streams() {
            Ok(lightmap)
        } else {
            Err(LevelSetMiss::NotStreaming(set))
        }
    }
}
