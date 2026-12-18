// Apply the reaction-ordered host equipment queue before deferred effects,
// mover crush and every other impact on the next fixed tick.
// See: context/lib/scripting.md §12 (Equipment steps) · entity_model.md §7c
use crate::scripting::builtins::{
    data_archetype::find_descriptor,
    npc_equipment::{layer_capacity, resolved_weapon_names},
};
use postretro_entities::components::defense_layers::{DefenseLayersComponent, LayerRefill};
use postretro_entities::data_descriptors::EquipmentSetDescriptor;
use postretro_entities::provenance::DescriptorProvenance;
use postretro_entities::{
    ComponentKind, ComponentValue, EntityId, EntityRegistry, EntityTypeDescriptor,
    NpcEquipmentItems, NpcEquipmentRequestKind,
};
use postretro_foundation::NumberOrIr;
use std::collections::BTreeSet;

pub(super) fn apply_requests(registry: &mut EntityRegistry, descriptors: &[EntityTypeDescriptor]) {
    let mut requests = registry.take_npc_equipment_requests();
    if !requests.is_empty() {
        let weapons = resolved_weapon_names(descriptors);
        for request in requests.drain(..) {
            for id in request.subjects {
                // An NPC without life states has no down or held state to
                // reach: dead means skipped, even before the sweep settles it.
                // One with life states keeps the settled-corpse rule.
                if !registry.is_npc(id)
                    || registry.npc_death_has_settled(id)
                    || (registry.npc_life_state_id(id).is_none() && registry.npc_is_dead(id))
                {
                    continue;
                }
                let descriptor = registry
                    .get_component::<DescriptorProvenance>(id)
                    .ok()
                    .and_then(|source| find_descriptor(descriptors, &source.canonical_name));
                // Silent on purpose: a reload that deletes the archetype strips
                // its Brain, so a subject still here has no set to equip.
                let Some(descriptor) = descriptor else {
                    continue;
                };
                match &request.kind {
                    NpcEquipmentRequestKind::Equip { set } => {
                        let entry = descriptor.equipment.as_deref().and_then(|entries| {
                            entries.iter().find(|entry| entry.set.name == *set)
                        });
                        let Some(entry) = entry else {
                            log::warn!(
                                "[Equipment] NPC {id} archetype `{}` does not declare equipment set `{set}`; skipping",
                                descriptor.canonical_name.as_deref().unwrap_or("<unnamed>")
                            );
                            continue;
                        };
                        equip(registry, id, descriptor, &entry.set, &weapons);
                    }
                    NpcEquipmentRequestKind::Wield { weapon } => {
                        let Some(equipment) = registry.npc_equipment(id) else {
                            continue;
                        };
                        if !equipment.carries(weapon) {
                            log::warn!(
                                "[Equipment] NPC {id} does not carry weapon `{weapon}`; skipping wield"
                            );
                            continue;
                        }
                        registry.mark_npc_equipment_script_step(id);
                        if !weapons.contains(weapon)
                            || descriptor
                                .mesh
                                .as_ref()
                                .is_some_and(|mesh| mesh.is_builtin_weapon(weapon))
                        {
                            continue;
                        }
                        let admitted = registry.npc_equipment(id).is_some_and(|equipment| {
                            equipment
                                .items()
                                .wielded_weapon
                                .as_deref()
                                .is_some_and(|hand| {
                                    super::wieldable_switch_request(
                                        hand,
                                        equipment.switch_target(),
                                        Some(weapon.as_str()),
                                    )
                                    .is_some()
                                })
                        });
                        if admitted {
                            registry.begin_npc_equipment_switch(id, weapon, None);
                        }
                    }
                }
            }
        }
    }
    registry.restore_npc_equipment_requests(requests);
}

fn equip(
    registry: &mut EntityRegistry,
    id: EntityId,
    descriptor: &EntityTypeDescriptor,
    set: &EquipmentSetDescriptor,
    weapons: &BTreeSet<String>,
) {
    let Some(equipment) = registry.npc_equipment(id) else {
        return;
    };
    let worn_before: Vec<String> = equipment.items().layer_capacities.keys().cloned().collect();
    let builtin = |name: &str| {
        descriptor
            .mesh
            .as_ref()
            .is_some_and(|mesh| mesh.is_builtin_weapon(name))
    };
    let carried_weapons: Vec<String> = set
        .weapons
        .iter()
        .filter(|name| weapons.contains(*name))
        .cloned()
        .collect();
    let wielded_weapon = equipment
        .items()
        .wielded_weapon
        .as_ref()
        .filter(|name| carried_weapons.contains(name) && !builtin(name))
        .or_else(|| {
            set.wield
                .as_ref()
                .filter(|name| carried_weapons.contains(name) && !builtin(name))
        })
        .or_else(|| carried_weapons.iter().find(|name| !builtin(name)))
        .cloned();
    let items = NpcEquipmentItems {
        carried_weapons,
        wielded_weapon,
        worn_gear: set.gear.clone(),
        layer_capacities: set
            .layers
            .iter()
            .map(|layer| (layer.layer.clone(), layer.capacity))
            .collect(),
    };
    // A worn override a reload kept over a now-expression base: dropping it
    // leaves a capacity only the expression knows, evaluated once the new
    // items no longer carry the override.
    let mut evaluate = Vec::new();
    if let Some(health) = descriptor.health.as_ref()
        && let Ok(ComponentValue::DefenseLayers(layers)) =
            registry.get_component_value_mut(id, ComponentKind::DefenseLayers)
    {
        for (index, layer) in layers.layers.iter_mut().enumerate() {
            let base = health
                .layers
                .iter()
                .find(|entry| {
                    entry
                        .layer
                        .handle("layer")
                        .is_ok_and(|name| name.name() == layer.name)
                })
                .map(|entry| &entry.capacity);
            let capacity = items
                .layer_capacities
                .get(&layer.name)
                .map(|capacity| layer_capacity(*capacity))
                .or(match base {
                    Some(NumberOrIr::Literal(capacity)) => Some(*capacity),
                    _ => None,
                });
            if let Some(capacity) = capacity {
                if layer.capacity != capacity {
                    layer.capacity = capacity;
                    layer.value = capacity;
                    layer.refill = LayerRefill::None;
                }
            } else if matches!(base, Some(NumberOrIr::Ir(_))) && worn_before.contains(&layer.name) {
                evaluate.push(index);
            }
        }
    }
    registry.mark_npc_equipment_script_step(id);
    registry.cancel_npc_equipment_switch(id);
    registry.replace_npc_equipment_items(id, items);
    // Like the literal layers above, a capacity the equip changes arrives full
    // before any hit on the apply tick.
    if !evaluate.is_empty()
        && let Some(source) = registry.defense_parameters().cloned()
        && let Ok(mut layers) = registry
            .get_component::<DefenseLayersComponent>(id)
            .cloned()
    {
        for index in evaluate {
            let before = layers.layers[index].capacity;
            source.evaluate_capacity(registry, id, &mut layers, index);
            let layer = &mut layers.layers[index];
            if layer.capacity != before {
                layer.value = layer.capacity;
                layer.refill = LayerRefill::None;
            }
        }
        let _ = registry.set_component(id, layers);
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod capacity_tests;
