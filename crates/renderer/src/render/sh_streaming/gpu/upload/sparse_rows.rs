//! Sparse compose row uploads, clears and capacity checks.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency).

use super::*;
use crate::render::sh_streaming::direct_compose::DirectRowPlacement;
use crate::render::sh_streaming::payload::SparseRowHeader;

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

    /// The id-27 family's row targets, for an install's stream-thread build.
    pub(in crate::render::sh_streaming) fn indirect_sparse_targets(
        &self,
    ) -> Result<super::super::indirect::IndirectSparseTargets, ShResidencyDrainError> {
        self.indirect_compose.sparse_targets()
    }

    pub(in crate::render::sh_streaming) fn validate_indirect_sparse_row_for_capacity(
        &self,
        entry_start: u32,
        tile_f16_start: u32,
        row: SparseRowHeader,
        capacity: (u32, u32),
    ) -> Result<(), ShResidencyDrainError> {
        self.indirect_compose.validate_sparse_row_for_capacity(
            entry_start,
            tile_f16_start,
            row,
            capacity,
        )
    }

    /// A direct family's row targets, for an install's stream-thread build;
    /// `None` when the level composes no such family.
    pub(in crate::render::sh_streaming) fn direct_sparse_targets(
        &self,
        section_id: u32,
    ) -> Option<crate::render::sh_streaming::direct_compose::DirectSparseTargets> {
        self.direct_compose
            .as_ref()
            .and_then(|direct| direct.sparse_targets(section_id))
    }

    pub(in crate::render::sh_streaming) fn validate_direct_sparse_rows_for_capacity(
        &self,
        section_id: u32,
        rows: &[DirectRowPlacement],
        capacity: (u32, u32),
    ) -> Result<(), ShResidencyDrainError> {
        self.direct_compose
            .as_ref()
            .ok_or(ShResidencyDrainError::GpuCapacity {
                reason: "streamed direct sparse validation requested without a direct compose pool",
            })?
            .validate_sparse_rows_for_capacity(section_id, rows, capacity)
    }

    /// The row-pair buffer a clear of `(section_id, row)` writes, once the
    /// row is checked against it: what an eviction's request names.
    pub(in crate::render::sh_streaming) fn row_pair_target(
        &self,
        section_id: u32,
        row: u32,
    ) -> Result<&crate::render::GpuBuffer, ShResidencyDrainError> {
        if section_id == 27 {
            return self.indirect_compose.row_pair_target(row);
        }
        self.direct_compose
            .as_ref()
            .ok_or(ShResidencyDrainError::GpuCapacity {
                reason: "streamed direct sparse clear requested without a direct compose pool",
            })?
            .sparse_row_pair_target(section_id, row)
    }

    #[cfg(test)]
    pub(in crate::render::sh_streaming) fn clear_all_indirect_sparse_rows(
        &self,
        queue: &crate::render::uploads::UploadQueue,
    ) {
        self.indirect_compose.clear_all_row_pairs(queue);
    }

    #[cfg(test)]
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
