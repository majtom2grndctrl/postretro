//! Eviction: a cluster's references released and what it alone held freed,
//! a run of probe words at a time.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency)

use super::eviction_runs::EvictionScratch;
use super::eviction_split::{EvictionStep, SplitLap};
use super::requests::WordRequest;
use super::*;

impl ShResidencyState {
    /// Release this cluster's references and free what it alone held. Storage
    /// another reference keeps is left exactly as it is: nothing is zeroed,
    /// cleared or marked dirty for it. Returns whether any pool range came
    /// free: a cluster sharing everything it names frees nothing.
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
        let mut lap = SplitLap::start();
        self.validate_cluster_id(cluster_id)?;
        let resume = self.meter.enter(ShDrainPhase::EvictionBookkeeping);
        let Some(installed) = self.installed.remove(&cluster_id) else {
            self.meter.enter(resume);
            return Ok(false);
        };
        self.meter.count_eviction();
        lap.charge(&mut self.eviction_split, EvictionStep::Lookup);
        let mut scratch = std::mem::take(&mut self.eviction_scratch);
        let freed = self.evict_installed(
            request,
            references,
            cluster_id,
            &installed,
            &mut scratch,
            &mut lap,
        );
        self.eviction_scratch = scratch;
        self.meter.enter(resume);
        freed
    }

    fn evict_installed(
        &mut self,
        request: &mut WordRequest,
        references: &ProbeDepthTileReferences,
        cluster_id: u32,
        installed: &InstalledCluster,
        scratch: &mut EvictionScratch,
        lap: &mut SplitLap,
    ) -> Result<bool, ShResidencyDrainError> {
        // Shared words keep a count each, so the run's counts are tested per
        // word; what reaches zero comes out as runs, and everything after
        // works a run at a time.
        scratch.released.clear();
        scratch.released_moments.clear();
        for (start, moments) in installed.probes.runs() {
            let from = scratch.released.len();
            self.storage_refs.release_word_run(
                start,
                moments.len() as u32,
                &mut scratch.released,
            )?;
            for &(begin, end) in &scratch.released[from..] {
                scratch
                    .released_moments
                    .extend_from_slice(&moments[(begin - start) as usize..(end - start) as usize]);
            }
        }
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
        self.meter.enter(ShDrainPhase::EvictionPacking);
        let recorded =
            self.record_evicted_runs(references, &scratch.released, &scratch.released_moments);
        self.meter.enter(ShDrainPhase::EvictionBookkeeping);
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
        }
        lap.charge(&mut self.eviction_split, EvictionStep::RowRefs);

        let mut freed = self.release_nodes(installed, scratch)?;
        lap.charge(&mut self.eviction_split, EvictionStep::Nodes);
        freed |= self.release_sparse_rows(request, installed, scratch)?;
        lap.charge(&mut self.eviction_split, EvictionStep::SparseRows);

        self.pending_promotion.remove(&cluster_id);
        self.sampleable.remove(&cluster_id);
        self.release_unbacked_compose_waits(scratch);
        lap.charge(&mut self.eviction_split, EvictionStep::ComposeWaits);
        self.eviction_split.count_cluster(released_words as usize);

        #[cfg(test)]
        if self.word_changes.probe.per_cluster_reference && !scratch.released.is_empty() {
            self.meter.enter(ShDrainPhase::EvictionPacking);
            self.stage_word_changes(request, references)?;
        }
        Ok(freed)
    }

    /// The cluster's referenced nodes; the ranges of those it held last go
    /// back to the dense allocator together.
    fn release_nodes(
        &mut self,
        installed: &InstalledCluster,
        scratch: &mut EvictionScratch,
    ) -> Result<bool, ShResidencyDrainError> {
        scratch.node_ranges.clear();
        let mut freed = false;
        for node in &installed.referenced_nodes {
            if !self.storage_refs.release_node(node)? {
                continue;
            }
            if let Some(range) = self.node_slots.remove(node) {
                scratch.node_ranges.push(range);
                freed = true;
            }
        }
        super::allocator::release_ranges(&mut self.dense_slots, &mut scratch.node_ranges)?;
        #[cfg(feature = "dev-tools")]
        for range in &scratch.node_ranges {
            self.probe_readback
                .retire_slots(range.start..range.start + range.len);
        }
        Ok(freed)
    }

    /// The cluster's sparse rows: references, row-pair clears and row
    /// refs per row, then each family's pool frees together.
    fn release_sparse_rows(
        &mut self,
        request: &mut WordRequest,
        installed: &InstalledCluster,
        scratch: &mut EvictionScratch,
    ) -> Result<bool, ShResidencyDrainError> {
        scratch.sparse_rows.clear();
        for &(section_id, row) in &installed.sparse_rows {
            if !self.storage_refs.release_sparse_row(&(section_id, row))? {
                continue;
            }
            if section_id == MOVER_CHANNEL_ID {
                // The last cluster carrying this channel cell left: its pooled
                // payload frees in the same batch (`flush_mover_releases`),
                // and the rows it fed are dirty with the cluster's own.
                if self.gpu.is_some() {
                    self.released_mover_cells.push(row);
                }
                continue;
            }
            self.meter.count_released_row();
            self.eviction_split.count_row();
            // A CPU-only state installed its rows without GPU pools, so it
            // has no CSR pair to clear.
            if let Some(gpu) = self.gpu.as_ref() {
                gpu.row_pair_target(section_id, row)?;
                request.row_clears.push((section_id, row));
            }
            scratch.sparse_rows.push((section_id, row));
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
        }
        scratch.sparse_rows.sort_unstable();
        let mut freed = false;
        for family in scratch.sparse_rows.chunk_by(|a, b| a.0 == b.0) {
            if let Some(pool) = self.sparse_pools.get_mut(&family[0].0) {
                freed |=
                    pool.evict_rows(family.iter().map(|&(_, row)| row), &mut scratch.sparse)?;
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
    fn release_unbacked_compose_waits(&mut self, scratch: &mut EvictionScratch) {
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
