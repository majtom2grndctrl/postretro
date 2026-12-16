// Bound rig facts and revision-cached canonical NPC equipment snapshots.
use std::collections::{BTreeMap, BTreeSet};

use postretro_entities::provenance::DescriptorProvenance;
use postretro_entities::{EntityId, EntityRegistry, EntityTypeDescriptor};
use postretro_foundation::BehaviorGraphDescriptor;

#[derive(Debug)]
pub(crate) struct EquipmentSnapshot {
    resolved: BTreeSet<String>,
    builtin: BTreeSet<String>,
    implicit: Vec<String>,
    implicit_hand: Option<String>,
    revision: Option<u64>,
    canonical: bool,
    carried: Vec<String>,
    hand: Option<String>,
    target: Option<String>,
    switching: bool,
    script_tick: Option<u64>,
    tick: u64,
}

impl EquipmentSnapshot {
    pub(super) fn bind(
        graph: &BehaviorGraphDescriptor,
        descriptors: &[EntityTypeDescriptor],
        rig: Option<&EntityTypeDescriptor>,
    ) -> Self {
        // Lookup keeps the first descriptor, including a non-weapon shadow.
        let mut table = BTreeMap::new();
        for descriptor in descriptors {
            if let Some(name) = descriptor.canonical_name.as_deref() {
                table.entry(name).or_insert(descriptor);
            }
        }
        let resolved: BTreeSet<String> = table
            .iter()
            .filter_map(|(name, descriptor)| {
                descriptor.weapon.is_some().then(|| (*name).to_string())
            })
            .collect();
        let builtin: BTreeSet<String> = rig
            .and_then(|rig| rig.mesh.as_ref())
            .into_iter()
            .flat_map(|mesh| mesh.mounts.iter().flatten())
            .filter(|mount| mount.muzzle_socket.is_some() && mount.attachments.is_none())
            .map(|mount| mount.item.clone())
            .collect();
        let live = rig.and_then(|rig| rig.behavior.as_ref());
        let implicit: Vec<String> = graph
            .attacks
            .keys()
            .filter_map(|name| super::projectile_attacks::effective_attack(graph, live, name))
            .filter_map(|attack| attack.weapon.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let implicit_hand = implicit
            .iter()
            .find(|name| resolved.contains(*name) && !builtin.contains(*name))
            .cloned();
        Self {
            resolved,
            builtin,
            implicit,
            implicit_hand,
            revision: None,
            canonical: false,
            carried: Vec::new(),
            hand: None,
            target: None,
            switching: false,
            script_tick: None,
            tick: 0,
        }
    }

    fn refresh(&mut self, registry: &EntityRegistry, entity: EntityId) {
        self.tick = registry.host_tick();
        if let Some(equipment) = registry.npc_equipment(entity) {
            if !self.canonical || self.revision != Some(equipment.revision()) {
                self.carried.clone_from(&equipment.items().carried_weapons);
                self.hand.clone_from(&equipment.items().wielded_weapon);
                match equipment.switch_target() {
                    Some(name) => {
                        let target = self.target.get_or_insert_with(String::new);
                        target.clear();
                        target.push_str(name);
                    }
                    None => {
                        self.target = None;
                    }
                }
                self.revision = Some(equipment.revision());
            }
            self.canonical = true;
            self.switching = equipment.switching();
            self.script_tick = equipment.script_applied_tick();
        } else {
            self.canonical = false;
            self.revision = None;
            self.switching = false;
            self.script_tick = None;
        }
    }

    pub(crate) fn carries(&self, name: &str) -> bool {
        let carried = if self.canonical {
            &self.carried
        } else {
            &self.implicit
        };
        carried.iter().any(|weapon| weapon == name)
    }
    fn hand(&self) -> Option<&str> {
        if self.canonical {
            self.hand.as_deref()
        } else {
            self.implicit_hand.as_deref()
        }
    }
    pub(crate) fn wields(&self, name: &str) -> bool {
        self.carries(name)
            && (self.builtin.contains(name) || (self.hand() == Some(name) && !self.switching))
    }
    pub(crate) fn can_enter_wield(&self, name: &str) -> bool {
        if !self.carries(name)
            || !self.resolved.contains(name)
            || self.builtin.contains(name)
            || self.script_tick == Some(self.tick)
        {
            return false;
        }
        let Some(hand) = self.hand() else {
            return false;
        };
        let target = if self.canonical {
            self.target.as_deref()
        } else {
            None
        };
        crate::sim::wieldable_switch_request(hand, target, Some(name)).is_some()
    }
    pub(crate) fn keeps_wield_activity(&self, name: &str) -> bool {
        self.hand() == Some(name) || (self.canonical && self.target.as_deref() == Some(name))
    }
}

impl super::BrainEntityPrograms {
    pub(crate) fn carries_weapon(&self, name: &str) -> bool {
        self.equipment.carries(name)
    }
    pub(crate) fn implicit_hand(&self) -> Option<&str> {
        self.equipment.implicit_hand.as_deref()
    }
    pub(crate) fn switching(&self) -> bool {
        self.equipment.switching
    }
    pub(crate) fn equipment(&self) -> &EquipmentSnapshot {
        &self.equipment
    }
    pub(crate) fn is_builtin_weapon(&self, name: &str) -> bool {
        self.equipment.builtin.contains(name)
    }
    pub(crate) fn wields_weapon(&self, name: &str) -> bool {
        self.equipment.wields(name)
    }
    pub(crate) fn can_enter_wield(&self, name: &str) -> bool {
        self.equipment.can_enter_wield(name)
    }
    pub(crate) fn keeps_wield_activity(&self, name: &str) -> bool {
        self.equipment.keeps_wield_activity(name)
    }

    pub(super) fn configure_equipment(
        &mut self,
        registry: &EntityRegistry,
        entity: EntityId,
        descriptors: &[EntityTypeDescriptor],
    ) {
        let rig = registry
            .get_component::<DescriptorProvenance>(entity)
            .ok()
            .and_then(|source| {
                crate::scripting::builtins::data_archetype::find_descriptor(
                    descriptors,
                    &source.canonical_name,
                )
            });
        self.equipment = EquipmentSnapshot::bind(&self.graph, descriptors, rig);
        self.equipment.refresh(registry, entity);
    }
}

impl super::BrainPrograms {
    /// Refresh after controller timers and canonical mutations, before compute.
    /// Stable revisions reuse every retained identity allocation.
    pub(crate) fn refresh_equipment_state(&mut self, registry: &EntityRegistry) {
        for (&entity, entry) in &mut self.entries {
            entry.equipment.refresh(registry, entity);
        }
    }
}

#[cfg(test)]
mod tests;
