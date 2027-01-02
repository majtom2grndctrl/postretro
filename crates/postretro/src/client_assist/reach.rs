// Whether a teammate is in reach of the local player to revive: what the key
// `assist` shares chooses by, and `player.assistAvailable`.
// See: context/lib/input.md §2 · context/lib/items.md §5

use super::glue::{gather_candidates, gather_host_candidates, local_helper};
use crate::netcode::NetEndpoint;
use crate::scripting_systems::press_prompts::PressPrompts;
use crate::sim::assist::assist_candidate;
use crate::trigger_system::PlayerId;

impl crate::App {
    /// Settle what the next frame's presses would do, and tell the input layer
    /// and the HUD alike, so that the key does what the player is shown. Runs
    /// while every pawn stands where the assist step reads it.
    pub(crate) fn settle_press_prompts(&mut self) {
        let render_server_tick = self.remote_player_presentation.render_server_tick;
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let scratch = &mut self.client_assist.markers;
        let registry = session.scripting.script_ctx.registry.borrow();
        let (helper, choice) = match session.net_endpoint.as_ref() {
            Some(NetEndpoint::Client { replication, .. }) => {
                let helper = local_helper(&registry, registry.local_player_pawn());
                gather_candidates(
                    replication,
                    render_server_tick,
                    helper.as_ref().map(|helper| helper.id),
                    &mut scratch.pawns,
                    &mut scratch.table,
                    &mut scratch.candidates,
                );
                // The host chooses items, and has not said which.
                (helper, Default::default())
            }
            _ => {
                let pawn = registry.local_player_movement_pawn();
                let helper = local_helper(&registry, pawn);
                gather_host_candidates(
                    &registry,
                    &session.assist_state,
                    helper.as_ref().map(|helper| helper.id),
                    &mut scratch.group,
                    &mut scratch.candidates,
                );
                let choice = pawn
                    .map(|pawn| session.touch_system.choice(PlayerId::Local(pawn)))
                    .unwrap_or_default();
                (helper, choice)
            }
        };
        let teammate_in_reach =
            helper.is_some_and(|helper| assist_candidate(&helper, &scratch.candidates).is_some());
        drop(registry);
        session
            .input_system
            .set_teammate_in_reach(teammate_in_reach);
        let class = session.device_family.current().class();
        session
            .scripting
            .player_hud_state
            .set_press_prompts(PressPrompts {
                choice,
                teammate_in_reach,
                use_revives: session.input_system.assist_shares_use(class),
            });
    }
}

#[cfg(test)]
#[path = "reach_tests.rs"]
mod tests;
