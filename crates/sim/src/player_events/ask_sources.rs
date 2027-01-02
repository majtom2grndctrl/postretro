//! What a tick's players asked for: each sale is settled and each
//! `requested(request, { when? })` fired, one ask at a time.
//! See: context/lib/scripting.md §12 (Player events) · context/lib/items.md §5

use postretro_entities::asks::PlayerAsk;
use postretro_entities::{EntityId, PlayerKey, SaleAttempt, ScriptCtx};
use postretro_foundation::asks::AskKind;
use postretro_foundation::{IrValue, eval_value_checked};
use postretro_scripting_core::ir_player_scope::PlayerConditionScope;

use super::{BoundTrigger, BoundWhen, PlayerEventResidual, PlayerEventTable};
use crate::transactions::transact;

impl BoundWhen {
    /// Whether it holds for the player `scope` was seeded with. One it has no
    /// value for, and one that divides by zero, does not.
    fn holds(&self, scope: &PlayerConditionScope) -> bool {
        scope.observes(&self.inputs)
            && matches!(
                eval_value_checked(&self.program, scope),
                Ok(IrValue::Bool(true))
            )
    }
}

impl PlayerEventTable {
    /// Answer every waiting ask, oldest first. Each settles whole, the events of
    /// its sale included, before the next is read, so the next sees what it
    /// changed. Returns what those events tried to buy themselves.
    pub(super) fn answer_asks(
        &self,
        script_ctx: &ScriptCtx,
        residuals: &mut Vec<PlayerEventResidual>,
    ) -> Vec<SaleAttempt> {
        let asks = script_ctx.asks.borrow_mut().take();
        let mut retries = Vec::new();
        for PlayerAsk { player, ask } in asks {
            // Gone since they asked.
            let Some(pawn) = player.pawn(&script_ctx.registry.borrow()) else {
                continue;
            };
            match ask.kind {
                AskKind::Transaction => {
                    let mut registry = script_ctx.registry.borrow_mut();
                    transact(&mut registry, script_ctx, pawn, &ask.name);
                }
                AskKind::Request => {
                    self.answer_request(&ask.name, player, pawn, script_ctx, residuals);
                }
            }
            retries.extend(self.report_sales(script_ctx, residuals));
        }
        retries
    }

    /// Fire every `requested` of `request` whose `when` holds for who asked. All
    /// of them are read before any fires, so two that exclude each other never
    /// both answer one press.
    fn answer_request(
        &self,
        request: &str,
        player: PlayerKey,
        pawn: EntityId,
        script_ctx: &ScriptCtx,
        residuals: &mut Vec<PlayerEventResidual>,
    ) {
        let bound = self.events.iter().enumerate();
        let subscribed: Vec<(usize, Option<&BoundWhen>)> = bound
            .filter_map(|(index, event)| match &event.trigger {
                BoundTrigger::Requested {
                    request: bound,
                    when,
                } if bound == request => Some((index, when.as_ref())),
                _ => None,
            })
            .collect();
        let (Some(scope), Some(dispatch_scope), false) = (
            self.scope.as_ref(),
            self.dispatch_scope.as_ref(),
            subscribed.is_empty(),
        ) else {
            script_ctx.asks.borrow_mut().warnings.unheard(request);
            return;
        };
        scope.seed_player(
            &script_ctx.registry.borrow(),
            &script_ctx.slot_table.borrow(),
            pawn,
            player.seat(),
        );
        let answering: Vec<usize> = subscribed
            .into_iter()
            .filter(|(_, when)| when.is_none_or(|when| when.holds(scope)))
            .map(|(index, _)| index)
            .collect();
        let mut dispatch_scope = dispatch_scope.borrow_mut();
        let mut registry = script_ctx.registry.borrow_mut();
        for event in answering {
            self.fire_event(
                event,
                player,
                pawn,
                script_ctx,
                &mut registry,
                &mut dispatch_scope,
                residuals,
            );
        }
    }
}
