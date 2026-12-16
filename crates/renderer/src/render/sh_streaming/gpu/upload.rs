//! Streamed SH pool upload batches: scratch, staging and submit.
//! See: context/lib/rendering_pipeline.md §4; context/lib/resource_management.md §8.

use super::super::{ShDrainMeter, ShDrainPhase};
use super::*;
use crate::render::GpuDevice;

mod isolated_atlas;
mod probe_words;
mod span_packing;
#[cfg(test)]
mod span_packing_tests;
mod sparse_rows;

pub(in crate::render::sh_streaming) use span_packing::{
    WORD_SPAN_MAX_GAP, WordRun, bridge_word_runs, pack_word_changes,
};

/// Largest upload scratch vector kept between batches. Budgeted drains stage
/// well under this; an oversized cluster's scratch is released after use.
const MAX_RETAINED_UPLOAD_SCRATCH_BYTES: usize = 16 * 1024 * 1024;

impl StreamingGpuPools {
    /// Staging buffers the residency uploads' pool has created: a drain that
    /// adds one found no pooled buffer to reuse (a cold drain).
    #[cfg(feature = "dev-tools")]
    pub(in crate::render::sh_streaming) fn staging_buffers_created(&self) -> u64 {
        self.staging.counts().1
    }

    /// Start an upload batch on the pools' reusable scratch vector.
    pub(in crate::render::sh_streaming) fn begin_uploads(
        &mut self,
        reserve: usize,
    ) -> StagedUploads {
        StagedUploads::from_scratch(std::mem::take(&mut self.upload_scratch), reserve)
    }

    /// Submit one recorded upload batch through the pools' staging buffers and
    /// keep its scratch vector for the next batch, unless it grew past the
    /// retention cap. `meter` counts the batch and times its steps, then
    /// resumes the caller's phase.
    pub(in crate::render::sh_streaming) fn submit_uploads(
        &mut self,
        uploads: StagedUploads,
        device: &GpuDevice,
        queue: &crate::render::uploads::UploadQueue,
        meter: &mut ShDrainMeter,
    ) {
        if !uploads.is_empty() {
            // What `submit` acquires: the staged bytes, word aligned.
            let staged = uploads.byte_len().next_multiple_of(4) as u64;
            meter.count_batch(staged, uploads.copy_count() as u64);
        }
        let resume = meter.enter(ShDrainPhase::Release);
        let scratch = uploads.submit(&mut self.staging, device, queue, meter);
        if scratch.capacity() <= MAX_RETAINED_UPLOAD_SCRATCH_BYTES {
            self.upload_scratch = scratch;
        }
        self.upload_scratch_row
            .set_reserved(self.upload_scratch.capacity() as u64);
        meter.enter(resume);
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
