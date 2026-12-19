//! A cluster's failure: its cause, the identity it failed under, and when
//! it may retry.
//! See: context/lib/rendering_pipeline.md §4 (Pool growth at device limits)

use std::collections::{BTreeMap, BTreeSet};

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct FailureIdentity {
    pub(super) generation: u64,
    pub(super) content_tag: [u8; 32],
    pub(super) cluster_id: u32,
    pub(super) chunk_hash: [u8; 32],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum FailureCause {
    Read,
    DeviceLimit {
        refused_at: f64,
    },
    /// Fragmentation left no room at the whole-map cap. The cluster is black
    /// until victims open a range, so while it stays a target it retries one
    /// hysteresis window after each refusal, with no need to leave first.
    WholeMapCap {
        refused_at: f64,
    },
}

#[derive(Debug, Clone, Copy)]
pub(super) struct FailureState {
    identity: FailureIdentity,
    pub(super) retry_spent: bool,
    pub(super) read_failed: bool,
    pub(super) cause: FailureCause,
    pub(super) left_target: bool,
    pub(super) left_target_horizon_revision: Option<u64>,
}

impl ShResidencyController {
    pub(super) fn mark_failed(
        &mut self,
        cluster_id: u32,
    ) -> Result<bool, ShResidencyControllerError> {
        self.mark_failure(cluster_id, FailureCause::Read)
    }

    pub(super) fn mark_failure(
        &mut self,
        cluster_id: u32,
        cause: FailureCause,
    ) -> Result<bool, ShResidencyControllerError> {
        let identity = FailureIdentity {
            generation: self.generation,
            content_tag: self.content_tag,
            cluster_id,
            chunk_hash: self.topology.chunk_hashes[cluster_id as usize],
        };
        self.release_permit()?;
        let state = &mut self.states[cluster_id as usize];
        let same_identity = state
            .failure
            .is_some_and(|failure| failure.identity == identity);
        let retry_spent = same_identity && state.failure.is_some_and(|failure| failure.retry_spent);
        // Device refusals retain the independent read retry and warning history.
        let prior_read_failed =
            same_identity && state.failure.is_some_and(|failure| failure.read_failed);
        let should_warn = cause == FailureCause::Read && !prior_read_failed;
        state.failure = Some(FailureState {
            identity,
            retry_spent,
            read_failed: prior_read_failed || cause == FailureCause::Read,
            cause,
            left_target: false,
            left_target_horizon_revision: None,
        });
        self.set_state(cluster_id, ClusterResidencyState::Failed);
        Ok(should_warn)
    }

    /// Failed targets that may read again this update: those this update
    /// touched, the read failures waiting on a horizon change when it
    /// changed, and the whole-map-cap refusals whose window ran out. `changes`
    /// holds each touched cluster's new target; every other cluster keeps
    /// its own. Runs before `changes` apply, so `self.targets` is still the
    /// last update's.
    pub(super) fn transition_failed_retries(
        &mut self,
        changes: &BTreeMap<u32, Option<TargetDirective>>,
        monotonic_seconds: f64,
        horizon_changed: bool,
    ) -> Result<(), ShResidencyControllerError> {
        let mut candidates: BTreeSet<u32> = changes
            .keys()
            .copied()
            .filter(|&cluster_id| {
                self.states[cluster_id as usize].state == ClusterResidencyState::Failed
            })
            .collect();
        if horizon_changed {
            candidates.extend(self.index.read_retries());
        }
        candidates.extend(
            self.index
                .take_due_cap_retries(&mut self.states, monotonic_seconds),
        );
        let mut retries = 0u64;
        for cluster_id in candidates {
            #[cfg(test)]
            {
                self.index.work.retry_checks += 1;
            }
            let targeted_now = changes
                .get(&cluster_id)
                .map_or_else(|| self.targets.contains(&cluster_id), Option::is_some);
            let was_targeted = self.targets.contains(&cluster_id);
            let expected_identity = FailureIdentity {
                generation: self.generation,
                content_tag: self.content_tag,
                cluster_id,
                chunk_hash: self.topology.chunk_hashes[cluster_id as usize],
            };
            let horizon_revision = self.horizon_revision;
            let state = &mut self.states[cluster_id as usize];
            if state.state != ClusterResidencyState::Failed || !targeted_now {
                continue;
            }
            let Some(failure) = &mut state.failure else {
                continue;
            };
            let returned = failure.left_target
                && failure
                    .left_target_horizon_revision
                    .is_some_and(|left_revision| horizon_revision > left_revision);
            let retry_allowed = match failure.cause {
                FailureCause::Read => returned && !failure.retry_spent,
                FailureCause::DeviceLimit { refused_at } => {
                    returned
                        && horizon_changed
                        && !was_targeted
                        && monotonic_seconds - refused_at >= HYSTERESIS_SECONDS
                }
                // A pin never leaves the targets, so this waits on the clock
                // alone. Each refusal restarts it: one re-read per window.
                FailureCause::WholeMapCap { refused_at } => {
                    monotonic_seconds - refused_at >= HYSTERESIS_SECONDS
                }
            };
            if failure.identity == expected_identity && retry_allowed {
                if failure.cause == FailureCause::Read {
                    failure.retry_spent = true;
                }
                failure.left_target = false;
                failure.left_target_horizon_revision = None;
                self.set_state(cluster_id, ClusterResidencyState::Absent);
                retries = retries.checked_add(1).ok_or(
                    ShResidencyControllerError::AccountingOverflow("stream retries"),
                )?;
            }
        }
        self.counters.retries = self.counters.retries.checked_add(retries).ok_or(
            ShResidencyControllerError::AccountingOverflow("stream retries"),
        )?;
        #[cfg(test)]
        self.assert_no_retry_missed(changes, monotonic_seconds, horizon_changed);
        Ok(())
    }

    /// Tests: no failed target the batch walk would retry is left failed.
    #[cfg(test)]
    fn assert_no_retry_missed(
        &self,
        changes: &BTreeMap<u32, Option<TargetDirective>>,
        monotonic_seconds: f64,
        horizon_changed: bool,
    ) {
        for (cluster_id, state) in self.states.iter().enumerate() {
            let cluster_id = cluster_id as u32;
            let targeted_now = changes
                .get(&cluster_id)
                .map_or_else(|| self.targets.contains(&cluster_id), Option::is_some);
            if state.state != ClusterResidencyState::Failed || !targeted_now {
                continue;
            }
            let Some(failure) = state.failure else {
                continue;
            };
            let returned = failure.left_target
                && failure
                    .left_target_horizon_revision
                    .is_some_and(|left_revision| self.horizon_revision > left_revision);
            let missed = match failure.cause {
                FailureCause::Read => returned && !failure.retry_spent,
                FailureCause::DeviceLimit { refused_at } => {
                    returned
                        && horizon_changed
                        && !self.targets.contains(&cluster_id)
                        && monotonic_seconds - refused_at >= HYSTERESIS_SECONDS
                }
                FailureCause::WholeMapCap { refused_at } => {
                    monotonic_seconds - refused_at >= HYSTERESIS_SECONDS
                }
            };
            assert!(!missed, "cluster {cluster_id}'s retry was missed");
        }
    }
}
