//! SH's half of the level-scope drain: target deltas, ready offers, admitted installs.
//! See: context/lib/rendering_pipeline.md §4

use super::*;
#[cfg(any(test, feature = "capture"))]
use crate::streaming::load::LoadRank;
use crate::streaming::request::StreamResource;
#[cfg(any(test, feature = "capture"))]
use crate::streaming::shared_drain::SharedDrain;
use crate::streaming::shared_drain::{LoadOffers, LoadShare};

/// What a drain's first half settled for its second.
#[derive(Debug)]
pub(crate) struct OfferedShDrain {
    evicts: bool,
    /// Read before the offer, which clears some of the waits it counts.
    mandatory_wait_past_trigger: bool,
    mandatory_cap_held: bool,
}

impl ShResidencyController {
    /// Emits a decoded-byte-bounded set of renderer-ready chunks plus an
    /// initial reset or sorted target deltas for the sync-proof path. This path
    /// deliberately names no evictions or capacity victims: the sync-proof
    /// capture path stays a stable no-eviction baseline, so past capacity its
    /// mandatory work grows the pool.
    #[cfg(any(test, feature = "capture"))]
    pub(crate) fn take_drain_batch(&mut self) -> Result<ShDrainBatch, ShResidencyControllerError> {
        self.take_drain_batch_alone(false)
    }

    /// Play's drain policy, and a capture run's over many views. Departed
    /// residents leave first, capacity victims only if mandatory work needs the
    /// room, and every eviction remains only a request until the renderer
    /// reports the release. A pool holding the whole map evicts nothing: see
    /// [`Self::begin_drain`].
    #[cfg(any(test, feature = "capture"))]
    pub(crate) fn take_async_drain_batch(
        &mut self,
    ) -> Result<ShDrainBatch, ShResidencyControllerError> {
        self.take_drain_batch_alone(true)
    }

    /// One async frame's controller work after completions are admitted: the
    /// drain batch first, then new read requests.
    #[cfg(test)]
    pub(crate) fn take_async_drain_batch_and_requests(
        &mut self,
    ) -> Result<(ShDrainBatch, Vec<ShClusterRequest>), ShResidencyControllerError> {
        let batch = self.take_async_drain_batch()?;
        let requests = self.take_requests()?;
        Ok((batch, requests))
    }

    /// Every request the controller's permits allow now, after the drain has
    /// taken what it will install.
    pub(crate) fn take_requests(
        &mut self,
    ) -> Result<Vec<ShClusterRequest>, ShResidencyControllerError> {
        let mut requests = Vec::new();
        while let Some(request) = self.take_next_request()? {
            requests.push(request);
        }
        Ok(requests)
    }

    /// A drain with SH as the only resource: the shared admission over SH's
    /// ready clusters alone.
    #[cfg(any(test, feature = "capture"))]
    fn take_drain_batch_alone(
        &mut self,
        eviction_enabled: bool,
    ) -> Result<ShDrainBatch, ShResidencyControllerError> {
        let mut drain = SharedDrain::default();
        let offered = self.begin_drain(eviction_enabled, &mut drain.offers(LoadRank::Running))?;
        drain
            .admit()
            .map_err(|_| ShResidencyControllerError::AccountingOverflow("drain decoded bytes"))?;
        self.finish_drain(offered, drain.share(LoadRank::Running))
    }

    /// First half of one drain: departed-ready cleanup, then every installable
    /// ready cluster offered to `drain`; none while admitted clusters are
    /// parked. The level-scope owner admits the merged list once, then calls
    /// [`Self::finish_drain`], or [`Self::park_drain`] when the drain does not
    /// run.
    pub(crate) fn begin_drain(
        &mut self,
        eviction_enabled: bool,
        drain: &mut LoadOffers<'_>,
    ) -> Result<OfferedShDrain, ShResidencyControllerError> {
        if !self.in_drain.is_empty()
            || self.departures_requested.is_some()
            || self.victims_requested
        {
            return Err(ShResidencyControllerError::InvalidDrainOutcome(
                "previous drain outcome was not applied before preparing another batch".into(),
            ));
        }
        self.drop_departed_ready()?;
        // While a replacement clear is out nothing is offered until it
        // lands, and the riders are chosen afresh below, the demoted among
        // them.
        if !self.renderer_clearing {
            self.release_demoted_waiters();
        }
        self.refresh_index();
        let mandatory_wait_past_trigger = self.mandatory_wait_past_trigger();
        // `drop_departed_ready` above left only targeted payloads, and no
        // cluster waits on another, so every one of them is installable, as
        // far as the stream's in-hand cap leaves room. While the renderer
        // holds its pool for a sizing the hand-off carries none, and while a
        // replacement clear is out those the cap leaves room for ride
        // uncharged: neither offers any. A mandatory cluster held back only
        // by an optional open placement is named, so the renderer yields it.
        let mut mandatory_cap_held = false;
        if self.renderer_clearing {
            self.ride_under_clear();
        } else if !self.renderer_sizing && self.parked.is_empty() {
            mandatory_cap_held = self.offer_ready(drain);
        }
        Ok(OfferedShDrain {
            evicts: eviction_enabled,
            mandatory_wait_past_trigger,
            mandatory_cap_held,
        })
    }

    /// Second half of one drain: its batch. Target deltas since the last
    /// hand-off, evictions and capacity policy, then the riders and SH's
    /// admitted clusters in admission order, those parked earlier first. The
    /// drain counters record SH's share.
    pub(crate) fn finish_drain(
        &mut self,
        offered: OfferedShDrain,
        drain: LoadShare<'_>,
    ) -> Result<ShDrainBatch, ShResidencyControllerError> {
        let mut batch = ShDrainBatch {
            generation: self.generation,
            content_tag: self.content_tag,
            mandatory_wait_past_trigger: offered.mandatory_wait_past_trigger,
            mandatory_cap_held: offered.mandatory_cap_held,
            ..ShDrainBatch::default()
        };
        self.take_target_changes(&mut batch)?;
        // The running level's clusters compose in the frame that draws them.
        if self.beside {
            batch.settle = self.settling_installs();
        }

        // Eviction is what fragments first-fit. A pool that holds the whole map
        // and has never released a range has no need of it: residents stay, and
        // first-fit from empty leaves no hole.
        let evicts = offered.evicts && !self.pool_holds_whole_map;
        if evicts {
            batch.evictions = self.departed_eviction_order();
        }
        self.departures_requested = (!batch.evictions.is_empty()).then_some(batch.evictions.len());
        // Everything here allocates, so it runs only when mandatory work is
        // waiting, or a shrink wants room: an idle drain names no capacity
        // policy at all.
        if self.mandatory_work_ready() || self.renderer_wants_victims {
            batch.mandatory = self.mandatory_targets();
            if evicts && !batch.mandatory.is_empty() {
                batch.victims = self.capacity_victims();
                self.victims_requested = !batch.victims.is_empty();
            }
        }
        self.note_share(drain)?;
        // The riders the in-hand cap took go ahead of everything admitted,
        // uncharged; none while the renderer holds its pool for a sizing.
        if !self.renderer_sizing {
            self.hand_off_waiting(&mut batch);
        }
        let parked = std::mem::take(&mut self.parked);
        for cluster_id in parked
            .into_iter()
            .chain(drain.admitted_keys(StreamResource::Sh))
        {
            let ready = self
                .ready
                .remove(&cluster_id)
                .expect("an admitted SH key came from the ready map");
            self.in_drain.insert(cluster_id, ready.byte_charge);
            batch.ready.push(ready.prepared);
        }
        Ok(batch)
    }

    /// In place of [`Self::finish_drain`] when the drain does not run this
    /// frame: nothing is handed over, and the targets go on netting. The
    /// clusters just admitted keep their permits, charged against the frame's
    /// budget once, and the next drain that runs carries them; until then
    /// [`Self::begin_drain`] offers nothing.
    pub(crate) fn park_drain(
        &mut self,
        drain: LoadShare<'_>,
    ) -> Result<(), ShResidencyControllerError> {
        self.note_share(drain)?;
        self.parked.extend(drain.admitted_keys(StreamResource::Sh));
        Ok(())
    }

    fn note_share(&mut self, drain: LoadShare<'_>) -> Result<(), ShResidencyControllerError> {
        let share = drain.admission(StreamResource::Sh);
        let mut counters = self.counters;
        Self::add_to_counter(
            &mut counters.decoded_bytes_installed,
            share.bytes,
            "decoded bytes installed",
        )?;
        if share.admitted > 0 {
            counters.last_drain_decoded_bytes = share.bytes;
            counters.max_drain_decoded_bytes = counters.max_drain_decoded_bytes.max(share.bytes);
        }
        if share.left_behind {
            Self::increment_counter(&mut counters.budget_limited_drains, "budget-limited drains")?;
        }
        self.counters = counters;
        Ok(())
    }

    /// The generation's whole target set on its first drain, then only what
    /// changed since the last hand-off.
    fn take_target_changes(
        &mut self,
        batch: &mut ShDrainBatch,
    ) -> Result<(), ShResidencyControllerError> {
        if self.needs_target_reset {
            batch.target_reset = Some(target_bitset(self.topology.cluster_count(), &self.targets)?);
            self.needs_target_reset = false;
            self.index.unsent.clear();
        } else {
            for cluster_id in std::mem::take(&mut self.index.unsent) {
                if self.targets.contains(&cluster_id) {
                    batch.target_add.push(cluster_id);
                } else {
                    batch.target_remove.push(cluster_id);
                }
            }
        }
        #[cfg(test)]
        {
            if batch.target_reset.is_none() {
                let add: Vec<u32> = self
                    .targets
                    .difference(&self.sent_targets)
                    .copied()
                    .collect();
                let remove: Vec<u32> = self
                    .sent_targets
                    .difference(&self.targets)
                    .copied()
                    .collect();
                assert_eq!(
                    (&batch.target_add, &batch.target_remove),
                    (&add, &remove),
                    "the hand-off's target deltas are what changed"
                );
            }
            self.sent_targets = self.targets.clone();
        }
        Ok(())
    }
}

pub(super) fn target_bitset(
    cluster_count: usize,
    targets: &BTreeSet<u32>,
) -> Result<Vec<u64>, ShResidencyControllerError> {
    let words = cluster_count.div_ceil(64);
    let mut bitset = vec![0; words];
    for &cluster_id in targets {
        let index = usize::try_from(cluster_id).map_err(|_| {
            ShResidencyControllerError::InvalidTopology("cluster id exceeds usize".into())
        })?;
        let word = bitset.get_mut(index / 64).ok_or_else(|| {
            ShResidencyControllerError::InvalidTopology("target cluster is out of range".into())
        })?;
        *word |= 1u64 << (index % 64);
    }
    Ok(bitset)
}
