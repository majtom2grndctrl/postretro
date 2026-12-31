//! The session's players on the swap frame, which may run no tick: a crossing
//! empties no roster.
//! See: context/lib/scripting.md §5 (Session players)

use postretro_sim::sim::player_life::TriggerStageCapabilities;
use postretro_sim::trigger_system::{AuthoritativePlayer, PlayerId};

use crate::App;
use crate::netcode::session_players::CapturedPawns;

impl App {
    /// Publish the level's players as its first tick will find them: the first
    /// player stands there already, and a guest is loading.
    pub(super) fn publish_arrived_roster(&mut self) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let script_ctx = &session.scripting.script_ctx;
        let registry = script_ctx.registry.borrow();
        let arrived = registry
            .local_player_pawn()
            .map(|pawn| AuthoritativePlayer {
                id: PlayerId::Local(pawn),
                pawn,
            });
        let pawns = TriggerStageCapabilities::capture(&registry, arrived.as_slice()).stage_pawns();
        session.session_players.publish_tick(
            session.seat_table.as_mut(),
            &registry,
            CapturedPawns {
                captured: &pawns.captured,
                counted: &pawns.counted,
            },
            &mut script_ctx.slot_table.borrow_mut(),
        );
    }
}
