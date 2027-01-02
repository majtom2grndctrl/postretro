//! The sales players have paid for and not yet heard of, as a save or the end of
//! their level is about to read what they hold.
//! See: context/lib/items.md §4

use postretro_scripting_core::reaction_dispatch::dispatch_deferred_named_events_with_sequences;
use postretro_sim::residual_drain::{ResidualRegistries, drain_frame_residuals};

use crate::App;

impl App {
    /// Run what `transacted` and `refused` owe for what a reaction to a sale
    /// bought, a tick early: the payment would be saved without it. Nothing waits
    /// on a client.
    pub(crate) fn hear_waiting_sales(&self) {
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let scripting = &session.scripting;
        let ctx = &scripting.script_ctx;
        // A reaction may fire another that buys, and nobody would hear of that
        // sale before the save.
        ctx.sales.borrow_mut().close();
        let mut residuals = Vec::new();
        self.player_events.report_waiting_sales(ctx, &mut residuals);
        let mut follow_ups = Vec::new();
        drain_frame_residuals(
            &[],
            &self.trigger_bindings,
            &session.trigger_system,
            &residuals,
            &self.player_events,
            &scripting.scheduler,
            ResidualRegistries {
                sequence: &scripting.sequence_registry,
                reaction: &scripting.reaction_registry,
                system: &scripting.system_registry,
            },
            ctx,
            &mut follow_ups,
            |_, _| None,
        );
        if !follow_ups.is_empty() {
            dispatch_deferred_named_events_with_sequences(
                follow_ups,
                &ctx.data_registry.borrow(),
                &scripting.sequence_registry,
                &scripting.reaction_registry,
                &scripting.system_registry,
                ctx,
            );
        }
        ctx.sales.borrow_mut().open();
    }
}
