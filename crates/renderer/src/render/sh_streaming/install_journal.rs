//! Undo journal for one in-flight cluster install, and the compose effects
//! its landing applies.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency, Write stream)
//!
//! Placement mutates the storage mirrors in place (references, allocations,
//! compose words) and records the exact inverse of each mutation, one entry
//! per run of probe words rather than per word. A failed or abandoned
//! placement replays those inverses newest-first, so rollback costs time
//! proportional to the work the install did, never to the map or to how much
//! of it is resident; and it runs under the drain's placement limit, a
//! record at a time, resuming next drain where a limit stopped it
//! (`roll_back_within`). What compose reads (row references, resident and
//! dirty rows) placement only records: the install's landing applies it, so no
//! compose plan names an install whose writes are still out, and a rollback
//! never touches a mark a landing made.
//!
//! A placement open across drains can outlive a resident it shares storage
//! with: that resident's departure releases its references but frees nothing
//! the placement still references. An undo that then takes such a reference
//! to zero performs the release the departure skipped (`roll_back_within`): the
//! node's range, the words and the sparse row free, and their zeros join the
//! request the caller sends before any later install can reuse them.

use super::allocator::{AllocationUndo, SparseInstallUndo};
use super::drain_limits::LimitedStep;
use super::eviction_split::SplitLap;
use super::requests::WordRequest;
use super::*;

/// One mutation's inverse. Kept small: large records live beside the list
/// (`InstallJournal`), so a run of probe words costs one short entry.
#[derive(Debug, Clone, Copy)]
enum Undo {
    /// A dense allocation: the top of `InstallJournal::dense`.
    DenseAllocation,
    /// A node ordinal's live range set.
    NodeSlot(u32),
    /// A node reference; `first` when no other cluster held one.
    NodeRef { node: u32, first: bool },
    /// One reference added on each of `len` words from `start`, and the
    /// compose words of the last `firsts` runs on the journal's stack of
    /// first-written runs overwritten, their old values the tail of its
    /// `previous`. The moment pairs of the run's other words, those another
    /// cluster held, are the tail of its `shared_moments`.
    WordRun { start: u32, len: u32, firsts: u32 },
    /// A sparse row reference; `first` when this install took the row's
    /// first.
    SparseRowRef { key: (u32, u32), first: bool },
    /// A sparse row's allocation: the top of `InstallJournal::sparse`.
    SparseRow,
    /// The per-word placement's entries (`placement_reference.rs`).
    #[cfg(test)]
    WordRef {
        dense: u32,
        first: bool,
        moment: (u16, u16),
    },
    #[cfg(test)]
    ComposeWord { dense: u32, previous: u32 },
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
    /// The moment pairs of every word a run referenced that another cluster
    /// already held, run after run: what an undo's release of one stages.
    shared_moments: Vec<(u16, u16)>,
    effects: ComposeEffects,
}

/// How far one call's rollback got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RollBack {
    /// The journal is empty: every mirror it touched is restored.
    pub(super) done: bool,
    /// It freed storage a departed resident shared with it.
    pub(super) freed: bool,
}

/// What an undo released whose freeing a departure skipped: storage this
/// install shared with a cluster that has left since.
#[derive(Debug, Default)]
struct Orphans {
    /// Half-open runs of probe words, and their moment pairs run after run.
    words: Vec<(u32, u32)>,
    moments: Vec<(u16, u16)>,
    node_ranges: Vec<PoolRange>,
    sparse_rows: Vec<(u32, u32)>,
}

impl Orphans {
    fn is_empty(&self) -> bool {
        self.words.is_empty() && self.node_ranges.is_empty() && self.sparse_rows.is_empty()
    }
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
    /// Every mutation is undone, or none was made.
    pub(super) fn is_empty(&self) -> bool {
        self.undo.is_empty()
    }

    /// Every node ordinal it references: its words, and the slots its upload
    /// was planned at, name the node's range as it stands.
    pub(super) fn named_nodes(&self) -> impl Iterator<Item = u32> + '_ {
        self.undo.iter().filter_map(|undo| match undo {
            Undo::NodeRef { node, .. } => Some(*node),
            _ => None,
        })
    }

    /// Every sparse row it references, by family.
    pub(super) fn named_rows(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.undo.iter().filter_map(|undo| match undo {
            Undo::SparseRowRef { key, .. } => Some(*key),
            _ => None,
        })
    }

    /// Every range it allocated ends by `cap`.
    pub(super) fn ends_within(&self, cap: &super::pool_demand::PoolCap) -> bool {
        self.dense
            .iter()
            .all(|undo| undo.range.end() <= cap.dense_slots)
            && self
                .sparse
                .iter()
                .all(|undo| cap.holds_row(undo.section_id, undo.ranges))
    }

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
        // First by count, not by slot: a slot no reference holds is not
        // another cluster's to have left.
        let first = self.storage_refs.add_node(node)?;
        journal.undo.push(Undo::NodeRef { node, first });
        Ok(first_writer)
    }

    /// Reference each of the `len` probe words from `start`, whose moment
    /// pairs are `moments`, and write `word(dense)` over each this install
    /// writes first, keeping what it replaces: one journal entry, with a
    /// reference pass over the run and a write pass over its first-written
    /// words. The other words' moment pairs are kept for an undo that
    /// releases them last. Returns how many first-written runs it found
    /// ([`InstallJournal::last_firsts`]).
    pub(super) fn journal_word_run(
        &mut self,
        journal: &mut InstallJournal,
        start: u32,
        len: u32,
        moments: &[(u16, u16)],
        word: impl Fn(u32) -> u32,
    ) -> Result<usize, ShResidencyDrainError> {
        if moments.len() != len as usize {
            return Err(ShResidencyDrainError::SlotOverflow);
        }
        let before = journal.firsts.len();
        self.storage_refs
            .add_word_run(start, len, &mut journal.firsts)?;
        let mut shared_from = start;
        for &(first, end) in &journal.firsts[before..] {
            journal.shared_moments.extend_from_slice(
                &moments[(shared_from - start) as usize..(first - start) as usize],
            );
            shared_from = end;
            // Inside the run the references just took, so inside the mirror.
            let words = &mut self.compose_words[first as usize..end as usize];
            journal.previous.extend_from_slice(words);
            for (dense, slot) in (first..end).zip(words) {
                *slot = word(dense);
            }
        }
        journal
            .shared_moments
            .extend_from_slice(&moments[(shared_from - start) as usize..]);
        let firsts = journal.firsts.len() - before;
        journal.undo.push(Undo::WordRun {
            start,
            len,
            firsts: firsts as u32,
        });
        Ok(firsts)
    }

    /// Reference `dense`'s probe word, whose moment pair is `moment`.
    /// Returns whether this install is its first writer.
    #[cfg(test)]
    pub(super) fn journal_reference_word(
        &mut self,
        journal: &mut InstallJournal,
        dense: u32,
        moment: (u16, u16),
    ) -> Result<bool, ShResidencyDrainError> {
        let first = self.storage_refs.add_word(dense)?;
        journal.undo.push(Undo::WordRef {
            dense,
            first,
            moment,
        });
        Ok(first)
    }

    /// Reference a sparse row. Returns whether this install is its first
    /// writer.
    pub(super) fn journal_reference_sparse_row(
        &mut self,
        journal: &mut InstallJournal,
        key: (u32, u32),
    ) -> Result<bool, ShResidencyDrainError> {
        let first = self.storage_refs.add_sparse_row(key)?;
        journal.undo.push(Undo::SparseRowRef { key, first });
        Ok(first)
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

    /// Restore every mirror the journal touched to its pre-install value,
    /// newest entry first, on whatever budget the state has: a test's whole
    /// rollback. Returns whether it freed storage a departed resident shared
    /// (`roll_back_within`).
    #[cfg(test)]
    pub(super) fn roll_back(
        &mut self,
        mut journal: InstallJournal,
        request: &mut WordRequest,
        references: &ProbeDepthTileReferences,
    ) -> Result<bool, ShResidencyDrainError> {
        let rolled = self.roll_back_within(&mut journal, request, references)?;
        assert!(rolled.done, "a rollback outside a drain runs whole");
        Ok(rolled.freed)
    }

    /// Restore the mirrors the journal touched to their pre-install values,
    /// newest entry first, until the drain's placement limit stops it at a
    /// record boundary, having taken at least one record. A record is a node
    /// with its slot and range, a run of probe words, or a sparse row with
    /// its allocation, so no stop leaves a referenced node or row half
    /// undone. The journal keeps what is left, for the next drain.
    ///
    /// A placement open across drains, or an undo that spans them, may meet
    /// evictions between its allocations and their undo: an allocation whose
    /// allocator has released a range since cannot be undone exactly, so its
    /// range goes back as a return instead, counting no release
    /// (`FirstFitRanges::return_range`).
    ///
    /// A reference this install took on storage another cluster held, and
    /// whose holder has left since, is the last one: its release frees the
    /// storage as that departure's would have, at the end of this call's
    /// records, with its zeros recorded for the next capture and its row
    /// pairs cleared in `request`. The caller sends `request` before any
    /// later install can reuse what it freed.
    pub(super) fn roll_back_within(
        &mut self,
        journal: &mut InstallJournal,
        request: &mut WordRequest,
        references: &ProbeDepthTileReferences,
    ) -> Result<RollBack, ShResidencyDrainError> {
        let mut orphans = Orphans::default();
        let mut released = Vec::new();
        let mut records = 0u64;
        // The run of probe words undone last this call: a long one reads the
        // clock next.
        let mut last_words = 0;
        let done = loop {
            let Some(&head) = journal.undo.last() else {
                break true;
            };
            // A run of probe words is a cheap record, its length capped at
            // its write piece's (`RUN_PIECE_WORDS`); a node or a sparse row,
            // with its slot or allocation, reads the clock each record. The
            // test-only per-word entries are cheap records too.
            let may = match head {
                Undo::WordRun { .. } => self
                    .budget
                    .may_continue_run(LimitedStep::Placement, last_words),
                #[cfg(test)]
                Undo::WordRef { .. } | Undo::ComposeWord { .. } => {
                    self.budget.may_continue_cheap(LimitedStep::Placement)
                }
                _ => self.budget.may_continue(LimitedStep::Placement),
            };
            if !may {
                break false;
            }
            journal.undo.pop();
            last_words = match head {
                Undo::WordRun { len, .. } => len,
                _ => 0,
            };
            self.undo_entry(head, journal, &mut orphans, &mut released);
            match head {
                // A first writer's node: its slot, then its range, undo with
                // its reference.
                Undo::NodeRef { node, .. } => {
                    if matches!(journal.undo.last(), Some(Undo::NodeSlot(slot)) if *slot == node) {
                        for _ in 0..2 {
                            let partner = journal.undo.pop().expect("a slot has its range");
                            self.undo_entry(partner, journal, &mut orphans, &mut released);
                        }
                    }
                    self.budget.work.place_nodes += 1;
                }
                // A first writer's row: its reference undoes with it.
                Undo::SparseRow => {
                    let partner = journal
                        .undo
                        .pop()
                        .expect("an allocated row has its reference");
                    debug_assert!(matches!(partner, Undo::SparseRowRef { .. }));
                    self.undo_entry(partner, journal, &mut orphans, &mut released);
                    self.budget.work.place_rows += 1;
                }
                Undo::SparseRowRef { .. } => self.budget.work.place_rows += 1,
                Undo::WordRun { len, .. } => self.budget.work.place_patches += u64::from(len),
                #[cfg(test)]
                Undo::WordRef { .. } | Undo::ComposeWord { .. } => {
                    self.budget.work.place_patches += 1;
                }
                Undo::NodeSlot(_) | Undo::DenseAllocation => {}
            }
            self.budget.record(LimitedStep::Placement);
            records += 1;
        };
        self.meter.placement.count_undo_records(records);
        if orphans.is_empty() {
            return Ok(RollBack { done, freed: false });
        }
        self.free_orphans(orphans, request, references)?;
        Ok(RollBack { done, freed: true })
    }

    /// Undo one journal entry, its side records taken from `journal`.
    fn undo_entry(
        &mut self,
        undo: Undo,
        journal: &mut InstallJournal,
        orphans: &mut Orphans,
        released: &mut Vec<(u32, u32)>,
    ) {
        match undo {
            Undo::DenseAllocation => {
                let DenseUndo { undo, range, epoch } =
                    journal.dense.pop().expect("a dense undo per allocation");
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
            Undo::NodeRef { node, first } => {
                let last = self
                    .storage_refs
                    .release_node(node)
                    .expect("an install journal only releases node refs it added");
                // A first reference's slot and range, if it allocated
                // them, undo with it.
                if last
                    && !first
                    && let Some(range) = self.node_slots.remove(node)
                {
                    orphans.node_ranges.push(range);
                }
            }
            Undo::WordRun {
                start,
                len,
                firsts: count,
            } => {
                let InstallJournal {
                    firsts,
                    previous,
                    shared_moments,
                    ..
                } = journal;
                let own = firsts.len() - count as usize;
                for &(first, end) in firsts[own..].iter().rev() {
                    let at = previous.len() - (end - first) as usize;
                    self.compose_words[first as usize..end as usize]
                        .copy_from_slice(&previous[at..]);
                    previous.truncate(at);
                }
                let first_words: u32 = firsts[own..].iter().map(|&(a, b)| b - a).sum();
                let moments_at = shared_moments.len() - (len - first_words) as usize;
                released.clear();
                self.storage_refs
                    .release_word_run(start, len, released)
                    .expect("an install journal only releases word refs it added");
                orphan_word_runs(
                    start,
                    &firsts[own..],
                    released,
                    &shared_moments[moments_at..],
                    orphans,
                );
                shared_moments.truncate(moments_at);
                firsts.truncate(own);
            }
            #[cfg(test)]
            Undo::WordRef {
                dense,
                first,
                moment,
            } => {
                let last = self
                    .storage_refs
                    .release_word(dense)
                    .expect("an install journal only releases word refs it added");
                if last && !first {
                    orphans.words.push((dense, dense + 1));
                    orphans.moments.push(moment);
                }
            }
            Undo::SparseRowRef { key, first } => {
                let last = self
                    .storage_refs
                    .release_sparse_row(&key)
                    .expect("an install journal only releases row refs it added");
                if last && !first {
                    orphans.sparse_rows.push(key);
                }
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
                } = journal.sparse.pop().expect("a sparse undo per row");
                self.sparse_pools
                    .get_mut(&section_id)
                    .expect("an install journal only names pools it allocated from")
                    .undo_install_since(undo, ranges, epochs);
            }
        }
    }

    /// Free what an undo released last, as the departure that skipped it
    /// would have: words, then nodes, then sparse rows, eviction's order.
    fn free_orphans(
        &mut self,
        mut orphans: Orphans,
        request: &mut WordRequest,
        references: &ProbeDepthTileReferences,
    ) -> Result<(), ShResidencyDrainError> {
        let mut scratch = std::mem::take(&mut self.eviction_scratch);
        let freed = (|| {
            if !orphans.words.is_empty() {
                scratch.released.clear();
                scratch.released_moments.clear();
                scratch.released.append(&mut orphans.words);
                scratch.released_moments.append(&mut orphans.moments);
                self.free_released_words(references, &mut scratch, &mut SplitLap::start())?;
            }
            self.free_node_ranges(&mut orphans.node_ranges)?;
            scratch.sparse_rows.clear();
            for (section_id, row) in orphans.sparse_rows {
                self.release_stored_sparse_row(request, section_id, row, &mut scratch.sparse_rows)?;
            }
            self.free_sparse_rows(&mut scratch.sparse_rows, &mut scratch.sparse)?;
            // A pending cluster waiting on a compose epoch whose last dirty
            // row this took is released, as after an eviction.
            self.release_unbacked_compose_waits(&mut scratch);
            Ok(())
        })();
        self.eviction_scratch = scratch;
        freed
    }
}

/// The words of a run released last that this install did not write first:
/// `released` less `firsts` (both ascending, inside the run from `start`),
/// each with its pair from `shared`, the moment pairs of the run's words
/// outside `firsts`, in order.
fn orphan_word_runs(
    start: u32,
    firsts: &[(u32, u32)],
    released: &[(u32, u32)],
    shared: &[(u16, u16)],
    orphans: &mut Orphans,
) {
    // A word's place among the run's shared words: its offset less the
    // first-written words below it.
    let shared_at = |dense: u32| {
        let below: u32 = firsts
            .iter()
            .map(|&(a, b)| b.min(dense).saturating_sub(a))
            .sum();
        (dense - start - below) as usize
    };
    for &(begin, end) in released {
        let mut from = begin;
        for &(a, b) in firsts {
            if b <= from || a >= end {
                continue;
            }
            if a > from {
                push_orphan(from, a, shared_at(from), shared, orphans);
            }
            from = from.max(b);
        }
        if from < end {
            push_orphan(from, end, shared_at(from), shared, orphans);
        }
    }
}

fn push_orphan(begin: u32, end: u32, at: usize, shared: &[(u16, u16)], orphans: &mut Orphans) {
    orphans.words.push((begin, end));
    orphans
        .moments
        .extend_from_slice(&shared[at..at + (end - begin) as usize]);
}
