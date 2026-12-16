//! Stage NPC carried-state exceptions alongside component refreshes.
//! See: context/lib/entity_model.md §7c; context/lib/scripting.md §2.

use super::*;
use crate::registry::NpcEquipmentItems;
use postretro_foundation::equipment_draw_index;
use std::collections::BTreeSet;

pub(super) fn plan_equipment(
    entity: EntityId,
    descriptor: &EntityTypeDescriptor,
    descriptors: &[EntityTypeDescriptor],
    registry: &EntityRegistry,
    plan: &mut DescriptorRefreshPlan,
) {
    let Some(current) = registry.npc_equipment(entity) else {
        return;
    };
    if !registry.is_npc(entity) {
        return;
    }
    let declared = descriptor.equipment.is_some();
    if current.has_declared_equipment() && declared {
        return;
    }
    let builtin = |name: &str| {
        descriptor
            .mesh
            .as_ref()
            .is_some_and(|mesh| mesh.is_builtin_weapon(name))
    };
    let mut warning = None;
    let items = if let Some(entries) = descriptor.equipment.as_ref() {
        let source = current.spawn();
        let keyed = source
            .key
            .as_deref()
            .and_then(|key| entries.iter().find(|entry| entry.set.name == key));
        if source.key.is_some() && keyed.is_none() {
            warning = source.key.clone();
        }
        let weights: Vec<_> = entries.iter().map(|entry| entry.weight).collect();
        let chosen = keyed.or_else(|| {
            equipment_draw_index(source.draw_seed, &weights).map(|index| &entries[index])
        });
        let Some(chosen) = chosen else {
            return;
        };
        let mut seen = BTreeSet::new();
        let weapons: BTreeSet<_> = descriptors
            .iter()
            .filter_map(|descriptor| {
                let name = descriptor.canonical_name.as_ref()?;
                (seen.insert(name) && descriptor.weapon.is_some()).then_some(name)
            })
            .collect();
        let carried_weapons: Vec<_> = chosen
            .set
            .weapons
            .iter()
            .filter(|name| weapons.contains(name))
            .cloned()
            .collect();
        let wielded_weapon = chosen
            .set
            .wield
            .as_ref()
            .filter(|name| carried_weapons.contains(name) && !builtin(name))
            .or_else(|| carried_weapons.iter().find(|name| !builtin(name)))
            .cloned();
        NpcEquipmentItems {
            carried_weapons,
            wielded_weapon,
            worn_gear: chosen.set.gear.clone(),
            layer_capacities: chosen
                .set
                .layers
                .iter()
                .map(|layer| (layer.layer.clone(), layer.capacity))
                .collect(),
        }
    } else {
        warning = current.spawn().key.clone();
        let carried_weapons: Vec<_> = descriptor
            .behavior
            .as_ref()
            .map(|graph| {
                graph
                    .attack_weapons()
                    .into_iter()
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let wielded_weapon = carried_weapons.iter().find(|name| !builtin(name)).cloned();
        NpcEquipmentItems {
            carried_weapons,
            wielded_weapon,
            ..Default::default()
        }
    };
    if current.has_declared_equipment() == declared && current.items() == &items {
        return;
    }
    plan.actions.push(DescriptorRefreshAction::NpcEquipment {
        entity,
        items,
        declared,
        archetype: descriptor.canonical_name.clone().unwrap_or_default(),
        warning,
    });
}

pub(super) fn apply_equipment(
    registry: &mut EntityRegistry,
    entity: EntityId,
    items: &NpcEquipmentItems,
    declared: bool,
    archetype: &str,
    warning: Option<&str>,
) {
    if let Some(key) = warning {
        let source = registry
            .npc_equipment(entity)
            .map(|state| state.spawn().clone());
        if let Some(source) = source {
            let owner = source.spawner.unwrap_or(entity);
            if registry.mark_npc_equipment_key_warning(owner, archetype, key, declared) {
                let label = registry
                    .get_map_kvp(owner, "targetname")
                    .ok()
                    .flatten()
                    .unwrap_or_else(|| owner.to_string());
                log::warn!(
                    "[Equipment] reload key `{key}` on `{label}` archetype `{archetype}` {}",
                    if declared {
                        "is unknown; drawing a declared set"
                    } else {
                        "has no equipment block; carrying attack weapons"
                    }
                );
            }
        }
    }
    registry.cancel_npc_equipment_switch(entity);
    registry.replace_npc_equipment_items(entity, items.clone());
    registry.set_npc_equipment_declared(entity, declared);
}

fn pending_items<'a>(
    plan: &'a DescriptorRefreshPlan,
    entity: EntityId,
) -> Option<(&'a NpcEquipmentItems, bool)> {
    plan.actions.iter().find_map(|action| match action {
        DescriptorRefreshAction::NpcEquipment {
            entity: target,
            items,
            declared,
            ..
        } if *target == entity => Some((items, *declared)),
        _ => None,
    })
}

pub(super) fn effective_health(
    entity: EntityId,
    base: &postretro_foundation::HealthDescriptor,
    registry: &EntityRegistry,
    plan: &DescriptorRefreshPlan,
) -> postretro_foundation::HealthDescriptor {
    let mut health = base.clone();
    let items = pending_items(plan, entity)
        .map(|(items, _)| items)
        .or_else(|| registry.npc_equipment(entity).map(|state| state.items()));
    if let Some(items) = items {
        for entry in &mut health.layers {
            if let Ok(layer) = entry.layer.handle("layer")
                && let Some(capacity) = items.layer_capacities.get(layer.name())
            {
                entry.capacity = postretro_foundation::NumberOrIr::Literal(
                    capacity.min(f64::from(f32::MAX)) as f32,
                );
            }
        }
    }
    health
}

pub(super) fn fill_added_capacities(
    entity: EntityId,
    registry: &EntityRegistry,
    plan: &DescriptorRefreshPlan,
    descriptor: &EntityTypeDescriptor,
    layers: &mut DefenseLayersComponent,
) {
    if !pending_items(plan, entity).is_some_and(|(_, declared)| declared) {
        return;
    }
    let live = registry
        .get_component::<DefenseLayersComponent>(entity)
        .ok();
    for layer in &mut layers.layers {
        let literal = pending_items(plan, entity)
            .is_some_and(|(items, _)| items.layer_capacities.contains_key(&layer.name))
            || descriptor.health.as_ref().is_some_and(|health| {
                health.layers.iter().any(|entry| {
                    entry
                        .layer
                        .handle("layer")
                        .is_ok_and(|name| name.name() == layer.name)
                        && matches!(entry.capacity, postretro_foundation::NumberOrIr::Literal(_))
                })
            });
        // New expression layers must retain their deferred Fill until the
        // first parameter evaluation, as an ordinary descriptor refresh does.
        if !literal {
            continue;
        }
        if live
            .and_then(|old| old.layer(&layer.name))
            .is_none_or(|old| old.capacity != layer.capacity)
        {
            layer.value = layer.capacity;
            layer.refill = Default::default();
        }
    }
}
