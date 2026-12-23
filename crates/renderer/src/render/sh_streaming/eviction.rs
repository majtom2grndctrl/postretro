//! Eviction: a cluster's references released and what it alone held freed,
//! a run of probe words at a time, resumable inside a cluster under the
//! drain's limits.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency, Bounded SH pool)

use super::allocator::SparseEvictScratch;
use super::drain_limits::{LimitedStep, RUN_PIECE_WORDS};
use super::eviction_runs::EvictionScratch;
use super::eviction_split::{EvictionStep, SplitLap};
use super::requests::WordRequest;
use super::*;

/// The one eviction a drain's limit stopped part-way: its cluster has left
/// `installed`, `sampleable` and promotion, and the next drain resumes it
/// before any other eviction. It is confirmed in the drain it finishes,
/// whatever its targets do meanwhile.
#[derive(Debug)]
pub(super) struct OpenEviction {
    pub(super) cluster_id: u32,
    installed: InstalledCluster,
    /// The next run, the moments of every run before it, and the probes of
    /// it already walked.
    run: usize,
    moment_at: usize,
    offset: u32,
    /// The next referenced node and sparse row.
    node: usize,
    row: usize,
    /// Some pool range came free.
    freed: bool,
}

impl ShResidencyState {
    /// Evict `cluster_id` whole: release its references and free what it
    /// alone held. Storage another reference keeps is left exactly as it is:
    /// nothing is zeroed, cleared or marked dirty for it. Returns whether any
    /// pool range came free: a cluster sharing everything it names frees
    /// nothing. Outside a drain the budget is unlimited, so it finishes; a
    /// drain under limits uses [`Self::start_eviction`] and
    /// [`Self::continue_eviction`].
    #[cfg(test)]
    pub(super) fn evict(
        &mut self,
        request: &mut WordRequest,
        references: &ProbeDepthTileReferences,
        cluster_id: u32,
    ) -> Result<bool, ShResidencyDrainError> {
        #[cfg(test)]
        if self.eviction_scratch.per_word_reference {
            return self.evict_per_word_reference(request, references, cluster_id);
        }
        if !self.start_eviction(cluster_id)? {
            return Ok(false);
        }
        let finished = self.continue_eviction(request, references)?;
        debug_assert!(finished.is_some(), "an eviction outside a drain finishes");
        Ok(finished.is_some_and(|(_, freed)| freed))
    }

    /// Begin evicting `cluster_id`: it leaves `installed`, sampling and
    /// promotion now, and its storage is released record by record. Returns
    /// whether it was installed. Only one eviction is open at a time.
    pub(super) fn start_eviction(
        &mut self,
        cluster_id: u32,
    ) -> Result<bool, ShResidencyDrainError> {
        self.validate_cluster_id(cluster_id)?;
        debug_assert!(
            self.open_eviction.is_none(),
            "one eviction is open at a time"
        );
        let Some(installed) = self.installed.remove(&cluster_id) else {
            return Ok(false);
        };
        self.pending_promotion.remove(&cluster_id);
        self.sampleable.remove(&cluster_id);
        if self
            .promotion_cursor
            .is_some_and(|cursor| cursor.cluster_id == cluster_id)
        {
            self.promotion_cursor = None;
        }
        self.open_eviction = Some(OpenEviction {
            cluster_id,
            installed,
            run: 0,
            moment_at: 0,
            offset: 0,
            node: 0,
            row: 0,
            freed: false,
        });
        Ok(true)
    }

    /// The open eviction's cluster, if a limit stopped one part-way.
    pub(super) fn open_eviction_cluster(&self) -> Option<u32> {
        self.open_eviction.as_ref().map(|open| open.cluster_id)
    }

    /// Release the open eviction's records while the drain's budget allows:
    /// its probe-word runs (a run piece is a record), then its nodes, then
    /// its sparse rows. Returns `(cluster, freed)` once it has finished,
    /// `None` while it stays open.
    pub(super) fn continue_eviction(
        &mut self,
        request: &mut WordRequest,
        references: &ProbeDepthTileReferences,
    ) -> Result<Option<(u32, bool)>, ShResidencyDrainError> {
        let Some(mut open) = self.open_eviction.take() else {
            return Ok(None);
        };
        let resume = self.meter.enter(ShDrainPhase::EvictionBookkeeping);
        let mut scratch = std::mem::take(&mut self.eviction_scratch);
        let mut lap = SplitLap::start();
        let done = self
            .evict_records(request, references, &mut open, &mut scratch, &mut lap)
            .inspect(|&finished| {
                if finished {
                    // Its last records are done: what waited on a row it
                    // took is checked now.
                    self.release_unbacked_compose_waits(&mut scratch);
                    lap.charge(&mut self.eviction_split, EvictionStep::ComposeWaits);
                }
            });
        self.eviction_scratch = scratch;
        self.meter.enter(resume);
        if !done? {
            self.open_eviction = Some(open);
            return Ok(None);
        }
        // A finished cluster is a record too: a cohort of empty clusters is
        // bounded as well.
        self.budget.record(LimitedStep::Eviction);
        self.meter.count_eviction();
        self.eviction_split.count_finished_cluster();
        #[cfg(test)]
        if self.word_changes.probe.per_cluster_reference {
            self.meter.enter(ShDrainPhase::EvictionPacking);
            self.stage_word_changes(request, references)?;
            self.meter.enter(resume);
        }
        Ok(Some((open.cluster_id, open.freed)))
    }

    /// Every record left of `open` the budget allows, phase by phase.
    /// Returns whether none is left.
    fn evict_records(
        &mut self,
        request: &mut WordRequest,
        references: &ProbeDepthTileReferences,
        open: &mut OpenEviction,
        scratch: &mut EvictionScratch,
        lap: &mut SplitLap,
    ) -> Result<bool, ShResidencyDrainError> {
        lap.charge(&mut self.eviction_split, EvictionStep::Lookup);
        while open.run < open.installed.probes.run_count() {
            if !self.evict_word_runs(references, open, scratch, lap)? {
                return Ok(false);
            }
        }
        if open.node < open.installed.referenced_nodes.len() {
            open.freed |= self.release_nodes(open, scratch)?;
            lap.charge(&mut self.eviction_split, EvictionStep::Nodes);
            if open.node < open.installed.referenced_nodes.len() {
                return Ok(false);
            }
        }
        if open.row < open.installed.sparse_rows.len() {
            open.freed |= self.release_sparse_rows(request, open, scratch)?;
            lap.charge(&mut self.eviction_split, EvictionStep::SparseRows);
            if open.row < open.installed.sparse_rows.len() {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// One batch of run pieces from the cursor, as many as the budget
    /// allows (at least one when the eviction has had no record this drain),
    /// through the per-run pipeline. Returns whether the budget let it begin.
    fn evict_word_runs(
        &mut self,
        references: &ProbeDepthTileReferences,
        open: &mut OpenEviction,
        scratch: &mut EvictionScratch,
        lap: &mut SplitLap,
    ) -> Result<bool, ShResidencyDrainError> {
        // Shared words keep a count each, so a run's counts are tested per
        // word; what reaches zero comes out as runs, and everything after
        // works a run at a time.
        scratch.released.clear();
        scratch.released_moments.clear();
        let mut walked_any = false;
        while open.run < open.installed.probes.run_count()
            && self.budget.may_continue(LimitedStep::Eviction)
        {
            let (start, moments) = open.installed.probes.run_at(open.run, open.moment_at);
            let left = moments.len() as u32 - open.offset;
            // A piece is one record, capped so the clock can stop a long run.
            let take = left
                .min(u32::try_from(self.budget.eviction_walk_room()).unwrap_or(u32::MAX))
                .min(RUN_PIECE_WORDS);
            let piece = start + open.offset;
            let from = scratch.released.len();
            self.storage_refs
                .release_word_run(piece, take, &mut scratch.released)?;
            let mut released = 0u64;
            for &(begin, end) in &scratch.released[from..] {
                scratch
                    .released_moments
                    .extend_from_slice(&moments[(begin - start) as usize..(end - start) as usize]);
                released += u64::from(end - begin);
            }
            // A run the cap cut joins back where its pieces meet, so what is
            // zeroed and recorded does not depend on the cut. Its moment
            // pairs already lie in order.
            if let Some(joined) = from.checked_sub(1)
                && from < scratch.released.len()
                && scratch.released[joined].1 == scratch.released[from].0
            {
                scratch.released[joined].1 = scratch.released[from].1;
                scratch.released.remove(from);
            }
            let work = &mut self.budget.work;
            work.evict_walked += u64::from(take);
            work.evict_released_words += released;
            work.evict_requested_writes += released;
            self.budget.record(LimitedStep::Eviction);
            walked_any = true;
            open.offset += take;
            if open.offset == moments.len() as u32 {
                open.moment_at += moments.len();
                open.run += 1;
                open.offset = 0;
            }
        }
        if !walked_any {
            return Ok(false);
        }
        self.free_released_words(references, scratch, lap)?;
        Ok(true)
    }

    /// Zero and free `scratch.released`, the runs of probe words whose last
    /// reference left, with their moment pairs in `scratch.released_moments`:
    /// their zeros recorded for the open request's capture, both mirrors
    /// zeroed, and their affinity rows released and marked dirty. Eviction
    /// and an undone placement's releases (`InstallJournal`) share it.
    pub(super) fn free_released_words(
        &mut self,
        references: &ProbeDepthTileReferences,
        scratch: &mut EvictionScratch,
        lap: &mut SplitLap,
    ) -> Result<(), ShResidencyDrainError> {
        scratch.order_released();
        let released_words: u32 = scratch
            .released
            .iter()
            .map(|&(begin, end)| end - begin)
            .sum();
        lap.charge(&mut self.eviction_split, EvictionStep::ReleaseWords);

        // The zeros reach the request's one capture (`stage_word_changes`),
        // sent before any later ready item in the same drain can reuse a
        // freed range, so they land first. The texture moments retain their
        // baked values, but their indirection word is invalid so sampling
        // uses the miss policy. The priors kept here are the words before
        // this zeroing.
        let resume = self.meter.enter(ShDrainPhase::EvictionPacking);
        let recorded =
            self.record_evicted_runs(references, &scratch.released, &scratch.released_moments);
        self.meter.enter(resume);
        recorded?;
        lap.charge(&mut self.eviction_split, EvictionStep::Record);

        for &(begin, end) in &scratch.released {
            let range = begin as usize..end as usize;
            self.compose_words
                .get_mut(range.clone())
                .ok_or(ShResidencyDrainError::SlotOverflow)?
                .fill(0);
            self.sampled_words
                .get_mut(range)
                .ok_or(ShResidencyDrainError::SlotOverflow)?
                .fill(0);
        }
        self.meter.count_released_words(u64::from(released_words));
        self.eviction_split.count_words(released_words as usize);
        #[cfg(feature = "dev-tools")]
        if released_words > 0 {
            self.probe_readback.sample_words_changed();
        }
        lap.charge(&mut self.eviction_split, EvictionStep::Mirrors);

        // Release per affinity row, not per probe; each release keeps the
        // resident unions in step without rebuilding them.
        for &(begin, end) in &scratch.released {
            scratch.rows.add_run(self.grid_dimensions, begin, end)?;
        }
        scratch.rows.take_sorted(&mut scratch.row_list);
        lap.charge(&mut self.eviction_split, EvictionStep::RowCounts);
        for &(row, count) in &scratch.row_list {
            self.indirect_dirty_rows.insert(row);
            self.release_row_refs(RowRefTable::IndirectBase, row, count)?;
            if self.direct_required {
                // Without id-41/id-45 no direct pass consumes dirty rows.
                if self.direct_compose_required {
                    self.direct_promotion_dirty_rows.insert(row);
                    self.direct_animated_dirty_rows.insert(row);
                }
                self.release_row_refs(RowRefTable::DirectBase, row, count)?;
            }
            self.release_owed_row(row);
        }
        lap.charge(&mut self.eviction_split, EvictionStep::RowRefs);
        Ok(())
    }

    /// The cluster's referenced nodes from the cursor, a record each; the
    /// ranges of those it held last go back to the dense allocator together.
    fn release_nodes(
        &mut self,
        open: &mut OpenEviction,
        scratch: &mut EvictionScratch,
    ) -> Result<bool, ShResidencyDrainError> {
        scratch.node_ranges.clear();
        let mut freed = false;
        while open.node < open.installed.referenced_nodes.len()
            && self.budget.may_continue(LimitedStep::Eviction)
        {
            let node = open.installed.referenced_nodes[open.node];
            open.node += 1;
            self.budget.work.evict_walked += 1;
            self.budget.record(LimitedStep::Eviction);
            if !self.storage_refs.release_node(node)? {
                continue;
            }
            if let Some(range) = self.node_slots.remove(node) {
                scratch.node_ranges.push(range);
                freed = true;
            }
        }
        self.free_node_ranges(&mut scratch.node_ranges)?;
        Ok(freed)
    }

    /// Return `ranges`, those of nodes whose last reference left and whose
    /// slots are gone, to the dense allocator together.
    pub(super) fn free_node_ranges(
        &mut self,
        ranges: &mut Vec<PoolRange>,
    ) -> Result<(), ShResidencyDrainError> {
        super::allocator::release_ranges(&mut self.dense_slots, ranges)?;
        #[cfg(feature = "dev-tools")]
        for range in ranges.iter() {
            self.probe_readback
                .retire_slots(range.start..range.start + range.len);
        }
        Ok(())
    }

    /// The cluster's sparse rows from the cursor, a record each: references,
    /// row-pair clears and row refs per row, then each family's pool frees
    /// together.
    fn release_sparse_rows(
        &mut self,
        request: &mut WordRequest,
        open: &mut OpenEviction,
        scratch: &mut EvictionScratch,
    ) -> Result<bool, ShResidencyDrainError> {
        scratch.sparse_rows.clear();
        while open.row < open.installed.sparse_rows.len()
            && self.budget.may_continue(LimitedStep::Eviction)
        {
            let (section_id, row) = open.installed.sparse_rows[open.row];
            open.row += 1;
            self.budget.work.evict_walked += 1;
            self.budget.record(LimitedStep::Eviction);
            if !self.storage_refs.release_sparse_row(&(section_id, row))? {
                continue;
            }
            self.budget.work.evict_cleared_rows += 1;
            self.budget.work.evict_requested_writes += 1;
            self.release_stored_sparse_row(request, section_id, row, &mut scratch.sparse_rows)?;
        }
        self.free_sparse_rows(&mut scratch.sparse_rows, &mut scratch.sparse)
    }

    /// The sparse row `(section_id, row)` lost its last reference: its pair
    /// cleared in `request`, its compose rows released and dirty, and the row
    /// pushed to `freed` for [`Self::free_sparse_rows`]. A mover-channel
    /// cell's release is flushed with the request (`flush_mover_releases`).
    pub(super) fn release_stored_sparse_row(
        &mut self,
        request: &mut WordRequest,
        section_id: u32,
        row: u32,
        freed: &mut Vec<(u32, u32)>,
    ) -> Result<(), ShResidencyDrainError> {
        if section_id == MOVER_CHANNEL_ID {
            // The last cluster carrying this channel cell left: its pooled
            // payload frees in the same batch (`flush_mover_releases`),
            // and the rows it fed are dirty with the cluster's own.
            if self.gpu.is_some() {
                self.released_mover_cells.push(row);
            }
            return Ok(());
        }
        self.meter.count_released_row();
        self.eviction_split.count_row();
        // A CPU-only state installed its rows without GPU pools, so it
        // has no CSR pair to clear.
        if let Some(gpu) = self.gpu.as_ref() {
            gpu.row_pair_target(section_id, row)?;
            request.row_clears.push((section_id, row));
        }
        freed.push((section_id, row));
        self.dirty_rows.insert((section_id, row));
        match section_id {
            INDIRECT_DELTA_ID => {
                self.indirect_dirty_rows.insert(row);
                self.release_row_refs(RowRefTable::IndirectDelta, row, 1)?;
            }
            DIRECT_DELTA_ID => {
                self.direct_promotion_dirty_rows.insert(row);
                self.direct_animated_dirty_rows.insert(row);
                self.release_row_refs(RowRefTable::DirectPromotion, row, 1)?;
            }
            ANIMATED_DIRECT_DELTA_ID => {
                self.direct_animated_dirty_rows.insert(row);
                self.release_row_refs(RowRefTable::DirectAnimated, row, 1)?;
            }
            _ => {}
        }
        Ok(())
    }

    /// Free `rows`' pool ranges, each family's together. Returns whether
    /// any was live.
    pub(super) fn free_sparse_rows(
        &mut self,
        rows: &mut [(u32, u32)],
        scratch: &mut SparseEvictScratch,
    ) -> Result<bool, ShResidencyDrainError> {
        rows.sort_unstable();
        let mut freed = false;
        for family in rows.chunk_by(|a, b| a.0 == b.0) {
            if let Some(pool) = self.sparse_pools.get_mut(&family[0].0) {
                freed |= pool.evict_rows(family.iter().map(|&(_, row)| row), scratch)?;
            }
        }
        Ok(freed)
    }

    /// A cluster that wrote nothing waits on a compose epoch another install
    /// asked for. If that install left with the last dirty row, no pass will
    /// run to reach the epoch, and whatever was shared is composed or freed,
    /// so the wait is over. Any eviction can take that row, promoted or not,
    /// so this runs after each one. A family whose pending clusters all ask
    /// for the current epoch has nothing to change, so it scans no row; one
    /// that does starts from the last resident dirty row it found.
    pub(super) fn release_unbacked_compose_waits(&mut self, scratch: &mut EvictionScratch) {
        let differs = |pick: fn(&InstalledCluster) -> u64, epoch: u64| {
            self.pending_promotion.iter().any(|cluster_id| {
                self.installed
                    .get(cluster_id)
                    .is_some_and(|installed| pick(installed) != epoch)
            })
        };
        let indirect_waits = differs(
            |installed| installed.required_indirect_epoch,
            self.indirect_compose_epoch,
        );
        let direct_waits = differs(
            |installed| installed.required_direct_epoch,
            self.direct_compose_epoch,
        );
        let indirect_idle = indirect_waits && {
            let resident_dirty = |row: &u32| {
                self.indirect_dirty_rows.contains(row) && self.indirect_resident_rows.contains(row)
            };
            if !scratch
                .indirect_witness
                .as_ref()
                .is_some_and(resident_dirty)
            {
                scratch.indirect_witness = self
                    .indirect_dirty_rows
                    .iter()
                    .copied()
                    .find(|row| self.indirect_resident_rows.contains(row));
            }
            scratch.indirect_witness.is_none()
        };
        let direct_idle = direct_waits && {
            let dirty = |row: &u32| {
                self.direct_promotion_dirty_rows.contains(row)
                    || self.direct_animated_dirty_rows.contains(row)
            };
            if !scratch
                .direct_witness
                .is_some_and(|row| dirty(&row) && self.direct_compose_resident(row))
            {
                scratch.direct_witness = self
                    .direct_promotion_dirty_rows
                    .iter()
                    .chain(&self.direct_animated_dirty_rows)
                    .copied()
                    .find(|&row| self.direct_compose_resident(row));
            }
            scratch.direct_witness.is_none()
        };
        if !indirect_idle && !direct_idle {
            return;
        }
        for cluster_id in &self.pending_promotion {
            let Some(installed) = self.installed.get_mut(cluster_id) else {
                continue;
            };
            if indirect_idle {
                installed.required_indirect_epoch = self.indirect_compose_epoch;
            }
            if direct_idle {
                installed.required_direct_epoch = self.direct_compose_epoch;
            }
        }
    }
}
