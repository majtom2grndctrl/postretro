//! Staging compose words, sampled words and depth-moment texels.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency).

use super::span_packing::{
    MomentUploadSpan, WordUploadSpan, pack_moment_upload_spans, pack_word_upload_spans,
};
use super::*;
use postretro_render_cpu::sh_depth_tiles::ProbeDepthTileReferences;

impl StreamingGpuPools {
    pub(in crate::render::sh_streaming) fn upload_compose_words(
        &self,
        queue: &crate::render::uploads::UploadQueue,
        words: &[u32],
    ) {
        let bytes = u32_bytes(words);
        queue.direct_write_buffer(&self.compose_indirection, 0, &bytes);
    }

    /// An install's first-written compose words, among its batch's naming
    /// writes: they land after every tile and row they name.
    pub(in crate::render::sh_streaming) fn upload_changed_compose_words(
        &self,
        uploads: &mut StagedUploads,
        words: &[u32],
        changed: impl IntoIterator<Item = u32>,
    ) -> Result<(), ShResidencyDrainError> {
        write_word_spans(
            uploads.naming(),
            &self.compose_indirection,
            pack_word_upload_spans(words, changed)?,
        )
    }

    pub(in crate::render::sh_streaming) fn upload_sample_words_and_moments(
        &self,
        uploads: &mut StagedUploads,
        words: &[u32],
        updates: &[(u32, u16, u16)],
        grid: [u32; 3],
        references: &ProbeDepthTileReferences,
    ) -> Result<(), ShResidencyDrainError> {
        let spans = pack_moment_upload_spans(words, updates, grid, references)?;
        write_word_spans(
            uploads,
            &self.sampled_indirection,
            pack_word_upload_spans(words, updates.iter().map(|&(dense, _, _)| dense))?,
        )?;
        self.upload_moment_spans(uploads, spans)
    }

    /// Moment texels alone, for writers whose sampled words did not change,
    /// in the frame thread's own upload: a mover's tile-reference rewrite.
    pub(in crate::render::sh_streaming) fn write_frame_moments(
        &self,
        queue: &crate::render::uploads::UploadQueue,
        words: &[u32],
        updates: &[(u32, u16, u16)],
        grid: [u32; 3],
        references: &ProbeDepthTileReferences,
    ) -> Result<(), ShResidencyDrainError> {
        for span in pack_moment_upload_spans(words, updates, grid, references)? {
            let row_bytes =
                u32::try_from(span.row_bytes()).map_err(|_| ShResidencyDrainError::SlotOverflow)?;
            queue.write_texture(
                &self.depth_moments,
                span.origin,
                &span.bytes,
                row_bytes,
                span.rows,
                wgpu::Extent3d {
                    width: row_bytes / 8,
                    height: span.rows,
                    depth_or_array_layers: 1,
                },
            );
        }
        Ok(())
    }

    fn upload_moment_spans(
        &self,
        uploads: &mut StagedUploads,
        spans: Vec<MomentUploadSpan>,
    ) -> Result<(), ShResidencyDrainError> {
        for span in spans {
            let row_bytes =
                u32::try_from(span.row_bytes()).map_err(|_| ShResidencyDrainError::SlotOverflow)?;
            uploads.write_texture(
                &self.depth_moments,
                span.origin,
                &span.bytes,
                row_bytes,
                span.rows,
                wgpu::Extent3d {
                    width: row_bytes / 8,
                    height: span.rows,
                    depth_or_array_layers: 1,
                },
            )?;
            uploads.end_record();
        }
        Ok(())
    }
}

fn write_word_spans(
    uploads: &mut StagedUploads,
    destination: &wgpu::Buffer,
    spans: Vec<WordUploadSpan>,
) -> Result<(), ShResidencyDrainError> {
    for span in spans {
        uploads.write_buffer(
            destination,
            u64::from(span.dense_start) * std::mem::size_of::<u32>() as u64,
            &span.bytes,
        )?;
        uploads.end_record();
    }
    Ok(())
}
