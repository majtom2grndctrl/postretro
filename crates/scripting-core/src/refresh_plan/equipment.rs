//! Stage NPC carried-state exceptions alongside component refreshes.
//! See: context/lib/entity_model.md §7c; context/lib/scripting.md §2.

use super::*;
use crate::components::brain::BrainComponent;
use crate::registry::NpcEquipmentItems;
use postretro_foundation::equipment_draw_index;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

/// Stage the reload exceptions to "hot reload never re-equips" for one live
/// NPC. A declaration that survives the reload is left alone, so set edits
/// reach only the next spawn or `equip`. A reload that adds or removes
/// `equipment` re-derives the items at once from the retained spawn key and
/// draw seed, as spawn would under the new rule. An archetype without
/// `equipment` carries the weapons of the graph the NPC spawned with and
/// still runs, each attack resolved by name through the reloaded graph, else
/// the spawn-time attack when the name is gone. So an edited weapon on an
/// attack that keeps its name is carried and wielded with no switch, and a
/// renamed attack keeps the weapon it fires. A reload that drops `behavior`
/// leaves the items alone, and a settled corpse, not a live instance, keeps
/// what it carried and wore.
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
    if !registry.is_npc(entity) || registry.npc_death_has_settled(entity) {
        return;
    }
    // The spawner keeps arming new copies from its level entry until the next
    // level load (`refresh_npc_descriptors`, crates/sim/src/spawner.rs), so
    // live copies keep their items too rather than being disarmed.
    if descriptor.behavior.is_none() {
        return;
    }
    let declared = descriptor.equipment.is_some();
    // Never re-equip a surviving declaration: its live items are the worn
    // state, and set edits wait for the next spawn or `equip`.
    if current.has_declared_equipment() && declared {
        return;
    }
    // The staged mesh is the post-deferral one: mesh edits wait for the next
    // level load, so built-in detection reads the rig loaded with the level.
    let builtin = |name: &str| {
        descriptor
            .mesh
            .as_ref()
            .is_some_and(|mesh| mesh.is_builtin_weapon(name))
    };
    let mut warning = None;
    // Mirrors `equip_at_spawn` (crates/sim/src/scripting/builtins/npc_equipment.rs):
    // key else draw, resolved weapons only, the set's `wield` else the first
    // carried weapon not built into the rig, gear and layer overrides copied.
    // Change both together. Unlike spawn, a declared list that draws nothing
    // leaves the items alone; load validation rejects such a list.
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
        // Match the canonical first-descriptor lookup even when a duplicate
        // name's first descriptor has no weapon component.
        let mut seen = BTreeSet::new();
        let weapons: BTreeSet<_> = descriptors
            .iter()
            .filter_map(|candidate| {
                let name = candidate.canonical_name.as_ref()?;
                (seen.insert(name) && candidate.weapon.is_some()).then_some(name)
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
        let Ok(brain) = registry.get_component::<BrainComponent>(entity) else {
            return;
        };
        // The AI resolves the running graph's attacks the same way
        // (`effective_attack` in crates/ai/src/brain_programs/projectile_attacks.rs,
        // used by `EquipmentSnapshot::bind`). Change both together.
        let reloaded = descriptor.behavior.as_ref();
        let carried_weapons: Vec<_> = brain
            .graph
            .attacks
            .iter()
            .filter_map(|(name, spawned)| {
                reloaded
                    .and_then(|graph| graph.attacks.get(name))
                    .unwrap_or(spawned)
                    .weapon
                    .clone()
            })
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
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
        // Provenance matched this descriptor by canonical name, so it is set.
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
            // A spawned copy's key is its spawner's, so warn once per spawner,
            // the same scope spawn warns under.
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

fn pending_items(
    plan: &DescriptorRefreshPlan,
    entity: EntityId,
) -> Option<(&NpcEquipmentItems, bool)> {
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

/// The worn layer-capacity overrides the instance has after this plan: the
/// staged items when the reload re-equips it, else the live ones. `None` when
/// it wears no override.
pub(super) fn worn_capacities<'a>(
    entity: EntityId,
    registry: &'a EntityRegistry,
    plan: &'a DescriptorRefreshPlan,
) -> Option<&'a BTreeMap<String, f64>> {
    pending_items(plan, entity)
        .map(|(items, _)| items)
        .or_else(|| registry.npc_equipment(entity).map(|state| state.items()))
        .map(|items| &items.layer_capacities)
        .filter(|capacities| !capacities.is_empty())
}

/// The base health with each worn override substituted as a literal, so
/// `refreshed` treats an overridden layer as literal: its kept value clamps
/// at once rather than waiting for an expression evaluation.
pub(super) fn effective_health<'a>(
    base: &'a postretro_foundation::HealthDescriptor,
    worn: Option<&BTreeMap<String, f64>>,
) -> Cow<'a, postretro_foundation::HealthDescriptor> {
    let Some(worn) = worn else {
        return Cow::Borrowed(base);
    };
    let mut health = base.clone();
    for entry in &mut health.layers {
        if let Ok(layer) = entry.layer.handle("layer")
            && let Some(capacity) = worn.get(layer.name())
        {
            entry.capacity = postretro_foundation::NumberOrIr::Literal(layer_capacity(*capacity));
        }
    }
    Cow::Owned(health)
}

/// Restore each worn override's capacity after `refreshed`, which routes
/// literals through the base capacity range. Spawn and `equip` keep an
/// override past that range, so the reload must too, or every reload would
/// cut it. A kept layer's value clamps to the override; a new one is full.
pub(super) fn apply_worn_capacities(
    live: Option<&DefenseLayersComponent>,
    worn: Option<&BTreeMap<String, f64>>,
    layers: &mut DefenseLayersComponent,
) {
    let Some(worn) = worn else {
        return;
    };
    for layer in &mut layers.layers {
        let Some(&capacity) = worn.get(&layer.name) else {
            continue;
        };
        layer.capacity = layer_capacity(capacity);
        layer.value = live
            .and_then(|old| old.layer(&layer.name))
            .map_or(layer.capacity, |old| old.value.min(layer.capacity));
    }
}

/// A reload that adds `equipment` equips as at spawn, where layers arrive
/// full: fill each literal layer whose capacity the addition changed. A
/// layer whose capacity did not change keeps its value.
pub(super) fn fill_added_capacities(
    entity: EntityId,
    plan: &DescriptorRefreshPlan,
    descriptor: &EntityTypeDescriptor,
    live: Option<&DefenseLayersComponent>,
    worn: Option<&BTreeMap<String, f64>>,
    layers: &mut DefenseLayersComponent,
) {
    if !pending_items(plan, entity).is_some_and(|(_, declared)| declared) {
        return;
    }
    for layer in &mut layers.layers {
        let literal = worn.is_some_and(|worn| worn.contains_key(&layer.name))
            || descriptor.health.as_ref().is_some_and(|health| {
                health.layers.iter().any(|entry| {
                    entry
                        .layer
                        .handle("layer")
                        .is_ok_and(|name| name.name() == layer.name)
                        && matches!(entry.capacity, postretro_foundation::NumberOrIr::Literal(_))
                })
            });
        // An expression layer with no override keeps what `refreshed` gave
        // it: a new one its deferred Fill until the first parameter
        // evaluation, a kept one its value, as an ordinary refresh does.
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

/// Spawn's override conversion (`layer_capacity` in
/// crates/sim/src/scripting/builtins/npc_equipment.rs): finite within f32
/// storage, with no base-range ceiling.
fn layer_capacity(value: f64) -> f32 {
    value.min(f64::from(f32::MAX)) as f32
}
