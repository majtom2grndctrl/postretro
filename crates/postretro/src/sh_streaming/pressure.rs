//! Capacity-victim order, what happens to a victim, and departed-resident order.
//! The renderer owns capacity truth; this file owns only who goes first.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)

use super::*;

impl ShResidencyController {
    pub(super) fn mandatory_work_ready(&self) -> bool {
        self.ready
            .keys()
            .any(|&cluster_id| self.is_mandatory_target(cluster_id))
    }

    /// Every mandatory target, sorted: what growth sizes to, and which ready
    /// items may evict or grow. Kept by change (`target_index.rs`).
    pub(crate) fn mandatory_targets(&self) -> Vec<u32> {
        debug_assert!(self.index.is_clean(), "mandatory set read before a refresh");
        self.index.mandatory().collect()
    }

    /// The settle set's clusters the renderer holds and has yet to make
    /// sampleable, sorted. Free while none is on its way.
    pub(super) fn settling_installs(&self) -> Vec<u32> {
        debug_assert!(self.index.is_clean(), "settle set read before a refresh");
        const ON_ITS_WAY: [ClusterResidencyState; 2] = [
            ClusterResidencyState::Placed,
            ClusterResidencyState::InstalledUncomposed,
        ];
        if ON_ITS_WAY.map(|state| self.index.state_count(state)) == [0, 0] {
            return Vec::new();
        }
        self.index
            .mandatory()
            .filter(|&cluster_id| {
                let state = &self.states[cluster_id as usize];
                state.class.is_some_and(TargetClass::is_settle_target)
                    && ON_ITS_WAY.contains(&state.state)
            })
            .collect()
    }

    /// Optional residents in eviction order: SeamWarm and Band by the pressure
    /// comparator, then Hysteresis, paused or not, then Mirror, then Held. A
    /// just-installed cluster is protected until it composes, and so is a
    /// resident the frame draws outside its targets. Held residents go last of
    /// all: they are what a held frame draws, but a read the hold still owes
    /// matters more. Kept by change.
    pub(super) fn capacity_victims(&self) -> Vec<u32> {
        debug_assert!(self.index.is_clean(), "victim order read before a refresh");
        self.index.victims().collect()
    }

    pub(super) fn may_evict_this_drain(&self, cluster_id: u32) -> bool {
        self.requested_departure(cluster_id) || self.requested_victim(cluster_id)
    }

    /// The drain's hand-off named the cluster a departure. Read while the
    /// outcome applies, before the orderings are re-keyed.
    pub(super) fn requested_departure(&self, cluster_id: u32) -> bool {
        self.departures_requested.is_some()
            && self.states[cluster_id as usize].indexed.is_departure()
    }

    /// Tests: the departures this drain's hand-off named.
    #[cfg(test)]
    pub(super) fn requested_departures(&self) -> std::collections::BTreeSet<u32> {
        (0..self.states.len() as u32)
            .filter(|&cluster_id| self.requested_departure(cluster_id))
            .collect()
    }

    /// Tests: the capacity victims this drain's hand-off named.
    #[cfg(test)]
    pub(super) fn requested_victims(&self) -> std::collections::BTreeSet<u32> {
        (0..self.states.len() as u32)
            .filter(|&cluster_id| self.requested_victim(cluster_id))
            .collect()
    }

    /// The drain's hand-off named the cluster a capacity victim.
    pub(super) fn requested_victim(&self, cluster_id: u32) -> bool {
        self.victims_requested && self.states[cluster_id as usize].indexed.is_victim()
    }

    /// A cluster that lost its place to capacity leaves the targets until the
    /// horizon changes, so it cannot thrash at the render cadence. Its
    /// hysteresis ends here too: the room it held is what was wanted.
    pub(super) fn yield_capacity_victim(&mut self, cluster_id: u32) {
        self.set_suppressed(cluster_id, true);
        self.set_hysteresis_start(cluster_id, None);
        self.set_target(cluster_id, None);
        self.set_visible_live(cluster_id, false);
        // The next target update reclassifies it, suppressed.
        self.mark_reclassify(cluster_id);
        let horizon_revision = self.horizon_revision;
        if let Some(failure) = &mut self.states[cluster_id as usize].failure {
            failure.left_target = true;
            failure.left_target_horizon_revision = Some(horizon_revision);
        }
    }

    /// The pool had no room for these clusters, which only the mirror draws.
    /// For each, optional residents that serve no pixel depart, in victim
    /// order, until their bytes cover its own, and it is read again. Where all
    /// of them hold less, it yields as any optional cluster does. Each cluster
    /// gets one such try a horizon, so a pool too broken up to seat it does
    /// not empty.
    pub(super) fn make_room_for_mirror(&mut self, refused: Vec<u32>) {
        for cluster_id in refused {
            self.refresh_index();
            let needed = self.topology.encoded_chunk_bytes[cluster_id as usize];
            let (mut leaving, mut bytes) = (Vec::new(), 0);
            if !self.is_held() && self.mirror_made_room.insert(cluster_id) {
                let mirror = self.pressure_class_rank(cluster_id);
                for victim in self.index.victims() {
                    if bytes >= needed || self.pressure_class_rank(victim) >= mirror {
                        break;
                    }
                    bytes += self.topology.encoded_chunk_bytes[victim as usize];
                    leaving.push(victim);
                }
            }
            if bytes < needed || leaving.is_empty() {
                leaving = vec![cluster_id];
            }
            for victim in leaving {
                self.yield_capacity_victim(victim);
            }
        }
    }

    /// Expired hysteresis departures, least recently seen first, whose
    /// cluster-id tie-break keeps the order deterministic. Kept by change.
    pub(super) fn departed_eviction_order(&self) -> Vec<u32> {
        debug_assert!(
            self.index.is_clean(),
            "departure order read before a refresh"
        );
        self.index.departures().collect()
    }

    /// Yields by class: the band before seam-warm work, Hysteresis late,
    /// because it stops doorway thrash, then what only an optional mirror
    /// draws, and what a held frame draws after everything else. Within a class
    /// the victim order then takes lower authored priority, the farthest reach
    /// lead (outside the reach counts as farthest), then least recently seen
    /// (`target_index::VictimKey`).
    pub(super) fn pressure_class_rank(&self, cluster_id: u32) -> u8 {
        match self.states[cluster_id as usize].class {
            Some(TargetClass::Band) => 0,
            Some(TargetClass::SeamWarm) => 1,
            Some(TargetClass::Mirror) => 3,
            Some(TargetClass::Held) => 4,
            // Callers rank only optional residents; the key stays total
            // regardless.
            _ => 2,
        }
    }
}
