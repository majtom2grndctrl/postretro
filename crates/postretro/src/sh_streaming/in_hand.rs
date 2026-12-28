//! The renderer's write stream as the controller sees it: placed clusters
//! whose writes are out, the in-hand cap on their bytes, and their landing.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool, Write stream)

use super::*;
use crate::streaming::drain_budget::{DrainItem, DrainRank};
use crate::streaming::shared_drain::LoadOffers;

/// The most SH payload bytes in hand: placed and unlanded, with every
/// cluster the hand-off carries, riders and offers alike. A cluster larger
/// than the cap goes alone once the stream is empty: nothing placed and no
/// rider the renderer is still working on. Four play drains' budget, as the
/// lightmap's in-hand pair cap is: 32 MiB. Camera-route replays peaked at
/// 31.2 MiB in hand on the Mac's glossy route and 27.8 MiB on the GTX 1660
/// Super's. Provisional, the owner's.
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
    /// turn optional, a landing or a failure ends it; one that ends by
    /// landing in the drain that placed it counts that drain. Walks the
    /// ready and placed clusters, each holding a stream permit, those
    /// part-evicted, which the eviction limit bounds, and the waits set
    /// aside, which only mandatory targets keep.
    pub(super) fn refresh_stream_facts(&mut self, carried: usize) {
        let drain = self.drains;
        let states = &self.states;
        let is_mandatory = |cluster_id: u32| {
            states[cluster_id as usize]
                .class
                .is_some_and(TargetClass::is_mandatory)
        };
        let mut broken = Vec::new();
        self.stream_waits.retain(|&cluster_id, since| {
            let state = &states[cluster_id as usize];
            let waits = Self::waits_on_stream(state);
            if !waits {
                broken.push((cluster_id, *since));
            } else if state.class == Some(TargetClass::Mirror) {
                // Nobody's lateness: its wait starts once it is demanded more.
                *since = drain;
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
        // A wait set aside whose cluster was placed and landed in this
        // drain ends here, still mandatory: it counts this drain, as it
        // would had its landing come a drain later.
        let mut landed = Vec::new();
        self.paused_waits.retain(|&cluster_id, &mut paused| {
            let state = &states[cluster_id as usize];
            let keeps = is_mandatory(cluster_id) && Self::resumes_wait(state);
            if !keeps && is_mandatory(cluster_id) && Self::landed(state) {
                landed.push((cluster_id, paused));
            }
            keeps
        });
        let waits = &self.stream_waits;
        self.mandatory_waits
            .retain(|&cluster_id, _| waits.contains_key(&cluster_id) && is_mandatory(cluster_id));
        let (mut longest, mut mandatory) = (0, 0);
        let mut while_mandatory = 0;
        for (cluster_id, paused) in landed {
            let wait = drain - paused.since + 1;
            self.report_wait_past_ceiling(cluster_id, paused.paused_at - paused.since, wait);
            longest = longest.max(wait);
            mandatory = mandatory.max(wait);
            while_mandatory = while_mandatory.max(drain - paused.mandatory_since + 1);
        }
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
            .fold(while_mandatory, u64::max);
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

    /// Its writes have landed: installed, composed or not.
    fn landed(state: &ClusterState) -> bool {
        matches!(
            state.state,
            ClusterResidencyState::InstalledUncomposed | ClusterResidencyState::Sampleable
        )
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

    /// Offer the ready clusters the in-hand cap leaves room for
    /// (`fit_under_cap`) to `drain`; the riders it leaves room for ride the
    /// hand-off (`hand_off_waiting`). Below the cap with room for them all,
    /// the offer is today's. A growth's charged waiter is offered, never
    /// carried: left out by the budget, it waits on the budget, not the
    /// stream. Returns whether a mandatory cluster was held back only by an
    /// optional rider whose placement is open
    /// (`ShDrainBatch::mandatory_cap_held`).
    pub(super) fn offer_ready(&mut self, drain: &mut LoadOffers<'_>) -> bool {
        for &cluster_id in self.ready.keys() {
            let state = &mut self.states[cluster_id as usize];
            if state.growth_charged {
                state.waiting = false;
                state.waiting_mandatory = false;
                state.waiting_tried = false;
            }
        }
        let (offers, mandatory_cap_held) = self.fit_under_cap();
        for (rank, bytes) in offers {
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
                state.waiting_tried = false;
            }
        }
        for (rank, _) in self.fit_under_cap().0 {
            let state = &mut self.states[rank.key() as usize];
            state.waiting = true;
            state.waiting_mandatory = state.class.is_some_and(TargetClass::is_mandatory);
        }
    }

    /// A rider every hand-off carries, one the renderer is still working
    /// on: its placement is open, or it is mandatory work that tried in the
    /// last drain and still waits (`waiting_tried`): its room being made by
    /// a placement the renderer does not name, or a growth it has just
    /// asked or joined. (From the next drain the renderer holds a growth's
    /// waiter back before its try, so it goes through the cap as any other
    /// cluster.) The renderer must see an open placement to finish or yield
    /// it, or it undoes it. Each rode the last hand-off, so the cap already
    /// counts it.
    fn rides_always(state: &ClusterState) -> bool {
        state.waiting
            && (state.placing
                || (state.waiting_tried && state.class.is_some_and(TargetClass::is_mandatory)))
    }

    /// The in-hand cap's one rule, for offers and riders alike. The riders
    /// the renderer is still working on ride first (`rides_always`). Every
    /// other ready cluster, a rider or not, is taken in one order (a
    /// growth's charged waiters, then today's order) while it fits the room
    /// the cap leaves after the placed clusters, those riders and everything
    /// taken before it. The first that does not fit, and every later one, is
    /// held back by the cap (`cap_held`), waiting uncharged. The renderer
    /// tries the hand-off in its own order, riders ahead of admitted offers,
    /// but which clusters are taken does not depend on it, so their bytes
    /// stay within the cap. Today's order puts mandatory classes first, so
    /// no optional bytes but an open placement's ever keep mandatory work
    /// out. Charged waiters first means no other cluster takes the room of a
    /// waiter every growth ask waits on: an asker the renderer defers for it
    /// returns blocked and goes through the cap behind it, and a charged
    /// waiter whose own ask was deferred has spent its charge.
    /// With the stream empty (nothing placed, no such rider), the first
    /// cluster fits alone, however large, and nothing after it. Returns the
    /// taken clusters that are not riders, to offer, and whether the first
    /// mandatory cluster held back would have fit with the optional open
    /// placement yielded: the renderer then yields it, so the room returns
    /// next drain. Walks the ready set, which the stream permits bound.
    fn fit_under_cap(&mut self) -> (Vec<(DrainRank, u64)>, bool) {
        let (mut carried, mut optional_placing) = (0u64, 0u64);
        let mut candidates: Vec<(bool, DrainRank, u64)> = Vec::with_capacity(self.ready.len());
        for (&cluster_id, ready) in &self.ready {
            let state = &mut self.states[cluster_id as usize];
            if Self::rides_always(state) {
                state.cap_held = false;
                carried = carried.saturating_add(ready.byte_charge);
                if !state.class.is_some_and(TargetClass::is_mandatory) {
                    optional_placing = optional_placing.saturating_add(ready.byte_charge);
                }
                continue;
            }
            candidates.push((
                !state.growth_charged,
                DrainRank::sh(
                    state.class.unwrap_or(TargetClass::Hysteresis).drain_class(),
                    Self::offer_priority(state),
                    cluster_id,
                ),
                ready.byte_charge,
            ));
        }
        candidates.sort_unstable();
        let in_hand = self.in_hand_bytes();
        let placed_empty = self.placed.is_empty();
        let room = MAX_SH_IN_HAND_BYTES.saturating_sub(in_hand.saturating_add(carried));
        // The room with the optional open placement yielded.
        let yielded = carried - optional_placing;
        let room_yielded = MAX_SH_IN_HAND_BYTES.saturating_sub(in_hand.saturating_add(yielded));
        let mut offers = Vec::with_capacity(candidates.len());
        let mut taken = 0u64;
        let mut held = false;
        let mut mandatory_cap_held = false;
        for (index, (_, rank, bytes)) in candidates.into_iter().enumerate() {
            let state = &mut self.states[rank.key() as usize];
            let alone = placed_empty && carried == 0 && index == 0;
            let fits = alone || taken.saturating_add(bytes) <= room;
            if !held && !fits && state.class.is_some_and(TargetClass::is_mandatory) {
                mandatory_cap_held = optional_placing > 0
                    && ((placed_empty && yielded == 0 && index == 0)
                        || taken.saturating_add(bytes) <= room_yielded);
            }
            held |= !fits;
            state.cap_held = held;
            if held {
                continue;
            }
            taken = taken.saturating_add(bytes);
            if !state.waiting {
                offers.push((rank, bytes));
            }
            if alone && bytes > room {
                // Over the cap: it goes alone.
                held = true;
            }
        }
        (offers, mandatory_cap_held)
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
