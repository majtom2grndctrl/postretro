//! Sparse compose row uploads, clears and capacity checks.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency).

use super::*;
use crate::render::sh_streaming::direct_compose::DirectSparseRowUpload;
use crate::render::sh_streaming::{ParsedSparseRow, SparseInstallPlan};

impl StreamingGpuPools {
    pub(in crate::render::sh_streaming) fn sparse_entry_capacity(&self, section_id: u32) -> u32 {
        match section_id {
            27 => self.indirect_compose.entry_capacity(),
            DIRECT_DELTA_SECTION | ANIMATED_DIRECT_DELTA_SECTION => self
                .direct_compose
                .as_ref()
                .and_then(|direct| direct.entry_capacity(section_id))
                .unwrap_or(0),
            _ => 0,
        }
    }

    pub(in crate::render::sh_streaming) fn sparse_tile_f16_capacity(&self, section_id: u32) -> u32 {
        match section_id {
            27 => self.indirect_compose.tile_f16_capacity(),
            DIRECT_DELTA_SECTION | ANIMATED_DIRECT_DELTA_SECTION => self
                .direct_compose
                .as_ref()
                .and_then(|direct| direct.tile_f16_capacity(section_id))
                .unwrap_or(0),
            _ => 0,
        }
    }

    pub(in crate::render::sh_streaming) fn upload_indirect_sparse_rows(
        &mut self,
        uploads: &mut StagedUploads,
        rows: &[&SparseInstallPlan],
    ) -> Result<(), ShResidencyDrainError> {
        self.indirect_compose.upload_sparse_rows(uploads, rows)
    }

    pub(in crate::render::sh_streaming) fn validate_indirect_sparse_row_for_capacity(
        &self,
        entry_start: u32,
        tile_f16_start: u32,
        row: &ParsedSparseRow,
        capacity: (u32, u32),
    ) -> Result<(), ShResidencyDrainError> {
        self.indirect_compose.validate_sparse_row_for_capacity(
            entry_start,
            tile_f16_start,
            row,
            capacity,
        )
    }

    pub(in crate::render::sh_streaming) fn upload_direct_sparse_rows(
        &mut self,
        uploads: &mut StagedUploads,
        section_id: u32,
        rows: &[DirectSparseRowUpload<'_>],
    ) -> Result<(), ShResidencyDrainError> {
        self.direct_compose
            .as_ref()
            .ok_or(ShResidencyDrainError::GpuCapacity {
                reason: "streamed direct sparse upload requested without a direct compose pool",
            })?
            .upload_sparse_rows(uploads, section_id, rows)
    }

    pub(in crate::render::sh_streaming) fn validate_direct_sparse_rows_for_capacity(
        &self,
        section_id: u32,
        rows: &[DirectSparseRowUpload<'_>],
        capacity: (u32, u32),
    ) -> Result<(), ShResidencyDrainError> {
        self.direct_compose
            .as_ref()
            .ok_or(ShResidencyDrainError::GpuCapacity {
                reason: "streamed direct sparse validation requested without a direct compose pool",
            })?
            .validate_sparse_rows_for_capacity(section_id, rows, capacity)
    }

    pub(in crate::render::sh_streaming) fn clear_indirect_sparse_row(
        &self,
        uploads: &mut StagedUploads,
        row: u32,
    ) -> Result<(), ShResidencyDrainError> {
        self.indirect_compose.clear_row_pair(uploads, row)
    }

    pub(in crate::render::sh_streaming) fn clear_all_indirect_sparse_rows(
        &self,
        queue: &crate::render::uploads::UploadQueue,
    ) {
        self.indirect_compose.clear_all_row_pairs(queue);
    }

    pub(in crate::render::sh_streaming) fn clear_direct_sparse_row(
        &self,
        uploads: &mut StagedUploads,
        section_id: u32,
        row: u32,
    ) -> Result<(), ShResidencyDrainError> {
        self.direct_compose
            .as_ref()
            .ok_or(ShResidencyDrainError::GpuCapacity {
                reason: "streamed direct sparse clear requested without a direct compose pool",
            })?
            .clear_sparse_row_pair(uploads, section_id, row)
    }

    pub(in crate::render::sh_streaming) fn clear_all_direct_sparse_rows(
        &self,
        queue: &crate::render::uploads::UploadQueue,
    ) -> Result<(), ShResidencyDrainError> {
        let Some(direct) = self.direct_compose.as_ref() else {
            return Ok(());
        };
        direct.clear_all_row_pairs(queue, DIRECT_DELTA_SECTION)?;
        if self.has_animated_direct_pass {
            direct.clear_all_row_pairs(queue, ANIMATED_DIRECT_DELTA_SECTION)?;
        }
        Ok(())
    }
}
