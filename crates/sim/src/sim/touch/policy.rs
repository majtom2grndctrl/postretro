//! Touch facts, press claims, and effect application.

use std::collections::{BTreeMap, HashMap};

use glam::Vec3;
use postretro_entities::components::billboard_emitter::BillboardEmitterComponent;
use postretro_entities::components::grant::{
    GrantOutcome, apply_item_health_grant, grant_resource_capped, resolved_carrier_resource_max,
    would_grant_health_from_item, would_grant_resource,
};
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::light::LightComponent;
use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::components::touchable::TouchableComponent;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::{
    AmmoReserve, ComponentKind, DeferredEffectComponent, DescriptorProvenance, EntityId,
    EntityRegistry, EntityTypeDescriptor, TouchMode,
};
use postretro_foundation::{GiveDescriptor, NumberOrIr};

use super::super::player_life::TriggerStageCapabilities;
use super::{TouchEffect, TouchFacts};
use crate::scripting::builtins::data_archetype::find_descriptor;
use crate::scripting::builtins::wieldable_inventory::acquire_wieldable;
use crate::trigger_system::PlayerId;

#[derive(Debug, Clone, Copy)]
pub(super) struct OverlapPair {
    pub(super) drop_guarded: bool,
    pub(super) distance_squared: f32,
}

#[derive(Debug)]
pub(super) struct TouchEvaluation {
    pub(super) player: PlayerId,
    pub(super) pawn: EntityId,
    pub(super) distance_squared: f32,
    pub(super) contests: bool,
    pub(super) effects: Vec<TouchEffect>,
}

#[derive(Debug, Default, Clone, Copy)]
pub(super) struct AppliedEffects {
    pub(super) consumed: bool,
    pub(super) repointed_inventory: bool,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn press_claims(
    registry: &EntityRegistry,
    descriptors: &[EntityTypeDescriptor],
    policy: fn(&TouchFacts) -> Vec<TouchEffect>,
    capabilities: &TriggerStageCapabilities,
    use_pressed: &HashMap<PlayerId, bool>,
    modes: &BTreeMap<EntityId, TouchMode>,
    overlaps: &BTreeMap<EntityId, BTreeMap<PlayerId, OverlapPair>>,
    player_capsules: &BTreeMap<PlayerId, (EntityId, Vec3, f32, f32)>,
) -> BTreeMap<PlayerId, EntityId> {
    let mut claims = BTreeMap::new();
    for (&item, item_overlaps) in overlaps {
        if modes.get(&item) != Some(&TouchMode::Press) {
            continue;
        }
        for (&player, overlap) in item_overlaps {
            if !use_pressed.get(&player).copied().unwrap_or(false) {
                continue;
            }
            if !capabilities.permits_seam_touch(player) {
                continue;
            }
            let Some(&(pawn, _, _, _)) = player_capsules.get(&player) else {
                continue;
            };
            let facts = touch_facts(registry, pawn, item, player, use_pressed);
            if evaluate_item_effects(registry, descriptors, pawn, item, &facts, policy).is_empty() {
                continue;
            }
            let replace = claims.get(&player).is_none_or(|current| {
                let current_distance = overlaps
                    .get(current)
                    .and_then(|pairs| pairs.get(&player))
                    .expect("claim candidates remain in the overlap table")
                    .distance_squared;
                overlap
                    .distance_squared
                    .total_cmp(&current_distance)
                    .is_lt()
                    || (overlap
                        .distance_squared
                        .total_cmp(&current_distance)
                        .is_eq()
                        && item < *current)
            });
            if replace {
                claims.insert(player, item);
            }
        }
    }
    claims
}

pub(super) fn evaluate_item_effects(
    registry: &EntityRegistry,
    descriptors: &[EntityTypeDescriptor],
    pawn: EntityId,
    item: EntityId,
    facts: &TouchFacts,
    policy: fn(&TouchFacts) -> Vec<TouchEffect>,
) -> Vec<TouchEffect> {
    if item_is_wieldable(registry, descriptors, item) {
        return policy(facts);
    }
    if would_non_weapon_item_apply(registry, descriptors, pawn, item) {
        vec![TouchEffect::Give]
    } else {
        Vec::new()
    }
}

fn item_is_wieldable(
    registry: &EntityRegistry,
    descriptors: &[EntityTypeDescriptor],
    item: EntityId,
) -> bool {
    if matches!(
        registry.has_component_kind(item, ComponentKind::Weapon),
        Ok(true)
    ) || matches!(
        registry.has_component_kind(item, ComponentKind::Agent),
        Ok(true)
    ) {
        return true;
    }
    item_descriptor(registry, descriptors, item)
        .is_some_and(|descriptor| descriptor.weapon.is_some())
}

fn item_descriptor<'a>(
    registry: &EntityRegistry,
    descriptors: &'a [EntityTypeDescriptor],
    item: EntityId,
) -> Option<&'a EntityTypeDescriptor> {
    let provenance = registry.get_component::<DescriptorProvenance>(item).ok()?;
    find_descriptor(descriptors, &provenance.canonical_name)
}

/// One function judges whether an item's `gives` would change `pawn` (`Probe`)
/// and applies them in list order when taken (`Apply`).
fn would_non_weapon_item_apply(
    registry: &EntityRegistry,
    descriptors: &[EntityTypeDescriptor],
    pawn: EntityId,
    item: EntityId,
) -> bool {
    let Some(touchable) = item_descriptor(registry, descriptors, item)
        .and_then(|descriptor| descriptor.touchable.as_ref())
    else {
        return false;
    };
    if touchable.gives.is_empty() {
        return true;
    }
    touchable
        .gives
        .iter()
        .any(|entry| give_entry_would_change(registry, pawn, entry))
}

fn apply_non_weapon_item_gives(
    registry: &mut EntityRegistry,
    descriptors: &[EntityTypeDescriptor],
    pawn: EntityId,
    item: EntityId,
) -> bool {
    if !would_non_weapon_item_apply(registry, descriptors, pawn, item) {
        return false;
    }
    let gives = item_descriptor(registry, descriptors, item)
        .and_then(|descriptor| descriptor.touchable.as_ref())
        .map(|touchable| touchable.gives.clone())
        .unwrap_or_default();
    for entry in &gives {
        apply_give_entry(registry, pawn, entry);
    }
    true
}

fn evaluate_give_amount(
    registry: &EntityRegistry,
    pawn: EntityId,
    amount: &NumberOrIr,
) -> Option<f32> {
    let raw = match amount {
        NumberOrIr::Literal(value) => *value,
        NumberOrIr::Ir(expr) => registry
            .resource_parameters()?
            .evaluate_taker_number(registry, pawn, expr)?,
    };
    (raw.is_finite() && raw > 0.0).then_some(raw)
}

fn give_entry_would_change(
    registry: &EntityRegistry,
    pawn: EntityId,
    entry: &GiveDescriptor,
) -> bool {
    match entry {
        GiveDescriptor::Health { amount } => evaluate_give_amount(registry, pawn, amount)
            .is_some_and(|value| would_grant_health_from_item(registry, pawn, value)),
        GiveDescriptor::Resource { resource, amount } => {
            let Some(value) = evaluate_give_amount(registry, pawn, amount) else {
                return false;
            };
            let Ok(handle) = resource.handle("touchable.gives.resource") else {
                return false;
            };
            let Ok(name) = handle.expect_resource() else {
                return false;
            };
            let max = resolved_carrier_resource_max(registry, pawn, name);
            would_grant_resource(registry, pawn, name, value, max)
        }
    }
}

fn apply_give_entry(
    registry: &mut EntityRegistry,
    pawn: EntityId,
    entry: &GiveDescriptor,
) -> GrantOutcome {
    match entry {
        GiveDescriptor::Health { amount } => match evaluate_give_amount(registry, pawn, amount) {
            Some(value) => apply_item_health_grant(registry, pawn, value),
            None => GrantOutcome::Unchanged,
        },
        GiveDescriptor::Resource { resource, amount } => {
            let Some(value) = evaluate_give_amount(registry, pawn, amount) else {
                return GrantOutcome::Unchanged;
            };
            let Ok(handle) = resource.handle("touchable.gives.resource") else {
                return GrantOutcome::SkippedInvalidAmount;
            };
            let Ok(name) = handle.expect_resource() else {
                return GrantOutcome::SkippedInvalidAmount;
            };
            let max = resolved_carrier_resource_max(registry, pawn, name);
            grant_resource_capped(registry, pawn, name, value, max)
        }
    }
}

pub(super) fn touch_facts(
    registry: &EntityRegistry,
    pawn: EntityId,
    item: EntityId,
    player: PlayerId,
    use_pressed: &HashMap<PlayerId, bool>,
) -> TouchFacts {
    let owned_count = owned_count(registry, pawn, item);
    let free_slots = registry
        .get_component::<Inventory>(pawn)
        .map(|inventory| {
            inventory
                .wieldables
                .iter()
                .filter(|slot| slot.is_none())
                .count() as u32
        })
        .unwrap_or(0);
    let weapon = registry.get_component::<WeaponComponent>(item).ok();
    let magazine = weapon.map_or(0, |weapon| weapon.magazine);
    let reserve = weapon
        .and_then(|weapon| weapon.ammo.as_ref())
        .and_then(|ammo| {
            registry
                .get_component::<AmmoReserve>(pawn)
                .ok()
                .map(|reserve| reserve.available(&ammo.ammo_type))
        })
        .unwrap_or(0);

    TouchFacts {
        owned_count,
        free_slots,
        magazine,
        reserve,
        pressed: use_pressed.get(&player).copied().unwrap_or(false),
    }
}

fn owned_count(registry: &EntityRegistry, pawn: EntityId, item: EntityId) -> u32 {
    let Ok(item_provenance) = registry.get_component::<DescriptorProvenance>(item) else {
        return 0;
    };
    let item_name = &item_provenance.canonical_name;
    registry
        .get_component::<Inventory>(pawn)
        .map(|inventory| {
            inventory
                .wieldables
                .iter()
                .flatten()
                .filter(|weapon| {
                    registry
                        .get_component::<DescriptorProvenance>(**weapon)
                        .is_ok_and(|provenance| provenance.canonical_name == *item_name)
                })
                .count() as u32
        })
        .unwrap_or(0)
}

pub(super) fn apply_effects(
    registry: &mut EntityRegistry,
    descriptors: &[EntityTypeDescriptor],
    pawn: EntityId,
    item: EntityId,
    effects: &[TouchEffect],
) -> AppliedEffects {
    let mut applied = AppliedEffects::default();
    for effect in effects {
        match effect {
            TouchEffect::Acquire => {
                if acquire_wieldable(registry, pawn, item).is_some() {
                    remove_world_item_components(registry, item);
                    applied.consumed = true;
                    applied.repointed_inventory = true;
                }
            }
            TouchEffect::Give => {
                if apply_non_weapon_item_gives(registry, descriptors, pawn, item) {
                    remove_world_item_components(registry, item);
                    let _ = registry.mark_for_end_of_frame_removal(item);
                    applied.consumed = true;
                }
            }
        }
    }
    applied
}

fn remove_world_item_components(registry: &mut EntityRegistry, item: EntityId) {
    let _ = registry.remove_component::<TouchableComponent>(item);
    let _ = registry.remove_component::<MeshComponent>(item);
    let _ = registry.remove_component::<LightComponent>(item);
    let _ = registry.remove_component::<BillboardEmitterComponent>(item);
    if let Ok(deferred) = registry
        .get_component::<DeferredEffectComponent>(item)
        .cloned()
    {
        let mut deferred = deferred;
        deferred.pending.clear();
        deferred.overflow_reported = false;
        let _ = registry.set_component(item, deferred);
    }
}
