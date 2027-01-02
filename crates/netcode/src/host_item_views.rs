// What each connected client is told of the world's items: what its presses
// would do, and which items are not there for its player.
// See: context/lib/networking.md §Per-recipient removal · context/lib/items.md §3, §5

use std::collections::{HashMap, HashSet};

use postretro_entities::{DataRegistry, EntityRegistry};
use postretro_net::wire::{WireActionPrompt, WirePrice};
use postretro_sim::item_spawner::Price;
use postretro_sim::sim::touch::{ItemChoice, PressChoice, TouchSystem};
use postretro_sim::trigger_system::PlayerId;

use crate::NetworkIdAllocator;
use crate::seat::SeatTable;

/// The host's item state that a snapshot is built from.
#[derive(Clone, Copy)]
pub struct HostItems<'a> {
    pub touch: &'a TouchSystem,
    pub seats: &'a SeatTable,
    pub data: &'a DataRegistry,
}

impl HostItems<'_> {
    /// What each participating client's presses would do, by client id. One with
    /// nothing to press for has no entry.
    pub(crate) fn action_prompts(
        self,
        registry: &EntityRegistry,
        allocator: &NetworkIdAllocator,
        participating: &[u64],
    ) -> HashMap<u64, WireActionPrompt> {
        participating
            .iter()
            .filter_map(|&client_id| {
                let choice = self.touch.choice(PlayerId::Remote(client_id));
                Some((client_id, action_prompt(choice, registry, allocator)?))
            })
            .collect()
    }

    /// The items each participating client may not see, by network id. A player
    /// with no pawn just now still has what they took.
    pub(crate) fn hidden(
        self,
        registry: &EntityRegistry,
        allocator: &NetworkIdAllocator,
        participating: &[u64],
    ) -> HashMap<u64, HashSet<u32>> {
        let hidden = self.touch.hidden_items(registry, self.data);
        participating
            .iter()
            .filter_map(|&client_id| {
                let player = self.seats.taker(self.seats.seat_for_client(client_id)?);
                let ids: HashSet<u32> = hidden
                    .from(player)
                    .into_iter()
                    .filter_map(|item| Some(allocator.network_id_for_entity(item)?.0))
                    .collect();
                (!ids.is_empty()).then_some((client_id, ids))
            })
            .collect()
    }
}

/// `choice` as its player is shown it. A trade press that would only take an
/// item, as `use` does, is no trade to offer.
fn action_prompt(
    choice: PressChoice,
    registry: &EntityRegistry,
    allocator: &NetworkIdAllocator,
) -> Option<WireActionPrompt> {
    let named =
        |choice: ItemChoice| Some((allocator.network_id_for_entity(choice.item)?.0, choice));
    let by_use = choice.by_use.and_then(named);
    let by_trade = choice
        .by_trade
        .filter(|choice| choice.trades)
        .and_then(named);
    let price = |chosen: Option<(u32, ItemChoice)>| {
        let Price { amount, resource } = chosen?.1.price?;
        let listed = &registry.resources().resources;
        Some(WirePrice {
            resource: listed.get(usize::from(resource))?.name.clone(),
            amount,
        })
    };
    let prompt = WireActionPrompt {
        use_item: by_use.map(|(item, _)| item),
        use_trades: by_use.is_some_and(|(_, choice)| choice.trades),
        price: price(by_use),
        world_use: choice.world_use,
        trade_item: by_trade.map(|(item, _)| item),
        trade_price: price(by_trade),
    };
    prompt.is_valid().then_some(prompt)
}
