//! Staging compose words and depth-moment texels.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency).

#[cfg(test)]
use super::span_packing::pack_moment_upload_spans;
use super::span_packing::stack_moment_texels;
use super::*;
#[cfg(test)]
use postretro_render_cpu::sh_depth_tiles::ProbeDepthTileReferences;

impl StreamingGpuPools {
    #[cfg(test)]
    pub(in crate::render::sh_streaming) fn upload_compose_words(
        &self,
        queue: &crate::render::uploads::UploadQueue,
        words: &[u32],
    ) {
        let bytes = u32_bytes(words);
        queue.direct_write_buffer(&self.compose_indirection, 0, &bytes);
    }

    #[cfg(test)]
    pub(in crate::render::sh_streaming) fn upload_moments(
        &self,
        uploads: &mut StagedUploads,
        words: &[u32],
        updates: &[(u32, u16, u16)],
        grid: [u32; 3],
        references: &ProbeDepthTileReferences,
    ) -> Result<(), ShResidencyDrainError> {
        for span in pack_moment_upload_spans(words, updates, grid, references)? {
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

    /// Moment texels alone, packed by the caller, in the frame thread's own
    /// upload: a mover's tile-reference rewrite.
    pub(in crate::render::sh_streaming) fn write_frame_texels(
        &self,
        queue: &crate::render::uploads::UploadQueue,
        texels: &[crate::render::sh_streaming::requests::MomentTexel],
        grid: [u32; 3],
    ) -> Result<(), ShResidencyDrainError> {
        for span in stack_moment_texels(texels, grid)? {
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
}
