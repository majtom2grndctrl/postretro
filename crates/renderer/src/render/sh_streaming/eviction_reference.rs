//! The per-word eviction every drain ran before eviction worked in runs,
//! kept as the equivalence tests' reference (`eviction_tests.rs`).
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency)

use super::requests::WordRequest;
use super::*;

impl ShResidencyState {
    /// `evict`, a word, a node and a sparse row at a time: each word's
    /// reference released, its prior read, both mirrors zeroed and its
    /// affinity row found alone, every row sorted, each pool range freed
    /// alone, and the compose waits rescanned whole.
    pub(super) fn evict_per_word_reference(
        &mut self,
        request: &mut WordRequest,
        references: &ProbeDepthTileReferences,
        cluster_id: u32,
    ) -> Result<bool, ShResidencyDrainError> {
        self.validate_cluster_id(cluster_id)?;
        let resume = self.meter.enter(ShDrainPhase::EvictionBookkeeping);
        let Some(installed) = self.installed.remove(&cluster_id) else {
            self.meter.enter(resume);
            return Ok(false);
        };
        self.meter.count_eviction();
        let mut freed = false;
        let mut sample_updates = Vec::with_capacity(installed.probes.len());
        let mut priors = Vec::with_capacity(installed.probes.len());
        let mut dense_rows = Vec::with_capacity(installed.probes.len());
        for patch in installed.probes.iter() {
            if !self.storage_refs.release_word(patch.dense)? {
                continue;
            }
            self.meter.count_released_words(1);
            priors.push(
                *self
                    .sampled_words
                    .get(patch.dense as usize)
                    .ok_or(ShResidencyDrainError::SlotOverflow)?,
            );
            invalidate_dense_words(
                &mut self.compose_words,
                &mut self.sampled_words,
                patch.dense,
            )?;
            dense_rows.push(self.affinity_row_for_dense(patch.dense)?);
            sample_updates.push((patch.dense, patch.mean_distance, patch.mean_sq_distance));
        }
        for (row, count) in row_counts(dense_rows) {
            self.indirect_dirty_rows.insert(row);
            self.release_row_refs(RowRefTable::IndirectBase, row, count)?;
            if self.direct_required {
                if self.direct_compose_required {
                    self.direct_promotion_dirty_rows.insert(row);
                    self.direct_animated_dirty_rows.insert(row);
                }
                self.release_row_refs(RowRefTable::DirectBase, row, count)?;
            }
        }
        for node in installed.referenced_nodes {
            if !self.storage_refs.release_node(&node)? {
                continue;
            }
            if let Some(range) = self.node_slots.remove(&node) {
                #[cfg(feature = "dev-tools")]
                self.probe_readback
                    .retire_slots(range.start..range.start + range.len);
                self.dense_slots.release(range)?;
                freed = true;
            }
        }
        for (section_id, row) in installed.sparse_rows {
            if !self.storage_refs.release_sparse_row(&(section_id, row))? {
                continue;
            }
            if section_id == MOVER_CHANNEL_ID {
                if self.gpu.is_some() {
                    self.released_mover_cells.push(row);
                }
                continue;
            }
            self.meter.count_released_row();
            if let Some(gpu) = self.gpu.as_ref() {
                self.meter.enter(ShDrainPhase::EvictionPacking);
                gpu.row_pair_target(section_id, row)?;
                request.row_clears.push((section_id, row));
                self.meter.enter(ShDrainPhase::EvictionBookkeeping);
            }
            if let Some(pool) = self.sparse_pools.get_mut(&section_id) {
                freed |= pool.evict(row)?.is_some();
            }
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
        self.pending_promotion.remove(&cluster_id);
        self.sampleable.remove(&cluster_id);
        self.release_unbacked_compose_waits_reference();
        self.meter.enter(ShDrainPhase::EvictionPacking);
        let recorded =
            self.record_word_changes(request, references, &sample_updates, &priors, true);
        self.meter.enter(resume);
        recorded?;
        Ok(freed)
    }

    /// The compose-wait check over every dirty row and pending cluster.
    fn release_unbacked_compose_waits_reference(&mut self) {
        let indirect_idle = !self
            .indirect_dirty_rows
            .iter()
            .any(|row| self.indirect_resident_rows.contains(row));
        let direct_idle = !self
            .direct_promotion_dirty_rows
            .iter()
            .chain(&self.direct_animated_dirty_rows)
            .any(|&row| self.direct_compose_resident(row));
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

/// Invalidate both publicly reachable indirection mirrors before returning a
/// dense slot to the first-fit allocator. The physical tile can retain stale
/// texels, but neither sampling nor compose may address it after this step.
pub(super) fn invalidate_dense_words(
    compose_words: &mut [u32],
    sampled_words: &mut [u32],
    dense: u32,
) -> Result<(), ShResidencyDrainError> {
    let index = usize::try_from(dense).map_err(|_| ShResidencyDrainError::SlotOverflow)?;
    let compose = compose_words
        .get_mut(index)
        .ok_or(ShResidencyDrainError::SlotOverflow)?;
    let sampled = sampled_words
        .get_mut(index)
        .ok_or(ShResidencyDrainError::SlotOverflow)?;
    *compose = 0;
    *sampled = 0;
    Ok(())
}
