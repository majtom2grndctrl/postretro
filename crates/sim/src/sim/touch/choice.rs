//! What a press of `use` or `trade_wieldable` would do for each player: the one
//! answer that the press and its prompt share.
//! See: context/lib/items.md §5

use std::collections::{BTreeMap, BTreeSet};

use postretro_entities::{EntityId, TouchMode};

use super::PlayerCapsules;
use super::overlap::Overlaps;
use super::policy::{would_hand_over, would_take};
use super::trade::Trades;
use crate::sim::player_life::TriggerStageCapabilities;
use crate::sim::settlement::{Settled, SettlementWorld};
use crate::trigger_system::PlayerId;

/// An item that a press would take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemChoice {
    pub item: EntityId,
    /// It would cost the weapon in hand.
    pub trades: bool,
}

/// What a press of each command would do for one player now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PressChoice {
    /// What `use` would take. While there is one, `use` works nothing else.
    pub by_use: Option<ItemChoice>,
    /// A trigger or seam in reach would answer `use`.
    pub world_use: bool,
    /// What `trade_wieldable` would take, for a weapon or into a free slot.
    pub by_trade: Option<ItemChoice>,
}

/// What one choosing pass reads beside the settlement.
pub(super) struct Choosing<'a> {
    pub(super) capsules: &'a PlayerCapsules,
    pub(super) capabilities: &'a TriggerStageCapabilities,
    pub(super) overlaps: &'a Overlaps,
    pub(super) trades: &'a Trades,
    /// The players whose `use` a trigger or seam would answer.
    pub(super) world_use: &'a BTreeSet<PlayerId>,
}

impl Choosing<'_> {
    /// Every player with something to press for.
    pub(super) fn choose(
        &self,
        world: &mut SettlementWorld<'_>,
        pawns: &[EntityId],
    ) -> BTreeMap<PlayerId, PressChoice> {
        let mut choices: BTreeMap<PlayerId, PressChoice> = BTreeMap::new();
        for &player in self.world_use {
            choices.entry(player).or_default().world_use = true;
        }
        let by_use = self.nearest_to_sight(|player, pawn, item| {
            if self.overlaps.modes.get(&item) != Some(&TouchMode::Press) {
                return None;
            }
            // A press that would only trade is for the trigger or seam in
            // reach, if there is one.
            let gives_up = self
                .trades
                .slot_by_use(player)
                .filter(|_| !self.world_use.contains(&player));
            would_take(world, pawns, pawn, item, gives_up)
        });
        for (player, choice) in by_use {
            choices.entry(player).or_default().by_use = Some(choice);
        }
        let by_trade = self.nearest_to_sight(|player, pawn, item| {
            // An `auto` weapon comes by itself while a slot is free.
            (self.overlaps.modes.get(&item) == Some(&TouchMode::Press)
                || self.trades.is_full(player))
            .then(|| would_hand_over(world, pawns, pawn, item, self.trades.slot(player)))
            .flatten()
        });
        for (player, choice) in by_trade {
            choices.entry(player).or_default().by_trade = Some(choice);
        }
        choices
    }

    /// Each player's item nearest their line of sight, of those that `serves`
    /// says something would come of.
    fn nearest_to_sight(
        &self,
        mut serves: impl FnMut(PlayerId, EntityId, EntityId) -> Option<Settled>,
    ) -> BTreeMap<PlayerId, ItemChoice> {
        let mut nearest: BTreeMap<PlayerId, (f32, ItemChoice)> = BTreeMap::new();
        for (&item, item_overlaps) in &self.overlaps.players {
            for (&player, overlap) in item_overlaps {
                let (Some(angle), true) = (
                    overlap.off_sight,
                    self.capabilities.permits_seam_touch(player),
                ) else {
                    continue;
                };
                // Items come in entity order, so an equal angle keeps the first.
                let nearer = nearest
                    .get(&player)
                    .is_none_or(|(best, _)| angle.total_cmp(best).is_lt());
                let (pawn, ..) = self.capsules[&player];
                if nearer && let Some(settled) = serves(player, pawn, item) {
                    let trades = settled.given_up.is_some();
                    nearest.insert(player, (angle, ItemChoice { item, trades }));
                }
            }
        }
        nearest
            .into_iter()
            .map(|(player, (_, choice))| (player, choice))
            .collect()
    }
}
