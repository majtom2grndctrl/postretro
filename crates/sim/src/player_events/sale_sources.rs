//! The discrete `transacted(transaction?)` and `refused(what?)` sources: every
//! try at buying something, once each, after the counts have moved.
//! See: context/lib/scripting.md §12 (Player events) · context/lib/items.md §4

use postretro_entities::{PlayerKey, SaleAttempt, SaleOf, ScriptCtx};
use postretro_scripting_core::group_resolution::is_player_pawn;

use super::{BoundTrigger, PlayerEventResidual, PlayerEventTable};
use crate::transactions::transact;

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
    /// in the order they were tried, each in composed order, and add them to
    /// `heard`. What those reactions try to buy is carried to the next tick, so
    /// one that buys again runs once a tick and the tick ends.
    pub(super) fn report_sales(
        &self,
        script_ctx: &ScriptCtx,
        heard: &mut Vec<SaleAttempt>,
        residuals: &mut Vec<PlayerEventResidual>,
    ) {
        let attempts = script_ctx.sales.borrow_mut().take_attempts();
        self.report(&attempts, script_ctx, residuals);
        heard.extend(attempts);
    }

    /// The same for what the last tick `carried` and for the asks it put off.
    /// The tick's own sales have all been `heard` by now: one equal to them has
    /// had its run.
    pub(super) fn report_carried(
        &self,
        script_ctx: &ScriptCtx,
        mut carried: Vec<SaleAttempt>,
        heard: &[SaleAttempt],
        residuals: &mut Vec<PlayerEventResidual>,
    ) {
        let put_off = script_ctx.sales.borrow_mut().take_put_off();
        for (pawn, name) in put_off {
            // Gone since they asked.
            if is_player_pawn(&script_ctx.registry.borrow(), pawn) {
                let mut registry = script_ctx.registry.borrow_mut();
                transact(&mut registry, script_ctx, pawn, &name);
            }
        }
        for attempt in script_ctx.sales.borrow_mut().take_attempts() {
            if !carried.contains(&attempt) {
                carried.push(attempt);
            }
        }
        carried.retain(|attempt| !heard.contains(attempt));
        self.report(&carried, script_ctx, residuals);
    }

    /// The players are about to be saved, or their level to end: report now every
    /// sale they have paid for and not heard of, so what `transacted` does is saved
    /// with the payment. A reaction that buys again waits for the next tick, if the
    /// level has one.
    pub fn report_waiting_sales(
        &self,
        script_ctx: &ScriptCtx,
        residuals: &mut Vec<PlayerEventResidual>,
    ) {
        let (fresh, carried) = {
            let mut sales = script_ctx.sales.borrow_mut();
            (sales.take_attempts(), sales.take_carried())
        };
        script_ctx.sales.borrow_mut().close();
        self.report(&fresh, script_ctx, residuals);
        let unheard: Vec<_> = carried
            .into_iter()
            .filter(|attempt| !fresh.contains(attempt))
            .collect();
        self.report(&unheard, script_ctx, residuals);
        script_ctx.sales.borrow_mut().open();
    }

    fn report(
        &self,
        attempts: &[SaleAttempt],
        script_ctx: &ScriptCtx,
        residuals: &mut Vec<PlayerEventResidual>,
    ) {
        let Some(dispatch_scope) = self.dispatch_scope.as_ref() else {
            return;
        };
        let mut dispatch_scope = dispatch_scope.borrow_mut();
        let mut registry = script_ctx.registry.borrow_mut();
        for attempt in attempts {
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
        let mut sales = script_ctx.sales.borrow_mut();
        for retry in sales.take_attempts() {
            sales.carry(retry);
        }
    }
}
