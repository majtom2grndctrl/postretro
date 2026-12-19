//! The renderer's write stream as the controller sees it: placed clusters
//! whose writes are out, the in-hand cap on their bytes, and their landing.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool, Write stream)

use super::*;
use crate::streaming::drain_budget::{DrainItem, DrainRank};
use crate::streaming::shared_drain::SharedDrain;

/// The most placed, unlanded SH payload bytes the stream holds. At the cap
/// no SH item is offered to the shared drain; a cluster larger than the cap
/// is offered alone once the stream is empty. Four play drains' budget, as
/// the lightmap's in-hand pair cap is: 32 MiB. Task 7's replay peaked at
/// 31.2 MiB in hand on the Mac's glossy route and 27.8 MiB on the 1660's.
/// Provisional (`streaming-frame-bounds--sh-pool` Task 7), the owner's.
pub(crate) const MAX_SH_IN_HAND_BYTES: u64 =
    4 * crate::streaming::drain_budget::MAX_INSTALL_DECODED_BYTES_PER_DRAIN;

/// A placed cluster whose writes are out.
#[derive(Debug, Clone, Copy)]
pub(super) struct PlacedCluster {
    /// Its ready-byte charge: what the in-hand cap counts.
    byte_charge: u64,
    /// The drain that placed it.
    drain: u64,
}

impl ShResidencyController {
    /// Placed payload bytes whose writes have not landed.
    pub(crate) fn in_hand_bytes(&self) -> u64 {
        self.placed.values().map(|placed| placed.byte_charge).sum()
    }

    /// The write stream after the latest drain.
    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub(crate) fn stream_facts(&self) -> ShStreamFacts {
        self.stream_facts
    }

    /// Ready or placed, the cluster waits on the stream: the `waiting on
    /// stream` miss bucket's cause.
    pub(super) fn waits_on_stream(state: &ClusterState) -> bool {
        state.state == ClusterResidencyState::Placed
            || (state.state == ClusterResidencyState::Ready
                && (state.cap_held || state.waiting || state.sizing_held))
    }

    /// After a drain's outcome: each cluster in the stream wait keeps the
    /// drain its wait began, and each of a mandatory class the drain it was
    /// first found mandatory there, and the facts read the longest of each.
    /// Walks only the ready and placed clusters, each holding a stream
    /// permit, so the walk is bounded by the permits.
    pub(super) fn refresh_stream_facts(&mut self, carried: usize) {
        let drain = self.drains;
        let states = &self.states;
        self.stream_waits
            .retain(|&cluster_id, _| Self::waits_on_stream(&states[cluster_id as usize]));
        for &cluster_id in self.placed.keys().chain(self.ready.keys()) {
            if Self::waits_on_stream(&states[cluster_id as usize]) {
                self.stream_waits.entry(cluster_id).or_insert(drain);
            }
        }
        let is_mandatory = |cluster_id: u32| {
            states[cluster_id as usize]
                .class
                .is_some_and(TargetClass::is_mandatory)
        };
        let waits = &self.stream_waits;
        self.mandatory_waits
            .retain(|&cluster_id, _| waits.contains_key(&cluster_id) && is_mandatory(cluster_id));
        let (mut longest, mut mandatory) = (0, 0);
        for (&cluster_id, &since) in &self.stream_waits {
            let wait = drain - since + 1;
            self.report_wait_past_ceiling(cluster_id, wait);
            longest = longest.max(wait);
            if is_mandatory(cluster_id) {
                mandatory = mandatory.max(wait);
                self.mandatory_waits.entry(cluster_id).or_insert(drain);
            }
        }
        let while_mandatory = self
            .mandatory_waits
            .values()
            .map(|&since| drain - since + 1)
            .max()
            .unwrap_or(0);
        self.stream_facts = ShStreamFacts {
            carried_departures: u32::try_from(carried).unwrap_or(u32::MAX),
            waiting_clusters: u32::try_from(self.stream_waits.len()).unwrap_or(u32::MAX),
            longest_wait_drains: longest,
            longest_mandatory_wait_drains: mandatory,
            longest_wait_while_mandatory_drains: while_mandatory,
            in_hand_bytes: self.in_hand_bytes(),
            ..self.stream_facts
        };
    }

    /// Offer the ready clusters to `drain` in today's order while they fit
    /// the room the in-hand cap leaves: the first that does not fit stops the
    /// offer, and it and every later one wait with the controller, uncharged
    /// (counted in the stream-wait bucket). With the stream empty, a first
    /// cluster larger than the cap is offered alone. Below the cap with room
    /// for them all, the offer is today's.
    pub(super) fn offer_ready(&mut self, drain: &mut SharedDrain) {
        let mut offers: Vec<(DrainRank, u64)> = self
            .ready
            .iter()
            .filter(|&(&cluster_id, _)| !self.states[cluster_id as usize].waiting)
            .map(|(&cluster_id, ready)| {
                let state = &self.states[cluster_id as usize];
                (
                    DrainRank::sh(
                        state.class.unwrap_or(TargetClass::Hysteresis).drain_class(),
                        Self::offer_priority(state),
                        cluster_id,
                    ),
                    ready.byte_charge,
                )
            })
            .collect();
        offers.sort_unstable();
        let stream_empty = self.placed.is_empty();
        let room = MAX_SH_IN_HAND_BYTES.saturating_sub(self.in_hand_bytes());
        let mut offered = 0u64;
        let mut held = false;
        for (index, (rank, bytes)) in offers.into_iter().enumerate() {
            let alone = stream_empty && index == 0;
            held |= !alone && offered.saturating_add(bytes) > room;
            self.states[rank.key() as usize].cap_held = held;
            if held {
                continue;
            }
            offered = offered.saturating_add(bytes);
            drain.offer(DrainItem { rank, bytes });
            if alone && bytes > room {
                // Over the cap: it goes alone.
                held = true;
            }
        }
    }

    /// The outcome's placed clusters leave the ready phase for the stream:
    /// each keeps its permit and ready charge, and is offered no more.
    pub(super) fn apply_placed(&mut self, placed: &[u32]) {
        for &cluster_id in placed {
            let byte_charge = self
                .in_drain
                .remove(&cluster_id)
                .expect("outcome ids were checked");
            self.placed.insert(
                cluster_id,
                PlacedCluster {
                    byte_charge,
                    drain: self.drains,
                },
            );
            let state = &mut self.states[cluster_id as usize];
            state.cap_held = false;
            state.waiting = false;
            state.waiting_mandatory = false;
            state.growth_charged = false;
            state.placing = false;
            self.set_state(cluster_id, ClusterResidencyState::Placed);
        }
    }

    /// The outcome's installed clusters: their writes landed, so their
    /// permit and ready charge go back. A cluster that left the targets
    /// meanwhile is installed all the same, and departs once Sampleable.
    /// The stream facts keep the largest one's landing time.
    pub(super) fn apply_installed(&mut self, installed: &[u32]) {
        let mut largest = (0, 0);
        for &cluster_id in installed {
            let PlacedCluster { byte_charge, drain } = self
                .placed
                .remove(&cluster_id)
                .expect("preflight checked every installed cluster was placed");
            if byte_charge > largest.0 {
                largest = (byte_charge, self.drains - drain);
            }
            self.release_ready_charge(byte_charge)
                .expect("preflight validated installed ready bytes");
            self.release_permit()
                .expect("preflight validated installed permit");
            self.set_state(cluster_id, ClusterResidencyState::InstalledUncomposed);
            Self::increment_counter(&mut self.counters.installs, "stream installs")
                .expect("preflight validated install counter");
        }
        (
            self.stream_facts.largest_landed_bytes,
            self.stream_facts.largest_landed_drains,
        ) = largest;
    }

    /// Check what `apply_installed` will release against the ledgers it
    /// releases from, before anything changes.
    pub(super) fn preflight_installed(
        &self,
        outcome: &ShDrainOutcome,
        cpu: &mut CpuPhaseLedger,
        permits: &mut usize,
        counters: &mut ShResidencyCounters,
    ) -> Result<(), ShResidencyControllerError> {
        for &cluster_id in &outcome.installed {
            let byte_charge = match self.placed.get(&cluster_id) {
                Some(placed) => placed.byte_charge,
                None if outcome.placed.contains(&cluster_id) => self.in_drain[&cluster_id],
                None => {
                    return Err(ShResidencyControllerError::InvalidDrainOutcome(
                        "renderer installed a cluster it never placed".into(),
                    ));
                }
            };
            cpu.ready.remove(byte_charge, "ready bytes")?;
            *permits =
                permits
                    .checked_sub(1)
                    .ok_or(ShResidencyControllerError::AccountingUnderflow(
                        "stream permits",
                    ))?;
            Self::increment_counter(&mut counters.installs, "stream installs")?;
        }
        Ok(())
    }
}
