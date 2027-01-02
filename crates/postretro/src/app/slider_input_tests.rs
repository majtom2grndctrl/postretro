// Slider value steps through the shared focus step, the command drain and the
// drawn slider, on frames where nothing else is queued.
// See: context/lib/ui.md §4

use postretro_entities::SlotValue;
use postretro_ui::descriptor::AnchoredTree;
use postretro_ui::modal_stack::ScopeTier;
use postretro_ui::theme::UiTheme;
use postretro_ui::tree::{FocusRectOwner, ImageSizes, UiTree};
use serde_json::json;

use crate::input::{NavIntent, SliderSet, SliderWrite, UiIntent, UiIntentPayload};
use crate::{App, LevelRequest};

use crate::startup::lifecycle::tests::test_app;

const DEVICE: [u32; 2] = [1280, 720];
const MENU: &str = "sliderMenu";
const SLOT: &str = "options.viewFeelScale";

/// What the player sees of the slider.
#[derive(Debug, PartialEq)]
struct Drawn {
    readout: String,
    thumb_x: f32,
}

/// A pushed mod menu holding one slider, drawn and focused through one retained
/// tree across frames, as the renderer holds it.
struct QuietMenu {
    app: App,
    ui: UiTree,
}

impl QuietMenu {
    fn open() -> Self {
        let descriptor: AnchoredTree = serde_json::from_value(json!({
            "anchor": "topLeft", "offset": [0.0, 0.0], "captureMode": "capture",
            "root": {
                "kind": "slider", "id": "viewFeel", "label": "View feel",
                "bind": {"slot": SLOT}, "min": 0.0, "max": 1.0, "step": 0.1,
                "valueDisplay": {"min": 0.0, "max": 100.0, "suffix": "%", "decimalPlaces": 0},
                "capturesNav": ["nav.left", "nav.right"],
            },
        }))
        .expect("the slider menu parses");
        let ui = UiTree::from_descriptor(&descriptor, &UiTheme::engine_default());
        let mut app = test_app();
        let stack = &mut app.session.as_mut().unwrap().modal_stack;
        stack
            .registry_mut()
            .register(MENU, descriptor, ScopeTier::Mod, false);
        stack.push_named(MENU, None);
        app.update_player_options(0.0, false);
        Self { app, ui }
    }

    /// Draw the menu from this frame's slots and export its focus rects for the
    /// next one.
    fn draw(&mut self) -> Drawn {
        let session = self.app.session.as_mut().unwrap();
        let snapshot = App::build_ui_read_snapshot(
            &session.modal_stack,
            &mut session.presentation_cells,
            &session.scripting.script_ctx.slot_table.borrow(),
            None,
            0.0,
            session.ui_input_mode,
            self.app.ui_focused_id.clone(),
            false,
            None,
            None,
        );
        let top = snapshot.trees.last().expect("the menu is open");
        assert_eq!(top.name, MENU);
        let data = self.ui.build_draw_data_retained(
            DEVICE,
            &mut session.font_system,
            &ImageSizes::new(),
            &snapshot.slot_values,
            &snapshot.cell_values,
            0.0,
        );
        let mut rects = self.ui.export_focus_rects(
            &top.descriptor,
            DEVICE,
            &snapshot.slot_values,
            &snapshot.cell_values,
        );
        rects.owner = Some(FocusRectOwner {
            name: top.name.clone(),
            tier: top.tier,
        });
        session.ui_focus_rects = Some(rects);
        let [_track, _fill, thumb] = data.quads.instances.as_slice() else {
            panic!("track, fill and thumb, got {}", data.quads.instances.len());
        };
        let [readout] = data.texts.as_slice() else {
            panic!("one readout, got {}", data.texts.len());
        };
        Drawn {
            readout: readout.content.clone(),
            thumb_x: thumb.rect[0],
        }
    }

    /// One frame: focus step, command drain, options update, draw. Nothing but
    /// the slider has work, so the command queue is empty around the drain.
    fn quiet_frame(&mut self, nav: Option<NavIntent>, dt: f32) -> Drawn {
        let intents: Vec<UiIntent> = nav
            .map(|nav| UiIntent {
                seq: 0,
                payload: UiIntentPayload::Nav(nav),
            })
            .into_iter()
            .collect();
        let result = self.app.run_ui_focus_step(&intents, false, "unused", dt);
        assert_eq!(result.focused.as_deref(), Some("viewFeel"));
        assert!(result.activations.is_empty() && !result.cancelled);
        self.assert_no_commands();
        self.app.dispatch_system_commands();
        self.assert_no_commands();
        self.app.update_player_options(dt, false);
        self.draw()
    }

    fn assert_no_commands(&self) {
        let session = self.app.session.as_ref().unwrap();
        assert!(session.scripting.script_ctx.system_commands.is_empty());
    }

    fn slot(&self) -> f32 {
        let session = self.app.session.as_ref().unwrap();
        let table = session.scripting.script_ctx.slot_table.borrow();
        match table.get(SLOT).and_then(|record| record.value.as_ref()) {
            Some(SlotValue::Number(value)) => *value,
            other => panic!("{SLOT} holds {other:?}"),
        }
    }
}

// Regression: a step waited for some other command to run the drain, so an
// arrow press on a quiet menu showed nothing until the player changed tabs.
#[test]
fn an_arrow_press_on_a_quiet_menu_moves_the_value_the_readout_and_the_thumb() {
    let mut menu = QuietMenu::open();
    menu.draw();
    let before = menu.quiet_frame(None, 0.016);
    assert_eq!(before.readout, "View feel: 100%");

    let after = menu.quiet_frame(Some(NavIntent::Left), 0.016);

    assert!((menu.slot() - 0.9).abs() < 1e-6, "{}", menu.slot());
    assert_eq!(after.readout, "View feel: 90%");
    assert!(
        after.thumb_x < before.thumb_x,
        "{before:?} then {after:?}: the thumb moves left"
    );
}

// Regression: a held arrow's repeat steps waited the same way.
#[test]
fn a_held_arrow_on_a_quiet_menu_steps_again_on_each_repeat() {
    let mut menu = QuietMenu::open();
    menu.draw();
    menu.quiet_frame(None, 0.016);
    let pressed = menu.quiet_frame(Some(NavIntent::Left), 0.016);

    // Past the 400 ms default delay: one repeat step.
    let repeated = menu.quiet_frame(None, 0.41);

    assert!((menu.slot() - 0.8).abs() < 1e-6, "{}", menu.slot());
    assert_eq!(repeated.readout, "View feel: 80%");
    assert!(
        repeated.thumb_x < pressed.thumb_x,
        "{pressed:?} then {repeated:?}: the thumb moves left"
    );
}

#[test]
fn a_settled_menu_frame_leaves_the_slider_as_drawn() {
    let mut menu = QuietMenu::open();
    menu.draw();
    menu.quiet_frame(None, 0.016);
    let stepped = menu.quiet_frame(Some(NavIntent::Left), 0.0);
    menu.app.session.as_mut().unwrap().ui_focus.release_repeat();

    assert_eq!(menu.quiet_frame(None, 0.016), stepped);
    assert!((menu.slot() - 0.9).abs() < 1e-6, "a step applies once");
}

// A session end returns before the drain, so a slider write queued that frame
// is still waiting when the store changes hands. Only the player's own
// options survive it.
#[test]
fn leaving_a_level_keeps_only_slider_writes_to_player_options() {
    type Leave = fn(&mut App);
    let leave: [Leave; 2] = [
        |app| {
            app.enqueue_level_request(LevelRequest::Unload);
            app.drain_level_requests();
        },
        App::discard_pending_system_commands,
    ];
    for leave in leave {
        let mut app = test_app();
        let write = |slot: &str| {
            SliderWrite::Set(SliderSet {
                drag: 1,
                id: "scale".to_string(),
                slot: slot.to_string(),
                owner: None,
                value: 0.5,
            })
        };
        let kept = write("options.viewFeelScale");
        let session = app.session.as_mut().unwrap();
        session.pending_slider_writes = vec![write("run.difficulty"), kept.clone()];
        leave(&mut app);
        let session = app.session.as_ref().unwrap();
        assert_eq!(session.pending_slider_writes, [kept]);
    }
}
