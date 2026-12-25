//! Affinity rows, deferred promotion and its compose epochs.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency)

use super::drain_limits::LimitedStep;
use super::requests::WordRequest;
use super::*;

/// Where the promotion a limit stopped part-way resumes: its cluster, which
/// install of it, the next run with the moments of every run before it, and
/// the probes of that run already promoted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PromotionCursor {
    pub(super) cluster_id: u32,
    pub(super) serial: u64,
    run: usize,
    moment_at: usize,
    offset: u32,
}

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

    /// Publish every install whose compose has run, and an unpublished set's
    /// settle clusters without one (`first_compose.rs`), a probe at a time under
    /// the drain's promotion limit: the cluster a limit stopped part-way
    /// resumes first. A cluster's promoted note goes with the request that
    /// holds its last word, so it is sampleable once that lands.
    pub(super) fn promote_completed(
        &mut self,
        request: &mut WordRequest,
        references: &ProbeDepthTileReferences,
    ) -> Result<(), ShResidencyDrainError> {
        let mut ready = promotion_sweep_candidates(&self.pending_promotion);
        // The part-promoted cluster goes first, if it is still the same
        // install; otherwise its cursor is stale.
        if let Some(cursor) = self.promotion_cursor.take()
            && self.pending_promotion.contains(&cursor.cluster_id)
            && self
                .installed
                .get(&cursor.cluster_id)
                .is_some_and(|installed| installed.serial == cursor.serial)
        {
            ready.retain(|&cluster_id| cluster_id != cursor.cluster_id);
            ready.insert(0, cursor.cluster_id);
            self.promotion_cursor = Some(cursor);
        }
        for cluster_id in ready {
            let Some(installed) = self.installed.get(&cluster_id) else {
                continue;
            };
            let resuming = self
                .promotion_cursor
                .is_some_and(|cursor| cursor.cluster_id == cluster_id);
            if !resuming
                && !self.promotes_before_compose(cluster_id)
                && !installed_cluster_is_sampleable(
                    installed,
                    self.indirect_compose_epoch,
                    self.direct_compose_epoch,
                )
            {
                continue;
            }
            if !self.budget.may_continue(LimitedStep::Promotion) {
                break;
            }
            let mut cursor = self.promotion_cursor.take().unwrap_or(PromotionCursor {
                cluster_id,
                serial: installed.serial,
                run: 0,
                moment_at: 0,
                offset: 0,
            });
            if !self.promote_records(request, references, &mut cursor)? {
                self.promotion_cursor = Some(cursor);
                break;
            }
            self.pending_promotion.remove(&cluster_id);
            // Sampleable once this request lands (`land_promotions`).
            self.word_changes.promoted(cluster_id, cursor.serial);
        }
        Ok(())
    }

    /// Promote the cursor's cluster from where it stopped while the budget
    /// allows. Returns whether its last probe is done.
    fn promote_records(
        &mut self,
        request: &mut WordRequest,
        references: &ProbeDepthTileReferences,
        cursor: &mut PromotionCursor,
    ) -> Result<bool, ShResidencyDrainError> {
        let installed = self
            .installed
            .get(&cursor.cluster_id)
            .expect("the promotion cursor names an installed cluster");
        // A shared word another cluster promoted is already published.
        let mut priors = Vec::new();
        let mut updates = Vec::new();
        let required = (
            installed.required_indirect_epoch,
            installed.required_direct_epoch,
        );
        let early = !installed_cluster_is_sampleable(
            installed,
            self.indirect_compose_epoch,
            self.direct_compose_epoch,
        );
        let mut finished = true;
        'runs: while cursor.run < installed.probes.run_count() {
            let (start, moments) = installed.probes.run_at(cursor.run, cursor.moment_at);
            while (cursor.offset as usize) < moments.len() {
                if !self.budget.may_continue_cheap(LimitedStep::Promotion) {
                    finished = false;
                    break 'runs;
                }
                let at = cursor.offset as usize;
                let dense = (start + cursor.offset) as usize;
                if self.sampled_words[dense] != self.compose_words[dense] {
                    priors.push(std::mem::replace(
                        &mut self.sampled_words[dense],
                        self.compose_words[dense],
                    ));
                    let (mean, mean_sq) = moments[at];
                    updates.push((dense as u32, mean, mean_sq));
                }
                self.budget.work.promote_words += 1;
                self.budget.record(LimitedStep::Promotion);
                cursor.offset += 1;
            }
            cursor.moment_at += moments.len();
            cursor.run += 1;
            cursor.offset = 0;
        }
        if early {
            self.owe_first_compose(required, &updates)?;
        }
        #[cfg(feature = "dev-tools")]
        if !updates.is_empty() {
            self.probe_readback.sample_words_changed();
        }
        self.record_word_changes(request, references, &updates, &priors, false)?;
        Ok(finished)
    }

    /// The highest compose epochs any install still needs, those promoted
    /// ahead of their compose included.
    pub(super) fn highest_pending_epochs(&self) -> (u64, u64) {
        self.pending_promotion
            .iter()
            .filter_map(|cluster_id| self.installed.get(cluster_id))
            .fold(
                (
                    self.indirect_compose_epoch.max(self.early_epochs().0),
                    self.direct_compose_epoch.max(self.early_epochs().1),
                ),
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
