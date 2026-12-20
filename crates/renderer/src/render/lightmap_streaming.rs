// Renderer entry points for streamed lightmap cell blocks: the per-frame
// drain and the pool counters.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)

mod diagnostics;

use postretro_level_loader::{LightmapDrainBatch, LightmapDrainOutcome};

use super::Renderer;
use crate::lighting::lightmap::{LightmapResidencyDrainError, LightmapStreamCounters};
pub use diagnostics::{LightmapMissBuckets, LightmapStreamingLiveDiagnostics, StreamingReachLever};

impl Renderer {
    /// Execute the controller's lightmap drain batch. Call once per frame,
    /// before `render_frame_indirect` or a capture frame records the forward
    /// pass, so the frame samples what this drain made resident.
    ///
    /// The batch is validated before anything changes. A batch from an
    /// earlier generation (including a previous level's, after a reload) is
    /// rejected. A later generation within the level means a new controller
    /// that holds nothing resident: its first drain frees every block the
    /// earlier one held, without reporting them evicted, and keeps the pool
    /// textures. Each drain lands at most one batch the stream thread built,
    /// every ready one while settling, then places its own pairs and asks for
    /// theirs: a pair becomes sampleable in the drain that lands all of its
    /// planes with its table entry, never with half of them.
    ///
    /// Its frame-thread time is kept for the frame's SH drain, which runs
    /// after it: a raised SH budget gets only what this drain and the probe
    /// drain left of the streaming drains' one ceiling.
    pub fn drain_lightmap_residency(
        &mut self,
        batch: LightmapDrainBatch,
    ) -> Result<LightmapDrainOutcome, LightmapResidencyDrainError> {
        let started = std::time::Instant::now();
        let drained = self.drain_lightmap_residency_untimed(batch);
        self.streaming_spend.add(started.elapsed());
        drained
    }

    fn drain_lightmap_residency_untimed(
        &mut self,
        batch: LightmapDrainBatch,
    ) -> Result<LightmapDrainOutcome, LightmapResidencyDrainError> {
        let Self {
            device,
            queue,
            full,
            ..
        } = self;
        let full = full
            .as_mut()
            .expect("renderer full-init must complete before full-ready paths run");
        // No level, no streamed pool: the no-level renderer streams nothing.
        let Some(level) = full.level.as_mut() else {
            return Err(LightmapResidencyDrainError::NotStreaming);
        };
        // Growth builds on the renderer's upload thread, ahead of any level
        // load queued there.
        if level.lightmap_resources.stream_needs_uploads()
            && let Some(uploads) = full.upload_thread.submitter()
        {
            level.lightmap_resources.attach_stream_uploads(uploads);
        }
        level.lightmap_resources.attach_stream(&full.stream_thread);
        let drained = level
            .lightmap_resources
            .drain_streaming(device, queue, batch);
        let meter_changed = match &drained {
            Ok((_, meter_changed)) => *meter_changed,
            // A refused drain can still have landed an earlier batch and
            // released a retirement. Installs and table writes leave the
            // meter as it was; a landed generation swap or a release changes
            // the retiring bytes. The next drain that succeeds binds the new
            // generation and refreshes the live rows.
            Err(_) => {
                level.lightmap_residency_report.retiring_bytes
                    != level.lightmap_resources.retiring_bytes()
            }
        };
        if meter_changed {
            level.lightmap_residency_report = level.lightmap_residency_report.with_static_rows(
                level.lightmap_resources.residency.clone(),
                level.lightmap_resources.retiring_bytes(),
            );
        }
        drained.map(|(outcome, _)| outcome)
    }

    /// Land every lightmap batch before the drain that asks for it returns:
    /// capture's synchronous path. Play lands bounded and never waits.
    pub fn land_lightmap_synchronously(&mut self) {
        if let Some(level) = self.full.as_mut().and_then(|full| full.level.as_mut()) {
            level.lightmap_resources.set_stream_landing_policy(
                super::uploads::stream_landing::LandingPolicy::Synchronous,
            );
        }
    }

    /// Drop every lightmap batch out, so none lands: the level's lightmap
    /// streaming declined, and drains no more. Batches land in order, so every
    /// entry still addresses its own texels.
    pub fn drop_lightmap_batches(&mut self) {
        if let Some(level) = self.full.as_mut().and_then(|full| full.level.as_mut()) {
            level.lightmap_resources.drop_stream_batches();
        }
    }

    /// Wait for the installed level's lightmap repack chain, if one is out on
    /// its planning worker, so the next drain may land it, and for any pool
    /// growth job out on the upload thread. Only the synchronous preload and
    /// test harnesses call this: no frame waits on either. Returns whether
    /// anything came in.
    pub fn settle_lightmap_plan(&mut self) -> bool {
        self.full
            .as_mut()
            .and_then(|full| full.level.as_mut())
            .is_some_and(|level| level.lightmap_resources.settle_stream_plan())
    }

    /// Counters of the installed level's streamed lightmap pool, `None` when
    /// the level does not stream its blocks.
    pub fn lightmap_stream_counters(&self) -> Option<LightmapStreamCounters> {
        self.full
            .as_ref()?
            .level
            .as_ref()?
            .lightmap_resources
            .stream_counters()
    }
}
