//! A replacement clear's fresh CPU session: every residency mirror a clear
//! returns to its post-load state, built off the frame thread and swapped
//! in whole. Its mirrors are sized by the level (probes, nodes, rows), so
//! building them, or dropping the old ones, grows with the level: the
//! stream thread does both, in order with the clear's requests, and the
//! frame thread only swaps the fields over, a fixed number of moves.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool, Session clear)

use super::*;

/// What sizes a fresh session: plain counts, sent to the thread that builds
/// it.
#[derive(Debug, Clone)]
pub(super) struct SessionSizes {
    probes: usize,
    nodes: usize,
    row_capacity: usize,
    /// Each sparse family's rows.
    sparse_rows: Vec<(u32, usize)>,
}

/// The session mirrors a clear resets, as one value: built fresh, or the old
/// session's, retired to be dropped off the frame thread.
pub(super) struct SessionMirrors {
    node_slots: Held<NodeSlots>,
    storage_refs: Held<StorageRefs>,
    dense_slots: Held<FirstFitRanges>,
    sparse_pools: Held<BTreeMap<u32, SparsePool>>,
    installed: BTreeMap<u32, InstalledCluster>,
    sampleable: BTreeSet<u32>,
    pending_promotion: BTreeSet<u32>,
    pending_depth_tile_texels: BTreeSet<u32>,
    dirty_rows: BTreeSet<(u32, u32)>,
    indirect_dirty_rows: BTreeSet<u32>,
    indirect_resident_rows: RowBitSet,
    indirect_base_row_refs: RowRefCounts,
    indirect_delta_row_refs: RowRefCounts,
    direct_promotion_dirty_rows: BTreeSet<u32>,
    direct_animated_dirty_rows: BTreeSet<u32>,
    direct_promotion_resident_rows: RowBitSet,
    direct_animated_resident_rows: RowBitSet,
    direct_base_row_refs: RowRefCounts,
    direct_promotion_row_refs: RowRefCounts,
    direct_animated_row_refs: RowRefCounts,
    released_mover_cells: Vec<u32>,
    compose_planner: StreamedComposePlanner,
    compose_membership_touched: RowQueue,
    /// The thread that built it, or swapped it out (tests: proof the fresh
    /// one was not built on the frame's).
    #[cfg(test)]
    pub(super) built_on: std::thread::ThreadId,
}

impl SessionMirrors {
    /// Every mirror as the load leaves it.
    pub(super) fn fresh(sizes: &SessionSizes) -> Self {
        let rows = sizes.row_capacity;
        Self {
            node_slots: Held::new(NodeSlots::with_nodes(sizes.nodes)),
            storage_refs: Held::new(StorageRefs::with_counts(sizes.probes, sizes.nodes)),
            dense_slots: Held::new(FirstFitRanges::default()),
            sparse_pools: Held::new(
                sizes
                    .sparse_rows
                    .iter()
                    .map(|&(family, rows)| (family, SparsePool::new(rows)))
                    .collect(),
            ),
            installed: BTreeMap::new(),
            sampleable: BTreeSet::new(),
            pending_promotion: BTreeSet::new(),
            pending_depth_tile_texels: BTreeSet::new(),
            dirty_rows: BTreeSet::new(),
            indirect_dirty_rows: BTreeSet::new(),
            indirect_resident_rows: RowBitSet::with_row_capacity(rows),
            indirect_base_row_refs: RowRefCounts::default(),
            indirect_delta_row_refs: RowRefCounts::default(),
            direct_promotion_dirty_rows: BTreeSet::new(),
            direct_animated_dirty_rows: BTreeSet::new(),
            direct_promotion_resident_rows: RowBitSet::with_row_capacity(rows),
            direct_animated_resident_rows: RowBitSet::with_row_capacity(rows),
            direct_base_row_refs: RowRefCounts::default(),
            direct_promotion_row_refs: RowRefCounts::default(),
            direct_animated_row_refs: RowRefCounts::default(),
            released_mover_cells: Vec::new(),
            compose_planner: StreamedComposePlanner::with_row_capacity(rows),
            compose_membership_touched: RowQueue::with_row_capacity(rows),
            #[cfg(test)]
            built_on: std::thread::current().id(),
        }
    }
}

impl ShResidencyState {
    /// What a fresh session of this level is sized by.
    pub(super) fn session_sizes(&self) -> SessionSizes {
        SessionSizes {
            probes: self.compose_words.len(),
            nodes: self.node_index.len(),
            row_capacity: self.indirect_resident_rows.row_capacity(),
            sparse_rows: self
                .sparse_pools
                .iter()
                .map(|(&family, pool)| (family, pool.row_pairs.len()))
                .collect(),
        }
    }

    /// Swap `fresh` in for the session's mirrors, field by field, returning
    /// the old ones to be dropped off the frame thread.
    pub(super) fn swap_in_mirrors(&mut self, fresh: SessionMirrors) -> SessionMirrors {
        use std::mem::replace;
        SessionMirrors {
            node_slots: replace(&mut self.node_slots, fresh.node_slots),
            storage_refs: replace(&mut self.storage_refs, fresh.storage_refs),
            dense_slots: replace(&mut self.dense_slots, fresh.dense_slots),
            sparse_pools: replace(&mut self.sparse_pools, fresh.sparse_pools),
            installed: replace(&mut self.installed, fresh.installed),
            sampleable: replace(&mut self.sampleable, fresh.sampleable),
            pending_promotion: replace(&mut self.pending_promotion, fresh.pending_promotion),
            pending_depth_tile_texels: replace(
                &mut self.pending_depth_tile_texels,
                fresh.pending_depth_tile_texels,
            ),
            dirty_rows: replace(&mut self.dirty_rows, fresh.dirty_rows),
            indirect_dirty_rows: replace(&mut self.indirect_dirty_rows, fresh.indirect_dirty_rows),
            indirect_resident_rows: replace(
                &mut self.indirect_resident_rows,
                fresh.indirect_resident_rows,
            ),
            indirect_base_row_refs: replace(
                &mut self.indirect_base_row_refs,
                fresh.indirect_base_row_refs,
            ),
            indirect_delta_row_refs: replace(
                &mut self.indirect_delta_row_refs,
                fresh.indirect_delta_row_refs,
            ),
            direct_promotion_dirty_rows: replace(
                &mut self.direct_promotion_dirty_rows,
                fresh.direct_promotion_dirty_rows,
            ),
            direct_animated_dirty_rows: replace(
                &mut self.direct_animated_dirty_rows,
                fresh.direct_animated_dirty_rows,
            ),
            direct_promotion_resident_rows: replace(
                &mut self.direct_promotion_resident_rows,
                fresh.direct_promotion_resident_rows,
            ),
            direct_animated_resident_rows: replace(
                &mut self.direct_animated_resident_rows,
                fresh.direct_animated_resident_rows,
            ),
            direct_base_row_refs: replace(
                &mut self.direct_base_row_refs,
                fresh.direct_base_row_refs,
            ),
            direct_promotion_row_refs: replace(
                &mut self.direct_promotion_row_refs,
                fresh.direct_promotion_row_refs,
            ),
            direct_animated_row_refs: replace(
                &mut self.direct_animated_row_refs,
                fresh.direct_animated_row_refs,
            ),
            released_mover_cells: replace(
                &mut self.released_mover_cells,
                fresh.released_mover_cells,
            ),
            compose_planner: replace(&mut self.compose_planner, fresh.compose_planner),
            compose_membership_touched: replace(
                &mut self.compose_membership_touched,
                fresh.compose_membership_touched,
            ),
            #[cfg(test)]
            built_on: std::thread::current().id(),
        }
    }
}
