//! Which weapon a player with no free slot would give up, and for which one.
//! See: context/lib/items.md §2

use std::collections::{BTreeMap, BTreeSet};

use postretro_entities::data_descriptors::WhenFull;
use postretro_entities::{
    DescriptorProvenance, EntityId, EntityRegistry, EntityTypeDescriptor, TouchMode,
};

use super::drop::{PutDown, find_put_down};
use super::policy::{Overlaps, nearest, would_hand_over};
use super::{PlayerCapsules, TouchPresses};
use crate::collision::moving::CombinedCollisionWorld;
use crate::scripting::builtins::data_archetype::find_descriptor;
use crate::sim::inventory_slots::free_slots_now;
use crate::sim::player_life::TriggerStageCapabilities;
use crate::sim::settlement::SettlementWorld;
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

/// Whether what `player` pressed this tick may put the weapon in hand on the
/// floor. A selection pressed with it must reach that weapon first.
pub(crate) fn may_give_up_weapon(
    registry: &EntityRegistry,
    descriptors: &[EntityTypeDescriptor],
    presses: &TouchPresses,
    player: PlayerId,
    pawn: EntityId,
) -> bool {
    presses.drops(player)
        || presses.trades(player)
        || (presses.uses(player)
            && when_full(registry, descriptors, pawn) == WhenFull::Trade
            && free_slots_now(registry, pawn) == 0)
}

/// What one touch pass may trade: the weapon in hand of each player who stands
/// on something and has no free slot. One who cannot put theirs down is absent.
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
    ) -> Self {
        let mut trades = Self::default();
        let standing: BTreeSet<PlayerId> = overlaps
            .values()
            .flat_map(|players| players.keys().copied())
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
            if let Ok(put_down) = find_put_down(registry, collision_world, descriptors, capsule) {
                trades.offers.insert(player, put_down);
                if when_full(registry, descriptors, pawn) == WhenFull::Trade {
                    trades.by_use.insert(player);
                }
            }
        }
        trades
    }

    /// The slot `player` gives up by `trade_wieldable`, if it comes to that.
    pub(super) fn slot(&self, player: PlayerId) -> Option<usize> {
        self.offers.get(&player).map(|put_down| put_down.slot)
    }

    /// The slot `player` gives up by `use`.
    pub(super) fn slot_by_use(&self, player: PlayerId) -> Option<usize> {
        self.slot(player).filter(|_| self.by_use.contains(&player))
    }

    /// `player` has their weapon of this pass and trades for no other.
    pub(super) fn close(&mut self, player: PlayerId) -> Option<PutDown> {
        self.offers.remove(&player)
    }

    /// The weapon `trade_wieldable` is for, by player: the nearest it would put
    /// in their inventory. `auto` ones come by themselves while a slot is free.
    pub(super) fn targets(
        &self,
        world: &mut SettlementWorld<'_>,
        pawns: &[EntityId],
        capabilities: &TriggerStageCapabilities,
        modes: &BTreeMap<EntityId, TouchMode>,
        overlaps: &Overlaps,
        capsules: &PlayerCapsules,
    ) -> BTreeMap<PlayerId, EntityId> {
        nearest(overlaps, capsules, |player, pawn, item| {
            capabilities.permits_seam_touch(player)
                && (modes.get(&item) == Some(&TouchMode::Press) || self.full.contains(&player))
                && would_hand_over(world, pawns, pawn, item, self.slot(player)).is_some()
        })
    }
}
