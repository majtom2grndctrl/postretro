//! The discrete `transacted(transaction?)` and `refused(what?)` sources: every
//! try at buying something, once each, after the counts have moved.
//! See: context/lib/scripting.md §12 (Player events) · context/lib/items.md §4

use postretro_entities::{PlayerKey, SaleAttempt, SaleOf, ScriptCtx};
use postretro_scripting_core::group_resolution::is_player_pawn;

use super::{BoundTrigger, PlayerEventResidual, PlayerEventTable};

impl BoundTrigger {
    fn hears(&self, attempt: &SaleAttempt) -> bool {
        let named = |transaction: &Option<String>, item: &Option<String>| match &attempt.of {
            SaleOf::Transaction(name) => {
                item.is_none() && transaction.as_ref().is_none_or(|wanted| wanted == name)
            }
            SaleOf::Item(name) => {
                transaction.is_none() && item.as_ref().is_none_or(|wanted| wanted == name)
            }
        };
        match self {
            Self::Transacted { transaction } => attempt.sold && named(transaction, &None),
            Self::Refused { transaction, item } => !attempt.sold && named(transaction, item),
            _ => false,
        }
    }
}

impl PlayerEventTable {
    /// Fire every `transacted` and `refused` for the sales nobody has heard of,
    /// in the order they were tried, each in composed order. Returns what those
    /// reactions tried to buy themselves.
    pub(super) fn report_sales(
        &self,
        script_ctx: &ScriptCtx,
        residuals: &mut Vec<PlayerEventResidual>,
    ) -> Vec<SaleAttempt> {
        let attempts = script_ctx.sales.borrow_mut().take_attempts();
        let Some(dispatch_scope) = self.dispatch_scope.as_ref() else {
            return Vec::new();
        };
        let mut dispatch_scope = dispatch_scope.borrow_mut();
        let mut registry = script_ctx.registry.borrow_mut();
        for attempt in &attempts {
            // Gone since: it was tried on the last tick, or before they left.
            if !is_player_pawn(&registry, attempt.pawn) {
                continue;
            }
            let player = PlayerKey::of(&registry, attempt.pawn);
            for event in 0..self.events.len() {
                if self.events[event].trigger.hears(attempt) {
                    self.fire_event(
                        event,
                        player,
                        attempt.pawn,
                        script_ctx,
                        &mut registry,
                        &mut dispatch_scope,
                        residuals,
                    );
                }
            }
        }
        drop(registry);
        script_ctx.sales.borrow_mut().take_attempts()
    }
}
