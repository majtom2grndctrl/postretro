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

    /// Repack every queued probe the GPU samples into the frame thread's own
    /// upload: a tile-reference rewrite follows mover state in the frame it
    /// changes, so it is frame work, not a stream request. R and `E[d²]` come
    /// from the retained id-34 base metadata (the id-50 decode in
    /// `level-format` refuses a patch whose moments disagree with id 34, so
    /// promotion wrote the same bits), G from `references`, and B/A from the
    /// word the GPU holds: the mirror's, unless a request out writes the
    /// texel, then the word before the oldest such request. So a promotion
    /// still out keeps its probe invalid, and an eviction still out keeps it
    /// valid with the new reference. With no request out, an invalid word is
    /// not written: nothing reads its reference. A probe a request out writes
    /// is written again when the newest such request lands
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
        let mut texels = Vec::with_capacity(self.pending_depth_tile_texels.len());
        let queued: Vec<u32> = self.pending_depth_tile_texels.iter().copied().collect();
        for dense in queued {
            let index = dense as usize;
            let newest = *self
                .sampled_words
                .get(index)
                .ok_or(ShResidencyDrainError::SlotOverflow)?;
            // With a request out writing it, the texel takes the word the
            // GPU holds, valid or not, and the new reference; otherwise only a
            // valid word is worth a write.
            let word = match self.rewrite_texel_after_stream(dense) {
                Some(held) => held,
                None if newest & PROBE_INDIRECTION_VALID_BIT != 0 => newest,
                None => continue,
            };
            let probe = self
                .base_metadata
                .probes
                .get(index)
                .ok_or(ShResidencyDrainError::SlotOverflow)?;
            let second = references.second_channel(dense, probe.mean_sq_distance);
            texels.push((
                dense,
                [
                    probe.mean_distance,
                    second,
                    word as u16,
                    (word >> 16) as u16,
                ],
            ));
        }
        if let Some(gpu) = self.gpu.as_ref()
            && !texels.is_empty()
        {
            gpu.write_frame_texels(
                queue.ok_or(ShResidencyDrainError::GpuCapacity {
                    reason: "streamed tile-reference texels flushed without a queue",
                })?,
                &texels,
                self.grid_dimensions(),
            )?;
        }
        self.pending_depth_tile_texels.clear();
        Ok(())
    }
}
