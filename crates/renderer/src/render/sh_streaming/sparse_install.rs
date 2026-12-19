//! Sparse-row reference planning.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency)

use super::payload::SparseRowHeader;
use super::*;

impl ShResidencyState {
    /// Reference one row of an already-validated chunk and allocate it if
    /// this install writes it first. Returns the row to upload; a row already
    /// live keeps its one copy (`None`). The install journal restores every
    /// CPU mirror if a later step refuses; no queue write has started.
    pub(super) fn allocate_sparse_row(
        &mut self,
        journal: &mut InstallJournal,
        cluster_id: u32,
        section_id: u32,
        header: SparseRowHeader,
    ) -> Result<Option<SparseInstallPlan>, ShResidencyDrainError> {
        if !self.sparse_pools.contains_key(&section_id) {
            return Err(malformed(
                cluster_id,
                "sparse source disappeared during install",
            ));
        }
        if !self.journal_reference_sparse_row(journal, (section_id, header.row))? {
            return Ok(None);
        }
        let (entries, tiles) = self
            .journal_install_sparse_row(
                journal,
                section_id,
                header.row,
                header.entry_count,
                header.tile_f16_count,
            )
            .map_err(|_| malformed(cluster_id, "sparse row cannot allocate pool range"))?;
        let row = header.row;
        self.journal_dirty_row(journal, section_id, row);
        match section_id {
            INDIRECT_DELTA_ID => {
                self.journal_insert_row(journal, RowSet::IndirectDirty, row);
                self.journal_add_row_refs(journal, RowRefTable::IndirectDelta, row, 1)?;
            }
            DIRECT_DELTA_ID => {
                self.journal_insert_row(journal, RowSet::DirectPromotionDirty, row);
                // Pass B samples Pass A's result, so an id-41 change must
                // dirty both unions when id-45 is present.
                self.journal_insert_row(journal, RowSet::DirectAnimatedDirty, row);
                self.journal_add_row_refs(journal, RowRefTable::DirectPromotion, row, 1)?;
            }
            ANIMATED_DIRECT_DELTA_ID => {
                self.journal_insert_row(journal, RowSet::DirectAnimatedDirty, row);
                self.journal_add_row_refs(journal, RowRefTable::DirectAnimated, row, 1)?;
            }
            _ => unreachable!("placement validates streamed families"),
        }
        Ok(Some(SparseInstallPlan {
            section_id,
            header,
            entries,
            tiles,
        }))
    }
}
