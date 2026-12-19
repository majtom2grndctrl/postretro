//! The renderer's write stream as the controller sees it: placed clusters
//! whose writes are out, the in-hand cap on their bytes, and their landing.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool, Write stream)

use super::*;
use crate::streaming::drain_budget::{DrainItem, DrainRank};
use crate::streaming::shared_drain::SharedDrain;

/// The most SH payload bytes in hand: placed and unlanded, with the waiting
/// clusters riding the hand-off (for a mandatory offer, only the riders that
/// are mandatory or whose placement is open). At the cap no SH item is
/// offered to the shared drain; a cluster larger than the cap is offered
/// alone once the stream is empty, nothing placed and none of the riders its
/// room counts. Four play drains' budget, as the lightmap's in-hand pair cap
/// is: 32 MiB. Camera-route replays peaked at 31.2 MiB in hand on the Mac's
/// glossy route and 27.8 MiB on the GTX 1660 Super's. Provisional, the
/// owner's.
pub(crate) const MAX_SH_IN_HAND_BYTES: u64 =
    4 * crate::streaming::drain_budget::MAX_INSTALL_DECODED_BYTES_PER_DRAIN;

/// A mandatory target's stream wait, broken off on its way back to the
/// stream: where it began, where it began while mandatory, and the first
/// drain it was out of the wait.
#[derive(Debug, Clone, Copy)]
pub(super) struct PausedWait {
    since: u64,
    mandatory_since: u64,
    paused_at: u64,
}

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

    /// The cluster waits on the stream or the renderer's limits: the
    /// `waiting on stream` miss bucket's cause. Placed with its writes out;
    /// ready and held back by the in-hand cap, returned to wait (its
    /// placement open, its room being made, behind another's placement or a
    /// growth, or under a replacement clear) or held out by a growth's
    /// sizing; or a target whose eviction is still finishing.
    pub(super) fn waits_on_stream(state: &ClusterState) -> bool {
        state.state == ClusterResidencyState::Placed
            || (state.state == ClusterResidencyState::Ready
                && (state.cap_held || state.waiting || state.sizing_held))
            || (state.evicting && state.class.is_some())
    }

    /// After a drain's outcome: each cluster in the stream wait keeps the
    /// drain its wait began, and each of a mandatory class the drain it was
    /// first found mandatory there, and the facts read the longest of each.
    /// A wait that breaks off while its cluster stays a mandatory target on
    /// its way to the stream (its eviction finished, read again, ready and
    /// left out of a drain) is set aside with both starts, and resumes from
    /// them when it waits again: the player sees one late cluster, so the
    /// wait while mandatory counts from the drain it became mandatory. A
    /// turn optional, a landing or a failure ends it. Walks the ready and
    /// placed clusters, each holding a stream permit, those part-evicted,
    /// which the eviction limit bounds, and the waits set aside, which only
    /// mandatory targets keep.
    pub(super) fn refresh_stream_facts(&mut self, carried: usize) {
        let drain = self.drains;
        let states = &self.states;
        let is_mandatory = |cluster_id: u32| {
            states[cluster_id as usize]
                .class
                .is_some_and(TargetClass::is_mandatory)
        };
        let mut broken = Vec::new();
        self.stream_waits.retain(|&cluster_id, &mut since| {
            let waits = Self::waits_on_stream(&states[cluster_id as usize]);
            if !waits {
                broken.push((cluster_id, since));
            }
            waits
        });
        // What each wait read at the last refresh, for the ceiling's log:
        // a resumed wait may cross it while set aside.
        let mut resumed = BTreeMap::new();
        for &cluster_id in self
            .placed
            .keys()
            .chain(self.ready.keys())
            .chain(self.part_evicted.keys())
        {
            if Self::waits_on_stream(&states[cluster_id as usize])
                && !self.stream_waits.contains_key(&cluster_id)
            {
                // Set aside while mandatory; mandatory still, it resumes.
                let paused = self
                    .paused_waits
                    .remove(&cluster_id)
                    .filter(|_| is_mandatory(cluster_id));
                let since = match paused {
                    Some(paused) => {
                        self.mandatory_waits
                            .insert(cluster_id, paused.mandatory_since);
                        resumed.insert(cluster_id, paused.paused_at - paused.since);
                        paused.since
                    }
                    None => drain,
                };
                self.stream_waits.insert(cluster_id, since);
            }
        }
        for (cluster_id, since) in broken {
            if is_mandatory(cluster_id) && Self::resumes_wait(&states[cluster_id as usize]) {
                self.paused_waits.insert(
                    cluster_id,
                    PausedWait {
                        since,
                        mandatory_since: self
                            .mandatory_waits
                            .get(&cluster_id)
                            .copied()
                            .unwrap_or(drain),
                        paused_at: drain,
                    },
                );
            }
        }
        self.paused_waits.retain(|&cluster_id, _| {
            is_mandatory(cluster_id) && Self::resumes_wait(&states[cluster_id as usize])
        });
        let waits = &self.stream_waits;
        self.mandatory_waits
            .retain(|&cluster_id, _| waits.contains_key(&cluster_id) && is_mandatory(cluster_id));
        let (mut longest, mut mandatory) = (0, 0);
        for (&cluster_id, &since) in &self.stream_waits {
            let wait = drain - since + 1;
            let before = resumed.get(&cluster_id).copied().unwrap_or(wait - 1);
            self.report_wait_past_ceiling(cluster_id, before, wait);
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

    /// A cluster out of the stream wait still on its way to it: absent (its
    /// eviction finished), read in flight, or ready. Landed, resident or
    /// failed, its wait is over.
    fn resumes_wait(state: &ClusterState) -> bool {
        matches!(
            state.state,
            ClusterResidencyState::Absent
                | ClusterResidencyState::Queued
                | ClusterResidencyState::Ready
        )
    }

    /// Offer the ready clusters to `drain` in today's order while they fit
    /// the in-hand cap's room (`fit_under_cap`): the first that does not fit
    /// stops the offer, and it and every later one wait with the controller,
    /// uncharged (counted in the stream-wait bucket). Below the cap with room
    /// for them all, the offer is today's. A growth's charged waiter is
    /// offered, never carried: left out by the budget, it waits on the
    /// budget, not the stream. Returns whether a mandatory cluster was held
    /// back only by an optional rider whose placement is open
    /// (`ShDrainBatch::mandatory_cap_held`).
    pub(super) fn offer_ready(&mut self, drain: &mut SharedDrain) -> bool {
        for &cluster_id in self.ready.keys() {
            let state = &mut self.states[cluster_id as usize];
            if state.growth_charged {
                state.waiting = false;
                state.waiting_mandatory = false;
            }
        }
        let (fits, mandatory_cap_held) = self.fit_under_cap();
        for (rank, bytes) in fits {
            drain.offer(DrainItem { rank, bytes });
        }
        mandatory_cap_held
    }

    /// While a replacement clear is out nothing is offered: of the ready
    /// clusters, those that fit the in-hand cap's room in today's order ride
    /// each hand-off uncharged, and the rest are held back by the cap; either
    /// way each counts in the stream-wait bucket. Nothing of this generation
    /// places until the clear lands, so the riders are chosen afresh each
    /// time, and the drain that lands it places no more than the cap holds,
    /// limits lifted or not. Walks the ready set, which the stream permits
    /// bound.
    pub(super) fn ride_under_clear(&mut self) {
        for &cluster_id in self.ready.keys() {
            let state = &mut self.states[cluster_id as usize];
            if !state.placing {
                state.waiting = false;
                state.waiting_mandatory = false;
            }
        }
        for (rank, _) in self.fit_under_cap().0 {
            let state = &mut self.states[rank.key() as usize];
            state.waiting = true;
            state.waiting_mandatory = state.class.is_some_and(TargetClass::is_mandatory);
        }
    }

    /// The ready clusters not riding, in today's order, while they fit the
    /// room the in-hand cap leaves after the placed clusters and the riders:
    /// for a mandatory cluster only the riders that are mandatory or whose
    /// placement is open, so optional riders never keep mandatory work out
    /// of the hand-off (where an optional placement at its fit yields to
    /// it); for any other, every rider. The first that does not fit, and
    /// every later one, is held back by the cap (`cap_held`). With the stream
    /// empty for the first cluster (nothing placed, none of the riders its
    /// room counts), one larger than the cap fits alone, and nothing after
    /// it. Mandatory clusters come first in today's order, so an optional
    /// one's smaller room never holds one back. Also returns whether the
    /// first mandatory cluster held back would have fit without the
    /// optional riders whose placement is open: the renderer then yields
    /// that placement, so the room returns next drain.
    fn fit_under_cap(&mut self) -> (Vec<(DrainRank, u64)>, bool) {
        // Every rider's bytes, those a mandatory offer's room counts, and
        // of those the optional ones whose placement is open.
        let (mut riders, mut mandatory_riders, mut optional_placing) = (0u64, 0u64, 0u64);
        for (&cluster_id, ready) in &self.ready {
            let state = &self.states[cluster_id as usize];
            if state.waiting {
                riders = riders.saturating_add(ready.byte_charge);
                let mandatory = state.class.is_some_and(TargetClass::is_mandatory);
                if state.placing || mandatory {
                    mandatory_riders = mandatory_riders.saturating_add(ready.byte_charge);
                }
                if state.placing && !mandatory {
                    optional_placing = optional_placing.saturating_add(ready.byte_charge);
                }
            }
        }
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
        let in_hand = self.in_hand_bytes();
        let placed_empty = self.placed.is_empty();
        let mut fits = Vec::with_capacity(offers.len());
        let mut offered = 0u64;
        let mut held = false;
        let mut mandatory_cap_held = false;
        for (index, (rank, bytes)) in offers.into_iter().enumerate() {
            let state = &mut self.states[rank.key() as usize];
            let mandatory = state.class.is_some_and(TargetClass::is_mandatory);
            let counted = if mandatory { mandatory_riders } else { riders };
            let room = MAX_SH_IN_HAND_BYTES.saturating_sub(in_hand.saturating_add(counted));
            let alone = placed_empty && counted == 0 && index == 0;
            let fits_room = alone || offered.saturating_add(bytes) <= room;
            if !held && !fits_room && mandatory {
                // Held here first: would it fit with the optional open
                // placements yielded?
                let counted = counted.saturating_sub(optional_placing);
                let room = MAX_SH_IN_HAND_BYTES.saturating_sub(in_hand.saturating_add(counted));
                mandatory_cap_held = optional_placing > 0
                    && ((placed_empty && counted == 0 && index == 0)
                        || offered.saturating_add(bytes) <= room);
            }
            held |= !fits_room;
            state.cap_held = held;
            if held {
                continue;
            }
            offered = offered.saturating_add(bytes);
            fits.push((rank, bytes));
            if alone && bytes > room {
                // Over the cap: it goes alone.
                held = true;
            }
        }
        (fits, mandatory_cap_held)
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
            self.states[cluster_id as usize].clear_ready_flags();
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
