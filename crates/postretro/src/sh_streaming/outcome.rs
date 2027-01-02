//! Applying the renderer's drain outcome: what it placed, installed, made
//! sampleable, evicted, refused, deferred or left waiting, checked whole
//! before anything changes.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)

use std::collections::BTreeSet;

use super::*;

impl ShResidencyController {
    /// Applies renderer ownership transfer after one drain. Deferred chunks
    /// are returned intact by the renderer and continue retaining their permit.
    pub(crate) fn apply_drain_outcome(
        &mut self,
        outcome: ShDrainOutcome,
    ) -> Result<(), ShResidencyControllerError> {
        validate_outcome_lists(&outcome)?;
        if outcome
            .evicted
            .iter()
            .chain(&outcome.evicting)
            .any(|&cluster_id| {
                !self.may_evict_this_drain(cluster_id) && !self.states[cluster_id as usize].evicting
            })
        {
            return Err(ShResidencyControllerError::InvalidDrainOutcome(
                "renderer released a cluster that this drain did not request for eviction".into(),
            ));
        }
        let expected: BTreeSet<_> = self.in_drain.keys().copied().collect();
        let returned: BTreeSet<_> = outcome
            .placed
            .iter()
            .chain(&outcome.dropped)
            .chain(&outcome.refused)
            .chain(&outcome.whole_map_refused)
            .chain(&outcome.pool_refused)
            .copied()
            .chain(
                outcome
                    .deferred
                    .iter()
                    .chain(&outcome.waiting)
                    .map(|prepared| prepared.chunk.cluster_id),
            )
            .collect();
        if expected != returned {
            return Err(ShResidencyControllerError::InvalidDrainOutcome(
                "outcome does not account for every drained cluster exactly once".into(),
            ));
        }
        if outcome
            .placed
            .iter()
            .any(|cluster_id| !self.targets.contains(cluster_id))
        {
            return Err(ShResidencyControllerError::InvalidDrainOutcome(
                "renderer placed a cluster that is no longer targeted".into(),
            ));
        }
        for prepared in outcome.deferred.iter().chain(&outcome.waiting) {
            let cluster_id = prepared.chunk.cluster_id;
            let byte_charge = u64::try_from(prepared.chunk.bytes.len()).map_err(|_| {
                ShResidencyControllerError::AccountingOverflow("deferred chunk byte length")
            })?;
            if prepared.generation != self.generation
                || prepared.content_tag != self.content_tag
                || !self.targets.contains(&cluster_id)
                || self.in_drain.get(&cluster_id) != Some(&byte_charge)
            {
                return Err(ShResidencyControllerError::InvalidDrainOutcome(
                    "deferred chunk does not match the current drain".into(),
                ));
            }
        }
        self.preflight_drain_outcome(&outcome)?;
        self.pool_holds_whole_map = outcome.pool_holds_whole_map;
        self.renderer_clearing = outcome.clearing;
        self.renderer_composing = outcome.compose_behind;
        self.renderer_sizing = outcome.pool_held;
        self.renderer_wants_victims = outcome.victims_wanted;
        self.drains += 1;
        // Before this drain's own refusals, which the new size made.
        if outcome.pool_resized {
            for cluster_id in self.lift_suppression() {
                self.mark_reclassify(cluster_id);
            }
        }

        // The renderer reports only actual releases; a cluster it kept stays
        // resident and is retried later. The orderings are re-keyed only once
        // the whole outcome applies, so each id's place still reads what this
        // drain's hand-off named.
        let mut departed = 0usize;
        for &cluster_id in &outcome.evicted {
            departed += usize::from(self.requested_departure(cluster_id));
            let victim = self.requested_victim(cluster_id);
            self.states[cluster_id as usize].evicted = true;
            self.set_evicting(cluster_id, false);
            self.set_state(cluster_id, ClusterResidencyState::Absent);
            Self::increment_counter(&mut self.counters.evictions, "stream evictions")
                .expect("preflight validated eviction counter");
            if victim {
                self.yield_capacity_victim(cluster_id);
            }
        }
        self.apply_evicting(&outcome.evicting);
        // A departure counts as carried until it is evicted: one the renderer
        // did not release stays resident and is requested again next drain,
        // and one stopped part-way, this drain or an earlier one, finishes
        // leaving. An earlier one is in no hand-off's departure order.
        let leaving_since_earlier = self
            .part_evicted
            .iter()
            .filter(|&(&cluster_id, &departure)| departure && !self.requested_departure(cluster_id))
            .count();
        let carried =
            self.departures_requested.take().unwrap_or(0) - departed + leaving_since_earlier;
        self.victims_requested = false;

        // Placed first: one placed and landed in the same drain is placed,
        // then installed.
        self.apply_placed(&outcome.placed);
        self.apply_installed(&outcome.installed);
        self.apply_sampleable(&outcome.sampleable);
        self.sampleable_this_frame = outcome.sampleable;
        for cluster_id in outcome.dropped {
            let byte_charge = self
                .in_drain
                .remove(&cluster_id)
                .expect("outcome ids were checked");
            self.release_ready_charge(byte_charge)
                .expect("preflight validated dropped ready bytes");
            self.release_permit()
                .expect("preflight validated dropped permit");
            self.states[cluster_id as usize].clear_ready_flags();
            self.set_state(cluster_id, ClusterResidencyState::Absent);
        }
        for cluster_id in outcome.refused {
            let refused_at = self.last_time.expect("drained target has an update time");
            self.fail_refused(cluster_id, FailureCause::DeviceLimit { refused_at });
        }
        for cluster_id in outcome.whole_map_refused {
            let refused_at = self.last_time.expect("drained target has an update time");
            self.fail_refused(cluster_id, FailureCause::WholeMapCap { refused_at });
        }
        let mut refused_mirror = Vec::new();
        for cluster_id in outcome.pool_refused {
            let byte_charge = self
                .in_drain
                .remove(&cluster_id)
                .expect("outcome ids were checked");
            self.release_ready_charge(byte_charge)
                .expect("preflight validated pool-refused ready bytes");
            self.release_permit()
                .expect("preflight validated pool-refused permit");
            self.states[cluster_id as usize].clear_ready_flags();
            self.set_state(cluster_id, ClusterResidencyState::Absent);
            if self.states[cluster_id as usize].class == Some(TargetClass::Mirror) {
                refused_mirror.push(cluster_id);
            } else {
                self.yield_capacity_victim(cluster_id);
            }
        }
        for prepared in outcome.deferred {
            let cluster_id = prepared.chunk.cluster_id;
            let tracked = self
                .in_drain
                .remove(&cluster_id)
                .expect("outcome ids were checked");
            let byte_charge = u64::try_from(prepared.chunk.bytes.len())
                .expect("preflight validated deferred chunk byte length");
            debug_assert_eq!(
                byte_charge, tracked,
                "preflight validated deferred byte charge"
            );
            self.ready.insert(
                cluster_id,
                ReadyCluster {
                    prepared,
                    byte_charge,
                },
            );
            // Parked behind a retirement: charged as today's deferral is, a
            // growth's waiter out of its charged set.
            self.states[cluster_id as usize].clear_ready_flags();
            self.set_state(cluster_id, ClusterResidencyState::Ready);
        }
        self.apply_waiting(
            outcome.waiting,
            outcome.open_placement,
            &outcome.waiting_blocked,
            &outcome.charge_spent,
        );
        // A growth refused under ready clusters the drain did not carry: each
        // fails as the growing drain's own refusal does.
        for cluster_id in outcome.growth_refused {
            let refused_at = self.last_time.expect("drained target has an update time");
            self.fail_ready_refused(cluster_id, FailureCause::DeviceLimit { refused_at });
        }
        for cluster_id in outcome.growth_whole_map_refused {
            let refused_at = self.last_time.expect("drained target has an update time");
            self.fail_ready_refused(cluster_id, FailureCause::WholeMapCap { refused_at });
        }
        self.apply_growth_waiters(&outcome.growth_waiters);
        self.mark_held();
        self.make_room_for_mirror(refused_mirror);
        self.refresh_stream_facts(carried);
        self.refresh_index();
        Ok(())
    }

    /// The renderer's promotion of each cluster landed this drain: it is
    /// sampleable from this drain, never the drain that asked, and never
    /// before the renderer says so.
    fn apply_sampleable(&mut self, sampleable: &[u32]) {
        for &cluster_id in sampleable {
            self.set_state(cluster_id, ClusterResidencyState::Sampleable);
        }
    }

    /// A refused install releases its payload and fails only this cluster,
    /// out of any wait it rode in.
    fn fail_refused(&mut self, cluster_id: u32, cause: FailureCause) {
        let byte_charge = self
            .in_drain
            .remove(&cluster_id)
            .expect("outcome ids were checked");
        self.release_ready_charge(byte_charge)
            .expect("preflight validated refused ready bytes");
        self.states[cluster_id as usize].clear_ready_flags();
        self.mark_failure(cluster_id, cause)
            .expect("preflight validated refused permit");
    }

    /// A ready cluster, held with the controller, refused for a growth that
    /// cannot be: its payload goes and it fails as `fail_refused` does.
    fn fail_ready_refused(&mut self, cluster_id: u32, cause: FailureCause) {
        let Some(ready) = self.ready.remove(&cluster_id) else {
            return;
        };
        self.release_ready_charge(ready.byte_charge)
            .expect("a ready cluster's charge is held");
        self.states[cluster_id as usize].clear_ready_flags();
        self.mark_failure(cluster_id, cause)
            .expect("a ready cluster holds its permit");
    }

    /// Validate every arithmetic transition before mutating controller state.
    /// Renderer outcomes cross a subsystem boundary: an overflow must reject
    /// the entire outcome, not release an eviction and then fail an install.
    fn preflight_drain_outcome(
        &self,
        outcome: &ShDrainOutcome,
    ) -> Result<(), ShResidencyControllerError> {
        let mut cpu = self.cpu;
        let mut permits = self.permits_in_use;
        let mut counters = self.counters;

        for &cluster_id in &outcome.evicted {
            // One whose eviction began earlier finishes leaving whatever its
            // targets do meanwhile.
            let finishing = self.states[cluster_id as usize].evicting;
            if !finishing
                && (self.topology.hints.pinned.contains(&cluster_id)
                    || self.states[cluster_id as usize]
                        .class
                        .is_some_and(TargetClass::is_mandatory))
            {
                return Err(ShResidencyControllerError::InvalidDrainOutcome(
                    "renderer attempted to evict a protected SH target".into(),
                ));
            }
            if self.states[cluster_id as usize].state != ClusterResidencyState::Sampleable {
                return Err(ShResidencyControllerError::InvalidDrainOutcome(
                    "renderer released a controller-nonresident cluster".into(),
                ));
            }
            Self::increment_counter(&mut counters.evictions, "stream evictions")?;
        }
        for &cluster_id in &outcome.placed {
            self.preflight_drained_ready_state(cluster_id)?;
        }
        self.preflight_installed(outcome, &mut cpu, &mut permits, &mut counters)?;
        for &cluster_id in outcome
            .dropped
            .iter()
            .chain(&outcome.refused)
            .chain(&outcome.whole_map_refused)
            .chain(&outcome.pool_refused)
        {
            self.preflight_drained_ready_state(cluster_id)?;
            let byte_charge = self.in_drain[&cluster_id];
            cpu.ready.remove(byte_charge, "ready bytes")?;
            permits =
                permits
                    .checked_sub(1)
                    .ok_or(ShResidencyControllerError::AccountingUnderflow(
                        "stream permits",
                    ))?;
        }
        for &cluster_id in &outcome.evicting {
            if self.states[cluster_id as usize].state != ClusterResidencyState::Sampleable {
                return Err(ShResidencyControllerError::InvalidDrainOutcome(
                    "renderer is evicting a controller-nonresident cluster".into(),
                ));
            }
        }
        for &cluster_id in &outcome.sampleable {
            let installed_now = outcome.installed.contains(&cluster_id);
            if self.states[cluster_id as usize].state != ClusterResidencyState::InstalledUncomposed
                && !installed_now
            {
                return Err(ShResidencyControllerError::InvalidDrainOutcome(
                    "renderer made sampleable a cluster the controller has not installed".into(),
                ));
            }
        }
        for prepared in outcome.deferred.iter().chain(&outcome.waiting) {
            let cluster_id = prepared.chunk.cluster_id;
            self.preflight_drained_ready_state(cluster_id)?;
            let byte_charge = u64::try_from(prepared.chunk.bytes.len()).map_err(|_| {
                ShResidencyControllerError::AccountingOverflow("deferred chunk byte length")
            })?;
            if self.in_drain.get(&cluster_id) != Some(&byte_charge) {
                return Err(ShResidencyControllerError::InvalidDrainOutcome(
                    "deferred chunk changed its accounted byte length".into(),
                ));
            }
        }
        Ok(())
    }

    fn preflight_drained_ready_state(
        &self,
        cluster_id: u32,
    ) -> Result<(), ShResidencyControllerError> {
        if self.states[cluster_id as usize].state != ClusterResidencyState::Ready {
            return Err(ShResidencyControllerError::InvalidDrainOutcome(
                "renderer outcome names a controller-nonready drained cluster".into(),
            ));
        }
        Ok(())
    }

    /// Tests: a renderer stand-in reports every installed cluster's
    /// promotion landed.
    #[cfg(test)]
    pub(crate) fn promote_composed_clusters(&mut self) {
        let installed: Vec<u32> = (0..self.states.len() as u32)
            .filter(|&cluster_id| {
                self.states[cluster_id as usize].state == ClusterResidencyState::InstalledUncomposed
            })
            .collect();
        self.apply_sampleable(&installed);
        self.refresh_index();
    }
}

pub(super) fn validate_outcome_lists(
    outcome: &ShDrainOutcome,
) -> Result<(), ShResidencyControllerError> {
    let mut ids = BTreeSet::new();
    for &cluster_id in outcome
        .placed
        .iter()
        .chain(&outcome.dropped)
        .chain(&outcome.refused)
        .chain(&outcome.whole_map_refused)
        .chain(&outcome.pool_refused)
        .chain(&outcome.evicted)
        .chain(&outcome.evicting)
    {
        if !ids.insert(cluster_id) {
            return Err(ShResidencyControllerError::InvalidDrainOutcome(
                "placed, dropped, refused, and evicted ids must not overlap or repeat".into(),
            ));
        }
    }
    for prepared in outcome.deferred.iter().chain(&outcome.waiting) {
        if !ids.insert(prepared.chunk.cluster_id) {
            return Err(ShResidencyControllerError::InvalidDrainOutcome(
                "deferred id overlaps another outcome".into(),
            ));
        }
    }
    // A growth's refusals fail ready clusters the drain did not carry: none
    // is placed, returned or named twice.
    for &cluster_id in outcome
        .growth_refused
        .iter()
        .chain(&outcome.growth_whole_map_refused)
    {
        if !ids.insert(cluster_id) {
            return Err(ShResidencyControllerError::InvalidDrainOutcome(
                "a growth refusal names a cluster the drain carried, or repeats".into(),
            ));
        }
    }
    let mut blocked = BTreeSet::new();
    for &cluster_id in &outcome.waiting_blocked {
        let waiting = outcome
            .waiting
            .iter()
            .any(|prepared| prepared.chunk.cluster_id == cluster_id);
        if !waiting || !blocked.insert(cluster_id) || outcome.open_placement == Some(cluster_id) {
            return Err(ShResidencyControllerError::InvalidDrainOutcome(
                "a blocked id is not a waiting cluster, repeats, or is the open placement".into(),
            ));
        }
    }
    let mut spent = BTreeSet::new();
    for &cluster_id in &outcome.charge_spent {
        if !blocked.contains(&cluster_id) || !spent.insert(cluster_id) {
            return Err(ShResidencyControllerError::InvalidDrainOutcome(
                "a spent charge names no blocked waiting cluster, or repeats".into(),
            ));
        }
    }
    if let Some(open) = outcome.open_placement
        && !outcome
            .waiting
            .iter()
            .any(|prepared| prepared.chunk.cluster_id == open)
    {
        return Err(ShResidencyControllerError::InvalidDrainOutcome(
            "the open placement is not among the waiting clusters".into(),
        ));
    }
    // A promotion lands at least a drain after its install, but a stand-in
    // may land both at once: a sampleable id repeats nothing but
    // `installed`.
    let mut sampleable = BTreeSet::new();
    for &cluster_id in &outcome.sampleable {
        if !sampleable.insert(cluster_id)
            || ids.contains(&cluster_id) && !outcome.placed.contains(&cluster_id)
        {
            return Err(ShResidencyControllerError::InvalidDrainOutcome(
                "a sampleable id repeats or overlaps another outcome".into(),
            ));
        }
    }
    // An install lands in the drain that placed it, or a later one; it can
    // be in `placed` too, never in another list, and never twice.
    let mut installed = BTreeSet::new();
    for &cluster_id in &outcome.installed {
        if !installed.insert(cluster_id)
            || (ids.contains(&cluster_id) && !outcome.placed.contains(&cluster_id))
        {
            return Err(ShResidencyControllerError::InvalidDrainOutcome(
                "an installed id repeats or overlaps another outcome".into(),
            ));
        }
    }
    Ok(())
}
