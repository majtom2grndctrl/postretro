// Baseline/ack state machine shared by the sparse overlay records: faction sentiment and friendly fire.
// See: context/lib/networking.md §Admission and content parity

use std::collections::HashMap;

use crate::client::baseline_is_newer;

/// Host-side tracker for one complete sparse overlay. It does not share
/// `ServerStateReplication`: an overlay is a dynamic set with no
/// `StateSlotDescriptor`, while each record is still acked and repaired by the
/// same snapshot cadence as state slots.
#[derive(Debug)]
pub(super) struct SparseOverlayReplication<P> {
    current: Vec<P>,
    /// Generation of the overlay lowered into `current`. Unchanged snapshot
    /// frames reuse the existing allocation and lowering.
    cached_generation: Option<u64>,
    baseline_id: u32,
    next_baseline_id: u32,
    /// First baseline issued for the current level/schema generation. A delayed
    /// ack from the preceding generation must not advance a freshly reset client.
    minimum_valid_baseline_id: u32,
    /// `client_id -> latest acknowledged complete-overlay baseline`; zero means a
    /// newly participating client has no baseline and must receive a full set.
    client_baselines: HashMap<u64, u32>,
}

/// One recipient's record: the complete set, against its held baseline when
/// it has one.
pub(super) struct SparseOverlayRecord<'a, P> {
    /// `None` for a full baseline.
    pub(super) baseline_ref: Option<u32>,
    pub(super) baseline_id: u32,
    pub(super) entries: &'a [P],
}

impl<P> Default for SparseOverlayReplication<P> {
    fn default() -> Self {
        Self {
            current: Vec::new(),
            cached_generation: None,
            // Baseline zero means "none held" on both sides. An empty overlay still
            // needs a real initial baseline so a late join can clear stale local data.
            baseline_id: 1,
            next_baseline_id: 2,
            minimum_valid_baseline_id: 1,
            client_baselines: HashMap::new(),
        }
    }
}

impl<P: PartialEq> SparseOverlayReplication<P> {
    #[cfg(test)]
    pub(super) fn entries(&self) -> &[P] {
        &self.current
    }

    pub(super) fn register_client(&mut self, client_id: u64) {
        self.client_baselines.entry(client_id).or_insert(0);
    }

    pub(super) fn remove_client(&mut self, client_id: u64) {
        self.client_baselines.remove(&client_id);
    }

    pub(super) fn reset_client_baselines(&mut self) {
        for baseline in self.client_baselines.values_mut() {
            *baseline = 0;
        }
        // Give the unchanged complete set a fresh identity too. Otherwise a delayed
        // ack from the prior level could make a reset client appear current without
        // ever receiving the required full overlay baseline.
        self.baseline_id = self.next_baseline_id;
        self.minimum_valid_baseline_id = self.baseline_id;
        self.next_baseline_id = self.next_baseline_id.wrapping_add(1).max(1);
    }

    /// Lower the overlay only when its `generation` moved; a changed set takes
    /// a new baseline id. Returns whether it lowered this call. A lowering
    /// error keeps the last encodable set.
    pub(super) fn ingest_lowered(
        &mut self,
        generation: u64,
        lower: impl FnOnce() -> Result<Vec<P>, String>,
    ) -> Result<bool, String> {
        if self.cached_generation == Some(generation) {
            return Ok(false);
        }
        let entries = lower()?;
        if self.current != entries {
            self.current = entries;
            self.baseline_id = self.next_baseline_id;
            self.next_baseline_id = self.next_baseline_id.wrapping_add(1).max(1);
        }
        self.cached_generation = Some(generation);
        Ok(true)
    }

    pub(super) fn apply_ack(&mut self, client_id: u64, baseline: Option<u32>) {
        let Some(acknowledged) = baseline else {
            return;
        };
        let Some(held) = self.client_baselines.get_mut(&client_id) else {
            return;
        };
        // A delayed ack may name the immediately previous complete set after the
        // host has already advanced again. Record that progress anyway: acks advance
        // monotonically, and the client applies any newer complete set whatever
        // reference it names. A forged future id remains outside the issued
        // namespace and is ignored.
        if acknowledged >= self.minimum_valid_baseline_id
            && acknowledged < self.next_baseline_id
            && acknowledged > *held
        {
            *held = acknowledged;
        }
    }

    /// `None` when the recipient is unregistered or already holds the set.
    pub(super) fn record_for_client(&self, client_id: u64) -> Option<SparseOverlayRecord<'_, P>> {
        let held = *self.client_baselines.get(&client_id)?;
        if held == self.baseline_id {
            return None;
        }
        Some(SparseOverlayRecord {
            baseline_ref: (held != 0).then_some(held),
            baseline_id: self.baseline_id,
            entries: &self.current,
        })
    }
}

/// Whether a client adopts a validated complete-set record, given the
/// baseline it holds. Returns the id to hold and ack.
///
/// Each record carries the complete set, so any held baseline older than a
/// delta's id suffices. Without one, leaving the delta unacked retries
/// safely: the host re-emits until it sees an ack. A record at the held id is
/// a resend and is skipped. This runs only for an accepted newest snapshot, so
/// an older id breaks newest-wins; an overlay has no refresh request, and this
/// record already is the complete set a refresh would deliver, so adopt and
/// ack it rather than leave the host resending forever.
pub(super) fn accept_overlay_record(
    held: Option<u32>,
    full_baseline: bool,
    baseline_id: u32,
    label: &str,
) -> Option<u32> {
    if full_baseline {
        return Some(baseline_id);
    }
    match held {
        None => None,
        Some(held) if held == baseline_id => None,
        Some(held) if !baseline_is_newer(baseline_id, held) => {
            log::warn!(
                "[Net] {label} delta {baseline_id} is older than held {held}; adopting it as a complete set"
            );
            Some(baseline_id)
        }
        Some(_) => Some(baseline_id),
    }
}
