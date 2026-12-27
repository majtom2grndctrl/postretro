//! Visible misses: each drawn, not-Sampleable cluster's cause, counted once
//! per continuous visible episode and, for the walk's tally, once per frame.
//! An episode counts in its first missing frame's bucket, unless any of its
//! frames waits: then it counts in the wait's bucket and in no other.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency)

use std::collections::BTreeSet;

use postretro_renderer::ShMissBuckets;

use super::*;

/// The one bucket a visible miss lands in; see `ShMissBuckets`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MissCause {
    OutsideReach,
    TrimmedByPressure,
    ReadInFlight,
    HeldByDrainBudget,
    WaitingOnStream,
    AwaitingCompose,
    Failed,
    DeviceLimited,
    AtWholeMapCap,
}

impl MissCause {
    fn bucket(self, buckets: &mut ShMissBuckets) -> &mut u64 {
        match self {
            Self::OutsideReach => &mut buckets.outside_reach,
            Self::TrimmedByPressure => &mut buckets.trimmed_by_pressure,
            Self::ReadInFlight => &mut buckets.read_in_flight,
            Self::HeldByDrainBudget => &mut buckets.held_by_drain_budget,
            Self::WaitingOnStream => &mut buckets.waiting_on_stream,
            Self::AwaitingCompose => &mut buckets.awaiting_compose,
            Self::Failed => &mut buckets.failed,
            Self::DeviceLimited => &mut buckets.device_limited,
            Self::AtWholeMapCap => &mut buckets.at_whole_map_cap,
        }
    }
}

impl ShResidencyController {
    /// Count a miss once for each continuous visible episode. Counting every
    /// render frame would turn refresh rate into a diagnostic input and would
    /// hide the useful question: how often did a drawn cluster lack sampleable
    /// residency?
    ///
    /// `drawn` is the frame's real drawn set, whatever targeting may read of
    /// it. Each miss lands in one bucket, read from the cluster's state before
    /// this frame retargets it: the episode's first missing frame's, until a
    /// frame of the episode waits on the stream or the renderer's limits,
    /// which moves the episode into the wait's bucket for good (`open_misses`
    /// keeps where each open episode is filed). Test builds also classify
    /// every missing drawn cluster at this same point, episode or not. A
    /// cluster an optional mirror draws counts in `mirror_misses` alone.
    pub(super) fn record_visible_misses(
        &mut self,
        drawn: &BTreeSet<u32>,
    ) -> Result<(), ShResidencyControllerError> {
        self.sampleable_this_frame.clear();
        let mut open = std::mem::take(&mut self.open_misses);
        open.retain(|id, _| drawn.contains(id) && !self.is_optional_mirror(*id));
        self.open_misses = open;
        let mut open = std::mem::take(&mut self.open_mirror_misses);
        open.retain(|id| drawn.contains(id) && self.is_optional_mirror(*id));
        self.open_mirror_misses = open;
        self.counters.last_frame_drawn_not_resident = 0;
        for &cluster_id in drawn {
            let state = &self.states[cluster_id as usize];
            if state.state != ClusterResidencyState::Sampleable || state.evicting {
                self.record_miss(cluster_id)?;
            }
        }
        Ok(())
    }

    /// Whether only the mirror draws the cluster, as an optional demand that
    /// no pin and no reach within lead L outranks.
    fn is_optional_mirror(&self, cluster_id: u32) -> bool {
        self.mirror_only.contains(&cluster_id)
            && !matches!(
                self.states[cluster_id as usize].class,
                Some(TargetClass::Pinned | TargetClass::Lead)
            )
    }

    /// One drawn, not-sampleable cluster of this frame.
    fn record_miss(&mut self, cluster_id: u32) -> Result<(), ShResidencyControllerError> {
        if self.is_optional_mirror(cluster_id) {
            if self.open_mirror_misses.insert(cluster_id) {
                Self::increment_counter(&mut self.counters.mirror_misses, "mirror misses")?;
            }
            return Ok(());
        }
        self.counters.last_frame_drawn_not_resident += 1;
        let cause = self.miss_cause(cluster_id);
        #[cfg(test)]
        {
            *cause.bucket(&mut self.latest_update_miss_frames) += 1;
        }
        match self.open_misses.get(&cluster_id).copied() {
            None => {
                Self::increment_counter(&mut self.counters.misses, "visible misses")?;
                Self::increment_counter(
                    cause.bucket(&mut self.counters.miss_buckets),
                    "visible miss bucket",
                )?;
                self.open_misses.insert(cluster_id, cause);
            }
            Some(filed)
                if cause == MissCause::WaitingOnStream && filed != MissCause::WaitingOnStream =>
            {
                let from = filed.bucket(&mut self.counters.miss_buckets);
                *from =
                    from.checked_sub(1)
                        .ok_or(ShResidencyControllerError::AccountingUnderflow(
                            "visible miss bucket",
                        ))?;
                Self::increment_counter(
                    cause.bucket(&mut self.counters.miss_buckets),
                    "visible miss bucket",
                )?;
                self.open_misses.insert(cluster_id, cause);
            }
            Some(_) => {}
        }
        Ok(())
    }

    /// The frame just recorded could not compose these clusters, which a
    /// drain had named sampleable ahead of their first compose: it samples
    /// none of them, so each it draws is its miss, awaiting compose, unless
    /// it already counted one before its own drain. A later drain names each
    /// sampleable again.
    pub(crate) fn withdraw_sampleable(
        &mut self,
        withdrawn: &[u32],
    ) -> Result<(), ShResidencyControllerError> {
        for &cluster_id in withdrawn {
            if self.states[cluster_id as usize].state != ClusterResidencyState::Sampleable {
                return Err(ShResidencyControllerError::InvalidDrainOutcome(
                    "renderer withdrew a cluster the controller does not hold sampleable".into(),
                ));
            }
            self.set_state(cluster_id, ClusterResidencyState::InstalledUncomposed);
            let drawn = self.index.prev_visible.contains(&cluster_id)
                || self.drawn_outside_targets.contains(&cluster_id)
                || self.mirror_only.contains(&cluster_id);
            let counted = self.sampleable_this_frame.contains(&cluster_id);
            if drawn && !counted && !self.full_demand && !self.beside {
                self.record_miss(cluster_id)?;
            }
        }
        self.refresh_index();
        Ok(())
    }

    /// The cluster's own state names the cause: no cluster waits on another.
    /// An absent drawn cluster a held frame will not read reads as outside
    /// the reach, because only the reach reads there.
    fn miss_cause(&self, cluster_id: u32) -> MissCause {
        let state = &self.states[cluster_id as usize];
        // Waiting on the stream or on the renderer's limits, its eviction
        // stopped part-way included: the wait's bucket.
        if Self::waits_on_stream(state) || state.evicting {
            return MissCause::WaitingOnStream;
        }
        match state.state {
            ClusterResidencyState::Failed => self.failure_miss_cause(cluster_id),
            ClusterResidencyState::InstalledUncomposed => MissCause::AwaitingCompose,
            ClusterResidencyState::Queued => MissCause::ReadInFlight,
            ClusterResidencyState::Placed => MissCause::WaitingOnStream,
            ClusterResidencyState::Ready => MissCause::HeldByDrainBudget,
            ClusterResidencyState::Absent | ClusterResidencyState::Sampleable => {
                if state.suppressed {
                    MissCause::TrimmedByPressure
                } else if self.targets.contains(&cluster_id) {
                    // Targeted and waiting for a permit or the issuer.
                    MissCause::ReadInFlight
                } else {
                    MissCause::OutsideReach
                }
            }
        }
    }

    /// Settle-set targets the renderer refused for the device's limits. None
    /// lands while the view that wants it holds still: a refused target reads
    /// again only after it leaves.
    #[cfg(feature = "capture")]
    pub(crate) fn settle_targets_past_device_limit(&self) -> usize {
        self.targets
            .iter()
            .filter(|&&cluster_id| {
                self.states[cluster_id as usize]
                    .class
                    .is_some_and(TargetClass::is_settle_target)
                    && self.miss_cause(cluster_id) == MissCause::DeviceLimited
            })
            .count()
    }

    /// The clusters of the latest frame's drawn set that the renderer refused
    /// for the device's limits.
    #[cfg(all(feature = "capture", feature = "observability"))]
    pub(crate) fn drawn_past_device_limit(&self) -> usize {
        self.open_misses
            .keys()
            .filter(|&&cluster_id| self.miss_cause(cluster_id) == MissCause::DeviceLimited)
            .count()
    }

    fn failure_miss_cause(&self, cluster_id: u32) -> MissCause {
        match self.states[cluster_id as usize]
            .failure
            .map(|failure| failure.cause)
        {
            Some(FailureCause::DeviceLimit { .. }) => MissCause::DeviceLimited,
            Some(FailureCause::WholeMapCap { .. }) => MissCause::AtWholeMapCap,
            _ => MissCause::Failed,
        }
    }
}
