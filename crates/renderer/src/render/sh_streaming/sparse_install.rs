//! Sparse-row reference planning.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency)

use super::payload::SparseRowHeader;
use super::*;

impl ShResidencyState {
    /// Every sparse row the chunk names, each with its light list and tiles:
    /// the mover channel's borrowed terms.
    pub(super) fn collect_sparse_rows(
        &self,
        cluster_id: u32,
        chunk: &DecodedClusterShPayload,
    ) -> Result<Vec<(u32, ParsedSparseRow)>, ShResidencyDrainError> {
        self.collect_sparse_block_rows(cluster_id, chunk, parse_sparse_rows)
    }

    fn collect_sparse_block_rows(
        &self,
        cluster_id: u32,
        chunk: &DecodedClusterShPayload,
        parse: fn(u32, &[u8]) -> Result<Vec<ParsedSparseRow>, ShResidencyDrainError>,
    ) -> Result<Vec<(u32, ParsedSparseRow)>, ShResidencyDrainError> {
        let mut collected = Vec::new();
        let mut seen = BTreeSet::new();
        for block in chunk
            .blocks
            .iter()
            .filter(|block| block.kind == SPARSE_ROWS_BLOCK)
        {
            if !matches!(
                block.section_id,
                INDIRECT_DELTA_ID | DIRECT_DELTA_ID | ANIMATED_DIRECT_DELTA_ID
            ) {
                return Err(malformed(
                    cluster_id,
                    "chunk carries an unsupported sparse source",
                ));
            }
            if !self.sparse_pools.contains_key(&block.section_id) {
                return Err(malformed(
                    cluster_id,
                    "chunk carries an absent sparse source",
                ));
            }
            for row in parse(cluster_id, chunk.block_bytes(block))? {
                if !seen.insert((block.section_id, row.row)) {
                    return Err(malformed(cluster_id, "chunk repeats a sparse row"));
                }
                collected.push((block.section_id, row));
            }
        }
        Ok(collected)
    }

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
