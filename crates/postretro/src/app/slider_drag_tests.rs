// One slider driven by mouse, keyboard and gamepad through the queued input
// seam, the focus step, the command drain and the options bridge, in the
// shipped dev options menu and the engine accessibility panel.
// See: context/lib/ui.md §4, §4.1 · context/lib/player_options.md §3

use std::path::{Path, PathBuf};

use log::Level;
use postretro_test_log_capture::LogCapture;
use postretro_ui::demo::{ACCESSIBILITY_PANEL_NAME, build_accessibility_panel_descriptor};
use postretro_ui::descriptor::{AnchoredTree, Widget};
use postretro_ui::modal_stack::ScopeTier;
use postretro_ui::tree::{NodeInteraction, UiDrawData};
use winit::keyboard::KeyCode;

use super::window_modes::menu_tests::{draw_data, install_shipped_menu};
use crate::App;
use crate::input::{NavIntent, PhysicalInput, PointerPos, UiCaptureMode, UiIntentPayload};
use crate::startup::lifecycle::tests::test_app;

const MOUSE_SENSITIVITY: &str = "optionsMouseSensitivity";
const HOLD_TIMING: &str = "a11y_holdTimingScale";
const VIEW_FEEL_SLOT: &str = "options.viewFeelScale";
const FRAME: f32 = 0.016;

struct Menu {
    app: App,
    drawn: UiDrawData,
}

impl Menu {
    fn dev_options() -> Self {
        let mut app = test_app();
        install_shipped_menu(&mut app);
        Self::show(app)
    }

    fn accessibility_panel() -> Self {
        Self::with_tree(
            ACCESSIBILITY_PANEL_NAME,
            build_accessibility_panel_descriptor(),
            ScopeTier::Engine,
        )
    }

    fn with_tree(name: &str, tree: AnchoredTree, tier: ScopeTier) -> Self {
        let mut app = test_app();
        let stack = &mut app.session.as_mut().unwrap().modal_stack;
        stack.registry_mut().register(name, tree, tier, false);
        stack.push_named(name, None);
        app.accessibility_panel_was_open = name == ACCESSIBILITY_PANEL_NAME;
        Self::show(app)
    }

    fn show(mut app: App) -> Self {
        app.refresh_effective_bindings();
        let session = app.session.as_mut().unwrap();
        session.ui_dispatch.set_mode(UiCaptureMode::Capture);
        app.update_player_options(0.0, false);
        let drawn = draw_data(&mut app);
        let mut menu = Self { app, drawn };
        menu.frame();
        menu
    }

    fn frame(&mut self) {
        self.frame_of(FRAME);
    }

    /// One frame in production order: read last frame's input, focus step, a
    /// cancel's pop, command drain, options bridge, draw and export.
    fn frame_of(&mut self, dt: f32) {
        let app = &mut self.app;
        let options_were_open = app.options_menu_is_top();
        let dispatch = &mut app.session.as_mut().unwrap().ui_dispatch;
        let intents = dispatch.take_ready();
        dispatch.advance_frame();
        let result = app.run_ui_focus_step(&intents, false, "unused", dt);
        if result.cancelled {
            app.session.as_mut().unwrap().modal_stack.pop();
        }
        app.dispatch_system_commands();
        app.update_player_options(dt, options_were_open);
        if !self.closed() {
            self.drawn = draw_data(&mut self.app);
        }
    }

    fn closed(&self) -> bool {
        let session = self.app.session.as_ref().unwrap();
        session.modal_stack.active_name().is_none()
    }

    fn slider(&self, id: &str) -> (String, [f32; 4]) {
        let rects = self.app.session.as_ref().unwrap().ui_focus_rects.as_ref();
        let rect = rects.unwrap().rects.iter().find(|r| r.id == id);
        match &rect
            .unwrap_or_else(|| panic!("{id} is exported"))
            .interaction
        {
            Some(NodeInteraction::Slider { slot, track, .. }) => (slot.clone(), *track),
            other => panic!("{id} exports {other:?}"),
        }
    }

    fn value(&self, id: &str) -> f32 {
        self.slot(&self.slider(id).0)
    }

    fn slot(&self, slot: &str) -> f32 {
        let session = self.app.session.as_ref().unwrap();
        let table = session.scripting.script_ctx.slot_table.borrow();
        match table.get(slot).and_then(|record| record.value.as_ref()) {
            Some(postretro_entities::SlotValue::Number(value)) => *value,
            other => panic!("{slot} holds {other:?}"),
        }
    }

    fn write_slot(&self, slot: &str, value: f32) {
        let session = self.app.session.as_ref().unwrap();
        session.scripting.script_ctx.system_commands.push(
            postretro_entities::reactions::system_commands::SystemReactionCommand::SetState {
                slot: slot.to_string(),
                value: serde_json::json!(value),
                dispatch_source: "test".to_string(),
                dispatch_values: Vec::new(),
            },
        );
    }

    /// The device pixel `fraction` along the slider's track.
    fn along(&self, id: &str, fraction: f64) -> PointerPos {
        let track = self.slider(id).1;
        PointerPos {
            x: f64::from(track[0]) + (f64::from(track[2]) - 1.0) * fraction,
            y: f64::from(track[1] + track[3] * 0.5),
        }
    }

    fn press(&mut self, pos: PointerPos) {
        self.app.cursor_pos = Some(pos);
        let session = self.app.session.as_mut().unwrap();
        session.ui_dispatch.press_pointer(Some(pos), true);
    }

    fn move_to(&mut self, pos: PointerPos) {
        self.app.cursor_pos = Some(pos);
        let session = self.app.session.as_mut().unwrap();
        session.ui_dispatch.move_pointer(pos);
    }

    fn release(&mut self) {
        let pos = self.app.cursor_pos;
        let session = self.app.session.as_mut().unwrap();
        session.ui_dispatch.release_pointer(pos);
    }

    fn click(&mut self, pos: PointerPos) {
        self.press(pos);
        self.release();
        self.settle();
    }

    /// Run the capture frame and the frame that reads it.
    fn settle(&mut self) {
        self.frame();
        self.frame();
    }

    /// Press `input` once, as its device binds it.
    fn tap(&mut self, input: PhysicalInput) {
        let session = self.app.session.as_mut().unwrap();
        let context = session.ui_nav_context();
        let intent = session.bindings.ui_nav().intent_for(input, context);
        let intent = intent.unwrap_or_else(|| panic!("{input:?} navigates"));
        self.nav(intent);
        // The input goes up again before it repeats.
        self.app.session.as_mut().unwrap().ui_focus.release_repeat();
    }

    fn nav(&mut self, intent: NavIntent) {
        let session = self.app.session.as_mut().unwrap();
        let payload = UiIntentPayload::Nav(intent);
        session.ui_dispatch.dispatch_event(Some(payload));
        self.settle();
    }

    fn save_to(&mut self, path: PathBuf) {
        self.app.session.as_mut().unwrap().settings_path = Some(path);
    }

    /// Every value one device's taps step through, from `min` to `max`.
    fn stepped(&mut self, id: &str, input: PhysicalInput, steps: usize) -> Vec<f32> {
        let min = self.along(id, 0.0);
        self.click(min);
        let mut values = vec![self.value(id)];
        for _ in 0..steps {
            self.tap(input);
            values.push(self.value(id));
        }
        values
    }

    fn assert_devices_agree(&mut self, id: &str, steps: usize, ends: [f32; 2]) {
        let keyboard = self.stepped(id, PhysicalInput::Key(KeyCode::ArrowRight), steps);
        let gamepad = self.stepped(
            id,
            PhysicalInput::GamepadButton(gilrs::Button::DPadRight),
            steps,
        );
        let clicked: Vec<f32> = (0..=steps)
            .map(|step| {
                let pos = self.along(id, step as f64 / steps as f64);
                self.click(pos);
                self.value(id)
            })
            .collect();
        let start = self.along(id, 0.0);
        self.press(start);
        let dragged: Vec<f32> = (0..=steps)
            .map(|step| {
                let pos = self.along(id, step as f64 / steps as f64);
                self.move_to(pos);
                self.settle();
                self.value(id)
            })
            .collect();
        self.release();
        self.settle();

        assert_eq!([keyboard[0], keyboard[steps]], ends);
        assert!(keyboard.is_sorted_by(|a, b| a < b), "{keyboard:?}");
        assert_eq!(gamepad, keyboard);
        assert_eq!(clicked, keyboard);
        assert_eq!(dragged, keyboard);
    }

    /// The drawn thumb of `id`'s slider.
    fn thumb(&self, id: &str) -> [f32; 4] {
        let track = self.slider(id).1;
        let on_track = |r: &&[f32; 4]| r[1] == track[1] && r[3] == track[3];
        let quads: Vec<[f32; 4]> = self.drawn.quads.instances.iter().map(|q| q.rect).collect();
        *quads.iter().rfind(on_track).expect("a thumb is drawn")
    }

    fn shows(&self, content: &str) -> bool {
        self.drawn.texts.iter().any(|text| text.content == content)
    }
}

#[test]
fn every_device_reaches_the_same_values_in_the_dev_options_menu() {
    Menu::dev_options().assert_devices_agree(MOUSE_SENSITIVITY, 19, [0.0005, 0.01]);
}

#[test]
fn every_device_reaches_the_same_values_in_the_accessibility_panel() {
    let mut menu = Menu::accessibility_panel();
    menu.assert_devices_agree(HOLD_TIMING, 8, [1.0, 3.0]);
    let options = &menu.app.session.as_ref().unwrap().player_options;
    assert_eq!(options.accessibility.hold_timing_scale, 3.0);
}

#[test]
fn a_click_lands_the_frame_after_capture_at_its_release_position() {
    let mut menu = Menu::dev_options();
    let before = menu.value(MOUSE_SENSITIVITY);
    menu.press(menu.along(MOUSE_SENSITIVITY, 0.0));
    menu.move_to(menu.along(MOUSE_SENSITIVITY, 0.5));
    menu.move_to(menu.along(MOUSE_SENSITIVITY, 1.0));
    menu.release();

    menu.frame();
    assert_eq!(menu.value(MOUSE_SENSITIVITY), before, "the capture frame");
    menu.frame();
    assert_eq!(menu.value(MOUSE_SENSITIVITY), 0.01);
}

// Regression: an arrow on a press's own frame stepped the slider focused before it.
#[test]
fn an_arrow_on_a_clicks_frame_steps_the_clicked_slider() {
    let mut menu = Menu::dev_options();
    menu.click(menu.along(MOUSE_SENSITIVITY, 9.0 / 19.0));
    let clicked = menu.value(MOUSE_SENSITIVITY);
    menu.nav(NavIntent::Down);
    menu.press(menu.along(MOUSE_SENSITIVITY, 9.0 / 19.0));
    menu.release();
    menu.nav(NavIntent::Right);
    let stepped = menu.value(MOUSE_SENSITIVITY) - clicked;
    assert!((stepped - 0.0005).abs() < 1e-7, "{stepped}");
    let focused = menu.app.ui_focused_id.as_deref();
    assert_eq!(focused, Some(MOUSE_SENSITIVITY));
}

#[test]
fn the_thumb_and_the_mapped_readout_follow_the_cursor() {
    let mut menu = Menu::dev_options();
    menu.press(menu.along(MOUSE_SENSITIVITY, 0.0));
    menu.settle();
    assert!(menu.shows("1%"), "the readout maps min to 1%");
    // Grid point 9 of 19.
    let cursor = menu.along(MOUSE_SENSITIVITY, 9.0 / 19.0);
    menu.move_to(cursor);
    menu.settle();
    let thumb = menu.thumb(MOUSE_SENSITIVITY);
    let centre = f64::from(thumb[0] + thumb[2] * 0.5);
    assert!(
        (centre - cursor.x).abs() <= 1.0,
        "{thumb:?} under {cursor:?}"
    );
    assert!((menu.value(MOUSE_SENSITIVITY) - 0.005).abs() < 1e-7);
    assert!(menu.shows("48%"), "1% + 9/19 of 99%");
}

#[test]
fn another_write_survives_a_still_pointer_and_yields_to_a_moving_one() {
    let mut menu = Menu::dev_options();
    let slot = menu.slider(MOUSE_SENSITIVITY).0;
    menu.press(menu.along(MOUSE_SENSITIVITY, 1.0));
    menu.settle();
    menu.write_slot(&slot, 0.002);
    menu.settle();
    assert_eq!(menu.value(MOUSE_SENSITIVITY), 0.002, "still pointer");

    menu.move_to(menu.along(MOUSE_SENSITIVITY, 0.0));
    menu.frame();
    menu.write_slot(&slot, 0.002);
    menu.frame();
    assert_eq!(menu.value(MOUSE_SENSITIVITY), 0.0005, "same-frame move");
}

#[test]
fn a_refused_drag_warns_once_and_the_next_drag_warns_again() {
    let slider = |bind: &str, max: f32| -> AnchoredTree {
        serde_json::from_value(serde_json::json!({
            "anchor": "topLeft", "offset": [0.0, 0.0], "captureMode": "capture",
            "root": {
                "kind": "slider", "id": "refused", "label": "Refused",
                "bind": {"slot": bind}, "min": 0.0, "max": max, "step": 0.1,
            },
        }))
        .unwrap()
    };
    // A readonly slot from a mod tree, which gets no engine routing, a slot nothing
    // declares, and one whose range `[0, 1]` ends short of the slider's.
    let cases = [
        (
            "accessibility.screenShakeScale",
            1.0,
            "rejected write to readonly slot",
        ),
        (
            "nobody.declares",
            1.0,
            "slider drag on `nobody.declares` failed",
        ),
        (
            VIEW_FEEL_SLOT,
            5.0,
            "slider drag on `options.viewFeelScale` stops at 1",
        ),
    ];
    for (slot, max, warning) in cases {
        let capture = LogCapture::start();
        let mut menu = Menu::with_tree("modSettings", slider(slot, max), ScopeTier::Mod);
        for _ in 0..2 {
            capture.clear();
            menu.press(menu.along("refused", 0.1));
            for step in 2..6 {
                menu.move_to(menu.along("refused", f64::from(step) * 0.1));
                menu.frame();
            }
            menu.release();
            menu.settle();
            capture.assert_logged_once(Level::Warn, warning);
            capture.assert_not_logged(Level::Warn, "clamped slot");
        }
        assert_eq!(menu.slot(VIEW_FEEL_SLOT), 1.0, "{slot}");
        let shake = menu.app.session.as_ref().unwrap();
        let shake = shake.player_options.accessibility.screen_shake_scale;
        assert_eq!(shake, 1.0);
    }
}

fn saved(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

#[test]
fn a_drag_that_pauses_saves_once_after_its_release() {
    let dir = tempfile::tempdir().unwrap();
    let cases = [
        (Menu::dev_options(), MOUSE_SENSITIVITY, "mouse_sensitivity"),
        (
            Menu::accessibility_panel(),
            HOLD_TIMING,
            "hold_timing_scale",
        ),
    ];
    for (mut menu, id, key) in cases {
        let path = dir.path().join(format!("{key}.toml"));
        menu.save_to(path.clone());
        menu.press(menu.along(id, 0.5));
        menu.settle();
        menu.frame_of(5.0);
        menu.move_to(menu.along(id, 1.0));
        menu.settle();
        menu.frame_of(5.0);
        assert!(
            !path.exists(),
            "{key}: nothing saves while the button is down"
        );

        menu.release();
        menu.frame();
        menu.frame_of(5.0);
        assert!(!path.exists(), "{key}: the window opens at the release");
        menu.frame_of(0.24);
        assert!(!path.exists(), "{key}: 240 ms after it");
        menu.frame_of(0.02);
        assert!(saved(&path).contains(key), "{key}: {}", saved(&path));

        std::fs::remove_file(&path).unwrap();
        menu.frame_of(5.0);
        assert!(!path.exists(), "{key}: one drag, one save");
    }
}

#[test]
fn closing_mid_drag_saves_the_last_value_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let cases = [
        (
            Menu::dev_options(),
            MOUSE_SENSITIVITY,
            "mouse_sensitivity = 0.01",
        ),
        (
            Menu::accessibility_panel(),
            HOLD_TIMING,
            "hold_timing_scale = 3.0",
        ),
    ];
    for (index, (mut menu, id, line)) in cases.into_iter().enumerate() {
        let path = dir.path().join(format!("{index}.toml"));
        menu.save_to(path.clone());
        menu.press(menu.along(id, 0.5));
        menu.settle();
        // The last move and Escape arrive on one frame.
        menu.move_to(menu.along(id, 1.0));
        menu.nav(NavIntent::Cancel);
        assert!(menu.closed());
        assert!(saved(&path).contains(line), "{line}: {}", saved(&path));
    }
}

#[test]
fn a_drag_does_not_survive_a_frame_that_drops_ui_input() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let mut menu = Menu::dev_options();
    menu.save_to(path.clone());
    menu.press(menu.along(MOUSE_SENSITIVITY, 0.0));
    menu.settle();
    // Loading frames: the release is among what they drop, and they run no
    // focus step.
    menu.release();
    menu.app.drop_ui_input_on_non_ui_frame();
    menu.app.update_player_options(0.3, true);
    assert!(path.exists(), "the drag no longer holds the save");
    menu.move_to(menu.along(MOUSE_SENSITIVITY, 1.0));
    menu.settle();
    assert_eq!(menu.value(MOUSE_SENSITIVITY), 0.0005);
}

/// The panel's sliders draw the range and grid the engine writes on, or a drag
/// would land away from the cursor.
#[test]
fn every_panel_slider_shares_its_fields_range_and_step() {
    fn sliders<'a>(widget: &'a Widget, out: &mut Vec<&'a postretro_ui::descriptor::SliderWidget>) {
        match widget {
            Widget::Slider(slider) => out.push(slider),
            Widget::VStack(stack) | Widget::HStack(stack) => {
                stack.children.iter().for_each(|child| sliders(child, out));
            }
            Widget::Grid(grid) => grid.children.iter().for_each(|child| sliders(child, out)),
            _ => {}
        }
    }
    let panel = build_accessibility_panel_descriptor();
    let mut found = Vec::new();
    sliders(&panel.root, &mut found);
    assert!(!found.is_empty());
    for slider in found {
        let field = slider.bind.source.slot().unwrap();
        let field = field.strip_prefix("accessibility.").unwrap();
        assert_eq!(
            crate::options::numeric_field_range_and_step(field),
            Some(((slider.min, slider.max), slider.step)),
            "{field}"
        );
    }
}
