// The action prompt on the local-pawn record: what the recipient's use and trade
// presses would do where its pawn stands, as the host chose it.
// See: context/lib/networking.md §Version gates

use bitcode::{Decode, Encode};

use super::{RawEntityRecord, ValidationError};

/// What taking an item costs: an amount of one resource. It goes by name, since
/// two machines may list their resources in another order: one of them has
/// reloaded its mod, or plays another version of it.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct WirePrice {
    pub resource: String,
    pub amount: u32,
}

/// What the recipient's presses would do. An item is named by its network id.
#[derive(Debug, Clone, Default, PartialEq, Eq, Encode, Decode)]
pub struct WireActionPrompt {
    /// The item a use press would take.
    pub use_item: Option<u32>,
    /// Whether that take gives up the held weapon.
    pub use_trades: bool,
    /// What that take costs; `None` when it is free.
    pub price: Option<WirePrice>,
    /// Whether a use press would act on the world instead.
    pub world_use: bool,
    /// The item a trade press would take.
    pub trade_item: Option<u32>,
    pub trade_price: Option<WirePrice>,
}

impl WireActionPrompt {
    /// Whether a choice could have made this prompt: some press does something,
    /// and a trade or a price comes with the item it is about.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        let price_valid = |item: Option<u32>, price: &Option<WirePrice>| {
            price.as_ref().is_none_or(|price| {
                item.is_some() && price.amount > 0 && !price.resource.is_empty()
            })
        };
        (self.use_item.is_some() || self.world_use || self.trade_item.is_some())
            && (self.use_item.is_some() || !self.use_trades)
            && price_valid(self.use_item, &self.price)
            && price_valid(self.trade_item, &self.trade_price)
    }
}

impl RawEntityRecord {
    /// Validate the action prompt of a live record: only the recipient's own
    /// pawn carries one, and only one a choice could have made.
    pub(super) fn validate_action_prompt(
        &self,
    ) -> Result<Option<WireActionPrompt>, ValidationError> {
        match &self.action_prompt {
            Some(prompt) if !self.local_player || !prompt.is_valid() => {
                Err(ValidationError::InvalidActionPrompt)
            }
            prompt => Ok(prompt.clone()),
        }
    }
}

#[cfg(test)]
#[path = "action_prompt_tests.rs"]
mod tests;
