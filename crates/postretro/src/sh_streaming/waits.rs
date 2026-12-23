//! Clusters the renderer's per-drain limits hold back: ready clusters that
//! wait with the controller and ride the hand-off, and clusters whose
//! eviction a limit stopped part-way.
//! See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds, Bounded SH pool)

use super::*;
use crate::streaming::drain_budget::DrainRank;

/// How many drains a cluster may wait on the stream before the wait is
/// reported: the lightmap pool's hold ceiling, held to the worst-frame
/// ceiling's standard. A wait past it is logged and stops for the owner;
/// nothing cuts it short. Provisional, the owner's.
pub(crate) const SH_WAIT_CEILING_DRAINS: u64 = 24;

/// How many drains a mandatory cluster may wait on the stream before the
/// renderer's drain budget starts to step up (the waiting budget,
/// `ShDrainBatch::mandatory_wait_past_trigger`): from the drain after its
/// wait passes this count, until no mandatory wait does. Two drains: a
/// cluster that places within its first two drains at base never raises the
/// budget, and one that will not reaches the cap three drains later, well
/// inside the wait ceiling. At six drains, a Mac camera-route replay spent a
/// quarter of the ceiling at base before the first step. The count is the
/// whole stream wait, so a cluster that waited long as optional raises the
/// budget the drain it turns mandatory. Provisional: a GTX 1660 Super replay
/// may move it.
pub(crate) const SH_WAIT_BUDGET_TRIGGER_DRAINS: u64 = 2;

impl ShResidencyController {
    /// The priority a ready cluster is offered at: a growth's waiter, charged
    /// after its swap, goes ahead of every other SH item of its class, at
    /// that class's rank across resources.
    pub(super) fn offer_priority(state: &ClusterState) -> u32 {
        if state.growth_charged {
            u32::MAX
        } else {
            state.effective_priority
        }
    }

    /// A swap's waiters leave the wait, from the next drain until each is
    /// placed. One still a mandatory target is charged, ahead of its class;
    /// one demoted meanwhile is offered and charged as ordinary work. One the
    /// swap's outcome returned in no list left the ready set, or the targets:
    /// it is charged nothing.
    pub(super) fn apply_growth_waiters(&mut self, waiters: &[u32]) {
        for &cluster_id in waiters {
            if !self.ready.contains_key(&cluster_id) {
                continue;
            }
            let mandatory = self.is_mandatory_target(cluster_id);
            let state = &mut self.states[cluster_id as usize];
            state.waiting = state.placing;
            state.waiting_mandatory = false;
            state.waiting_tried = false;
            state.growth_charged = mandatory && !state.placing;
        }
    }

    /// After an outcome: while the renderer holds its pool for a sizing,
    /// every ready cluster is held out of the hand-off; while a replacement
    /// clear is out, the ready clusters the in-hand cap leaves room for ride
    /// each hand-off uncharged and the rest are held back by the cap
    /// (`ride_under_clear`). Either way each counts in the wait's bucket.
    pub(super) fn mark_held(&mut self) {
        let sizing = self.renderer_sizing;
        for &cluster_id in self.ready.keys() {
            self.states[cluster_id as usize].sizing_held = sizing;
        }
        if self.renderer_clearing {
            self.ride_under_clear();
        }
    }

    /// The renderer's waiting clusters return to the ready set, keeping
    /// their permit and ready charge, flagged to wait: offered to no
    /// admission, they ride each hand-off the in-hand cap leaves them room
    /// in, until placed, dropped or refused.
    /// `open_placement` names the one whose placement is open; `blocked`
    /// those the drain never tried, or whose ask it deferred; of those,
    /// `charge_spent` the growth's charged waiters whose deferred ask spent
    /// their charge.
    pub(super) fn apply_waiting(
        &mut self,
        waiting: Vec<PreparedShCluster>,
        open_placement: Option<u32>,
        blocked: &[u32],
        charge_spent: &[u32],
    ) {
        for prepared in waiting {
            let cluster_id = prepared.chunk.cluster_id;
            let byte_charge = self
                .in_drain
                .remove(&cluster_id)
                .expect("outcome ids were checked");
            let mandatory = self.states[cluster_id as usize]
                .class
                .is_some_and(TargetClass::is_mandatory);
            self.ready.insert(
                cluster_id,
                ReadyCluster {
                    prepared,
                    byte_charge,
                },
            );
            let state = &mut self.states[cluster_id as usize];
            let tried = !blocked.contains(&cluster_id);
            state.waiting = true;
            state.waiting_mandatory = mandatory;
            state.waiting_tried = mandatory && tried;
            // A growth's charged waiter leaves the charged set once its own
            // try fails to place it, a deferred ask included; one the drain
            // never tried keeps it.
            state.growth_charged &= !tried && !charge_spent.contains(&cluster_id);
            state.placing = open_placement == Some(cluster_id);
            state.cap_held = false;
            self.set_state(cluster_id, ClusterResidencyState::Ready);
        }
    }

    /// Clusters whose eviction a limit stopped part-way: Sampleable no more,
    /// and no longer anyone's departure or victim. A capacity victim yields
    /// now, its room already going to the install that asked for it; a
    /// departure stays carried until a drain confirms it.
    pub(super) fn apply_evicting(&mut self, evicting: &[u32]) {
        for &cluster_id in evicting {
            if !self.states[cluster_id as usize].evicting {
                if self.requested_victim(cluster_id) {
                    self.yield_capacity_victim(cluster_id);
                }
                let departure = self.requested_departure(cluster_id);
                self.part_evicted.insert(cluster_id, departure);
            }
            self.set_evicting(cluster_id, true);
        }
    }

    /// Before a drain: a mandatory waiter, or a growth's charged waiter,
    /// that is mandatory no more leaves the wait and the charge, to be
    /// offered and charged as optional work; except the one whose placement
    /// is open past its room, which keeps riding uncharged, charged once
    /// already, so its records are not undone and taken again (the renderer
    /// names no open placement that still holds mandatory room: that one's
    /// room returns to the pool). Walks the ready set, which the stream
    /// permits bound.
    pub(super) fn release_demoted_waiters(&mut self) {
        let demoted: Vec<u32> = self
            .ready
            .keys()
            .copied()
            .filter(|&cluster_id| {
                let state = &self.states[cluster_id as usize];
                ((state.waiting && state.waiting_mandatory) || state.growth_charged)
                    && !state.class.is_some_and(TargetClass::is_mandatory)
            })
            .collect();
        for cluster_id in demoted {
            let state = &mut self.states[cluster_id as usize];
            state.waiting = state.placing;
            state.waiting_mandatory = false;
            state.waiting_tried = false;
            state.growth_charged = false;
        }
    }

    /// The riders move into the hand-off ahead of admitted work, in today's
    /// order, outside admission and uncharged: those the in-hand cap's one
    /// rule took this drain (`fit_under_cap`), beside the offers it left
    /// room for, so placed, unlanded, riding and admitted bytes never pass
    /// the cap, a lone cluster apart. A rider it held back (`cap_held`)
    /// stays waiting, uncharged and in the wait's bucket. Walks the ready
    /// set, which the stream permits bound.
    pub(super) fn hand_off_waiting(&mut self, batch: &mut ShDrainBatch) {
        let mut riding: Vec<(DrainRank, u32)> = self
            .ready
            .keys()
            .filter_map(|&cluster_id| {
                let state = &self.states[cluster_id as usize];
                (state.waiting && !state.cap_held).then(|| {
                    (
                        DrainRank::sh(
                            state.class.unwrap_or(TargetClass::Hysteresis).drain_class(),
                            state.effective_priority,
                            cluster_id,
                        ),
                        cluster_id,
                    )
                })
            })
            .collect();
        riding.sort_unstable();
        for (_, cluster_id) in riding {
            let ready = self
                .ready
                .remove(&cluster_id)
                .expect("a riding cluster is in the ready set");
            self.in_drain.insert(cluster_id, ready.byte_charge);
            batch.ready.push(ready.prepared);
        }
    }

    /// Whether a mandatory cluster's stream wait has passed
    /// [`SH_WAIT_BUDGET_TRIGGER_DRAINS`], read before a drain: the waits the
    /// last outcome left, each counted to that drain as the stream facts
    /// count it, over clusters still waiting and of a mandatory class now.
    /// Walks the stream waits, which the stream permits bound. Never while
    /// the level streams beside the running one.
    pub(super) fn mandatory_wait_past_trigger(&self) -> bool {
        !self.beside
            && self.stream_waits.iter().any(|(&cluster_id, &since)| {
                let state = &self.states[cluster_id as usize];
                Self::waits_on_stream(state)
                    && state.class.is_some_and(TargetClass::is_mandatory)
                    && self.drains - since + 1 > SH_WAIT_BUDGET_TRIGGER_DRAINS
            })
    }

    /// A stream wait has just passed [`SH_WAIT_CEILING_DRAINS`], from
    /// `before` drains at the last refresh to `wait` now (a wait that resumes
    /// may cross it while set aside): logged once per wait, for the owner,
    /// but not while the level streams beside the running one.
    pub(super) fn report_wait_past_ceiling(&self, cluster_id: u32, before: u64, wait: u64) {
        if !self.beside && before <= SH_WAIT_CEILING_DRAINS && wait > SH_WAIT_CEILING_DRAINS {
            log::warn!(
                "[SH streaming] cluster {cluster_id} has waited {wait} drains on the write \
                 stream, past its {SH_WAIT_CEILING_DRAINS}-drain ceiling: a late surface \
                 for the owner to judge"
            );
        }
    }
}
