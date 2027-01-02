use super::*;
use crate::input::{NavIntent, UiIntent, UiIntentPayload};

/// The button on top, held for `seconds` more; `down` as it is pressed.
fn hold_the_button(app: &mut App, down: bool, seconds: f32) {
    let confirm = UiIntent {
        seq: 0,
        payload: UiIntentPayload::Nav(NavIntent::Confirm),
    };
    let intents = if down { vec![confirm] } else { Vec::new() };
    draw_data(app);
    app.run_ui_focus_step(&intents, false, "unused", seconds);
    app.dispatch_system_commands();
}

#[test]
fn two_presses_on_sixty_cash_sell_once_and_p15_repeat_on_hold_asks_per_repeat() {
    for who in [Who::Host, Who::Guest(NEAR)] {
        let mut party = open(&[NEAR]);
        hold(&party, who, "cash", 60);
        press_shop(&mut party, who, "vend");
        press_shop(&mut party, who, "vend");
        party.frames(4);
        let seen = ["cash", "slugs", "sold", "denied"];
        assert_eq!(counts(&party, who, seen), [10, 8, 1, 1], "{who:?}");

        // Once as it goes down, then once a repeat until it comes up.
        clear_menus(&mut party, who);
        hold(&party, who, "cash", 999);
        hold(&party, who, "slugs", 0);
        on_machine_of(&mut party, who, |app| {
            let stack = &mut app.session.as_mut().unwrap().modal_stack;
            stack.push_named("till", None);
            hold_the_button(app, true, 0.0);
            hold_the_button(app, false, 0.3);
            hold_the_button(app, false, 0.15);
            hold_the_button(app, false, 0.1);
            app.session
                .as_mut()
                .unwrap()
                .ui_focus
                .release_confirm_repeat();
            hold_the_button(app, false, 1.0);
        });
        party.frames(4);
        assert_eq!(counts(&party, who, seen), [849, 24, 4, 1], "{who:?}");
    }
}
