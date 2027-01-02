// What the local player's presses would do, as the host last said on the local
// pawn's record.
// See: context/lib/networking.md §Version gates · context/lib/items.md §5

use postretro_entities::EntityRegistry;
use postretro_net::wire::{NetworkId, WireActionPrompt, WirePrice};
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
        prompt: Option<&WireActionPrompt>,
    ) {
        if local_player {
            self.0 = prompt.map(|prompt| (network_id, prompt.clone()));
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
    /// have yet, or has just lost, is not offered, nor is one priced in a
    /// resource its own mod does not list: it would read as free.
    pub fn press_choice(&self, registry: &EntityRegistry) -> PressChoice {
        let Some((_, prompt)) = &self.press_prompt.0 else {
            return PressChoice::default();
        };
        let price_here = |WirePrice { resource, amount }: &WirePrice| {
            let resource = registry.resources().index_of(resource)?;
            Some(Price {
                amount: *amount,
                resource: u16::try_from(resource).ok()?,
            })
        };
        let item = |id: Option<u32>, trades: bool, price: &Option<WirePrice>| {
            Some(ItemChoice {
                item: self.entity_for_network_id(NetworkId(id?))?,
                trades,
                price: match price {
                    Some(price) => Some(price_here(price)?),
                    None => None,
                },
            })
        };
        PressChoice {
            by_use: item(prompt.use_item, prompt.use_trades, &prompt.price),
            world_use: prompt.world_use,
            by_trade: item(prompt.trade_item, true, &prompt.trade_price),
        }
    }
}

#[cfg(test)]
#[path = "press_choice_tests.rs"]
mod tests;
