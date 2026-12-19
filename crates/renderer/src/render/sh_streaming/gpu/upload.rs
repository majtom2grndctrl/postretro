//! Streamed SH pool upload batches: scratch, staging and submit.
//! See: context/lib/rendering_pipeline.md §4; context/lib/resource_management.md §8.

use super::*;

mod isolated_atlas;
mod probe_words;
mod span_packing;
#[cfg(test)]
mod span_packing_tests;
mod sparse_rows;

pub(in crate::render::sh_streaming) use isolated_atlas::write_isolated_tiles;
pub(in crate::render::sh_streaming) use span_packing::{
    MomentUploadSpan, WORD_SPAN_MAX_GAP, WordRun, WordUploadSpan, bridge_word_runs,
    capture_moment_texels, pack_word_request, stack_moment_texels,
};

/// Largest upload scratch vector kept between batches. Budgeted drains stage
/// well under this; an oversized cluster's scratch is released after use.
const MAX_RETAINED_UPLOAD_SCRATCH_BYTES: usize = 16 * 1024 * 1024;

impl StreamingGpuPools {
    /// Start a batch the frame thread packs (an install, a session clear's
    /// staged part) on the pools' reused byte vector. Its records are cut at
    /// `record_cap`, the landing bound, so its slices stay within it.
    #[cfg(test)]
    pub(in crate::render::sh_streaming) fn begin_uploads(
        &mut self,
        reserve: usize,
        record_cap: crate::render::uploads::SliceBound,
    ) -> StagedUploads {
        let mut uploads =
            StagedUploads::from_scratch(std::mem::take(&mut self.upload_scratch), reserve);
        uploads.set_record_cap(record_cap);
        uploads
    }

    /// Keep a packed batch's byte vector, back from the stream thread, for
    /// the next, unless it grew past the retention cap.
    pub(in crate::render::sh_streaming) fn keep_upload_scratch(&mut self, scratch: Vec<u8>) {
        if scratch.capacity() <= MAX_RETAINED_UPLOAD_SCRATCH_BYTES
            && scratch.capacity() >= self.upload_scratch.capacity()
        {
            self.upload_scratch = scratch;
        }
        self.upload_scratch_row
            .set_reserved(self.upload_scratch.capacity() as u64);
    }

    /// The residency staging pool, moved to the stream thread when the
    /// level's lane opens; `None` once taken.
    /// Staging buffers the pool created while the frame thread held it.
    #[cfg(test)]
    pub(in crate::render::sh_streaming) fn frame_staging_created(&self) -> u64 {
        self.staging.as_ref().map_or(0, |pool| pool.counts().1)
    }

    pub(in crate::render::sh_streaming) fn take_staging(&mut self) -> Option<StagingPool> {
        self.staging.take()
    }

    pub(in crate::render::sh_streaming) fn logical_bytes_per_dense_slot(
        &self,
    ) -> Result<u64, ShResidencyDrainError> {
        let extent = wgpu::Extent3d {
            width: PHYSICAL_TILE_DIMENSION,
            height: PHYSICAL_TILE_DIMENSION,
            depth_or_array_layers: 1,
        };
        // Compose outputs are active physical capacity, not a second logical
        // source payload. Keep this in lockstep with id-50 accounting.
        texture_bytes(self.base_format, extent)
            .checked_add(
                self.direct_format
                    .map_or(0, |format| texture_bytes(format, extent)),
            )
            .ok_or(ShResidencyDrainError::SlotOverflow)
    }
}
