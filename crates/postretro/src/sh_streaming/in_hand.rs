//! The renderer's write stream as the controller sees it: placed clusters
//! whose writes are out, the in-hand cap on their bytes, and their landing.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool, Write stream)

use super::*;
use crate::streaming::drain_budget::{DrainItem, DrainRank};
use crate::streaming::shared_drain::SharedDrain;

/// The most placed, unlanded SH payload bytes the stream holds. At the cap
/// no SH item is offered to the shared drain; a cluster larger than the cap
/// is offered alone once the stream is empty. Four play drains' budget, as
/// the lightmap's in-hand pair cap is. Provisional: Task 7 of
/// `streaming-frame-bounds--sh-pool` proposes it within SH's share.
pub(crate) const MAX_SH_IN_HAND_BYTES: u64 =
    4 * crate::streaming::drain_budget::MAX_INSTALL_DECODED_BYTES_PER_DRAIN;

impl ShResidencyController {
    /// Placed payload bytes whose writes have not landed.
    pub(crate) fn in_hand_bytes(&self) -> u64 {
        self.placed.values().sum()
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
            .map(|(&cluster_id, ready)| {
                let state = &self.states[cluster_id as usize];
                (
                    DrainRank::sh(
                        state.class.unwrap_or(TargetClass::Hysteresis).drain_class(),
                        state.effective_priority,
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
            self.placed.insert(cluster_id, byte_charge);
            let state = &mut self.states[cluster_id as usize];
            state.state = ClusterResidencyState::Placed;
            state.cap_held = false;
        }
    }

    /// The outcome's installed clusters: their writes landed, so their
    /// permit and ready charge go back. A cluster that left the targets
    /// meanwhile is installed all the same, and departs once Sampleable.
    pub(super) fn apply_installed(&mut self, installed: &[u32]) {
        for &cluster_id in installed {
            let byte_charge = self
                .placed
                .remove(&cluster_id)
                .expect("preflight checked every installed cluster was placed");
            self.release_ready_charge(byte_charge)
                .expect("preflight validated installed ready bytes");
            self.release_permit()
                .expect("preflight validated installed permit");
            self.states[cluster_id as usize].state = ClusterResidencyState::InstalledUncomposed;
            Self::increment_counter(&mut self.counters.installs, "stream installs")
                .expect("preflight validated install counter");
        }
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
                Some(&charge) => charge,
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
