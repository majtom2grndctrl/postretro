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

    /// Flush the queued texels now, on their own upload batch submitted
    /// ahead of the frame's commands: the mover live tiles move references
    /// after this frame's drain, and the frame must sample them.
    pub(in crate::render) fn flush_depth_tile_texels_now(
        &mut self,
        device: &GpuDevice,
        queue: &crate::render::uploads::UploadQueue,
        references: &ProbeDepthTileReferences,
    ) -> Result<(), ShResidencyDrainError> {
        if self.pending_depth_tile_texels.is_empty() {
            return Ok(());
        }
        let mut uploads = self.begin_uploads(0);
        let flushed = self.flush_depth_tile_texels(&mut uploads, references);
        self.submit_uploads(uploads, device, queue);
        flushed
    }

    /// Repack every queued probe that is still sampleable into `uploads`, the
    /// drain's promotion and eviction batch. R and `E[d²]` come from the
    /// retained id-34 base metadata (the id-50 decode in
    /// `level-format` refuses a patch whose moments disagree with id 34, so
    /// promotion wrote the same bits), B/A from
    /// the sampled word, G from `references`. The queue empties only once
    /// every texel is staged: a failure keeps it whole for the next flush,
    /// and restaging a texel that did land writes the same bits.
    pub(super) fn flush_depth_tile_texels(
        &mut self,
        uploads: &mut StagedUploads,
        references: &ProbeDepthTileReferences,
    ) -> Result<(), ShResidencyDrainError> {
        if self.pending_depth_tile_texels.is_empty() {
            return Ok(());
        }
        let resume = self.meter.enter(ShDrainPhase::MoverDepthTiles);
        let flushed = self.flush_queued_depth_tile_texels(uploads, references);
        self.meter.enter(resume);
        flushed
    }

    fn flush_queued_depth_tile_texels(
        &mut self,
        uploads: &mut StagedUploads,
        references: &ProbeDepthTileReferences,
    ) -> Result<(), ShResidencyDrainError> {
        let mut updates = Vec::with_capacity(self.pending_depth_tile_texels.len());
        for &dense in &self.pending_depth_tile_texels {
            let index = dense as usize;
            let word = *self
                .sampled_words
                .get(index)
                .ok_or(ShResidencyDrainError::SlotOverflow)?;
            if word & PROBE_INDIRECTION_VALID_BIT == 0 {
                continue;
            }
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
            gpu.upload_moments(
                uploads,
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
