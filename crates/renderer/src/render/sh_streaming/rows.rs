//! Affinity rows, deferred promotion and its compose epochs.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency)

use super::requests::WordRequest;
use super::*;

impl ShResidencyState {
    pub(super) fn affinity_row_for_dense(&self, dense: u32) -> Result<u32, ShResidencyDrainError> {
        let [width, height, depth] = self.grid_dimensions();
        let xy = width
            .checked_mul(height)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        if dense
            >= xy
                .checked_mul(depth)
                .ok_or(ShResidencyDrainError::SlotOverflow)?
        {
            return Err(ShResidencyDrainError::SlotOverflow);
        }
        let x = dense % width;
        let y = (dense / width) % height;
        let z = dense / xy;
        let affinity = [x / 4, y / 4, z / 4];
        let affinity_width = width.div_ceil(4);
        let affinity_height = height.div_ceil(4);
        let row = affinity[0]
            .checked_add(
                affinity[1]
                    .checked_mul(affinity_width)
                    .ok_or(ShResidencyDrainError::SlotOverflow)?,
            )
            .and_then(|row| {
                row.checked_add(
                    affinity[2].checked_mul(affinity_width.checked_mul(affinity_height)?)?,
                )
            })
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        Ok(row)
    }

    pub(super) fn promote_completed(
        &mut self,
        request: &mut WordRequest,
        references: &ProbeDepthTileReferences,
    ) -> Result<(), ShResidencyDrainError> {
        let ready = promotion_sweep_candidates(&self.pending_promotion);
        for cluster_id in ready {
            if let Some(installed) = self.installed.get(&cluster_id)
                && installed_cluster_is_sampleable(
                    installed,
                    self.indirect_compose_epoch,
                    self.direct_compose_epoch,
                )
            {
                // A shared word another cluster promoted is already published.
                let mut priors = Vec::new();
                let updates: Vec<_> = installed
                    .probes
                    .iter()
                    .filter_map(|patch| {
                        let dense = patch.dense as usize;
                        (self.sampled_words[dense] != self.compose_words[dense]).then(|| {
                            priors.push(std::mem::replace(
                                &mut self.sampled_words[dense],
                                self.compose_words[dense],
                            ));
                            (patch.dense, patch.mean_distance, patch.mean_sq_distance)
                        })
                    })
                    .collect();
                let serial = installed.serial;
                #[cfg(feature = "dev-tools")]
                if !updates.is_empty() {
                    self.probe_readback.sample_words_changed();
                }
                self.record_word_changes(request, references, &updates, &priors, false)?;
                self.pending_promotion.remove(&cluster_id);
                // Sampleable once this request lands (`land_promotions`).
                self.word_changes.promoted(cluster_id, serial);
            }
        }
        Ok(())
    }

    /// The highest compose epochs any install still awaiting promotion needs.
    pub(super) fn highest_pending_epochs(&self) -> (u64, u64) {
        self.pending_promotion
            .iter()
            .filter_map(|cluster_id| self.installed.get(cluster_id))
            .fold(
                (self.indirect_compose_epoch, self.direct_compose_epoch),
                |(indirect, direct), installed| {
                    (
                        indirect.max(installed.required_indirect_epoch),
                        direct.max(installed.required_direct_epoch),
                    )
                },
            )
    }
}

/// Promotion deliberately observes compose completion from a later drain.
/// Keeping this predicate pure makes the epoch contract testable without a
/// renderer device and prevents a cluster from being published before its
/// required compose passes are ready.
pub(super) fn installed_cluster_is_sampleable(
    installed: &InstalledCluster,
    indirect_compose_epoch: u64,
    direct_compose_epoch: u64,
) -> bool {
    installed.required_indirect_epoch <= indirect_compose_epoch
        && installed.required_direct_epoch <= direct_compose_epoch
}

/// Freeze the sweep candidate set at drain entry. Clusters installed later in
/// the same drain wait for the next sweep, after their compute work has had a
/// chance to encode.
pub(super) fn promotion_sweep_candidates(pending: &BTreeSet<u32>) -> Vec<u32> {
    pending.iter().copied().collect()
}
