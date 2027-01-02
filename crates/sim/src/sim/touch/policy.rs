//! What a world item offers the player who touches it, which pressed item each
//! player claims, and the item's removal once taken.
//! See: context/lib/items.md §2

use std::collections::BTreeMap;

use postretro_entities::{
    ComponentKind, DeferredEffectComponent, DescriptorProvenance, EntityId, EntityRegistry,
    EntityTypeDescriptor,
};

use super::PlayerCapsules;
use crate::scripting::builtins::data_archetype::find_descriptor;
use crate::scripting::builtins::world_attachments::remove_world_attachments;
use crate::sim::settlement::{Accept, Lot, Offer, Settled, SettlementWorld, preview, settle};
use crate::trigger_system::PlayerId;

#[derive(Debug, Clone, Copy)]
pub(super) struct OverlapPair {
    pub(super) drop_guarded: bool,
    pub(super) distance_squared: f32,
}

/// Who overlaps each item, and how closely.
pub(super) type Overlaps = BTreeMap<EntityId, BTreeMap<PlayerId, OverlapPair>>;

/// Each player's nearest item of those that `serves` them.
pub(super) fn nearest(
    overlaps: &Overlaps,
    capsules: &PlayerCapsules,
    mut serves: impl FnMut(PlayerId, EntityId, EntityId) -> bool,
) -> BTreeMap<PlayerId, EntityId> {
    let mut chosen: BTreeMap<PlayerId, (EntityId, f32)> = BTreeMap::new();
    for (&item, item_overlaps) in overlaps {
        for (&player, overlap) in item_overlaps {
            let Some(&(pawn, ..)) = capsules.get(&player) else {
                continue;
            };
            // Items come in entity order, so an equal distance keeps the first.
            let nearer = chosen
                .get(&player)
                .is_none_or(|(_, distance)| overlap.distance_squared.total_cmp(distance).is_lt());
            if nearer && serves(player, pawn, item) {
                chosen.insert(player, (item, overlap.distance_squared));
            }
        }
    }
    chosen
        .into_iter()
        .map(|(player, (item, _))| (player, item))
        .collect()
}

/// Whether `pawn` would get `item` now. With no slot free, a weapon comes only
/// for the one in the slot `gives_up`.
pub(super) fn would_take(
    world: &mut SettlementWorld<'_>,
    players: &[EntityId],
    pawn: EntityId,
    item: EntityId,
    gives_up: Option<usize>,
) -> bool {
    item_offer(
        world.registry,
        world.descriptors,
        players,
        pawn,
        item,
        gives_up,
    )
    .is_some_and(|offer| preview(world, &offer).is_ok())
}

/// What becomes of the payer's weapons, if `item` is a weapon they would hold.
pub(super) fn would_hand_over(
    world: &mut SettlementWorld<'_>,
    players: &[EntityId],
    pawn: EntityId,
    item: EntityId,
    gives_up: Option<usize>,
) -> Option<Settled> {
    let offer = item_offer(
        world.registry,
        world.descriptors,
        players,
        pawn,
        item,
        gives_up,
    )?;
    matches!(offer.lot, Lot::WorldWeapon { .. })
        .then(|| preview(world, &offer).ok())
        .flatten()
        .filter(|settled| !settled.armed.is_empty())
}

/// Give `item` to `pawn` and take it out of the world, unless it `stays` for
/// others; a weapon now held goes in any case. Returns who got a weapon by it
/// and what was given up for it, or `None` when it was not taken.
pub(super) fn take(
    world: &mut SettlementWorld<'_>,
    players: &[EntityId],
    pawn: EntityId,
    item: EntityId,
    gives_up: Option<usize>,
    stays: bool,
) -> Option<Settled> {
    let offer = item_offer(
        world.registry,
        world.descriptors,
        players,
        pawn,
        item,
        gives_up,
    )?;
    let settled = settle(world, &offer).ok()?;
    let in_hand = matches!(offer.lot, Lot::WorldWeapon { .. }) && !settled.armed.is_empty();
    if stays && !in_hand {
        return Some(settled);
    }
    remove_world_item_components(world.registry, item);
    if !in_hand {
        let _ = world.registry.mark_for_end_of_frame_removal(item);
    }
    Some(settled)
}

fn item_offer<'a>(
    registry: &EntityRegistry,
    descriptors: &'a [EntityTypeDescriptor],
    players: &'a [EntityId],
    pawn: EntityId,
    item: EntityId,
    gives_up: Option<usize>,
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
            gives_up,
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
    remove_world_attachments(registry, item);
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
