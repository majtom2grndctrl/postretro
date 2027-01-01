//! What a world item offers the player who touches it, which pressed item each
//! player claims, and the item's removal once taken.
//! See: context/lib/items.md §2

use std::collections::{BTreeMap, HashMap};

use postretro_entities::components::billboard_emitter::BillboardEmitterComponent;
use postretro_entities::components::light::LightComponent;
use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::components::touchable::TouchableComponent;
use postretro_entities::{
    ComponentKind, DeferredEffectComponent, DescriptorProvenance, EntityId, EntityRegistry,
    EntityTypeDescriptor, TouchMode,
};

use super::PlayerCapsules;
use crate::scripting::builtins::data_archetype::find_descriptor;
use crate::sim::player_life::TriggerStageCapabilities;
use crate::sim::settlement::{Accept, Lot, Offer, SettlementWorld, preview, settle};
use crate::trigger_system::PlayerId;

#[derive(Debug, Clone, Copy)]
pub(super) struct OverlapPair {
    pub(super) drop_guarded: bool,
    pub(super) distance_squared: f32,
}

/// The item each pressing player claims: the nearest one that would be taken.
pub(super) fn press_claims(
    world: &mut SettlementWorld<'_>,
    players: &[EntityId],
    capabilities: &TriggerStageCapabilities,
    use_pressed: &HashMap<PlayerId, bool>,
    modes: &BTreeMap<EntityId, TouchMode>,
    overlaps: &BTreeMap<EntityId, BTreeMap<PlayerId, OverlapPair>>,
    player_capsules: &PlayerCapsules,
) -> BTreeMap<PlayerId, EntityId> {
    let mut claims: BTreeMap<PlayerId, (EntityId, f32)> = BTreeMap::new();
    for (&item, item_overlaps) in overlaps {
        if modes.get(&item) != Some(&TouchMode::Press) {
            continue;
        }
        for (&player, overlap) in item_overlaps {
            if !use_pressed.get(&player).copied().unwrap_or(false)
                || !capabilities.permits_seam_touch(player)
            {
                continue;
            }
            let Some(&(pawn, ..)) = player_capsules.get(&player) else {
                continue;
            };
            // Items come in entity order, so an equal distance keeps the first.
            let nearer = claims
                .get(&player)
                .is_none_or(|(_, distance)| overlap.distance_squared.total_cmp(distance).is_lt());
            if nearer && would_take(world, players, pawn, item) {
                claims.insert(player, (item, overlap.distance_squared));
            }
        }
    }
    claims
        .into_iter()
        .map(|(player, (item, _))| (player, item))
        .collect()
}

pub(super) fn would_take(
    world: &mut SettlementWorld<'_>,
    players: &[EntityId],
    pawn: EntityId,
    item: EntityId,
) -> bool {
    item_offer(world.registry, world.descriptors, players, pawn, item)
        .is_some_and(|offer| preview(world, &offer).is_ok())
}

/// Give `item` to `pawn` and take it out of the world. Returns the players who
/// got a weapon by it, or `None` when it stays.
pub(super) fn take(
    world: &mut SettlementWorld<'_>,
    players: &[EntityId],
    pawn: EntityId,
    item: EntityId,
) -> Option<Vec<EntityId>> {
    let offer = item_offer(world.registry, world.descriptors, players, pawn, item)?;
    let armed = settle(world, &offer).ok()?.armed;
    remove_world_item_components(world.registry, item);
    let in_hand = matches!(offer.lot, Lot::WorldWeapon { .. }) && !armed.is_empty();
    if !in_hand {
        let _ = world.registry.mark_for_end_of_frame_removal(item);
    }
    Some(armed)
}

fn item_offer<'a>(
    registry: &EntityRegistry,
    descriptors: &'a [EntityTypeDescriptor],
    players: &'a [EntityId],
    pawn: EntityId,
    item: EntityId,
) -> Option<Offer<'a>> {
    let descriptor = registry
        .get_component::<DescriptorProvenance>(item)
        .ok()
        .and_then(|provenance| find_descriptor(descriptors, &provenance.canonical_name));
    let touchable = descriptor.and_then(|descriptor| descriptor.touchable.as_ref());
    // A weapon or an enemy in the world is itself what it gives.
    let wieldable = [ComponentKind::Weapon, ComponentKind::Agent]
        .into_iter()
        .any(|kind| matches!(registry.has_component_kind(item, kind), Ok(true)))
        || descriptor.is_some_and(|descriptor| descriptor.weapon.is_some());
    let lot = if wieldable {
        Lot::WorldWeapon {
            weapon: item,
            if_owned: touchable.and_then(|touchable| touchable.if_owned.as_deref()),
        }
    } else {
        Lot::Listed(&touchable?.gives)
    };
    let when = touchable.and_then(|touchable| touchable.take_when.as_ref());
    // `takeWhen` replaces the rule that an item which helps nobody stays, and
    // an item with nothing to give is a key.
    let accept = if when.is_some() || matches!(lot, Lot::Listed([])) {
        Accept::Always
    } else {
        Accept::WhenItHelps
    };
    Some(Offer {
        name: descriptor
            .and_then(|descriptor| descriptor.canonical_name.as_deref())
            .unwrap_or_default(),
        when,
        accept,
        cost: &[],
        lot,
        credits: touchable.map_or_else(Default::default, |touchable| touchable.credits),
        payer: pawn,
        players,
    })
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
