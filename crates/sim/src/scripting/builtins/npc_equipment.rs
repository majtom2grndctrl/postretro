// Spawn selection and materialization of canonical NPC carried state.
// See: context/lib/entity_model.md §4 (Equipment selection), §7c.

use super::MapEntity;
use postretro_entities::{
    EntityId, EntityRegistry, EntityTypeDescriptor, NpcEquipmentItems, NpcEquipmentSpawn,
};
use postretro_foundation::equipment_draw_index;
use std::collections::BTreeSet;

/// Match the canonical first-descriptor lookup even when a duplicate name's
/// first descriptor has no weapon component.
pub(crate) fn resolved_weapon_names(descriptors: &[EntityTypeDescriptor]) -> BTreeSet<String> {
    let mut seen = BTreeSet::new();
    descriptors
        .iter()
        .filter_map(|descriptor| {
            let name = descriptor.canonical_name.as_deref()?;
            (seen.insert(name) && descriptor.weapon.is_some()).then(|| name.to_owned())
        })
        .collect()
}

/// A reload that adds or removes `equipment` re-derives items by the same
/// rules (`plan_equipment`, crates/scripting-core/src/refresh_plan/equipment.rs):
/// key else draw, resolved weapons, `wield` fallback, gear and layer overrides.
/// Change both together. Spawn installs empty items when a declared list draws
/// nothing; reload leaves the items alone.
pub(crate) fn equip_at_spawn(
    registry: &mut EntityRegistry,
    id: EntityId,
    descriptor: &EntityTypeDescriptor,
    entity: &MapEntity,
    weapons: &BTreeSet<String>,
    seed: u64,
    spawner: Option<EntityId>,
) {
    let Some(graph) = descriptor.behavior.as_ref() else {
        return;
    };
    if descriptor.movement.is_some() {
        return;
    }
    let builtin = |weapon: &str| {
        descriptor
            .mesh
            .as_ref()
            .is_some_and(|mesh| mesh.is_builtin_weapon(weapon))
    };
    // The FGD documents a blank key as a weighted draw, and an editor keeps a
    // cleared value as "". The stored key is the trimmed one, so a reload
    // re-derives from the same input.
    let key = entity
        .key_values
        .get("equipment")
        .map(|key| key.trim())
        .filter(|key| !key.is_empty())
        .map(str::to_owned);
    let owner = descriptor
        .canonical_name
        .as_deref()
        .unwrap_or(&entity.classname);
    let chosen = descriptor.equipment.as_deref().and_then(|entries| {
        if let Some(key) = key.as_deref() {
            if let Some(entry) = entries.iter().find(|entry| entry.set.name == key) {
                return Some(entry);
            }
            warn_key(registry, id, spawner, entity, owner, key, true);
        }
        let weights: Vec<_> = entries.iter().map(|entry| entry.weight).collect();
        equipment_draw_index(seed, &weights).map(|index| &entries[index])
    });
    let items = if let Some(entry) = chosen {
        let carried_weapons: Vec<_> = entry
            .set
            .weapons
            .iter()
            .filter(|name| weapons.contains(*name))
            .cloned()
            .collect();
        let wielded_weapon = entry
            .set
            .wield
            .as_ref()
            .filter(|name| carried_weapons.contains(name) && !builtin(name))
            .or_else(|| carried_weapons.iter().find(|name| !builtin(name)))
            .cloned();
        NpcEquipmentItems {
            carried_weapons,
            wielded_weapon,
            worn_gear: entry.set.gear.clone(),
            layer_capacities: entry
                .set
                .layers
                .iter()
                .map(|layer| (layer.layer.clone(), layer.capacity))
                .collect(),
        }
    } else if descriptor.equipment.is_none() {
        if let Some(key) = key.as_deref() {
            warn_key(registry, id, spawner, entity, owner, key, false);
        }
        let carried_weapons: Vec<_> = graph
            .attack_weapons()
            .into_iter()
            .map(str::to_owned)
            .collect();
        let wielded_weapon = carried_weapons.iter().find(|name| !builtin(name)).cloned();
        NpcEquipmentItems {
            carried_weapons,
            wielded_weapon,
            ..Default::default()
        }
    } else {
        NpcEquipmentItems::default()
    };
    let _ = registry.install_npc_equipment(
        id,
        items,
        NpcEquipmentSpawn {
            draw_seed: seed,
            key,
            spawner,
        },
    );
    registry.set_npc_equipment_declared(id, descriptor.equipment.is_some());
}

fn warn_key(
    registry: &mut EntityRegistry,
    id: EntityId,
    spawner: Option<EntityId>,
    entity: &MapEntity,
    owner: &str,
    key: &str,
    declared: bool,
) {
    let subject = spawner.unwrap_or(id);
    if !registry.mark_npc_equipment_key_warning(subject, owner, key, declared) {
        return;
    }
    let origin = spawner.map_or_else(
        || entity.diagnostic_origin(),
        |id| {
            let name = registry.get_map_kvp(id, "targetname").ok().flatten();
            name.map_or_else(
                || format!("entity_spawner {id}"),
                |name| format!("entity_spawner `{name}` ({id})"),
            )
        },
    );
    if declared {
        log::warn!(
            "[Equipment] {origin}: equipment key `{key}` is unknown on archetype `{owner}`; drawing a declared set"
        );
    } else {
        log::warn!(
            "[Equipment] {origin}: equipment key `{key}` names a set on archetype `{owner}` without equipment; carrying every attack weapon"
        );
    }
}

/// Authoring accepts finite nonnegative f64 literals. At the live layer
/// boundary, preserve finiteness within the engine's f32 storage range.
pub(crate) fn layer_capacity(value: f64) -> f32 {
    value.min(f64::from(f32::MAX)) as f32
}

#[cfg(test)]
mod tests;
