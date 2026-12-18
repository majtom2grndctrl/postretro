//! Loader-to-renderer drain lifecycle and synchronous proof gate.
//! See: context/lib/rendering_pipeline.md §4

use std::collections::BTreeSet;

use super::*;

impl ShResidencyController {
    /// Reads at most one target chunk synchronously. This is intentionally a
    /// proof-only entry point (sync-proof mode); in async mode the workers
    /// read.
    pub(crate) fn read_one_sync_at_target_time(
        &mut self,
    ) -> Result<SyncReadResult, ShResidencyControllerError> {
        if self.manifest.is_none() {
            return Err(ShResidencyControllerError::MissingManifest);
        }
        let Some(request) = self.take_next_request()? else {
            return Ok(SyncReadResult::NoTargetReady);
        };
        let manifest = self
            .manifest
            .as_ref()
            .ok_or(ShResidencyControllerError::MissingManifest)?;
        let stored_len = manifest.payloads().index[request.cluster_id as usize].payload_len;
        let decoded_len = manifest.decoded_chunk_len(request.cluster_id);
        self.cpu.encoded.add(stored_len, "encoded bytes")?;
        let decoded = manifest.read_and_decode_cluster(request.cluster_id);
        self.cpu.encoded.remove(stored_len, "encoded bytes")?;
        match decoded {
            Ok(chunk) => {
                self.cpu.decoding.add(decoded_len, "decoding bytes")?;
                self.cpu.decoding.remove(decoded_len, "decoding bytes")?;
                let admission = self.admit_prepared(PreparedShCluster {
                    generation: request.generation,
                    content_tag: request.content_tag,
                    chunk,
                })?;
                debug_assert_eq!(admission, ShDrainAdmission::Ready);
                Ok(SyncReadResult::Prepared(request.cluster_id))
            }
            Err(error) => {
                let _ = self.mark_failed(request.cluster_id)?;
                Err(ShResidencyControllerError::SourceRead(error))
            }
        }
    }

    /// Reserves one lifecycle permit for the next worker or synchronous source
    /// read. Workers receive the returned identity without introducing an
    /// app-owned type at the renderer boundary.
    pub(crate) fn take_next_request(
        &mut self,
    ) -> Result<Option<ShClusterRequest>, ShResidencyControllerError> {
        if self.permits_in_use >= MAX_STREAM_PERMITS {
            return Ok(None);
        }
        let Some(cluster_id) = self.next_request_cluster() else {
            return Ok(None);
        };
        if self.states[cluster_id as usize].evicted {
            Self::increment_counter(&mut self.counters.rereads, "stream re-reads")?;
        }
        self.permits_in_use += 1;
        let state = &mut self.states[cluster_id as usize];
        state.state = ClusterResidencyState::Queued;
        state.evicted = false;
        // A requested cluster is targeted, so it has a class; Hysteresis, the
        // least urgent targeted class, should it ever lack one.
        debug_assert!(state.class.is_some(), "cluster {cluster_id} has a class");
        let class = state
            .class
            .map_or(DrainClass::Hysteresis, TargetClass::drain_class);
        Ok(Some(ShClusterRequest {
            generation: self.generation,
            content_tag: self.content_tag,
            cluster_id,
            chunk_hash: self.topology.chunk_hashes[cluster_id as usize],
            class,
        }))
    }

    /// A request the I/O issuer skipped because its cluster left the target
    /// set before the read. It returns to `Absent` with its permit released
    /// even if the cluster is targeted again by now: no bytes were read, so
    /// the next request simply re-issues it. Never a failure, never a warning.
    pub(crate) fn admit_cancelled_request(
        &mut self,
        request: ShClusterRequest,
    ) -> Result<(), ShResidencyControllerError> {
        if !self.matches_completion_identity(request)
            || self.states[request.cluster_id as usize].state != ClusterResidencyState::Queued
        {
            return Ok(());
        }
        let mut cancelled_requests = self.counters.cancelled_requests;
        Self::increment_counter(&mut cancelled_requests, "cancelled requests")?;
        self.release_permit()?;
        self.states[request.cluster_id as usize].state = ClusterResidencyState::Absent;
        self.counters.cancelled_requests = cancelled_requests;
        Ok(())
    }

    /// A failed worker completion releases exactly the request's permit and
    /// returns whether its identity is eligible for the one warning. A stale
    /// generation or changed chunk identity cannot fail a new request.
    pub(crate) fn admit_failed_request(
        &mut self,
        request: ShClusterRequest,
    ) -> Result<bool, ShResidencyControllerError> {
        if !self.matches_completion_identity(request)
            || self.states[request.cluster_id as usize].state != ClusterResidencyState::Queued
        {
            return Ok(false);
        }
        if !self.targets.contains(&request.cluster_id) {
            self.release_permit()?;
            self.states[request.cluster_id as usize].state = ClusterResidencyState::Absent;
            return Ok(false);
        }
        self.mark_failed(request.cluster_id)
    }

    #[cfg(test)]
    pub(crate) fn matches_queued_request(&self, request: ShClusterRequest) -> bool {
        self.matches_completion_identity(request)
            && self.targets.contains(&request.cluster_id)
            && self.states[request.cluster_id as usize].state == ClusterResidencyState::Queued
    }

    pub(crate) fn matches_completion_identity(&self, request: ShClusterRequest) -> bool {
        request.generation == self.generation
            && request.content_tag == self.content_tag
            && self.topology.chunk_hashes.get(request.cluster_id as usize)
                == Some(&request.chunk_hash)
    }

    /// Accepts a loader-decoded payload. Stale or departed work is dropped on
    /// the app side before renderer admission, releasing its permit exactly
    /// once. A checked loader decode has already verified the chunk hash.
    pub(crate) fn admit_prepared(
        &mut self,
        prepared: PreparedShCluster,
    ) -> Result<ShDrainAdmission, ShResidencyControllerError> {
        // Counted in encoded bytes so the figure shares a unit with the
        // workers' read counters; a foreign cluster id counts no bytes.
        let read_bytes = self
            .topology
            .encoded_chunk_bytes
            .get(prepared.chunk.cluster_id as usize)
            .copied()
            .unwrap_or(0);
        let admission = self.admit_prepared_payload(prepared)?;
        if admission != ShDrainAdmission::Ready {
            let mut counters = self.counters;
            Self::increment_counter(&mut counters.discarded_reads, "discarded reads")?;
            Self::add_to_counter(
                &mut counters.discarded_read_bytes,
                read_bytes,
                "discarded read bytes",
            )?;
            self.counters = counters;
        }
        Ok(admission)
    }

    fn admit_prepared_payload(
        &mut self,
        prepared: PreparedShCluster,
    ) -> Result<ShDrainAdmission, ShResidencyControllerError> {
        let cluster_id = prepared.chunk.cluster_id;
        let Some(state) = self.states.get(cluster_id as usize) else {
            return Ok(ShDrainAdmission::DroppedStale);
        };
        if prepared.generation != self.generation || prepared.content_tag != self.content_tag {
            // This controller may already have a fresh request for the same
            // cluster. A mismatched completion belongs to another session and
            // must not consume that request's permit or change its state.
            return Ok(ShDrainAdmission::DroppedStale);
        }
        if !self.targets.contains(&cluster_id) {
            if state.state == ClusterResidencyState::Queued {
                self.release_permit()?;
                self.states[cluster_id as usize].state = ClusterResidencyState::Absent;
            }
            return Ok(ShDrainAdmission::DroppedNotTargeted);
        }
        if state.state != ClusterResidencyState::Queued || self.ready.contains_key(&cluster_id) {
            return Ok(ShDrainAdmission::DroppedDuplicate);
        }
        let byte_charge = u64::try_from(prepared.chunk.bytes.len()).map_err(|_| {
            ShResidencyControllerError::AccountingOverflow("ready chunk byte length")
        })?;
        self.cpu.ready.add(byte_charge, "ready bytes")?;
        self.ready_row.set_reserved(self.cpu.ready.current_bytes);
        self.ready.insert(
            cluster_id,
            ReadyCluster {
                prepared,
                byte_charge,
            },
        );
        let state = &mut self.states[cluster_id as usize];
        state.state = ClusterResidencyState::Ready;
        // Held back by the in-hand cap only once an offer leaves it out.
        state.cap_held = false;
        state.placing = false;
        Ok(ShDrainAdmission::Ready)
    }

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
        self.drains += 1;

        // The renderer reports only actual releases; a cluster it kept stays
        // resident and is retried later.
        for &cluster_id in &outcome.evicted {
            self.states[cluster_id as usize].state = ClusterResidencyState::Absent;
            self.states[cluster_id as usize].evicted = true;
            self.states[cluster_id as usize].evicting = false;
            Self::increment_counter(&mut self.counters.evictions, "stream evictions")
                .expect("preflight validated eviction counter");
            if self.in_drain_victims.contains(&cluster_id) {
                self.yield_capacity_victim(cluster_id);
            }
        }
        self.apply_evicting(&outcome.evicting);
        // A departure the renderer did not release stays resident and is
        // requested again next drain, or, stopped part-way, finishes
        // leaving: carried over.
        let carried = self
            .in_drain_evictions
            .iter()
            .filter(|&&cluster_id| {
                self.states[cluster_id as usize].state != ClusterResidencyState::Absent
            })
            .count();
        self.in_drain_evictions.clear();
        self.in_drain_victims.clear();

        // Placed first: one placed and landed in the same drain is placed,
        // then installed.
        self.apply_placed(&outcome.placed);
        self.apply_installed(&outcome.installed);
        for cluster_id in outcome.dropped {
            let byte_charge = self
                .in_drain
                .remove(&cluster_id)
                .expect("outcome ids were checked");
            self.release_ready_charge(byte_charge)
                .expect("preflight validated dropped ready bytes");
            self.release_permit()
                .expect("preflight validated dropped permit");
            self.states[cluster_id as usize].state = ClusterResidencyState::Absent;
        }
        for cluster_id in outcome.refused {
            let refused_at = self.last_time.expect("drained target has an update time");
            self.fail_refused(cluster_id, FailureCause::DeviceLimit { refused_at });
        }
        for cluster_id in outcome.whole_map_refused {
            let refused_at = self.last_time.expect("drained target has an update time");
            self.fail_refused(cluster_id, FailureCause::WholeMapCap { refused_at });
        }
        for cluster_id in outcome.pool_refused {
            let byte_charge = self
                .in_drain
                .remove(&cluster_id)
                .expect("outcome ids were checked");
            self.release_ready_charge(byte_charge)
                .expect("preflight validated pool-refused ready bytes");
            self.release_permit()
                .expect("preflight validated pool-refused permit");
            self.states[cluster_id as usize].state = ClusterResidencyState::Absent;
            self.yield_capacity_victim(cluster_id);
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
            let state = &mut self.states[cluster_id as usize];
            state.state = ClusterResidencyState::Ready;
            // Parked behind a retirement: charged as today's deferral is.
            state.waiting = false;
            state.waiting_mandatory = false;
            state.placing = false;
        }
        self.apply_waiting(outcome.waiting, outcome.open_placement);
        self.refresh_stream_facts(carried);
        Ok(())
    }

    /// A refused install releases its payload and fails only this cluster.
    fn fail_refused(&mut self, cluster_id: u32, cause: FailureCause) {
        let byte_charge = self
            .in_drain
            .remove(&cluster_id)
            .expect("outcome ids were checked");
        self.release_ready_charge(byte_charge)
            .expect("preflight validated refused ready bytes");
        self.mark_failure(cluster_id, cause)
            .expect("preflight validated refused permit");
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

    /// The renderer calls this only at the next pre-compose drain after the
    /// prior frame's compose submission. That one-frame delay is what keeps a
    /// newly installed cluster's sample word invalid during its compose work.
    pub(crate) fn promote_composed_clusters(&mut self) {
        for state in &mut self.states {
            if state.state == ClusterResidencyState::InstalledUncomposed {
                state.state = ClusterResidencyState::Sampleable;
            }
        }
    }

    /// A horizon change makes optional work eligible again: the pool may have
    /// room for a new view, and only the renderer can say.
    pub(crate) fn clear_optional_suppression(&mut self) {
        for state in &mut self.states {
            state.suppressed = false;
        }
    }
}
