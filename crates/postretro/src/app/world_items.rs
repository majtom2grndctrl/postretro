// The world's items and who is at this machine: what its own screen leaves out,
// and what the world forgets of a player whose seat is released.
// See: context/lib/items.md §3

use postretro_entities::Taker;
use postretro_foundation::Seat;

use crate::App;
use crate::netcode::PlayerNews;

impl App {
    /// Forget the players whose seats were released since the last call, and give
    /// those who turned out to be a character again what is the character's. Runs
    /// ahead of the frame's ticks, so that what a player lost with their seat is
    /// there to take again on the first tick after it.
    pub(crate) fn forget_released_players(&mut self) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let Some(seats) = session.seat_table.as_mut() else {
            return;
        };
        let scripting = &session.scripting;
        let script_ctx = &scripting.script_ctx;
        for news in seats.take_player_news() {
            let player = match news {
                PlayerNews::Released(player) => player,
                PlayerNews::Recognized { seat, character } => {
                    session.saves.recognize_seat(seat, character);
                    session.touch_system.recognize_player(
                        &mut script_ctx.registry.borrow_mut(),
                        Taker::Seat(seat),
                        Taker::Character(character),
                    );
                    continue;
                }
            };
            session.touch_system.forget_player(
                &mut script_ctx.registry.borrow_mut(),
                script_ctx,
                &scripting.spawn_context,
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
