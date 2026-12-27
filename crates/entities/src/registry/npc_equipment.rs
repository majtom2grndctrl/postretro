// Canonical NPC carried identities and spawn provenance; no set identity is kept.
// See: context/lib/entity_model.md §2 (Equipment sets), §7c.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::{EntityId, EntityRegistry, RegistryError};

mod requests;
mod switching;
mod wield_pace;
pub use requests::{NpcEquipmentRequest, NpcEquipmentRequestKind};
pub use switching::{
    NpcEquipmentSwitch, NpcEquipmentSwitchPhase, NpcWeaponOperation, NpcWieldSource,
};
pub use wield_pace::NpcWieldPace;

/// The items and capacity overrides an instance currently carries. Weapons
/// keep set order, or sorted attack-weapon order without `equipment`.
/// Replication derives canonical lists on change.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NpcEquipmentItems {
    pub carried_weapons: Vec<String>,
    pub wielded_weapon: Option<String>,
    pub worn_gear: Vec<String>,
    pub layer_capacities: BTreeMap<String, f64>,
}

/// Durable spawn inputs for a reload that first adds equipment. A spawner id
/// identifies the owner of its key and warn-once scope, not an equipment set.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NpcEquipmentSpawn {
    pub draw_seed: u64,
    /// Original authored key only; guards, attack gates and wire never read it.
    pub key: Option<String>,
    pub spawner: Option<EntityId>,
}

/// One actor's current carried state. Weapon resources live in the host AI
/// controllers. Mutations go through the registry so consumers can use the
/// revision to rebuild only after a change.
#[derive(Debug, Clone, PartialEq)]
pub struct NpcCarriedEquipment {
    items: NpcEquipmentItems,
    has_declared_equipment: bool,
    spawn: NpcEquipmentSpawn,
    revision: u64,
    switch: Option<NpcEquipmentSwitch>,
    wield_pace: Option<NpcWieldPace>,
    operations: Vec<NpcWeaponOperation>,
    script_applied_tick: Option<u64>,
    life_revision: u64,
    incarnations: HashMap<String, u64>,
    next_incarnation: u64,
}

impl NpcCarriedEquipment {
    /// Whether the live archetype declares equipment, including an empty set.
    /// Implicit attack-weapon storage has no equipment field on the wire.
    pub fn has_declared_equipment(&self) -> bool {
        self.has_declared_equipment
    }
    pub fn items(&self) -> &NpcEquipmentItems {
        &self.items
    }
    pub fn spawn(&self) -> &NpcEquipmentSpawn {
        &self.spawn
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn carries(&self, weapon: &str) -> bool {
        self.items.carried_weapons.iter().any(|name| name == weapon)
    }
}

#[derive(Clone, Default)]
pub(super) struct NpcEquipmentTable {
    entries: HashMap<EntityId, NpcCarriedEquipment>,
    warned_keys: HashSet<(EntityId, String, String, bool)>,
    mount_changes: Vec<EntityId>,
    requests: Vec<NpcEquipmentRequest>,
}
impl NpcEquipmentTable {
    pub(super) fn remove(&mut self, id: EntityId) {
        self.entries.remove(&id);
        self.mount_changes.retain(|&changed| changed != id);
    }
    pub(super) fn clear_level(&mut self) {
        self.entries.clear();
        self.warned_keys.clear();
        self.mount_changes.clear();
        self.requests.clear();
    }
}

impl EntityRegistry {
    /// Selection warnings are scoped to the authored key owner. All copies
    /// from one spawner therefore warn once per level rather than per spawn.
    pub fn mark_npc_equipment_key_warning(
        &mut self,
        subject: EntityId,
        archetype: &str,
        key: &str,
        declared: bool,
    ) -> bool {
        self.npc_equipment.warned_keys.insert((
            subject,
            archetype.to_owned(),
            key.to_owned(),
            declared,
        ))
    }

    pub fn npc_equipment(&self, id: EntityId) -> Option<&NpcCarriedEquipment> {
        self.npc_equipment.entries.get(&id)
    }

    /// Install spawn state on a live actor, without creating item entities or
    /// an Inventory. The materializer owns descriptor and actor-kind checks.
    /// Installing over a live entry starts its weapons fresh: the bumped life
    /// revision makes the AI drop the old resources, a running switch among
    /// them, as it does for a raised corpse.
    pub fn install_npc_equipment(
        &mut self,
        id: EntityId,
        items: NpcEquipmentItems,
        spawn: NpcEquipmentSpawn,
    ) -> Result<(), RegistryError> {
        self.validate(id)?;
        let old = self.npc_equipment.entries.get(&id);
        let revision = old.map_or(1, |old| old.revision.wrapping_add(1));
        let life_revision = old.map_or(0, |old| old.life_revision.wrapping_add(1));
        let incarnations = items
            .carried_weapons
            .iter()
            .enumerate()
            .map(|(index, name)| (name.clone(), index as u64 + 1))
            .collect();
        let next_incarnation = items.carried_weapons.len() as u64;
        self.npc_equipment.entries.insert(
            id,
            NpcCarriedEquipment {
                items,
                has_declared_equipment: true,
                spawn,
                revision,
                switch: None,
                wield_pace: None,
                operations: Vec::new(),
                script_applied_tick: None,
                life_revision,
                incarnations,
                next_incarnation,
            },
        );
        Ok(())
    }

    /// Change declared-vs-implicit presence at spawn or reload without replacing
    /// carried identities or resource incarnations. Installation defaults to
    /// declared; materializers explicitly mark legacy archetypes implicit.
    pub fn set_npc_equipment_declared(&mut self, id: EntityId, declared: bool) -> bool {
        let Some(equipment) = self.npc_equipment.entries.get_mut(&id) else {
            return false;
        };
        if equipment.has_declared_equipment == declared {
            return false;
        }
        equipment.has_declared_equipment = declared;
        equipment.revision = equipment.revision.wrapping_add(1);
        self.mark_npc_equipment_mount_change(id);
        true
    }

    /// Replace current items while preserving the original selection inputs.
    /// An unchanged replacement does not invalidate derived consumers.
    pub fn replace_npc_equipment_items(&mut self, id: EntityId, items: NpcEquipmentItems) -> bool {
        let Some(equipment) = self.npc_equipment.entries.get_mut(&id) else {
            return false;
        };
        if equipment.items == items {
            return false;
        }
        let mounts_changed = equipment.items.carried_weapons != items.carried_weapons
            || equipment.items.wielded_weapon != items.wielded_weapon
            || equipment.items.worn_gear != items.worn_gear;
        equipment
            .incarnations
            .retain(|name, _| items.carried_weapons.contains(name));
        for name in &items.carried_weapons {
            if !equipment.incarnations.contains_key(name) {
                equipment.next_incarnation = equipment.next_incarnation.wrapping_add(1);
                equipment
                    .incarnations
                    .insert(name.clone(), equipment.next_incarnation);
            }
        }
        equipment.items = items;
        equipment.revision = equipment.revision.wrapping_add(1);
        if mounts_changed {
            self.mark_npc_equipment_mount_change(id);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ComponentKind, Transform};

    fn items() -> NpcEquipmentItems {
        NpcEquipmentItems {
            carried_weapons: vec!["rifle".into(), "pistol".into()],
            wielded_weapon: Some("rifle".into()),
            worn_gear: vec!["visor".into()],
            layer_capacities: BTreeMap::from([("armor".into(), 40.0)]),
        }
    }
    fn source() -> NpcEquipmentSpawn {
        NpcEquipmentSpawn {
            draw_seed: 123,
            key: Some("rifleKit".into()),
            spawner: None,
        }
    }

    #[test]
    fn npc_equipment_storage_is_host_state_without_inventory_or_item_entities() {
        let mut registry = EntityRegistry::new();
        let actor = registry.spawn(Transform::default());
        let count = registry
            .query_by_component_and_tag(ComponentKind::Transform, None)
            .count();
        registry
            .install_npc_equipment(actor, items(), source())
            .unwrap();
        assert_eq!(
            registry
                .query_by_component_and_tag(ComponentKind::Transform, None)
                .count(),
            count
        );
        assert!(
            !registry
                .has_component_kind(actor, ComponentKind::Inventory)
                .unwrap()
        );
        assert!(
            !registry
                .has_component_kind(actor, ComponentKind::Weapon)
                .unwrap()
        );
        let carried = registry.npc_equipment(actor).unwrap();
        assert_eq!(carried.items(), &items());
        assert_eq!(carried.spawn(), &source());
        assert!(carried.carries("pistol"));
        assert!(!carried.carries("rocket"));
        assert_eq!(carried.revision(), 1);
    }

    #[test]
    fn npc_equipment_storage_replacement_preserves_source_and_revises_only_changes() {
        let mut registry = EntityRegistry::new();
        let actor = registry.spawn(Transform::default());
        registry
            .install_npc_equipment(actor, items(), source())
            .unwrap();
        assert!(!registry.replace_npc_equipment_items(actor, items()));
        let mut changed = items();
        changed.wielded_weapon = Some("pistol".into());
        assert!(registry.replace_npc_equipment_items(actor, changed.clone()));
        let carried = registry.npc_equipment(actor).unwrap();
        assert_eq!(carried.items(), &changed);
        assert_eq!(carried.spawn(), &source());
        assert_eq!(carried.revision(), 2);
    }

    // The AI keeps a weapon's resources while its instance number and the
    // life revision match, and drives a running switch from them.
    #[test]
    fn npc_equipment_reinstall_over_a_live_entry_starts_its_weapons_fresh() {
        let mut registry = EntityRegistry::new();
        let actor = registry.spawn(Transform::default());
        registry
            .install_npc_equipment(actor, items(), source())
            .unwrap();
        assert!(registry.begin_npc_equipment_switch(actor, "pistol", None));
        let before = registry.npc_equipment(actor).unwrap().clone();
        registry
            .install_npc_equipment(actor, items(), source())
            .unwrap();
        let carried = registry.npc_equipment(actor).unwrap();
        assert_ne!(carried.life_revision(), before.life_revision());
        assert!(carried.revision() > before.revision());
        assert!(!carried.switching());
        assert!(registry.take_npc_weapon_operations(actor).is_empty());
    }

    #[test]
    fn npc_equipment_storage_despawn_and_slot_reuse_never_inherit_state() {
        let mut registry = EntityRegistry::new();
        let old = registry.spawn(Transform::default());
        registry
            .install_npc_equipment(old, items(), source())
            .unwrap();
        registry.despawn(old).unwrap();
        let new = registry.spawn(Transform::default());
        assert_ne!(new, old);
        assert!(registry.npc_equipment(old).is_none());
        assert!(registry.npc_equipment(new).is_none());
        assert!(!registry.replace_npc_equipment_items(old, items()));
        assert!(
            registry
                .install_npc_equipment(old, items(), source())
                .is_err()
        );
        registry
            .install_npc_equipment(new, items(), source())
            .unwrap();
        assert_eq!(registry.npc_equipment(new).unwrap().revision(), 1);
    }

    #[test]
    fn npc_equipment_storage_level_unload_removes_all_carried_state() {
        let mut registry = EntityRegistry::new();
        let actor = registry.spawn(Transform::default());
        registry
            .install_npc_equipment(actor, items(), source())
            .unwrap();
        registry.clear_for_level_unload();
        assert!(registry.npc_equipment(actor).is_none());
        assert!(registry.npc_equipment.entries.is_empty());
        let replacement = registry.spawn(Transform::default());
        assert!(registry.npc_equipment(replacement).is_none());
    }

    #[test]
    fn npc_equipment_presence_distinguishes_empty_declared_and_implicit_without_item_changes() {
        let mut registry = EntityRegistry::new();
        let id = registry.spawn(Transform::default());
        registry
            .install_npc_equipment(
                id,
                NpcEquipmentItems::default(),
                NpcEquipmentSpawn {
                    draw_seed: 1,
                    key: None,
                    spawner: None,
                },
            )
            .unwrap();
        let initial = registry.npc_equipment(id).unwrap().clone();
        assert!(initial.has_declared_equipment());
        assert!(!registry.set_npc_equipment_declared(id, true));
        assert!(registry.set_npc_equipment_declared(id, false));
        let implicit = registry.npc_equipment(id).unwrap();
        assert!(!implicit.has_declared_equipment());
        assert_eq!(implicit.items(), initial.items());
        assert_eq!(implicit.spawn(), initial.spawn());
        assert_eq!(implicit.revision(), initial.revision() + 1);
        assert_eq!(registry.take_npc_equipment_mount_changes(), vec![id]);
        assert!(!registry.set_npc_equipment_declared(id, false));
        assert!(registry.set_npc_equipment_declared(id, true));
        assert!(registry.npc_equipment(id).unwrap().has_declared_equipment());
    }
}
