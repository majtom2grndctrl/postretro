//! Touch facts, press claims, and effect application.

use std::collections::{BTreeMap, HashMap};

use glam::Vec3;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::components::touchable::TouchableComponent;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::{
    AmmoReserve, DeferredEffectComponent, DescriptorProvenance, EntityId, EntityRegistry, TouchMode,
};

use super::{TouchEffect, TouchFacts};
use crate::scripting::builtins::wieldable_inventory::acquire_wieldable;
use crate::trigger_system::PlayerId;

#[derive(Debug, Clone, Copy)]
pub(super) struct OverlapPair {
    pub(super) entered: bool,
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

pub(super) fn press_claims(
    registry: &EntityRegistry,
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
            let Some(&(pawn, _, _, _)) = player_capsules.get(&player) else {
                continue;
            };
            if player_owns_item(registry, pawn, item) {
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

fn player_owns_item(registry: &EntityRegistry, pawn: EntityId, item: EntityId) -> bool {
    owned_count(registry, pawn, item) > 0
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
    pawn: EntityId,
    item: EntityId,
    effects: &[TouchEffect],
) -> bool {
    let mut applied = false;
    for effect in effects {
        match effect {
            TouchEffect::Acquire => {
                if acquire_wieldable(registry, pawn, item).is_some() {
                    remove_world_item_components(registry, item);
                    applied = true;
                }
            }
        }
    }
    applied
}

fn remove_world_item_components(registry: &mut EntityRegistry, item: EntityId) {
    let _ = registry.remove_component::<TouchableComponent>(item);
    let _ = registry.remove_component::<MeshComponent>(item);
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
