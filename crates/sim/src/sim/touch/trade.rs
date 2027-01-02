//! Which weapon a player with no free slot would give up, and for which one.
//! See: context/lib/items.md §2

use std::collections::{BTreeMap, BTreeSet};

use postretro_entities::data_descriptors::WhenFull;
use postretro_entities::{DescriptorProvenance, EntityId, EntityRegistry, EntityTypeDescriptor};

use super::PlayerCapsules;
use super::drop::{PutDown, find_put_down};
use super::overlap::Overlaps;
use crate::collision::moving::CombinedCollisionWorld;
use crate::scripting::builtins::data_archetype::find_descriptor;
use crate::sim::inventory_slots::free_slots_now;
use crate::trigger_system::PlayerId;

/// What `inventory.whenFull` says for the player of `pawn`.
fn when_full(
    registry: &EntityRegistry,
    descriptors: &[EntityTypeDescriptor],
    pawn: EntityId,
) -> WhenFull {
    registry
        .get_component::<DescriptorProvenance>(pawn)
        .ok()
        .and_then(|provenance| find_descriptor(descriptors, &provenance.canonical_name))
        .and_then(|descriptor| descriptor.inventory.as_ref())
        .map_or_else(WhenFull::default, |inventory| inventory.when_full)
}

/// What may be traded now: the weapon in hand of each player who stands on
/// something and has no free slot. One who cannot put theirs down is absent.
#[derive(Default)]
pub(super) struct Trades {
    offers: BTreeMap<PlayerId, PutDown>,
    by_use: BTreeSet<PlayerId>,
    full: BTreeSet<PlayerId>,
}

impl Trades {
    pub(super) fn of(
        registry: &EntityRegistry,
        collision_world: &CombinedCollisionWorld<'_>,
        descriptors: &[EntityTypeDescriptor],
        capsules: &PlayerCapsules,
        overlaps: &Overlaps,
        of: impl Fn(PlayerId) -> bool,
    ) -> Self {
        let mut trades = Self::default();
        let standing: BTreeSet<PlayerId> = overlaps
            .players
            .values()
            .flat_map(|players| players.keys().copied())
            .filter(|&player| of(player))
            .collect();
        for player in standing {
            let Some(capsule) = capsules.get(&player) else {
                continue;
            };
            let pawn = capsule.0;
            if free_slots_now(registry, pawn) > 0 {
                continue;
            }
            trades.full.insert(player);
            if when_full(registry, descriptors, pawn) == WhenFull::Trade {
                trades.by_use.insert(player);
            }
            if let Ok(put_down) = find_put_down(registry, collision_world, descriptors, capsule) {
                trades.offers.insert(player, put_down);
            }
        }
        trades
    }

    /// Whether `player` has no free slot.
    pub(super) fn is_full(&self, player: PlayerId) -> bool {
        self.full.contains(&player)
    }

    /// The slot `player` gives up by `trade_wieldable`, if it comes to that.
    pub(super) fn slot(&self, player: PlayerId) -> Option<usize> {
        self.offers.get(&player).map(|put_down| put_down.slot)
    }

    /// Whether `player` has no free slot and trades by `use`, whether or not
    /// there is room to put their weapon down.
    pub(super) fn may_by_use(&self, player: PlayerId) -> bool {
        self.by_use.contains(&player)
    }

    /// The slot `player` gives up by `use`.
    pub(super) fn slot_by_use(&self, player: PlayerId) -> Option<usize> {
        self.slot(player).filter(|_| self.may_by_use(player))
    }

    /// `player` has their weapon of this pass and trades for no other.
    pub(super) fn close(&mut self, player: PlayerId) -> Option<PutDown> {
        self.offers.remove(&player)
    }
}
