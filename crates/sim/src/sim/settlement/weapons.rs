// The weapons an offer hands over: who owns one, who has room, and the delivery
// once everything else has gone through.
// See: context/lib/items.md §2

use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::{
    DescriptorProvenance, EntityId, EntityRegistry, EntityTypeDescriptor, Transform,
};
use postretro_foundation::GiveDescriptor;

use super::{Refusal, SettlementWorld};
use crate::scripting::builtins::data_archetype::find_descriptor;
use crate::scripting::builtins::wieldable_inventory::{
    acquire_wieldable, settle_picked_up, spawn_given_weapon,
};
use crate::sim::inventory_slots::{max_slots_now, refresh_max_slots};

#[derive(Debug)]
pub(super) enum PlannedWeapon {
    World(EntityId),
    /// By canonical name. It spawns on delivery.
    Fresh(String),
}

/// The weapons handed over so far. One planned fills a slot and makes its
/// player an owner for the entries after it.
#[derive(Debug, Default)]
pub(super) struct WeaponPlan(Vec<(EntityId, PlannedWeapon)>);

impl WeaponPlan {
    pub(super) fn add(&mut self, player: EntityId, weapon: PlannedWeapon) {
        self.0.push((player, weapon));
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn armed(&self) -> Vec<EntityId> {
        let mut armed: Vec<EntityId> = self.0.iter().map(|(player, _)| *player).collect();
        armed.sort_unstable();
        armed.dedup();
        armed
    }

    /// Whether `player` carries, or is about to carry, a weapon of this name. A
    /// quick-melee weapon takes no slot and does not count.
    pub(super) fn owns(&self, registry: &EntityRegistry, player: EntityId, name: &str) -> bool {
        let carried = registry
            .get_component::<Inventory>(player)
            .is_ok_and(|inventory| {
                inventory
                    .wieldables
                    .iter()
                    .flatten()
                    .any(|weapon| name_of(registry, *weapon) == Some(name))
            });
        carried
            || self.0.iter().any(|(owner, weapon)| {
                *owner == player
                    && matches!(weapon, PlannedWeapon::Fresh(planned) if planned == name)
            })
    }

    pub(super) fn has_room(&self, registry: &EntityRegistry, player: EntityId) -> bool {
        let (Some(max_slots), Ok(inventory)) = (
            max_slots_now(registry, player),
            registry.get_component::<Inventory>(player),
        ) else {
            return false;
        };
        let planned = self.0.iter().filter(|(owner, _)| *owner == player).count();
        inventory.occupied_wieldable_count() + planned < usize::from(max_slots)
    }

    /// Put every planned weapon in its player's inventory. Spawns them all
    /// first, and leaves none behind when one cannot spawn.
    pub(super) fn deliver(self, world: &mut SettlementWorld<'_>) -> Result<(), Refusal> {
        if self.is_empty() {
            return Ok(());
        }
        let registry = &mut *world.registry;
        let mut spawned = Vec::new();
        let mut ready = Vec::with_capacity(self.0.len());
        for (player, weapon) in self.0 {
            let weapon = match weapon {
                PlannedWeapon::World(weapon) => weapon,
                PlannedWeapon::Fresh(name) => {
                    let at = registry
                        .get_component::<Transform>(player)
                        .map(|transform| transform.position)
                        .unwrap_or_default();
                    let fresh = if registry.is_full() {
                        world.warnings.registry_full(&name);
                        None
                    } else {
                        spawn_given_weapon(registry, world.descriptors, &name, at)
                    };
                    let Some(weapon) = fresh else {
                        for weapon in spawned {
                            let _ = registry.despawn(weapon);
                        }
                        return Err(Refusal::SpawnFailed);
                    };
                    spawned.push(weapon);
                    weapon
                }
            };
            ready.push((player, weapon));
        }
        for (player, weapon) in ready {
            refresh_max_slots(registry, player);
            let slot = acquire_wieldable(registry, player, weapon);
            debug_assert!(slot.is_some(), "a planned weapon has room");
        }
        settle_picked_up(registry, world.descriptors);
        Ok(())
    }
}

/// An enemy can be picked up too, and is held as the weapon it carries.
pub(super) fn can_be_held(registry: &EntityRegistry, item: EntityId) -> bool {
    registry.get_component::<WeaponComponent>(item).is_ok()
}

pub(super) fn name_of(registry: &EntityRegistry, weapon: EntityId) -> Option<&str> {
    registry
        .get_component::<DescriptorProvenance>(weapon)
        .ok()
        .map(|provenance| provenance.canonical_name.as_str())
}

/// What the weapon `name` gives a player who has one.
pub(super) fn if_owned<'d>(
    descriptors: &'d [EntityTypeDescriptor],
    name: &str,
) -> &'d [GiveDescriptor] {
    find_descriptor(descriptors, name)
        .and_then(|descriptor| descriptor.touchable.as_ref())
        .and_then(|touchable| touchable.if_owned.as_deref())
        .unwrap_or_default()
}
