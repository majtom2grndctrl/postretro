//! A press of `trade_wieldable` on its way into the tick it is for.

use postretro_sim::trigger_system::PlayerId;

use super::fixed_ticks::build_tick_command;
use super::tapped_triggers_tests::{armed, charged_blade};
use crate::input::{Action, ActionSnapshot, ButtonState};
use crate::sim_intents::SimIntents;

#[test]
fn a_trade_press_reaches_one_tick_as_a_trade_and_nothing_else() {
    let mut app = armed(charged_blade(), Some(charged_blade())).0;
    let ctx = app.session.as_ref().unwrap().scripting.script_ctx.clone();
    let pawn = crate::followed_player_pawn(&ctx.registry.borrow()).expect("a player");
    for (state, tick, pressed) in [
        (ButtonState::Pressed, 0, true),
        (ButtonState::Pressed, 1, false),
        (ButtonState::Held, 0, false),
    ] {
        let snapshot = ActionSnapshot::with_button_state(Action::TradeWieldable, state);
        let held = SimIntents::default();
        let built = build_tick_command(&mut app, &ctx, &snapshot, held, tick, 1.0 / 60.0);
        assert_eq!(built.command.trade_pressed, pressed, "{state:?}, {tick}");
        assert!(!built.command.use_pressed && !built.command.drop_pressed);
        let trades = &built.presses.trade_pressed;
        assert_eq!(trades.contains_key(&PlayerId::Local(pawn)), pressed);
        assert!(built.presses.use_pressed.is_empty() && built.presses.drop_pressed.is_empty());
    }
}
