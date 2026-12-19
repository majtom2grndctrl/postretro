//! A cluster's way to the drain: requests, the synchronous proof gate, and
//! admission of read, failed or cancelled completions.
//! See: context/lib/rendering_pipeline.md §4

use super::*;
use postretro_level_loader::{ShChunkChecker, check_sh_chunk};

impl ShResidencyController {
    /// Reads at most one target chunk synchronously, running `checker` (the
    /// renderer's content checks) beside its decode, as a worker does. This
    /// is intentionally a proof-only entry point (sync-proof mode); in async
    /// mode the workers read.
    pub(crate) fn read_one_sync_at_target_time(
        &mut self,
        checker: Option<&dyn ShChunkChecker>,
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
                let verdict = check_sh_chunk(checker, &chunk);
                let admission = self.admit_prepared(PreparedShCluster {
                    generation: request.generation,
                    content_tag: request.content_tag,
                    chunk,
                    verdict,
                })?;
                debug_assert_eq!(admission, ShDrainAdmission::Ready);
                Ok(SyncReadResult::Prepared(request.cluster_id))
            }
            Err(error) => {
                let _ = self.mark_failed(request.cluster_id)?;
                self.refresh_index();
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
        self.refresh_index();
        let Some(cluster_id) = self.next_request_cluster() else {
            return Ok(None);
        };
        if self.states[cluster_id as usize].evicted {
            Self::increment_counter(&mut self.counters.rereads, "stream re-reads")?;
        }
        self.permits_in_use += 1;
        self.set_state(cluster_id, ClusterResidencyState::Queued);
        self.refresh_index();
        let state = &mut self.states[cluster_id as usize];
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
        self.set_state(request.cluster_id, ClusterResidencyState::Absent);
        self.refresh_index();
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
            self.set_state(request.cluster_id, ClusterResidencyState::Absent);
            self.refresh_index();
            return Ok(false);
        }
        let warn = self.mark_failed(request.cluster_id);
        self.refresh_index();
        warn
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
                self.set_state(cluster_id, ClusterResidencyState::Absent);
                self.refresh_index();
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
        let (sizing, clearing) = (self.renderer_sizing, self.renderer_clearing);
        let mandatory = self.is_mandatory_target(cluster_id);
        let state = &mut self.states[cluster_id as usize];
        // A fresh payload: nothing an earlier read's wait left applies. Held
        // back by the in-hand cap only once an offer leaves it out.
        state.clear_ready_flags();
        // Held out of the hand-off while the renderer sizes a growth; while
        // a replacement clear is out, it waits, riding each hand-off
        // uncharged.
        state.sizing_held = sizing;
        state.waiting = clearing;
        state.waiting_mandatory = clearing && mandatory;
        self.set_state(cluster_id, ClusterResidencyState::Ready);
        self.refresh_index();
        Ok(ShDrainAdmission::Ready)
    }
}
