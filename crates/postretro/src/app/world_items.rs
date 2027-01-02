// The world's items and who is at this machine: what its own screen leaves out,
// and what the world forgets of a player whose seat is released.
// See: context/lib/items.md §3

use postretro_entities::Taker;
use postretro_foundation::Seat;

use crate::App;

impl App {
    /// Forget the players whose seats were released since the last call. Runs
    /// ahead of the frame's ticks, so that what a player lost with their seat is
    /// there to take again on the first tick after it.
    pub(crate) fn forget_released_players(&mut self) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let Some(seats) = session.seat_table.as_mut() else {
            return;
        };
        let script_ctx = &session.scripting.script_ctx;
        for player in seats.take_released_players() {
            session.touch_system.forget_player(
                &mut script_ctx.registry.borrow_mut(),
                script_ctx,
                player,
            );
            if let Taker::Seat(seat) = player {
                session.saves.forget_seat(seat);
            }
        }
    }

    /// Leave out of this machine's picture the items its own player may not see.
    /// A connected client is sent none of its own.
    pub(crate) fn withhold_hidden_items(&mut self) {
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let Some(seats) = session.seat_table.as_ref() else {
            return;
        };
        let script_ctx = &session.scripting.script_ctx;
        let hidden = session.touch_system.hidden_items(
            &script_ctx.registry.borrow(),
            &script_ctx.data_registry.borrow(),
        );
        script_ctx
            .registry
            .borrow_mut()
            .withhold_from_local_view(hidden.from(seats.taker(Seat(0))));
    }
}
