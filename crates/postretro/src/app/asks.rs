// What this machine's player asks the host for, and what the host hears its
// guests ask. Both wait in one queue for the next tick's player events.
// See: context/lib/items.md §5 · context/lib/ui.md §4

use std::collections::BTreeSet;

use postretro_entities::{PlayerKey, ScriptCtx};
use postretro_foundation::asks::Ask;
use postretro_scripting_core::ui::press_rules::{
    PressRules, button_sources, commit_sources, live_slot_owner,
};
use postretro_ui::modal_stack::{ModalStack, ScopeTier};

use crate::App;
use crate::netcode::NetEndpoint;

impl App {
    /// This machine's player asks for `ask`: of the host, or of this machine
    /// where it is the host. Where no level is being played, or the host has yet
    /// to let this player into it, nobody answers, and it says so once.
    pub(crate) fn raise_ask(&mut self, ask: Ask) {
        let at_frontend = self.at_frontend();
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let script_ctx = &session.scripting.script_ctx;
        let asker = {
            let registry = script_ctx.registry.borrow();
            let pawn = registry.local_player_pawn().filter(|_| !at_frontend);
            pawn.map(|pawn| PlayerKey::of(&registry, pawn))
        };
        match (session.net_endpoint.as_mut(), asker) {
            (Some(NetEndpoint::Client { client, .. }), _) if !client.is_participating() => {
                script_ctx.asks.borrow_mut().warnings.no_level(&ask);
            }
            (Some(endpoint @ NetEndpoint::Client { .. }), _) => {
                let _ = endpoint.send_ask(ask);
            }
            (_, Some(asker)) => script_ctx.asks.borrow_mut().push(asker, ask),
            (_, None) => script_ctx.asks.borrow_mut().warnings.no_level(&ask),
        }
    }

    /// Queue what guests have asked for since the last frame. A guest may ask
    /// only for what a button or text entry names here, so that one cannot
    /// reach what a player is never offered.
    pub(crate) fn hear_guest_asks(&mut self) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let Some(NetEndpoint::Host { command_queues, .. }) = session.net_endpoint.as_mut() else {
            return;
        };
        let heard = command_queues.take_asks();
        if heard.is_empty() {
            return;
        }
        session
            .offered_asks
            .refresh(&session.scripting.script_ctx, &session.modal_stack);
        let offered = &session.offered_asks;
        let Some(seats) = session.seat_table.as_ref() else {
            return;
        };
        let mut asks = session.scripting.script_ctx.asks.borrow_mut();
        for (client, ask) in heard {
            let Some(seat) = seats.seat_for_client(client) else {
                continue;
            };
            let player = PlayerKey::Seat(seat);
            if offered.asks.contains(&ask) {
                asks.push(player, ask);
            } else {
                asks.warnings.unasked(player, &ask);
            }
        }
    }
}

/// What the installed level's buttons and dialog commits, the mod's and its own,
/// ask for, kept until a menu or a reaction is replaced. A mod reload replaces
/// its menus with the rest of what this is made from.
#[derive(Debug, Default)]
pub(crate) struct OfferedAsks {
    /// The trees' and the reactions' generations that `asks` was made from.
    made_from: Option<[u64; 2]>,
    asks: BTreeSet<Ask>,
}

impl OfferedAsks {
    fn refresh(&mut self, script_ctx: &ScriptCtx, modal_stack: &ModalStack) {
        let reactions = script_ctx.data_registry.borrow().reactions_generation();
        let now = Some([modal_stack.trees_generation(), reactions]);
        if self.made_from != now {
            self.asks = offered_asks(script_ctx, modal_stack);
            self.made_from = now;
        }
    }
}

fn offered_asks(script_ctx: &ScriptCtx, modal_stack: &ModalStack) -> BTreeSet<Ask> {
    let registry = script_ctx.data_registry.borrow();
    let slots = script_ctx.slot_table.borrow();
    let mut sources = commit_sources(&registry.reactions);
    for tier in [ScopeTier::Mod, ScopeTier::Level] {
        for (name, tree) in modal_stack.resolved_trees_in(tier) {
            sources.extend(button_sources(name, tree));
        }
    }
    let rules = PressRules::new(&registry.reactions, |slot: &str| {
        live_slot_owner(&slots, slot)
    });
    let mut offered = rules.asks(&sources);
    offered.retain(|ask| registry.asks().check("ask", ask).is_ok());
    offered
}
