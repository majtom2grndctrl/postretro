//! What a world item offers the player who touches it, and its removal once
//! taken.
//! See: context/lib/items.md §2

use postretro_entities::{
    ComponentKind, DeferredEffectComponent, DescriptorProvenance, EntityId, EntityRegistry,
    EntityTypeDescriptor,
};
use postretro_foundation::GiveDescriptor;

use crate::scripting::builtins::data_archetype::find_descriptor;
use crate::scripting::builtins::world_attachments::remove_world_attachments;
use crate::sim::settlement::{
    Accept, Lot, Offer, Refusal, Settled, SettlementWorld, preview, settle,
};

/// An item that one player reaches for.
#[derive(Clone, Copy)]
pub(super) struct Reach<'a> {
    /// Every player in the game.
    pub(super) players: &'a [EntityId],
    pub(super) pawn: EntityId,
    pub(super) item: EntityId,
    /// What it costs where it stands; empty for a free one.
    pub(super) cost: &'a [GiveDescriptor],
    /// The slot whose weapon they would give up for it, where none is free.
    pub(super) gives_up: Option<usize>,
}

impl<'a> Reach<'a> {
    /// What becomes of the player's weapons if they get the item now, or `None`
    /// if they would not. With no slot free, a weapon comes only for the one in
    /// the slot `gives_up`.
    pub(super) fn would_take(self, world: &mut SettlementWorld<'_>) -> Option<Settled> {
        let offer = self.offer(world.registry, world.descriptors)?;
        preview(world, &offer).ok()
    }

    /// What becomes of the player's weapons, if the item is a weapon they would
    /// hold.
    pub(super) fn would_hand_over(self, world: &mut SettlementWorld<'_>) -> Option<Settled> {
        let offer = self.offer(world.registry, world.descriptors)?;
        matches!(offer.lot, Lot::WorldWeapon { .. })
            .then(|| preview(world, &offer).ok())
            .flatten()
            .filter(|settled| !settled.armed.is_empty())
    }

    /// Whether the item is a weapon that the player would get but for a free
    /// slot. Only then is it worth finding what they could give up.
    pub(super) fn lacks_only_a_slot(self, world: &mut SettlementWorld<'_>) -> bool {
        self.offer(world.registry, world.descriptors)
            .filter(|offer| matches!(offer.lot, Lot::WorldWeapon { .. }))
            .is_some_and(|offer| matches!(preview(world, &offer), Err(Refusal::SlotsFull)))
    }

    /// Whether the player could have the priced item only for the weapon in
    /// hand, however much they carry. `would_trade`, asked where it comes to
    /// that, says that a press lets them.
    pub(super) fn only_trades(
        self,
        world: &mut SettlementWorld<'_>,
        would_trade: impl FnOnce(&EntityRegistry) -> bool,
    ) -> bool {
        let Some(offer) = self.offer(world.registry, world.descriptors) else {
            return false;
        };
        let unpaid = Offer { cost: &[], ..offer };
        match preview(world, &unpaid) {
            Ok(settled) => settled.given_up.is_some(),
            Err(Refusal::SlotsFull) => would_trade(world.registry),
            Err(_) => false,
        }
    }

    /// Whether the item is a weapon.
    pub(super) fn is_weapon(self, world: &SettlementWorld<'_>) -> bool {
        self.offer(world.registry, world.descriptors)
            .is_some_and(|offer| matches!(offer.lot, Lot::WorldWeapon { .. }))
    }

    /// The player pays and gets the item, which goes out of the world unless it
    /// `stays` for others; a weapon now held goes in any case. Returns who got a
    /// weapon by it and what was given up for it, or `None` when it was not
    /// taken.
    pub(super) fn take(self, world: &mut SettlementWorld<'_>, stays: bool) -> Option<Settled> {
        let offer = self.offer(world.registry, world.descriptors)?;
        let settled = settle(world, &offer).ok()?;
        let in_hand = matches!(offer.lot, Lot::WorldWeapon { .. }) && !settled.armed.is_empty();
        if stays && !in_hand {
            return Some(settled);
        }
        remove_world_item_components(world.registry, self.item);
        if !in_hand {
            let _ = world.registry.mark_for_end_of_frame_removal(self.item);
        }
        Some(settled)
    }

    fn offer(
        self,
        registry: &EntityRegistry,
        descriptors: &'a [EntityTypeDescriptor],
    ) -> Option<Offer<'a>> {
        let Self {
            players,
            pawn,
            item,
            cost,
            gives_up,
        } = self;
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
        // `takeWhen` replaces the rule that an item which helps nobody stays, but
        // nobody pays for nothing. An item with nothing to give is a key.
        let free = cost.is_empty();
        let accept = if (free && when.is_some()) || matches!(lot, Lot::Listed([])) {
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
            cost,
            lot,
            credits: touchable.map_or_else(Default::default, |touchable| touchable.credits),
            payer: pawn,
            players,
        })
    }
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
