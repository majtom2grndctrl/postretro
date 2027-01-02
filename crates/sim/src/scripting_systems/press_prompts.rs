// What the local player is shown of what their next press would do:
// `player.action`, `player.trade` and `player.assistAvailable`.
// See: context/lib/items.md §5

use postretro_entities::components::action_prompt::ActionKind;
use postretro_entities::ctx::ScriptCtx;
use postretro_entities::provenance::DescriptorProvenance;
use postretro_entities::registry::EntityId;
use postretro_entities::slot_table::SlotValue;

use crate::scripting::builtins::data_archetype::find_descriptor;
use crate::sim::touch::{ItemChoice, PressChoice};

/// What this machine knows of its own player's next press.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PressPrompts {
    pub choice: PressChoice,
    /// A teammate is in reach to revive.
    pub teammate_in_reach: bool,
    /// The key of `use` is also that of `assist`, so that it revives the
    /// teammate in reach and does nothing else.
    pub use_revives: bool,
}

impl PressPrompts {
    /// Every prompt slot and its value now.
    pub(super) fn slots(&self, ctx: &ScriptCtx) -> [(&'static str, SlotValue); 11] {
        let used = if self.teammate_in_reach && self.use_revives {
            PressChoice::default()
        } else {
            self.choice
        };
        let kind = match used {
            PressChoice {
                by_use: Some(_), ..
            } => ActionKind::Item,
            PressChoice {
                world_use: true, ..
            } => ActionKind::Use,
            _ => ActionKind::None,
        };
        let (item, label) = used
            .by_use
            .map(|choice| item_names(ctx, choice.item))
            .unwrap_or_default();
        let trades = used.by_use.is_some_and(|choice| choice.trades);
        let (price, price_resource) = price_slots(ctx, used.by_use);
        let traded = self.choice.by_trade.filter(|choice| choice.trades);
        let traded_for = traded.map(|choice| item_names(ctx, choice.item).1);
        let (trade_price, trade_price_resource) = price_slots(ctx, traded);
        [
            (
                "player.action.kind",
                SlotValue::Enum(kind.as_str().to_string()),
            ),
            ("player.action.item", SlotValue::String(item)),
            ("player.action.label", SlotValue::String(label)),
            ("player.action.trades", SlotValue::Boolean(trades)),
            ("player.action.price", price),
            ("player.action.priceResource", price_resource),
            (
                "player.trade.available",
                SlotValue::Boolean(traded_for.is_some()),
            ),
            (
                "player.trade.label",
                SlotValue::String(traded_for.unwrap_or_default()),
            ),
            ("player.trade.price", trade_price),
            ("player.trade.priceResource", trade_price_resource),
            (
                "player.assistAvailable",
                SlotValue::Boolean(self.teammate_in_reach),
            ),
        ]
    }
}

/// What a choice costs and in which resource: 0 and "" when it is free.
fn price_slots(ctx: &ScriptCtx, choice: Option<ItemChoice>) -> (SlotValue, SlotValue) {
    let price = choice.and_then(|choice| choice.price);
    let resource = price.and_then(|price| {
        let registry = ctx.registry.borrow();
        let resources = &registry.resources().resources;
        Some(resources.get(usize::from(price.resource))?.name.clone())
    });
    (
        SlotValue::Number(price.map_or(0.0, |price| price.amount as f32)),
        SlotValue::String(resource.unwrap_or_default()),
    )
}

/// An item's canonical name, and its label or else that name.
fn item_names(ctx: &ScriptCtx, item: EntityId) -> (String, String) {
    let registry = ctx.registry.borrow();
    let Ok(provenance) = registry.get_component::<DescriptorProvenance>(item) else {
        return Default::default();
    };
    let name = provenance.canonical_name.clone();
    let label = find_descriptor(&ctx.data_registry.borrow().entities, &name)
        .and_then(|descriptor| descriptor.touchable.as_ref()?.label.clone())
        .unwrap_or_else(|| name.clone());
    (name, label)
}
