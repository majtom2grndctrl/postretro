// The UI focus step both frame paths run: drained intents to focus moves,
// slider steps and button activations.
// See: context/lib/input.md §5 · context/lib/ui.md §4

use crate::*;

impl App {
    /// Run the slider drag, split the drained UI intents into nav and clicks, move
    /// focus through the top tree, then step the focused slider and fire this
    /// tick's activations.
    /// `fallback_tree` is the tree that takes focus when no modal is up.
    ///
    /// Focus resolves against the rects the renderer exported last frame, so the
    /// ring may trail a focus change by one frame. Only the top tree takes focus.
    pub(crate) fn run_ui_focus_step(
        &mut self,
        ui_intents: &[input::UiIntent],
        text_entry_consumed_nav: bool,
        fallback_tree: &str,
        frame_dt: f32,
    ) -> input::FocusTickResult {
        let Some(session) = self.session.as_mut() else {
            return input::FocusTickResult::default();
        };
        let (active_key, active_name) = session.ui_focus_target(fallback_tree);
        session.prune_ui_focus();
        let rects = crate::session::focus_rects_for(session.ui_focus_rects.as_ref(), &active_name);
        let mut sets = session
            .ui_focus
            .drive_slider_drag(&active_key, rects, ui_intents);
        let before_nav = sets.iter().take_while(|set| !set.after_nav).count();
        let sets_after_nav = sets.split_off(before_nav);
        self.queue_slider_sets(sets);

        let mut nav_intents: Vec<input::NavIntent> = Vec::new();
        let mut click_positions: Vec<input::PointerPos> = Vec::new();
        for intent in ui_intents {
            match &intent.payload {
                input::UiIntentPayload::Nav(nav) => {
                    // A text-entry commit or cancel already took these; the
                    // directional moves still drive the on-screen keyboard.
                    if text_entry_consumed_nav
                        && matches!(nav, input::NavIntent::Confirm | input::NavIntent::Cancel)
                    {
                        continue;
                    }
                    nav_intents.push(*nav);
                }
                input::UiIntentPayload::Pointer(input::PointerIntent::Press { pos, .. }) => {
                    click_positions.push(*pos);
                }
                // The rest of a slider drag, driven above.
                input::UiIntentPayload::Pointer(
                    input::PointerIntent::Drag { .. }
                    | input::PointerIntent::Release { .. }
                    | input::PointerIntent::Cancel,
                ) => {}
                // Text-entry input, resolved before this step.
                input::UiIntentPayload::Text(_)
                | input::UiIntentPayload::Backspace
                | input::UiIntentPayload::Enter
                | input::UiIntentPayload::TextShortcut(_) => {}
            }
        }
        // The focused slider gets first refusal on its `capturesNav` names;
        // captured intents never reach the focus engine, so focus stays put.
        self.apply_slider_nav_capture(&mut nav_intents);
        self.queue_slider_sets(sets_after_nav);

        let cursor_pos = self.cursor_pos;
        let Some(session) = self.session.as_mut() else {
            return input::FocusTickResult::default();
        };
        let rects = crate::session::focus_rects_for(session.ui_focus_rects.as_ref(), &active_name);
        let focus_result = session.ui_focus.tick(
            Some(active_key.as_str()),
            rects,
            &nav_intents,
            cursor_pos,
            &click_positions,
            session.ui_input_mode,
            frame_dt,
        );
        self.ui_focused_id = focus_result.focused.clone();
        self.apply_slider_repeat_steps(focus_result.slider_steps);
        for tab in &focus_result.activations {
            self.fire_focused_button_activation(Some(tab));
        }
        // A gamepad confirm and a pointer click both report `confirmed`, so the
        // two have the same effect.
        if focus_result.confirmed {
            self.fire_focused_button_activation(focus_result.focused.as_deref());
        }
        focus_result
    }
}
