// The UI focus step both frame paths run: drained intents to focus moves,
// slider steps and button activations.
// See: context/lib/input.md §5 · context/lib/ui.md §4

use crate::*;

impl App {
    /// Offer the drained nav and pointer intents to the focus engine in arrival
    /// order, queue the slider writes they produced, then fire this tick's
    /// activations. `fallback_tree` is the tree that takes focus when no modal is
    /// up.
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
        let mut events: Vec<input::FocusEvent> = Vec::new();
        for intent in ui_intents {
            match &intent.payload {
                // A text-entry commit or cancel already took these; the
                // directional moves still drive the on-screen keyboard.
                input::UiIntentPayload::Nav(
                    input::NavIntent::Confirm | input::NavIntent::Cancel,
                ) if text_entry_consumed_nav => {}
                input::UiIntentPayload::Nav(nav) => events.push(input::FocusEvent::Nav(*nav)),
                input::UiIntentPayload::Pointer(pointer) => {
                    events.push(input::FocusEvent::Pointer(*pointer));
                }
                // Text-entry input, resolved before this step.
                input::UiIntentPayload::Text(_)
                | input::UiIntentPayload::Backspace
                | input::UiIntentPayload::Enter
                | input::UiIntentPayload::TextShortcut(_) => {}
            }
        }

        let cursor_pos = self.cursor_pos;
        let Some(session) = self.session.as_mut() else {
            return input::FocusTickResult::default();
        };
        let (active_key, active_name) = session.ui_focus_target(fallback_tree);
        session.prune_ui_focus();
        let rects = crate::session::focus_rects_for(session.ui_focus_rects.as_ref(), &active_name);
        let mut result = session.ui_focus.advance(
            Some(active_key.as_str()),
            rects,
            &events,
            cursor_pos,
            session.ui_input_mode,
            frame_dt,
        );
        self.ui_focused_id = result.focused.clone();
        self.queue_slider_writes(std::mem::take(&mut result.slider_writes));
        for id in &result.activations {
            self.fire_focused_button_activation(Some(id));
            // An activation that opened or closed a tree leaves the later ones
            // aimed at a tree that is no longer on top.
            let still_on_top = self
                .session
                .as_ref()
                .is_some_and(|session| session.ui_focus_target(fallback_tree).0 == active_key);
            if !still_on_top {
                break;
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use crate::input::{NavIntent, UiIntent, UiIntentPayload};
    use postretro_ui::modal_stack::ScopeTier;
    use postretro_ui::tree::UiTree;

    #[test]
    fn an_activation_that_closes_its_tree_ends_the_frames_activations() {
        const DIALOG: &str = "leaveDialog";
        let button = |id: &str, on_press: &str| serde_json::json!({"kind": "button", "id": id, "label": id, "onPress": on_press});
        let dialog: postretro_ui::descriptor::AnchoredTree =
            serde_json::from_value(serde_json::json!({
                "anchor": "center", "offset": [0.0, 0.0], "captureMode": "capture",
                "root": {
                    "kind": "vstack", "gap": 8.0, "padding": 8.0, "align": "start",
                    "focus": {"policy": "linear"},
                    "children": [
                        button("stay", postretro_ui::actions::CLOSE_DIALOG_ACTION),
                        button("leave", "ui.exitToDesktop"),
                    ],
                },
            }))
            .unwrap();
        let mut app = crate::startup::lifecycle::tests::test_app();
        let session = app.session.as_mut().unwrap();
        let mut tree =
            UiTree::from_descriptor(&dialog, &postretro_ui::theme::UiTheme::engine_default());
        let (slots, cells) = Default::default();
        tree.build_draw_data_retained(
            [1280, 720],
            &mut session.font_system,
            &postretro_ui::tree::ImageSizes::new(),
            &slots,
            &cells,
            0.0,
        );
        session.ui_focus_rects =
            Some(tree.export_focus_rects(&dialog, [1280, 720], &slots, &cells));
        let stack = &mut session.modal_stack;
        stack
            .registry_mut()
            .register(DIALOG, dialog, ScopeTier::Mod, false);
        stack.push_named(DIALOG, None);

        let press = |nav| UiIntent {
            seq: 0,
            payload: UiIntentPayload::Nav(nav),
        };
        let presses = [NavIntent::Confirm, NavIntent::Down, NavIntent::Confirm].map(press);
        let result = app.run_ui_focus_step(&presses, false, "unused", 0.016);

        assert_eq!(result.activations, ["stay", "leave"]);
        let stack = &app.session.as_ref().unwrap().modal_stack;
        assert_eq!(stack.active_name(), None, "stay closed the dialog");
        assert!(!app.pending_exit_to_desktop, "leave was no longer on top");
    }
}
