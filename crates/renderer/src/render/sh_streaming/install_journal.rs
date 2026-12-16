//! Undo journal for one in-flight cluster install.
//!
//! An install mutates the residency mirrors in place and records the exact
//! inverse of each mutation. A failed install replays those inverses
//! newest-first, so rollback costs time proportional to the work the install
//! did, never to the map or to how much of it is resident. A successful
//! install drops the journal.

use super::allocator::{AllocationUndo, SparseInstallUndo};
use super::*;

#[derive(Debug)]
enum Undo {
    DenseAllocation(AllocationUndo),
    NodeSlot(StoredNode),
    NodeRef(StoredNode),
    WordRef(u32),
    SparseRowRef((u32, u32)),
    ComposeWord {
        dense: u32,
        previous: u32,
    },
    DirtyRow((u32, u32)),
    RowInserted {
        set: RowSet,
        row: u32,
    },
    RowRef {
        table: RowRefTable,
        row: u32,
        count: u32,
    },
    SparseRow {
        section_id: u32,
        undo: SparseInstallUndo,
    },
}

#[derive(Debug, Default)]
pub(super) struct InstallJournal {
    undo: Vec<Undo>,
    /// Every dirty mark the install made, new or not: its landing marks
    /// them again (`land_install`).
    dirty: Vec<(RowSet, u32)>,
    dirty_keys: Vec<(u32, u32)>,
}

/// An install's dirty marks: row-set rows, and `(section, row)` keys.
pub(super) type DirtyMarks = (Vec<(RowSet, u32)>, Vec<(u32, u32)>);

impl InstallJournal {
    /// The install's dirty marks, for its landing.
    pub(super) fn take_dirty_marks(&mut self) -> DirtyMarks {
        (
            std::mem::take(&mut self.dirty),
            std::mem::take(&mut self.dirty_keys),
        )
    }
}

impl ShResidencyState {
    /// Reference `node`, allocating its dense range if nothing holds it yet.
    /// Returns whether this install is the node's first writer.
    pub(super) fn journal_reference_node(
        &mut self,
        journal: &mut InstallJournal,
        node: StoredNode,
        tile_count: u32,
    ) -> Result<bool, ShResidencyDrainError> {
        let first_writer = !self.node_slots.contains_key(&node);
        if first_writer {
            let (range, undo) = self.dense_slots.allocate_undoable(tile_count)?;
            journal.undo.push(Undo::DenseAllocation(undo));
            self.node_slots.insert(node, range);
            journal.undo.push(Undo::NodeSlot(node));
        }
        self.storage_refs.add_node(node)?;
        journal.undo.push(Undo::NodeRef(node));
        Ok(first_writer)
    }

    /// Reference `dense`'s probe word. Returns whether this install is its
    /// first writer.
    pub(super) fn journal_reference_word(
        &mut self,
        journal: &mut InstallJournal,
        dense: u32,
    ) -> Result<bool, ShResidencyDrainError> {
        let first_writer = self.storage_refs.add_word(dense)?;
        journal.undo.push(Undo::WordRef(dense));
        Ok(first_writer)
    }

    /// Reference a sparse row. Returns whether this install is its first
    /// writer.
    pub(super) fn journal_reference_sparse_row(
        &mut self,
        journal: &mut InstallJournal,
        key: (u32, u32),
    ) -> Result<bool, ShResidencyDrainError> {
        let first_writer = self.storage_refs.add_sparse_row(key)?;
        journal.undo.push(Undo::SparseRowRef(key));
        Ok(first_writer)
    }

    pub(super) fn journal_compose_word(
        &mut self,
        journal: &mut InstallJournal,
        dense: u32,
        word: u32,
    ) -> Result<(), ShResidencyDrainError> {
        let destination = self
            .compose_words
            .get_mut(dense as usize)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        let previous = std::mem::replace(destination, word);
        journal.undo.push(Undo::ComposeWord { dense, previous });
        Ok(())
    }

    pub(super) fn journal_dirty_row(
        &mut self,
        journal: &mut InstallJournal,
        section_id: u32,
        row: u32,
    ) {
        journal.dirty_keys.push((section_id, row));
        if self.dirty_rows.insert((section_id, row)) {
            journal.undo.push(Undo::DirtyRow((section_id, row)));
        }
    }

    pub(super) fn journal_insert_row(
        &mut self,
        journal: &mut InstallJournal,
        set: RowSet,
        row: u32,
    ) {
        if matches!(
            set,
            RowSet::IndirectDirty | RowSet::DirectPromotionDirty | RowSet::DirectAnimatedDirty
        ) {
            journal.dirty.push((set, row));
        }
        if self.row_set_insert(set, row) {
            journal.undo.push(Undo::RowInserted { set, row });
        }
    }

    /// Count `count` more contributors to `row` and keep the resident unions
    /// that table feeds in step, without rebuilding them.
    pub(super) fn journal_add_row_refs(
        &mut self,
        journal: &mut InstallJournal,
        table: RowRefTable,
        row: u32,
        count: u32,
    ) -> Result<(), ShResidencyDrainError> {
        let refs = self.row_ref_table_mut(table);
        let joins = !refs.contains_key(&row);
        increment_row_ref(refs, row, count)?;
        journal.undo.push(Undo::RowRef { table, row, count });
        if joins {
            self.compose_membership_touched.push(row);
        }
        for &set in table.resident_sets() {
            self.journal_insert_row(journal, set, row);
        }
        Ok(())
    }

    pub(super) fn journal_install_sparse_row(
        &mut self,
        journal: &mut InstallJournal,
        section_id: u32,
        row: u32,
        entries: u32,
        tile_f16: u32,
    ) -> Result<(PoolRange, PoolRange), ShResidencyDrainError> {
        let pool = self.sparse_pools.get_mut(&section_id).ok_or(
            ShResidencyDrainError::MalformedChunk {
                cluster_id: 0,
                reason: "sparse source disappeared during install",
            },
        )?;
        let (entry_range, tile_range, undo) = pool.install_undoable(row, entries, tile_f16)?;
        journal.undo.push(Undo::SparseRow { section_id, undo });
        Ok((entry_range, tile_range))
    }

    /// Restore every mirror the journal touched to its pre-install value.
    pub(super) fn roll_back(&mut self, journal: InstallJournal) {
        for undo in journal.undo.into_iter().rev() {
            match undo {
                Undo::DenseAllocation(undo) => self.dense_slots.undo_allocation(undo),
                Undo::NodeSlot(node) => {
                    self.node_slots.remove(&node);
                }
                Undo::NodeRef(node) => {
                    self.storage_refs
                        .release_node(&node)
                        .expect("an install journal only releases node refs it added");
                }
                Undo::WordRef(dense) => {
                    self.storage_refs
                        .release_word(dense)
                        .expect("an install journal only releases word refs it added");
                }
                Undo::SparseRowRef(key) => {
                    self.storage_refs
                        .release_sparse_row(&key)
                        .expect("an install journal only releases row refs it added");
                }
                Undo::ComposeWord { dense, previous } => {
                    self.compose_words[dense as usize] = previous;
                }
                Undo::DirtyRow(key) => {
                    self.dirty_rows.remove(&key);
                }
                Undo::RowInserted { set, row } => {
                    self.row_set_remove(set, row);
                }
                Undo::RowRef { table, row, count } => {
                    let refs = self.row_ref_table_mut(table);
                    decrement_row_ref(refs, row, count)
                        .expect("an install journal only releases row refs it added");
                    if !refs.contains_key(&row) {
                        self.compose_membership_touched.push(row);
                    }
                }
                Undo::SparseRow { section_id, undo } => self
                    .sparse_pools
                    .get_mut(&section_id)
                    .expect("an install journal only names pools it allocated from")
                    .undo_install(undo),
            }
        }
    }
}
