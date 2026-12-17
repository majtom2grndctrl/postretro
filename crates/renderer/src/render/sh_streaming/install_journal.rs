//! Undo journal for one in-flight cluster install, and the compose effects
//! its landing applies.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency, Write stream)
//!
//! Placement mutates the storage mirrors in place (references, allocations,
//! compose words) and records the exact inverse of each mutation, one entry
//! per run of probe words rather than per word. A failed placement replays
//! those inverses newest-first, so rollback costs time proportional to the
//! work the install did, never to the map or to how much of it is resident. What compose reads (row references, resident and dirty
//! rows) placement only records: the install's landing applies it, so no
//! compose plan names an install whose writes are still out, and a rollback
//! never touches a mark a landing made.

use super::allocator::{AllocationUndo, SparseInstallUndo};
use super::*;

/// One mutation's inverse. Kept small: large records live beside the list
/// (`InstallJournal`), so a run of probe words costs one short entry.
#[derive(Debug, Clone, Copy)]
enum Undo {
    /// A dense allocation: the top of `InstallJournal::dense`.
    DenseAllocation,
    /// A node ordinal's live range set.
    NodeSlot(u32),
    NodeRef(u32),
    /// One reference added on each of `len` words from `start`, and the
    /// compose words of the last `firsts` runs on the journal's stack of
    /// first-written runs overwritten, their old values the tail of its
    /// `previous`.
    WordRun {
        start: u32,
        len: u32,
        firsts: u32,
    },
    SparseRowRef((u32, u32)),
    /// A sparse row's allocation: the top of `InstallJournal::sparse`.
    SparseRow,
    /// The per-word placement's entries (`placement_reference.rs`).
    #[cfg(test)]
    WordRef(u32),
    #[cfg(test)]
    ComposeWord {
        dense: u32,
        previous: u32,
    },
}

/// A dense allocation, its range, and its allocator's release epoch then.
#[derive(Debug)]
struct DenseUndo {
    undo: AllocationUndo,
    range: PoolRange,
    epoch: u64,
}

/// A sparse row's allocation, its ranges and its pools' epochs then.
#[derive(Debug)]
struct SparseUndo {
    section_id: u32,
    undo: SparseInstallUndo,
    ranges: (PoolRange, PoolRange),
    epochs: (u64, u64),
}

#[derive(Debug, Default)]
pub(super) struct InstallJournal {
    undo: Vec<Undo>,
    dense: Vec<DenseUndo>,
    sparse: Vec<SparseUndo>,
    /// Every first-written run of probe words, in write order: a stack the
    /// rollback pops.
    firsts: Vec<(u32, u32)>,
    /// The compose words those runs overwrote, run after run.
    previous: Vec<u32>,
    effects: ComposeEffects,
}

/// What an install changes for compose, applied at its landing
/// (`land_install`): rows it references by table, rows it marks dirty, and
/// `(section, row)` keys it marks dirty. Counted in rows, never bytes.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct ComposeEffects {
    pub(super) row_refs: Vec<(RowRefTable, u32, u32)>,
    pub(super) dirty: Vec<(RowSet, u32)>,
    pub(super) dirty_keys: Vec<(u32, u32)>,
}

impl InstallJournal {
    /// The last `count` first-written runs, ascending within their run.
    pub(super) fn last_firsts(&self, count: usize) -> &[(u32, u32)] {
        &self.firsts[self.firsts.len() - count..]
    }

    /// The install's compose effects, for its landing.
    pub(super) fn take_compose_effects(&mut self) -> ComposeEffects {
        std::mem::take(&mut self.effects)
    }
}

impl ShResidencyState {
    /// Reference node ordinal `node`, allocating its dense range if nothing
    /// holds it yet. Returns whether this install is the node's first writer.
    pub(super) fn journal_reference_node(
        &mut self,
        journal: &mut InstallJournal,
        node: u32,
        tile_count: u32,
    ) -> Result<bool, ShResidencyDrainError> {
        let first_writer = !self.node_slots.contains(node);
        if first_writer {
            let epoch = self.dense_slots.epoch();
            let (range, undo) = self.dense_slots.allocate_undoable(tile_count)?;
            journal.undo.push(Undo::DenseAllocation);
            journal.dense.push(DenseUndo { undo, range, epoch });
            self.node_slots.insert(node, range);
            journal.undo.push(Undo::NodeSlot(node));
        }
        self.storage_refs.add_node(node)?;
        journal.undo.push(Undo::NodeRef(node));
        Ok(first_writer)
    }

    /// Reference each of the `len` probe words from `start`, and write
    /// `word(dense)` over each this install writes first, keeping what it
    /// replaces: one journal entry, with a reference pass over the run and a
    /// write pass over its first-written words. Returns how many
    /// first-written runs it found ([`InstallJournal::last_firsts`]).
    pub(super) fn journal_word_run(
        &mut self,
        journal: &mut InstallJournal,
        start: u32,
        len: u32,
        word: impl Fn(u32) -> u32,
    ) -> Result<usize, ShResidencyDrainError> {
        let before = journal.firsts.len();
        self.storage_refs
            .add_word_run(start, len, &mut journal.firsts)?;
        for &(first, end) in &journal.firsts[before..] {
            // Inside the run the references just took, so inside the mirror.
            let words = &mut self.compose_words[first as usize..end as usize];
            journal.previous.extend_from_slice(words);
            for (dense, slot) in (first..end).zip(words) {
                *slot = word(dense);
            }
        }
        let firsts = journal.firsts.len() - before;
        journal.undo.push(Undo::WordRun {
            start,
            len,
            firsts: firsts as u32,
        });
        Ok(firsts)
    }

    /// Reference `dense`'s probe word. Returns whether this install is its
    /// first writer.
    #[cfg(test)]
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

    #[cfg(test)]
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

    /// Mark `(section_id, row)` dirty at the install's landing.
    pub(super) fn journal_dirty_row(
        &mut self,
        journal: &mut InstallJournal,
        section_id: u32,
        row: u32,
    ) {
        journal.effects.dirty_keys.push((section_id, row));
    }

    /// Mark `row` dirty in `set` at the install's landing.
    pub(super) fn journal_insert_row(
        &mut self,
        journal: &mut InstallJournal,
        set: RowSet,
        row: u32,
    ) {
        journal.effects.dirty.push((set, row));
    }

    /// Count `count` more contributors to `row` in `table` at the install's
    /// landing, with the resident unions that table feeds.
    pub(super) fn journal_add_row_refs(
        &mut self,
        journal: &mut InstallJournal,
        table: RowRefTable,
        row: u32,
        count: u32,
    ) -> Result<(), ShResidencyDrainError> {
        journal.effects.row_refs.push((table, row, count));
        Ok(())
    }

    /// Apply a landed install's compose effects: its row references join
    /// their tables and resident unions, without rebuilding them, and its
    /// dirty marks are set.
    pub(super) fn apply_compose_effects(
        &mut self,
        effects: ComposeEffects,
    ) -> Result<(), ShResidencyDrainError> {
        for (table, row, count) in effects.row_refs {
            let joins = self.row_ref_table_mut(table).add(row, count)?;
            if joins {
                self.compose_membership_touched.push(row);
            }
            for &set in table.resident_sets() {
                self.row_set_insert(set, row);
            }
        }
        for (set, row) in effects.dirty {
            self.row_set_insert(set, row);
        }
        self.dirty_rows.extend(effects.dirty_keys);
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
        let epochs = (pool.entries.epoch(), pool.tiles.epoch());
        let (entry_range, tile_range, undo) = pool.install_undoable(row, entries, tile_f16)?;
        journal.undo.push(Undo::SparseRow);
        journal.sparse.push(SparseUndo {
            section_id,
            undo,
            ranges: (entry_range, tile_range),
            epochs,
        });
        Ok((entry_range, tile_range))
    }

    /// Restore every mirror the journal touched to its pre-install value.
    /// A placement open across drains may meet evictions between its
    /// allocations and this: an allocation whose allocator has released a
    /// range since cannot be undone exactly, so its range goes back as a
    /// return instead, counting no release (`FirstFitRanges::return_range`).
    pub(super) fn roll_back(&mut self, journal: InstallJournal) {
        let InstallJournal {
            undo,
            mut dense,
            mut sparse,
            mut firsts,
            mut previous,
            effects: _,
        } = journal;
        for undo in undo.into_iter().rev() {
            match undo {
                Undo::DenseAllocation => {
                    let DenseUndo { undo, range, epoch } =
                        dense.pop().expect("a dense undo per allocation");
                    if self.dense_slots.epoch() == epoch {
                        self.dense_slots.undo_allocation(undo);
                    } else {
                        self.dense_slots
                            .return_range(range)
                            .expect("an install journal returns only ranges it took");
                    }
                }
                Undo::NodeSlot(node) => {
                    self.node_slots.remove(node);
                }
                Undo::NodeRef(node) => {
                    self.storage_refs
                        .release_node(node)
                        .expect("an install journal only releases node refs it added");
                }
                Undo::WordRun {
                    start,
                    len,
                    firsts: count,
                } => {
                    for _ in 0..count {
                        let (first, end) = firsts.pop().expect("a first run per write");
                        let at = previous.len() - (end - first) as usize;
                        self.compose_words[first as usize..end as usize]
                            .copy_from_slice(&previous[at..]);
                        previous.truncate(at);
                    }
                    self.storage_refs
                        .unref_word_run(start, len)
                        .expect("an install journal only releases word refs it added");
                }
                #[cfg(test)]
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
                #[cfg(test)]
                Undo::ComposeWord { dense, previous } => {
                    self.compose_words[dense as usize] = previous;
                }
                Undo::SparseRow => {
                    let SparseUndo {
                        section_id,
                        undo,
                        ranges,
                        epochs,
                    } = sparse.pop().expect("a sparse undo per row");
                    self.sparse_pools
                        .get_mut(&section_id)
                        .expect("an install journal only names pools it allocated from")
                        .undo_install_since(undo, ranges, epochs);
                }
            }
        }
    }
}
