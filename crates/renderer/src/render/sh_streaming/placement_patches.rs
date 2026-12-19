//! A placement's writes: each run of probe words referenced and, where this
//! install is first, written, then each sparse row referenced and allocated,
//! under the drain's placement limit and the open placement's journal.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool, Write stream)

use super::drain_limits::{LimitedStep, RUN_PIECE_WORDS};
use super::eviction_runs::AffinityRowCounts;
use super::placement::OpenPlacement;
use super::placement_split::PlacementStep;
use super::placement_walk::PatchRun;
use super::*;

impl ShResidencyState {
    /// Reference every probe the chunk names, a run piece at a time. Each
    /// word is fully determined by its node's flags and live slot, so a run's
    /// words are one arithmetic sequence: the words another cluster already
    /// wrote stay as they are, and the rest are written in one pass. Then the
    /// first-written words' affinity rows are counted along their runs.
    pub(super) fn place_writes(
        &mut self,
        open: &mut OpenPlacement,
        prepared: &PreparedShCluster,
    ) -> Result<bool, ShResidencyDrainError> {
        if !open.has_dense_payload {
            return Ok(true);
        }
        #[cfg(test)]
        if open.reference.is_some() {
            return self.reference_patches(open, prepared);
        }
        #[cfg(not(test))]
        let _ = prepared;
        if open.run == 0 && open.run_offset == 0 {
            open.patches.probes.reserve_runs(open.runs.len());
        }
        // The piece taken last this drain: a long one reads the clock next.
        let mut last = 0;
        while open.run < open.runs.len() {
            if !self.budget.may_continue_run(LimitedStep::Placement, last) {
                return Ok(false);
            }
            let run = open.runs[open.run];
            let from = open.run_offset;
            // A piece is one record and, undone, one undo record: capped so
            // the clock can stop a long run either way.
            let take = (run.len - from)
                .min(self.budget.place_patch_room())
                .min(RUN_PIECE_WORDS);
            last = take;
            self.place_run_piece(open, run, from, take)?;
            self.meter.placement.count_patch_piece(take, from == 0);
            self.budget.work.place_patches += u64::from(take);
            self.budget.record(LimitedStep::Placement);
            open.run_offset += take;
            if open.run_offset == run.len {
                open.run += 1;
                open.run_offset = 0;
            }
        }
        open.patches
            .probes
            .set_moments(std::mem::take(&mut open.moments));
        self.meter.placement.step(PlacementStep::PatchRows);
        // Row refs and dirty rows follow stored words, not references: a
        // shared word changes nothing compose reads. The counts borrow
        // eviction's, which every take leaves empty.
        let mut counts = AffinityRowCounts::default();
        std::mem::swap(&mut counts, &mut self.eviction_scratch.rows);
        let counted = open
            .patches
            .first_written
            .iter()
            .try_for_each(|&(start, end)| counts.add_run(self.grid_dimensions, start, end));
        let mut rows = Vec::new();
        counts.take_sorted(&mut rows);
        std::mem::swap(&mut counts, &mut self.eviction_scratch.rows);
        counted?;
        self.meter.placement.count_affinity_rows(rows.len());
        self.journal_patch_rows(&mut open.journal, &rows)
    }

    /// The first-written probes' rows, `(row, words)` ascending: each marked
    /// dirty and referenced at the install's landing.
    pub(super) fn journal_patch_rows(
        &mut self,
        journal: &mut InstallJournal,
        rows: &[(u32, u32)],
    ) -> Result<bool, ShResidencyDrainError> {
        for &(row, count) in rows {
            self.journal_insert_row(journal, RowSet::IndirectDirty, row);
            self.journal_add_row_refs(journal, RowRefTable::IndirectBase, row, count)?;
            if self.direct_required {
                // An id-35 base without id-41/id-45 is sampled directly: no
                // direct pass will ever consume these dirty rows.
                if self.direct_compose_required {
                    self.journal_insert_row(journal, RowSet::DirectPromotionDirty, row);
                    self.journal_insert_row(journal, RowSet::DirectAnimatedDirty, row);
                }
                self.journal_add_row_refs(journal, RowRefTable::DirectBase, row, count)?;
            }
        }
        Ok(true)
    }

    /// `take` probes of `run` from its `from`th: one reference pass over
    /// their words, the words this install writes first written in one pass
    /// with one journal entry, and the probes gathered as a run.
    fn place_run_piece(
        &mut self,
        open: &mut OpenPlacement,
        run: PatchRun,
        from: u32,
        take: u32,
    ) -> Result<(), ShResidencyDrainError> {
        let cluster_id = open.cluster_id;
        let slot = self
            .node_slots
            .get(run.node)
            .ok_or(malformed(cluster_id, "stored node slot was not allocated"))?;
        let local = run.local + from;
        if local.checked_add(take).is_none_or(|end| end > slot.len) {
            return Err(malformed(
                cluster_id,
                "node-local stored rank exceeds live slot range",
            ));
        }
        let first_slot = slot
            .start
            .checked_add(local)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        let last_slot = first_slot
            .checked_add(take - 1)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        let flags = self.node_index.flags(run.node);
        // The last word's rewrite bounds every word's.
        rewrite_slot(flags, last_slot)?;
        let dense = run.dense + from;
        let word = |at: u32| flags | ((first_slot + (at - dense)) << PROBE_INDIRECTION_SLOT_SHIFT);
        // The walk kept a moment pair per patch, in the chunk's order.
        let moments_at = (run.patch + from) as usize;
        let moments = open
            .moments
            .get(moments_at..moments_at + take as usize)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        let firsts = self.journal_word_run(&mut open.journal, dense, take, moments, word)?;
        for &(start, end) in open.journal.last_firsts(firsts) {
            match open.patches.first_written.last_mut() {
                Some((_, last_end)) if *last_end == start => *last_end = end,
                _ => open.patches.first_written.push((start, end)),
            }
        }
        #[cfg(debug_assertions)]
        for at in dense..dense + take {
            debug_assert_eq!(
                self.compose_words[at as usize],
                word(at),
                "a shared probe word follows its node's live slot"
            );
        }
        open.patches.probes.push_run(dense, take);
        Ok(())
    }

    /// Reference every row and allocate the ones this install writes first,
    /// each checked against the pools as they will stand.
    pub(super) fn place_sparse_rows(
        &mut self,
        open: &mut OpenPlacement,
    ) -> Result<bool, ShResidencyDrainError> {
        let cluster_id = open.cluster_id;
        if open.row == 0 {
            open.sparse_plan.reserve(open.rows.len());
        }
        while open.row < open.rows.len() {
            // Two marks a row: the budget reads the clock per row already,
            // and the rows a drain takes are few (`DrainCeilings`).
            self.meter.placement.step(PlacementStep::SparseAllocate);
            if !self.budget.may_continue(LimitedStep::Placement) {
                return Ok(false);
            }
            self.budget.work.place_rows += 1;
            self.budget.record(LimitedStep::Placement);
            let (section_id, header) = open.rows[open.row];
            open.row += 1;
            self.meter.placement.count_sparse_row(header.entry_count);
            let Some(plan) =
                self.allocate_sparse_row(&mut open.journal, cluster_id, section_id, header)?
            else {
                continue;
            };
            self.meter.placement.step(PlacementStep::SparseValidate);
            self.validate_planned_row(&plan)?;
            open.sparse_plan.push(plan);
        }
        Ok(true)
    }
}
