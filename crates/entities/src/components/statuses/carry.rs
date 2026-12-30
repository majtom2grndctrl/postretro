// One entity's statuses, moved to the entity that stands in for it in the next level.
// See: context/lib/entity_model.md §7e (What a swap keeps)

use super::{
    ABSENT, PendingStatusApplication, StatusApplier, StatusInstance, StatusSet, StatusTable,
};
use crate::components::allegiance::AllegianceStamp;
use crate::registry::{EntityId, EntityRegistry};

/// What [`EntityRegistry::statuses_of`] read off `bearer`: ticks, time left and
/// stacks as they stood.
#[derive(Debug, Clone, PartialEq)]
pub struct CarriedStatuses {
    bearer: EntityId,
    instances: Vec<StatusInstance>,
    /// Applied since the last tick, and not counted yet.
    latched: Vec<PendingStatusApplication>,
}

impl CarriedStatuses {
    /// The applier as `heir`'s level knows it. The bearer's own hit is `heir`'s;
    /// everyone else stayed behind, so the credit goes by source id, as a new
    /// hit's does whose damager has gone.
    fn applier(&self, applier: StatusApplier, source: u16, heir: EntityId) -> StatusApplier {
        match applier {
            StatusApplier::Entity(entity) if entity == self.bearer => StatusApplier::Entity(heir),
            StatusApplier::Entity(_) => StatusApplier::Source(source),
            by_source => by_source,
        }
    }

    /// The stamp keeps its faction, which its ticks read. Its attacker is only
    /// compared with the victim, so one who stayed behind may stand.
    fn stamp(&self, stamp: Option<AllegianceStamp>, heir: EntityId) -> Option<AllegianceStamp> {
        stamp.map(|stamp| AllegianceStamp {
            attacker: if stamp.attacker == self.bearer {
                heir
            } else {
                stamp.attacker
            },
            ..stamp
        })
    }
}

impl StatusTable {
    /// `entity`'s set, empty where it had none.
    pub(super) fn set_for(&mut self, slot: usize, entity: EntityId) -> &mut StatusSet {
        let index = self.set_index(slot, entity).unwrap_or_else(|| {
            if self.by_slot.len() <= slot {
                self.by_slot.resize(slot + 1, ABSENT);
            }
            self.sets.push(StatusSet::new(entity, slot));
            self.by_slot[slot] = (self.sets.len() - 1) as u32;
            self.sets.len() - 1
        });
        &mut self.sets[index]
    }
}

impl EntityRegistry {
    /// `bearer`'s live statuses and those latched for its next tick.
    pub fn statuses_of(&self, bearer: EntityId) -> CarriedStatuses {
        let table = self.statuses();
        let set = table.sets().iter().find(|set| set.entity == bearer);
        CarriedStatuses {
            bearer,
            instances: set
                .into_iter()
                .flat_map(StatusSet::instances)
                .copied()
                .collect(),
            latched: (table.pending().iter())
                .filter(|pending| pending.target == bearer)
                .copied()
                .collect(),
        }
    }

    /// Give `heir` the statuses another entity carried. The host tick must have
    /// run on since they were read: each goes on from where it stood.
    pub fn inherit_statuses(&mut self, heir: EntityId, carried: &CarriedStatuses) {
        if !self.exists(heir) {
            return;
        }
        if !carried.instances.is_empty() {
            let set = self.statuses.set_for(heir.slot_index(), heir);
            for &instance in &carried.instances {
                set.insert(StatusInstance {
                    applier: carried.applier(instance.applier, instance.source, heir),
                    stamp: carried.stamp(instance.stamp, heir),
                    ..instance
                });
            }
        }
        for &latched in &carried.latched {
            self.statuses.latch(PendingStatusApplication {
                target: heir,
                applier: carried.applier(latched.applier, latched.source, heir),
                stamp: carried.stamp(latched.stamp, heir),
                ..latched
            });
        }
    }
}

#[cfg(test)]
#[path = "carry_tests.rs"]
mod tests;
