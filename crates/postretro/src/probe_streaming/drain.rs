//! One drain's plan per class: departures past hysteresis, then capacity
//! victims, then installs in capacity order, evictions before installs, on
//! the plan's time budget.
//! See: context/lib/rendering_pipeline.md §4 (Reflection-probe residency, Streaming frame bounds)

use std::cmp::{Ordering, Reverse};

use postretro_level_format::reflection_probes::ReflectionProbeClass;

use super::controller::{EvictedProbe, ProbeResidencyController, hysteresis_expired};
use super::demand::ProbeTier;
use super::plan_budget::{ProbePlanBudget, ProbePlanStep};

/// What one drain does to one class's pool. Hand `evict` and `install` to
/// the class's slot map in that order (`ProbeSlotMap::place`): an install
/// takes the lowest free slot, and every eviction's entry clear lands before
/// an install that reuses its slot. The plan never installs more than the
/// pool has room for, so the slot map refuses nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ProbeDrainPlan {
    /// Planned probes to evict: departures past hysteresis, ascending, then
    /// capacity victims in victim order.
    pub(crate) evict: Vec<u32>,
    /// Ready probes to install, in capacity order.
    pub(crate) install: Vec<u32>,
    /// Ready reads to discard: left the targets before their drain, or
    /// already planned. Nothing installs, no slot is taken, no entry set.
    #[cfg(test)]
    pub(crate) dropped: Vec<u32>,
    /// Ready band reads with no free slot: discarded and untargeted until the
    /// camera cell or L changes. Band never evicts.
    pub(crate) yielded: Vec<u32>,
    /// Ready probes the time budget left unreached, in capacity order: not
    /// committed, so they take no slot and evict nothing. Each keeps its
    /// record and permit with the session, uncharged, and is planned in a
    /// later drain.
    pub(crate) cut: Vec<u32>,
}

impl ProbeResidencyController {
    /// [`Self::plan_drain_on`] with no time budget: capture's synchronous
    /// preload, and tests of the plan itself.
    #[cfg(any(test, feature = "capture"))]
    pub(crate) fn plan_drain(
        &mut self,
        class: ReflectionProbeClass,
        ready: &[u32],
    ) -> ProbeDrainPlan {
        self.plan_drain_on(class, ready, &mut ProbePlanBudget::lifted())
    }

    /// Plans one drain of `class` over the probes whose reads are ready and
    /// admitted to this drain, and commits what `budget` let it reach: its
    /// installs are planned at once, and landed where the renderer says so.
    /// Call on every drain, ready work or not, so departed probes evict when
    /// their hysteresis runs out, whether or not the pool needs the room.
    ///
    /// The plan reads the clock between probes and stops at the first probe
    /// boundary past the budget, a pass of departures and one of installs,
    /// each taking at least one probe whatever the clock reads unless its
    /// step's drain-wide ceiling is already reached. A departure
    /// it did not reach stays planned and leaves in a later drain; a ready
    /// probe it did not reach comes back in [`ProbeDrainPlan::cut`],
    /// uncommitted, with no eviction made for it, capacity victims included.
    /// The budget's ceilings and the pool's slots bound the plan whatever the
    /// clock reads.
    pub(crate) fn plan_drain_on(
        &mut self,
        class: ReflectionProbeClass,
        ready: &[u32],
        budget: &mut ProbePlanBudget,
    ) -> ProbeDrainPlan {
        let departures = ProbePlanStep::Departures.index();
        let installs_step = ProbePlanStep::Installs.index();
        budget.begin_pass(departures);
        budget.begin_pass(installs_step);
        let mut plan = ProbeDrainPlan::default();
        let probe_count = self.tables.probe_count();
        {
            let demand = &self.demand[class];
            let residency = &self.residency[class];
            // A departure the clock did not reach holds its slot this drain.
            // The first departure goes whatever the clock reads, and once the
            // clock cuts departures it limits the installs to their first
            // probe, which so always finds a slot free: the budget never
            // makes a band read yield or a mandatory one take a victim. (The
            // departure ceiling is the two pools' slot ceilings together, so
            // it never stops departures with work left.)
            for &probe in &residency.planned_ids {
                if demand.directive(probe).is_none()
                    && hysteresis_expired(residency.left_demand_at[probe as usize], self.now)
                {
                    if !budget.may_continue(departures) {
                        break;
                    }
                    budget.record(departures);
                    plan.evict.push(probe);
                }
            }
            let mut installs: Vec<(u32, u32)> = Vec::with_capacity(ready.len());
            for &probe in ready {
                let admitted_at = (probe as usize) < probe_count
                    && !residency.planned[probe as usize]
                    && !residency.suppressed[probe as usize]
                    && !installs.iter().any(|&(_, queued)| queued == probe);
                match admitted_at.then(|| demand.admitted_at(probe)).flatten() {
                    Some(at) => installs.push((at, probe)),
                    #[cfg(test)]
                    None => plan.dropped.push(probe),
                    #[cfg(not(test))]
                    None => {}
                }
            }
            installs.sort_unstable();
            let mut free = self
                .tables
                .slots(class)
                .saturating_sub(residency.planned_ids.len() - plan.evict.len());
            // Built on the first install that needs one, from the probes
            // planned before this drain's capacity evictions.
            let mut victims: Option<std::vec::IntoIter<u32>> = None;
            let mut installs = installs.into_iter();
            for (_, probe) in installs.by_ref() {
                if !budget.may_continue(installs_step) {
                    plan.cut.push(probe);
                    break;
                }
                budget.record(installs_step);
                let mandatory = demand
                    .directive(probe)
                    .is_some_and(|directive| directive.tier.is_mandatory());
                if free > 0 {
                    free -= 1;
                    plan.install.push(probe);
                } else if !mandatory {
                    plan.yielded.push(probe);
                } else if let Some(victim) = victims
                    .get_or_insert_with(|| self.capacity_victims(class, &plan.evict).into_iter())
                    .next()
                {
                    plan.evict.push(victim);
                    plan.install.push(probe);
                } else {
                    // Unreachable: admitted probes never outnumber the
                    // slots, so a full pool holding an unadmitted install
                    // holds an unadmitted planned probe. Discard; it reads
                    // again.
                    #[cfg(test)]
                    plan.dropped.push(probe);
                }
            }
            plan.cut.extend(installs.map(|(_, probe)| probe));
        }
        self.commit(class, &plan);
        plan
    }

    fn commit(&mut self, class: ReflectionProbeClass, plan: &ProbeDrainPlan) {
        let residency = &mut self.residency[class];
        residency.last_evicted.clear();
        for &probe in &plan.evict {
            residency.last_evicted.push(EvictedProbe {
                probe,
                left_demand_at: residency.left_demand_at[probe as usize],
                landed: residency.landed[probe as usize],
            });
            residency.planned[probe as usize] = false;
            residency.landed[probe as usize] = false;
            residency.left_demand_at[probe as usize] = None;
        }
        if !plan.evict.is_empty() {
            // One pass over the pool's planned probes, however many leave.
            let planned = &residency.planned;
            residency
                .planned_ids
                .retain(|&probe| planned[probe as usize]);
        }
        for &probe in &plan.install {
            residency.planned[probe as usize] = true;
            residency.left_demand_at[probe as usize] = None;
            if let Err(at) = residency.planned_ids.binary_search(&probe) {
                residency.planned_ids.insert(at, probe);
            }
        }
        for &probe in &plan.yielded {
            residency.suppressed[probe as usize] = true;
        }
        #[cfg(test)]
        {
            let counters = &mut residency.counters;
            counters.installs += plan.install.len() as u64;
            counters.evictions += plan.evict.len() as u64;
            counters.dropped += plan.dropped.len() as u64;
            counters.yielded += plan.yielded.len() as u64;
            counters.cut += plan.cut.len() as u64;
        }
    }

    /// Takes back `class`'s latest plan, which the renderer refused whole:
    /// its installs return to unplanned (still targeted, so they are read
    /// again), its evictions to planned, landed or not and with their
    /// hysteresis as it was, and its yielded band reads to readable. The
    /// controller then believes exactly what the pool's slots hold. Call
    /// before the next [`Self::plan_drain`] of `class`, and before marking
    /// what the refusing drain landed.
    pub(crate) fn roll_back_drain(&mut self, class: ReflectionProbeClass, plan: &ProbeDrainPlan) {
        self.roll_back_installs(class, &plan.install);
        let residency = &mut self.residency[class];
        for evicted in std::mem::take(&mut residency.last_evicted) {
            let probe = evicted.probe;
            residency.planned[probe as usize] = true;
            residency.landed[probe as usize] = evicted.landed;
            residency.left_demand_at[probe as usize] = evicted.left_demand_at;
            if let Err(at) = residency.planned_ids.binary_search(&probe) {
                residency.planned_ids.insert(at, probe);
            }
            #[cfg(test)]
            {
                residency.counters.evictions -= 1;
            }
        }
        for &probe in &plan.yielded {
            residency.suppressed[probe as usize] = false;
        }
    }

    /// Takes back installs the renderer did not place (its slot map refused
    /// them): each returns to unplanned and is read again.
    pub(crate) fn roll_back_installs(&mut self, class: ReflectionProbeClass, probes: &[u32]) {
        let residency = &mut self.residency[class];
        for &probe in probes {
            if !std::mem::replace(&mut residency.planned[probe as usize], false) {
                continue;
            }
            residency.landed[probe as usize] = false;
            residency.left_demand_at[probe as usize] = None;
            if let Ok(at) = residency.planned_ids.binary_search(&probe) {
                residency.planned_ids.remove(at);
            }
            #[cfg(test)]
            {
                residency.counters.installs -= 1;
            }
        }
    }

    /// Planned probes the pool's admitted ones may take slots from, in victim
    /// order: band probes the capacity order trims (lowest priority, then
    /// farthest lead, then least recently drawn), then hysteresis (earliest
    /// departure first), then `Held`, then mandatory probes the order no
    /// longer reaches (last in the order first). An admitted probe is never
    /// a victim, so a camera-cell fit-set probe never evicts for a lower
    /// one. Ties break by probe id.
    fn capacity_victims(&self, class: ReflectionProbeClass, evicting: &[u32]) -> Vec<u32> {
        let demand = &self.demand[class];
        let residency = &self.residency[class];
        let mut victims: Vec<u32> = residency
            .planned_ids
            .iter()
            .copied()
            .filter(|&probe| demand.admitted_at(probe).is_none() && !evicting.contains(&probe))
            .collect();
        let group = |probe: u32| match demand.directive(probe).map(|d| d.tier) {
            Some(ProbeTier::Band) => 0u8,
            None => 1,
            Some(ProbeTier::Held) => 2,
            Some(_) => 3,
        };
        victims.sort_by(|&left, &right| {
            group(left).cmp(&group(right)).then_with(|| {
                let l = left as usize;
                let r = right as usize;
                match (demand.directive(left), demand.directive(right)) {
                    (Some(a), Some(b)) if a.tier == ProbeTier::Band => {
                        (a.priority, Reverse(a.lead))
                            .cmp(&(b.priority, Reverse(b.lead)))
                            .then_with(|| {
                                residency.last_drawn_at[l].total_cmp(&residency.last_drawn_at[r])
                            })
                    }
                    (None, None) => {
                        let at = |p: usize| residency.left_demand_at[p].unwrap_or(self.now);
                        at(l).total_cmp(&at(r))
                    }
                    (Some(a), Some(_)) if a.tier == ProbeTier::Held => {
                        residency.last_drawn_at[l].total_cmp(&residency.last_drawn_at[r])
                    }
                    (Some(a), Some(b)) => b.order_key(right).cmp(&a.order_key(left)),
                    _ => Ordering::Equal,
                }
                .then(left.cmp(&right))
            })
        });
        victims
    }
}
