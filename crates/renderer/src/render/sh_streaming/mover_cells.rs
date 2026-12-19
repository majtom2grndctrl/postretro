//! Per-cell residency of a streamed MoverProbeChannel (id 57) payload.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency, Mover
//! state lighting)
//!
//! Every cluster covering a listed cell carries that cell's id-57 row. Each
//! carrying cluster holds one `(57, cell)` storage reference, as a sparse row
//! does; the first places the cell's payload in the channel's pooled tables
//! and the last frees it. A streamed payload is the same data placed with
//! id 50's cells: residency, never a light- or mover-driven switch.

use postretro_level_format::mover_probe_channel::{MoverHalves, MoverStreamedRow};
use postretro_level_loader::ShChunkVerdict;

use super::install::StagedInstall;
use super::payload::{SparseRowView, parse_sparse_row_views};
use super::*;
use crate::render::mover_channel::{
    ClusterChannelWrites, ClusterSparseRow, ClusterTermRows, MoverChannelResources,
};

/// The storage-reference key family of a pooled channel cell.
pub(super) const MOVER_CHANNEL_ID: u32 = SectionId::MoverProbeChannel as u32;

impl ShResidencyState {
    /// Reference every pooled channel cell `prepared` carries and place the
    /// payloads it brings first, each at its fixed range, plus each whole
    /// direct cell still waiting for its borrowed terms. Runs under the
    /// install journal: a chunk the decode workers' checks refused
    /// (`prepared.verdict`, `chunk_check.rs`) is refused here before any
    /// upload, and rollback releases the references. Placement reads record
    /// headers alone, never a payload byte; the stream thread builds the
    /// cells' words from the same rows. The tables hold the whole payload
    /// from load, so no cell waits on room and nothing grows.
    pub(super) fn stage_mover_channel(
        &mut self,
        journal: &mut InstallJournal,
        gpu: &mut InstallGpu<'_>,
        prepared: &PreparedShCluster,
        staged: &mut StagedInstall,
    ) -> Result<ClusterChannelWrites, ShResidencyDrainError> {
        let cluster_id = prepared.chunk.cluster_id;
        // Nothing to place now. The verdict was checked as the placement
        // opened, and a level that can bring cells later always has one.
        if !gpu.sh.mover_channel.has_streamed_cells() {
            return Ok(ClusterChannelWrites::default());
        }
        let refuse = |error: &dyn std::fmt::Display| refuse_channel_cell(cluster_id, error);
        check_chunk_verdict(prepared)?;
        let channel_rows = match prepared.chunk.mover_channel_rows() {
            Some(block) => postretro_level_format::mover_probe_channel::parse_streamed_rows(block)
                .map_err(|error| refuse(&error))?,
            None => Vec::new(),
        };
        // Every cluster covering a pooled cell carries its id-57 row. A dense
        // row without it would leave the cell's payload unplaced, and the
        // cell would compose ungated with nothing said; refuse the cluster,
        // as a chunk omitting a required dense member is refused.
        let mut dense_cells = staged
            .dense_probes()
            .map(|dense| self.affinity_row_for_dense(dense))
            .collect::<Result<Vec<_>, _>>()?;
        dense_cells.sort_unstable();
        dense_cells.dedup();
        if let Some(cell) = dense_cells.into_iter().find(|&cell| {
            gpu.sh.mover_channel.pools_cell(cell)
                && !channel_rows.iter().any(|row| row.cell == cell)
        }) {
            return Err(refuse(&format!(
                "dense row of affinity cell {cell} arrives without its MoverProbeChannel (id 57) row"
            )));
        }
        let mut first_cells = Vec::new();
        for row in &channel_rows {
            if !gpu.sh.mover_channel.pools_cell(row.cell) {
                continue;
            }
            let key = (MOVER_CHANNEL_ID, row.cell);
            staged.push_sparse_reference(key);
            if self.journal_reference_sparse_row(journal, key)? {
                first_cells.push(row.cell);
                // A newly resident cell recomposes in both passes.
                self.journal_insert_row(journal, RowSet::IndirectDirty, row.cell);
                if self.direct_compose_required {
                    self.journal_insert_row(journal, RowSet::DirectPromotionDirty, row.cell);
                    self.journal_insert_row(journal, RowSet::DirectAnimatedDirty, row.cell);
                }
            }
        }
        // The id-41/45 row headers name the whole direct cells this cluster
        // can complete. Read only when a direct cell can take them.
        let term_rows = if gpu.sh.mover_channel.wants_terms(&first_cells) {
            term_row_views(cluster_id, &prepared.chunk)?
        } else {
            Vec::new()
        };
        let rows = cluster_term_rows(channel_rows, &term_rows, |row: &SparseRowView<'_>| {
            (
                row.row,
                &row.entry_tile_f16_offsets,
                MoverHalves::Encoded(row.tiles),
            )
        });
        gpu.sh
            .mover_channel
            .stage_cluster(&rows, &first_cells)
            .map_err(|error| refuse(&error))
    }

    /// Free every pooled cell whose last carrying cluster left since the
    /// last flush, into `uploads`, which is submitted before any later
    /// install can reuse a freed range. A cell a cluster referenced again
    /// before the flush is live once more and drops from the list, so a late
    /// flush never frees a range a resident cluster's payload occupies.
    pub(super) fn flush_mover_releases(
        &mut self,
        request: &mut super::requests::WordRequest,
        channel: &mut MoverChannelResources,
    ) -> Result<(), ShResidencyDrainError> {
        let resume = self.meter.enter(ShDrainPhase::EvictionPacking);
        self.drop_rereferenced_mover_releases();
        let mut released = Vec::new();
        for cell in std::mem::take(&mut self.released_mover_cells) {
            channel.release_cell(&mut released, cell).map_err(|_| {
                ShResidencyDrainError::GpuCapacity {
                    reason: "mover channel cell release is out of bounds",
                }
            })?;
        }
        request.mover_releases.extend(
            released
                .into_iter()
                .map(|(table, offset)| (super::requests::MoverTable::from_index(table), offset)),
        );
        self.mover_pool_bytes = channel.pool_bytes();
        self.meter.enter(resume);
        Ok(())
    }

    /// Drop each pending release whose cell holds a storage reference again.
    /// Checked at the flush, not when the reference is taken, so an install
    /// that rolls its reference back leaves the release pending.
    pub(super) fn drop_rereferenced_mover_releases(&mut self) {
        let refs = &self.storage_refs;
        self.released_mover_cells
            .retain(|&cell| !refs.holds_sparse_row(&(MOVER_CHANNEL_ID, cell)));
        self.released_mover_cells.sort_unstable();
        self.released_mover_cells.dedup();
    }

    /// Refresh the channel's share of the streamed pool for the snapshot.
    pub(super) fn observe_mover_pool(&mut self, channel: &MoverChannelResources) {
        self.mover_pool_bytes = channel.pool_bytes();
    }
}

/// Each id-41 and id-45 row `chunk` carries, its tiles the chunk's bytes in
/// place: what a gated direct cell borrows its terms from.
pub(super) fn term_row_views(
    cluster_id: u32,
    chunk: &DecodedClusterShPayload,
) -> Result<Vec<(u32, SparseRowView<'_>)>, ShResidencyDrainError> {
    let mut rows = Vec::new();
    for block in chunk.blocks.iter().filter(|block| {
        block.kind == SPARSE_ROWS_BLOCK
            && matches!(block.section_id, DIRECT_DELTA_ID | ANIMATED_DIRECT_DELTA_ID)
    }) {
        for row in parse_sparse_row_views(cluster_id, chunk.block_bytes(block))? {
            rows.push((block.section_id, row));
        }
    }
    Ok(rows)
}

/// The rows the channel reads of one cluster: its id-57 rows and each id-41
/// and id-45 row, `tiles` making each row's tiles the channel's halves.
pub(super) fn cluster_term_rows<'a, T>(
    channel_rows: Vec<MoverStreamedRow<'a>>,
    term_rows: &'a [(u32, T)],
    tiles: impl Fn(&'a T) -> (u32, &'a [u32], MoverHalves<'a>),
) -> ClusterTermRows<'a> {
    let mut rows = ClusterTermRows {
        channel_rows,
        ..ClusterTermRows::default()
    };
    for (section_id, row) in term_rows {
        let (cell, entry_offsets, tiles) = tiles(row);
        let term = ClusterSparseRow {
            cell,
            entry_offsets,
            tiles,
        };
        match *section_id {
            DIRECT_DELTA_ID => rows.static_rows.push(term),
            ANIMATED_DIRECT_DELTA_ID => rows.animated_rows.push(term),
            _ => {}
        }
    }
    rows
}

/// The decode workers' verdict on `prepared`, on a level with streamed id-57
/// cells: a refused chunk is refused as a malformed row always was, and one
/// with no verdict breaks the drain's contract. Placement checks it as it
/// opens, before it holds the placement or evicts anything, and again where
/// the cells are staged.
pub(super) fn check_chunk_verdict(
    prepared: &PreparedShCluster,
) -> Result<(), ShResidencyDrainError> {
    let cluster_id = prepared.chunk.cluster_id;
    match &prepared.verdict {
        ShChunkVerdict::Valid => Ok(()),
        ShChunkVerdict::Refused(reason) => Err(refuse_channel_cell(cluster_id, reason)),
        // Whatever decodes a streamed level's chunks runs the checker the
        // renderer names for it: a chunk without one breaks the contract.
        ShChunkVerdict::Unchecked => Err(ShResidencyDrainError::InvalidBatch(format!(
            "cluster {cluster_id} arrived without the content checks its \
             MoverProbeChannel (id 57) cells need"
        ))),
    }
}

fn refuse_channel_cell(cluster_id: u32, error: &dyn std::fmt::Display) -> ShResidencyDrainError {
    log::error!("[Renderer] streamed cluster {cluster_id}: {error}");
    malformed(
        cluster_id,
        "MoverProbeChannel (id 57) cell is malformed or incomplete",
    )
}

#[cfg(test)]
mod tests {
    use super::super::install_tests::SyntheticMap;
    use super::*;

    /// A pooled cell released and then referenced again before the flush is
    /// live: it leaves the pending list, so the flush cannot free its range.
    /// A cell still unreferenced stays pending, once.
    #[test]
    fn a_cell_referenced_again_before_the_flush_is_not_released() {
        let mut state = SyntheticMap::new([8, 4, 4], [1, 1, 1]).state();
        state.released_mover_cells = vec![5, 3, 5];
        state
            .storage_refs
            .add_sparse_row((MOVER_CHANNEL_ID, 5))
            .unwrap();
        state.drop_rereferenced_mover_releases();
        assert_eq!(state.released_mover_cells, [3]);

        // The re-reference rolled back: the release is pending again.
        state.released_mover_cells.push(5);
        state
            .storage_refs
            .release_sparse_row(&(MOVER_CHANNEL_ID, 5))
            .unwrap();
        state.drop_rereferenced_mover_releases();
        assert_eq!(state.released_mover_cells, [3, 5]);
    }
}
