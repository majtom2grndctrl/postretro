//! What a press of `use` or `trade_wieldable` would do for each player: the one
//! answer that the press and its prompt share.
//! See: context/lib/items.md §5

use std::collections::{BTreeMap, BTreeSet};

use postretro_entities::{EntityId, TouchMode};

use super::PlayerCapsules;
use super::overlap::Overlaps;
use super::policy::Reach;
use super::trade::Trades;
use crate::item_spawner::{HandOuts, Price};
use crate::sim::player_life::TriggerStageCapabilities;
use crate::sim::settlement::SettlementWorld;
use crate::trigger_system::PlayerId;

/// How far off a player's line of sight an item for sale may lie, for a press to
/// be for it.
const SHELF_SIGHT: f32 = 20.0 * std::f32::consts::PI / 180.0;

/// An item that a press is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemChoice {
    pub item: EntityId,
    /// It would cost the weapon in hand.
    pub trades: bool,
    /// What it costs; `None` when it is free. An item for sale is chosen
    /// whether or not the player can have it.
    pub price: Option<Price>,
}

/// What a press of each command would do for one player now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PressChoice {
    /// The item `use` is for. While there is one, `use` works no trigger or
    /// seam; a press that would only trade names none beside one.
    pub by_use: Option<ItemChoice>,
    /// A trigger or seam in reach would answer `use`.
    pub world_use: bool,
    /// What `trade_wieldable` is for, in place of a weapon or for a free slot.
    pub by_trade: Option<ItemChoice>,
}

/// What one choosing pass reads beside the settlement.
pub(super) struct Choosing<'a> {
    pub(super) capsules: &'a PlayerCapsules,
    pub(super) capabilities: &'a TriggerStageCapabilities,
    pub(super) overlaps: &'a Overlaps,
    pub(super) hand_outs: &'a HandOuts,
    pub(super) trades: &'a Trades<'a>,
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
        let by_use = self.nearest_to_sight(|player, item| self.by_use(world, pawns, player, item));
        for (player, choice) in by_use {
            // What is for sale has the look to itself even where it then yields:
            // the press must not buy what stands beside it.
            let yields = choice.price.is_some() && choice.trades;
            if yields && self.world_use.contains(&player) {
                continue;
            }
            choices.entry(player).or_default().by_use = Some(choice);
        }
        let by_trade =
            self.nearest_to_sight(|player, item| self.by_trade(world, pawns, player, item));
        for (player, choice) in by_trade {
            choices.entry(player).or_default().by_trade = Some(choice);
        }
        choices
    }

    /// Whether `use` is for `item`, and if so whether it costs the weapon in
    /// hand. A press that would only trade for a free item is for the trigger or
    /// seam in reach, if there is one. [`Self::choose`] has one for sale yield.
    fn by_use(
        &self,
        world: &mut SettlementWorld<'_>,
        pawns: &[EntityId],
        player: PlayerId,
        item: EntityId,
    ) -> Option<bool> {
        let reach = self.reach(pawns, player, item);
        if self.hand_outs.price_of(item).is_some() {
            return Some(reach.only_trades(world, |_| self.trades.may_by_use(player)));
        }
        if self.overlaps.modes.get(&item) != Some(&TouchMode::Press) {
            return None;
        }
        let may_trade = self.trades.may_by_use(player) && !self.world_use.contains(&player);
        let gives_up = (may_trade && reach.lacks_only_a_slot(world))
            .then(|| self.trades.slot(world.registry, player))
            .flatten();
        let settled = Reach { gives_up, ..reach }.would_take(world)?;
        Some(settled.given_up.is_some())
    }

    /// As [`Self::by_use`], for `trade_wieldable`, which is for weapons alone.
    fn by_trade(
        &self,
        world: &mut SettlementWorld<'_>,
        pawns: &[EntityId],
        player: PlayerId,
        item: EntityId,
    ) -> Option<bool> {
        let reach = self.reach(pawns, player, item);
        if self.hand_outs.price_of(item).is_some() {
            return reach.is_weapon(world).then(|| {
                reach.only_trades(world, |registry| {
                    self.trades.slot(registry, player).is_some()
                })
            });
        }
        // An `auto` weapon comes by itself while a slot is free.
        if self.overlaps.modes.get(&item) != Some(&TouchMode::Press) && !self.trades.is_full(player)
        {
            return None;
        }
        let gives_up = (self.trades.is_full(player) && reach.lacks_only_a_slot(world))
            .then(|| self.trades.slot(world.registry, player))
            .flatten();
        let settled = Reach { gives_up, ..reach }.would_hand_over(world)?;
        Some(settled.given_up.is_some())
    }

    /// `player` reaching for `item` with no weapon to give up for it.
    fn reach<'s>(&'s self, players: &'s [EntityId], player: PlayerId, item: EntityId) -> Reach<'s> {
        Reach {
            players,
            pawn: self.capsules[&player].0,
            item,
            cost: self.hand_outs.cost_of(item),
            gives_up: None,
        }
    }

    /// Each player's item nearest their line of sight, of those that `serves`
    /// says a press is for, with its answer whether that costs a weapon. One
    /// for sale counts only near the line, and comes before every free one.
    fn nearest_to_sight(
        &self,
        mut serves: impl FnMut(PlayerId, EntityId) -> Option<bool>,
    ) -> BTreeMap<PlayerId, ItemChoice> {
        let mut nearest: BTreeMap<PlayerId, (f32, ItemChoice)> = BTreeMap::new();
        for (&item, item_overlaps) in &self.overlaps.players {
            let price = self.hand_outs.price_of(item);
            for (&player, overlap) in item_overlaps {
                let (Some(angle), true) = (
                    overlap.off_sight,
                    self.capabilities.permits_seam_touch(player),
                ) else {
                    continue;
                };
                if price.is_some() && angle > SHELF_SIGHT {
                    continue;
                }
                // Items come in entity order, so an equal angle keeps the first.
                let first = nearest.get(&player).is_none_or(|(best, choice)| {
                    let free = price.is_none();
                    free.cmp(&choice.price.is_none())
                        .then(angle.total_cmp(best))
                        .is_lt()
                });
                if first && let Some(trades) = serves(player, item) {
                    let choice = ItemChoice {
                        item,
                        trades,
                        price,
                    };
                    nearest.insert(player, (angle, choice));
                }
            }
        }
        nearest
            .into_iter()
            .map(|(player, (_, choice))| (player, choice))
            .collect()
    }
}
