//! Clusters the renderer's per-drain limits hold back: ready clusters that
//! wait with the controller and ride every hand-off, and clusters whose
//! eviction a limit stopped part-way.
//! See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds, Bounded SH pool)

use super::*;
use crate::streaming::drain_budget::DrainRank;

/// How many drains a cluster may wait on the stream before the wait is
/// reported: `lightmap-pool`'s hold ceiling, held to the worst-frame
/// ceiling's standard. A wait past it is logged and stops for the owner;
/// nothing cuts it short. Provisional (`streaming-frame-bounds--sh-pool`
/// Task 7).
pub(crate) const SH_WAIT_CEILING_DRAINS: u64 = 24;

/// How many drains a mandatory cluster may wait on the stream before the
/// renderer's drain budget starts to step up (the waiting budget,
/// `ShDrainBatch::mandatory_wait_past_trigger`): from the drain after its
/// wait passes this count, until no mandatory wait does. A quarter of the
/// wait ceiling, so a raise of a few steps can clear the wait inside it.
/// Provisional: the burst and far-point replays that follow Task 8a set it
/// (`streaming-frame-bounds--sh-pool` AC 67).
pub(crate) const SH_WAIT_BUDGET_TRIGGER_DRAINS: u64 = 6;

impl ShResidencyController {
    /// The renderer's waiting clusters return to the ready set, keeping
    /// their permit and ready charge, flagged to wait: offered to no
    /// admission, they ride each hand-off until placed, dropped or refused.
    pub(super) fn apply_waiting(&mut self, waiting: Vec<PreparedShCluster>) {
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
            state.state = ClusterResidencyState::Ready;
            state.waiting = true;
            state.waiting_mandatory = mandatory;
            state.cap_held = false;
        }
    }

    /// Clusters whose eviction a limit stopped part-way: Sampleable no more,
    /// and no longer anyone's departure or victim. A capacity victim yields
    /// now, its room already going to the install that asked for it.
    pub(super) fn apply_evicting(&mut self, evicting: &[u32]) {
        for &cluster_id in evicting {
            if !self.states[cluster_id as usize].evicting
                && self.in_drain_victims.contains(&cluster_id)
            {
                self.yield_capacity_victim(cluster_id);
            }
            self.states[cluster_id as usize].evicting = true;
        }
    }

    /// Before a drain: a mandatory waiter that is mandatory no more leaves
    /// the wait, to be offered and charged as optional work. Walks the ready
    /// set, which the stream permits bound.
    pub(super) fn release_demoted_waiters(&mut self) {
        let demoted: Vec<u32> = self
            .ready
            .keys()
            .copied()
            .filter(|&cluster_id| {
                let state = &self.states[cluster_id as usize];
                state.waiting
                    && state.waiting_mandatory
                    && !state.class.is_some_and(TargetClass::is_mandatory)
            })
            .collect();
        for cluster_id in demoted {
            let state = &mut self.states[cluster_id as usize];
            state.waiting = false;
            state.waiting_mandatory = false;
        }
    }

    /// The waiting clusters move into the hand-off ahead of admitted work,
    /// in today's order, outside admission and uncharged.
    pub(super) fn hand_off_waiting(&mut self, batch: &mut ShDrainBatch) {
        let mut waiting: Vec<(DrainRank, u32)> = self
            .ready
            .keys()
            .copied()
            .filter(|&cluster_id| self.states[cluster_id as usize].waiting)
            .map(|cluster_id| {
                let state = &self.states[cluster_id as usize];
                (
                    DrainRank::sh(
                        state.class.unwrap_or(TargetClass::Hysteresis).drain_class(),
                        state.effective_priority,
                        cluster_id,
                    ),
                    cluster_id,
                )
            })
            .collect();
        waiting.sort_unstable();
        for (_, cluster_id) in waiting {
            let ready = self
                .ready
                .remove(&cluster_id)
                .expect("a waiting cluster is in the ready set");
            self.in_drain.insert(cluster_id, ready.byte_charge);
            batch.ready.push(ready.prepared);
        }
    }

    /// Whether a mandatory cluster's stream wait has passed
    /// [`SH_WAIT_BUDGET_TRIGGER_DRAINS`], read before a drain: the waits the
    /// last outcome left, each counted to that drain as the stream facts
    /// count it, over clusters still waiting and of a mandatory class now.
    /// Walks the stream waits, which the stream permits bound.
    pub(super) fn mandatory_wait_past_trigger(&self) -> bool {
        self.stream_waits.iter().any(|(&cluster_id, &since)| {
            let state = &self.states[cluster_id as usize];
            Self::waits_on_stream(state)
                && state.class.is_some_and(TargetClass::is_mandatory)
                && self.drains - since + 1 > SH_WAIT_BUDGET_TRIGGER_DRAINS
        })
    }

    /// A stream wait has just passed [`SH_WAIT_CEILING_DRAINS`]: logged once
    /// per wait, for the owner.
    pub(super) fn report_wait_past_ceiling(&self, cluster_id: u32, wait: u64) {
        if wait == SH_WAIT_CEILING_DRAINS + 1 {
            log::warn!(
                "[SH streaming] cluster {cluster_id} has waited {wait} drains on the write \
                 stream, past its {SH_WAIT_CEILING_DRAINS}-drain ceiling: a late surface \
                 for the owner to judge"
            );
        }
    }
}
