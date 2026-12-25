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
        for index in 0..result.activations.len() {
            self.fire_focused_button_activation(Some(&result.activations[index]));
            // Once an activation replaces the tree, or queues a command that will,
            // the frame's later activations and its cancel aim at a tree the player
            // has left.
            let still_on_top = self.session.as_ref().is_some_and(|session| {
                session.ui_focus_target(fallback_tree).0 == active_key
                    && !session
                        .scripting
                        .script_ctx
                        .system_commands
                        .will_leave_active_tree()
            });
            if !still_on_top {
                result.cancelled = false;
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

    const DIALOG: &str = "leaveDialog";

    /// An app whose top tree is a dialog: a first button firing `on_press`, above
    /// one that exits to the desktop.
    fn dialog_app(on_press: &str) -> crate::App {
        let button = |id: &str, on_press: &str| serde_json::json!({"kind": "button", "id": id, "label": id, "onPress": on_press});
        let dialog: postretro_ui::descriptor::AnchoredTree =
            serde_json::from_value(serde_json::json!({
                "anchor": "center", "offset": [0.0, 0.0], "captureMode": "capture",
                "root": {
                    "kind": "vstack", "gap": 8.0, "padding": 8.0, "align": "start",
                    "focus": {"policy": "linear"},
                    "children": [button("first", on_press), button("leave", "ui.exitToDesktop")],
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
        app
    }

    fn step(app: &mut crate::App, navs: &[NavIntent]) -> crate::input::FocusTickResult {
        let intents: Vec<UiIntent> = navs
            .iter()
            .map(|&nav| UiIntent {
                seq: 0,
                payload: UiIntentPayload::Nav(nav),
            })
            .collect();
        app.run_ui_focus_step(&intents, false, "unused", 0.016)
    }

    const PRESS_BOTH_THEN_CANCEL: [NavIntent; 4] = [
        NavIntent::Confirm,
        NavIntent::Down,
        NavIntent::Confirm,
        NavIntent::Cancel,
    ];

    #[test]
    fn an_activation_that_closes_its_tree_ends_the_frames_input() {
        let mut app = dialog_app(postretro_ui::actions::CLOSE_DIALOG_ACTION);
        let result = step(&mut app, &PRESS_BOTH_THEN_CANCEL);

        assert_eq!(result.activations, ["first", "leave"]);
        let stack = &app.session.as_ref().unwrap().modal_stack;
        assert_eq!(stack.active_name(), None, "the first button closed it");
        assert!(!app.pending_exit_to_desktop, "leave was no longer on top");
        assert!(!result.cancelled, "the cancel would close the tree beneath");
    }

    // A reaction's menu change waits in the command queue, so the stack still shows
    // the old tree when the next activation is up.
    #[test]
    fn an_activation_that_queues_a_menu_change_ends_the_frames_input() {
        use postretro_entities::data_descriptors::{
            NamedReaction, PrimitiveDescriptor, ReactionDescriptor,
        };
        for (primitive, args, leaves) in [
            ("joinSession", serde_json::json!({}), false),
            ("hostSession", serde_json::json!({}), false),
            ("endSession", serde_json::json!({}), false),
            ("openMenu", serde_json::json!({"tree": "options"}), true),
            ("closeDialog", serde_json::json!({}), true),
            ("loadLevel", serde_json::json!({"map": "e1m1"}), true),
            ("selectCharacter", serde_json::json!({"index": 0}), false),
        ] {
            let mut app = dialog_app("menu.first");
            let session = app.session.as_mut().unwrap();
            crate::scripting::reactions::system_commands::register_system_reaction_primitives(
                &mut session.scripting.system_registry,
            );
            let reaction = NamedReaction {
                name: "menu.first".into(),
                unnamed: false,
                descriptor: ReactionDescriptor::Primitive(PrimitiveDescriptor {
                    primitive: primitive.into(),
                    target: None,
                    kind: None,
                    tag: None,
                    on_complete: None,
                    args,
                }),
            };
            let ctx = &session.scripting.script_ctx;
            let mut registry = ctx.data_registry.borrow_mut();
            registry.populate_level(vec![reaction], vec![], &[]);
            drop(registry);

            let result = step(&mut app, &PRESS_BOTH_THEN_CANCEL);

            let queue = &app
                .session
                .as_ref()
                .unwrap()
                .scripting
                .script_ctx
                .system_commands;
            assert!(!queue.is_empty(), "{primitive} queued");
            assert_eq!(app.pending_exit_to_desktop, !leaves, "{primitive}");
            assert_eq!(result.cancelled, !leaves, "{primitive}");
        }
    }
}
