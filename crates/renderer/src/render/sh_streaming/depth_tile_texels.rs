//! A streamed level's side of a probe depth-tile reference rewrite: which
//! probes the seam may name, and the queued texels the next drain repacks.
//! See: context/lib/rendering_pipeline.md §4 (Probe depth moments, Cluster SH residency)

use super::*;
use crate::render::GpuDevice;
use crate::render::sh_depth_tile_rewrite::ProbeDepthTileRewriteError;

impl ShResidencyState {
    /// A rewrite may name only a valid probe of this level's lattice.
    pub(in crate::render) fn check_depth_tile_probe(
        &self,
        probe: u32,
    ) -> Result<(), ProbeDepthTileRewriteError> {
        let probes = &self.base_metadata.probes;
        match probes.get(probe as usize) {
            None => Err(ProbeDepthTileRewriteError::ProbeOutsideLattice {
                probe,
                probe_count: probes.len() as u32,
            }),
            Some(record) if record.validity == 0 => {
                Err(ProbeDepthTileRewriteError::InvalidProbe { probe })
            }
            Some(_) => Ok(()),
        }
    }

    /// Queue `probe`'s texel for the next drain, after the table changed. A
    /// probe not sampleable then needs nothing: its texel holds the invalid
    /// word, and the promotion that publishes it packs from the table.
    pub(in crate::render) fn queue_depth_tile_texel(&mut self, probe: u32) {
        self.pending_depth_tile_texels.insert(probe);
    }

    /// Flush the queued texels now, after the mover live tiles moved
    /// references past this frame's drain: the frame must sample them.
    pub(in crate::render) fn flush_depth_tile_texels_now(
        &mut self,
        _device: &GpuDevice,
        queue: &crate::render::uploads::UploadQueue,
        references: &ProbeDepthTileReferences,
    ) -> Result<(), ShResidencyDrainError> {
        self.flush_depth_tile_texels(Some(queue), references)
    }

    /// Repack every queued probe that is still sampleable into the frame
    /// thread's own upload: a tile-reference rewrite follows mover state in
    /// the frame it changes, so it is frame work, not a stream request. R and
    /// `E[d²]` come from the retained id-34 base metadata (the id-50 decode
    /// in `level-format` refuses a patch whose moments disagree with id 34,
    /// so promotion wrote the same bits), B/A from the sampled word, G from
    /// `references`, B/A from the mirror's word, the newest: a valid one
    /// names composed, live storage, and an invalid one is not written. A
    /// probe a request out also writes is written again when it lands
    /// (`rewrite_texel_after_stream`), so the reference that request captured
    /// does not outlast this one. The queue empties only
    /// once every texel is staged: a failure keeps it whole for the next
    /// flush, and restaging a texel that did land writes the same bits.
    pub(super) fn flush_depth_tile_texels(
        &mut self,
        queue: Option<&crate::render::uploads::UploadQueue>,
        references: &ProbeDepthTileReferences,
    ) -> Result<(), ShResidencyDrainError> {
        if self.pending_depth_tile_texels.is_empty() {
            return Ok(());
        }
        // Mover-driven frame work, not streaming (tests count streaming).
        #[cfg(test)]
        let _frame_work = crate::render::uploads::work_counters::suspend();
        let resume = self.meter.enter(ShDrainPhase::MoverDepthTiles);
        let flushed = self.flush_queued_depth_tile_texels(queue, references);
        self.meter.enter(resume);
        flushed
    }

    fn flush_queued_depth_tile_texels(
        &mut self,
        queue: Option<&crate::render::uploads::UploadQueue>,
        references: &ProbeDepthTileReferences,
    ) -> Result<(), ShResidencyDrainError> {
        let mut updates = Vec::with_capacity(self.pending_depth_tile_texels.len());
        let queued: Vec<u32> = self.pending_depth_tile_texels.iter().copied().collect();
        for dense in queued {
            let index = dense as usize;
            let word = *self
                .sampled_words
                .get(index)
                .ok_or(ShResidencyDrainError::SlotOverflow)?;
            if word & PROBE_INDIRECTION_VALID_BIT == 0 {
                continue;
            }
            self.rewrite_texel_after_stream(dense);
            let probe = self
                .base_metadata
                .probes
                .get(index)
                .ok_or(ShResidencyDrainError::SlotOverflow)?;
            updates.push((dense, probe.mean_distance, probe.mean_sq_distance));
        }
        if let Some(gpu) = self.gpu.as_ref()
            && !updates.is_empty()
        {
            gpu.write_frame_moments(
                queue.ok_or(ShResidencyDrainError::GpuCapacity {
                    reason: "streamed tile-reference texels flushed without a queue",
                })?,
                &self.sampled_words,
                &updates,
                self.grid_dimensions(),
                references,
            )?;
        }
        self.pending_depth_tile_texels.clear();
        Ok(())
    }
}
