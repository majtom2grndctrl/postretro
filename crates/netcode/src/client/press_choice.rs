// What the local player's presses would do, as the host last said on the local
// pawn's record.
// See: context/lib/networking.md §Version gates · context/lib/items.md §5

use postretro_entities::EntityRegistry;
use postretro_net::wire::{EntityRecord, NetworkId, SnapshotMessage, WireActionPrompt, WirePrice};
use postretro_sim::item_spawner::Price;
use postretro_sim::sim::touch::{ItemChoice, PressChoice};

use super::ClientReplication;

/// The prompt of the newest accepted local-pawn record, with the identity it
/// came for.
#[derive(Debug, Default)]
pub(super) struct RetainedPrompt(Option<(NetworkId, WireActionPrompt)>);

impl RetainedPrompt {
    /// Every local-pawn record says what there is to press for, so one that
    /// names nothing clears the prompt.
    pub(super) fn retain(
        &mut self,
        network_id: NetworkId,
        local_player: bool,
        prompt: Option<WireActionPrompt>,
    ) {
        if local_player {
            self.0 = prompt.map(|prompt| (network_id, prompt));
        }
    }

    pub(super) fn forget(&mut self, network_id: NetworkId) {
        self.0.take_if(|(id, _)| *id == network_id);
    }

    pub(super) fn clear(&mut self) {
        self.0 = None;
    }
}

impl ClientReplication {
    /// What the local player's presses would do. An item this client does not
    /// have yet, or has just lost, is not offered.
    pub fn press_choice(&self) -> PressChoice {
        let Some((_, prompt)) = self.press_prompt.0 else {
            return PressChoice::default();
        };
        let item = |id: Option<u32>, trades: bool, price: Option<WirePrice>| {
            Some(ItemChoice {
                item: self.entity_for_network_id(NetworkId(id?))?,
                trades,
                price: price.map(|WirePrice { resource, amount }| Price { amount, resource }),
            })
        };
        PressChoice {
            by_use: item(prompt.use_item, prompt.use_trades, prompt.price),
            world_use: prompt.world_use,
            by_trade: item(prompt.trade_item, true, prompt.trade_price),
        }
    }
}

/// Registry-blind wire validation does not know how many resources the mod has.
/// Validate the whole snapshot here, before clocks, identities or slots can
/// change.
pub(crate) fn snapshot_prices_name_resources(
    registry: &EntityRegistry,
    snapshot: &SnapshotMessage,
) -> bool {
    let count = registry.resources().resources.len();
    let valid = snapshot
        .records
        .iter()
        .filter_map(|record| match record {
            EntityRecord::FullBaseline { action_prompt, .. }
            | EntityRecord::Delta { action_prompt, .. } => action_prompt.as_ref(),
            EntityRecord::Despawn { .. } => None,
        })
        .flat_map(|prompt| [prompt.price, prompt.trade_price])
        .flatten()
        .all(|price| usize::from(price.resource) < count);
    if !valid {
        log::warn!("[Net] rejecting whole snapshot: a price names no resource of this mod");
    }
    valid
}

#[cfg(test)]
#[path = "press_choice_tests.rs"]
mod tests;
