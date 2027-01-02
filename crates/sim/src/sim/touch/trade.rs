//! Which weapon a player with no free slot would give up, and for which one.
//! See: context/lib/items.md §2

use std::cell::RefCell;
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
/// something and has no free slot.
pub(super) struct Trades<'a> {
    collision_world: &'a CombinedCollisionWorld<'a>,
    descriptors: &'a [EntityTypeDescriptor],
    capsules: &'a PlayerCapsules,
    full: BTreeSet<PlayerId>,
    by_use: BTreeSet<PlayerId>,
    /// Each player's weapon, once asked about; `None` for one who cannot put
    /// theirs down. Finding the place for it queries the level, and most of who
    /// stands on something with full hands stands on nothing to trade for.
    offers: RefCell<BTreeMap<PlayerId, Option<PutDown>>>,
}

impl<'a> Trades<'a> {
    pub(super) fn of(
        registry: &EntityRegistry,
        collision_world: &'a CombinedCollisionWorld<'a>,
        descriptors: &'a [EntityTypeDescriptor],
        capsules: &'a PlayerCapsules,
        overlaps: &Overlaps,
        of: impl Fn(PlayerId) -> bool,
    ) -> Self {
        let mut trades = Self {
            collision_world,
            descriptors,
            capsules,
            full: BTreeSet::new(),
            by_use: BTreeSet::new(),
            offers: RefCell::default(),
        };
        let standing: BTreeSet<PlayerId> = overlaps
            .players
            .values()
            .flat_map(|players| players.keys().copied())
            .filter(|&player| of(player))
            .collect();
        for player in standing {
            let Some(&(pawn, ..)) = capsules.get(&player) else {
                continue;
            };
            if free_slots_now(registry, pawn) > 0 {
                continue;
            }
            trades.full.insert(player);
            if when_full(registry, descriptors, pawn) == WhenFull::Trade {
                trades.by_use.insert(player);
            }
        }
        trades
    }

    /// Whether `player` has no free slot.
    pub(super) fn is_full(&self, player: PlayerId) -> bool {
        self.full.contains(&player)
    }

    /// The slot `player` gives up by `trade_wieldable`, if it comes to that.
    pub(super) fn slot(&self, registry: &EntityRegistry, player: PlayerId) -> Option<usize> {
        let capsule = self
            .capsules
            .get(&player)
            .filter(|_| self.is_full(player))?;
        let mut offers = self.offers.borrow_mut();
        let offer = offers.entry(player).or_insert_with(|| {
            find_put_down(registry, self.collision_world, self.descriptors, capsule).ok()
        });
        offer.map(|put_down| put_down.slot)
    }

    /// Whether `player` has no free slot and trades by `use`, whether or not
    /// there is room to put their weapon down.
    pub(super) fn may_by_use(&self, player: PlayerId) -> bool {
        self.by_use.contains(&player)
    }

    /// The slot `player` gives up by `use`.
    pub(super) fn slot_by_use(&self, registry: &EntityRegistry, player: PlayerId) -> Option<usize> {
        self.may_by_use(player)
            .then(|| self.slot(registry, player))
            .flatten()
    }

    /// `player` has their weapon of this pass and trades for no other.
    pub(super) fn close(&mut self, player: PlayerId) -> Option<PutDown> {
        self.offers.get_mut().insert(player, None).flatten()
    }
}
