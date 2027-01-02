// A `--play-input` timeline over whole Running frames: the commands its ticks
// get, its count across levels, and the player's own input while it plays.
// See: context/lib/testing_guide.md · context/lib/development_guide.md §6.4

use std::cell::Cell;

use postretro_entities::{EntityId, Transform};
use postretro_test_log_capture::LogCapture;
use serde_json::{Value, json};
use winit::event::{DeviceId, ElementState, MouseButton, WindowEvent};
use winit::keyboard::KeyCode;

use super::fixed_ticks::build_tick_command;
use super::offscreen_frame::OffscreenFrame;
use super::tapped_triggers_tests::{armed, charged_blade};
use crate::App;
use crate::input::{ActionSnapshot, ActivationInputCapture};
use crate::play_input::tests::launch_with;
use crate::scripted_input::{CommandEntry, CommandTick, HeldTriggers};
use crate::sim_intents::SimIntents;
use crate::startup::{LevelSource, LoopExit};

#[derive(Default)]
struct Exit(Cell<bool>);

impl LoopExit for Exit {
    fn exit(&self) {
        self.0.set(true);
    }
}

fn player() -> App {
    armed(charged_blade(), Some(charged_blade())).0
}

/// One Running frame that owes `ticks`.
fn frame(app: &mut App, ticks: u32) {
    OffscreenFrame::owing(app, ticks).play(app, &Exit::default());
}

fn walk(ticks: u32, commands: Value) -> Value {
    json!({ "ticks": ticks, "commands": commands })
}

fn pawn(app: &App) -> (EntityId, Transform) {
    let session = app.session.as_ref().unwrap();
    let registry = session.scripting.script_ctx.registry.borrow();
    let pawn = crate::followed_player_pawn(&registry).expect("a player");
    (pawn, *registry.get_component::<Transform>(pawn).unwrap())
}

/// How far the player gets along each axis over `ticks`, two a frame.
fn moved(app: &mut App, ticks: u32) -> glam::Vec3 {
    let from = pawn(app).1.position;
    for _ in 0..ticks / 2 {
        frame(app, 2);
    }
    pawn(app).1.position - from
}

#[test]
fn a_timeline_gives_each_tick_the_command_a_headless_run_gives_it() {
    let commands = json!([
        { "tick": 1, "fire": true, "aim": { "yaw_deg": 90.0, "pitch_deg": -10.0 } },
        { "tick": 3, "movement": { "wish_dir": [-1.0, 0.5], "running": true, "jump_pressed": true } },
        { "tick": 4, "use": true, "select_slot": 2, "reload": true, "alt_fire": true },
        { "tick": 6, "quick_melee": true, "movement": { "dash_pressed": true, "crouch_intent": true } },
    ]);
    let entries: Vec<CommandEntry> = serde_json::from_value(commands.clone()).unwrap();

    let mut app = player();
    launch_with(&mut app, walk(8, commands));
    app.play_input_begin_frame();
    let ctx = app.session.as_ref().unwrap().scripting.script_ctx.clone();
    let neutral = ActionSnapshot::with_button_states(&[]);
    let (mut triggers, mut activation) = <(HeldTriggers, ActivationInputCapture)>::default();
    for tick in 0..8 {
        // Two ticks a frame: a press on a frame's second tick is still a press.
        let held = SimIntents::default();
        let windowed = build_tick_command(&mut app, &ctx, &neutral, held, tick % 2, 1.0 / 60.0);
        let look = match tick {
            0 => (0.0, 0.0),
            _ => ((-10.0_f32).to_radians(), 90.0_f32.to_radians()),
        };
        activation.set_active(None);
        let headless =
            CommandTick::at(&entries, tick, &mut triggers).sim_command(look, tick, &mut activation);
        assert_eq!(
            format!("{:?}", windowed.command),
            format!("{headless:?}"),
            "tick {tick}"
        );
        let uses = windowed.presses.use_pressed.len();
        assert_eq!(uses, usize::from(tick == 4), "tick {tick}");
    }
}

#[test]
fn ticks_count_on_across_a_level_change() {
    let mut app = player();
    app.active_level_source = Some(LevelSource::Catalog("first".to_string()));
    let strafe = json!([
        { "tick": 0, "movement": { "wish_dir": [0.0, 1.0] } },
        { "tick": 40, "movement": { "wish_dir": [1.0, 0.0] } },
    ]);
    launch_with(&mut app, walk(80, strafe));
    let logs = LogCapture::start();
    let forward = moved(&mut app, 30);
    assert!(forward.z < 0.0 && forward.x == 0.0, "{forward}");

    app.unload_level();
    let mut next = player();
    let entered = next.session.take().unwrap().scripting.script_ctx.registry;
    let registry = &app.session.as_ref().unwrap().scripting.script_ctx.registry;
    registry.swap(&entered);
    app.collision_world = next.collision_world;
    app.active_level_source = Some(LevelSource::Catalog("second".to_string()));

    let forward = moved(&mut app, 10);
    assert!(forward.z < 0.0 && forward.x == 0.0, "{forward}");
    let right = moved(&mut app, 30);
    assert!(right.x > 0.0, "{right}");

    let said: Vec<String> = logs
        .records()
        .into_iter()
        .map(|record| record.message)
        .filter(|message| message.starts_with("[Play]"))
        .collect();
    assert_eq!(said.len(), 3, "{said:#?}");
    assert!(said[0].contains("walk.json starts in first"), "{said:#?}");
    assert!(
        said[1].contains("tick 0, pass 1 of 1: first, feet ("),
        "{said:#?}"
    );
    assert!(
        said[2].contains("tick 60, pass 1 of 1: second, feet ("),
        "{said:#?}"
    );
}

/// The player holds forward and the trigger down, and turns the mouse.
fn hold_everything(app: &mut App) {
    let input = &mut app.session.as_mut().unwrap().input_system;
    input.handle_keyboard_event(KeyCode::KeyW, true);
    input.handle_mouse_button(MouseButton::Left, true);
    input.handle_mouse_delta(400.0, 0.0);
}

#[test]
fn the_players_own_input_does_nothing_while_a_timeline_plays() {
    let mut app = player();
    hold_everything(&mut app);
    let own = moved(&mut app, 2);
    assert!(own.length() > 0.0 && app.camera.yaw != 0.0, "{own}");

    // Held down as the timeline takes over, and pressed again while it plays.
    let mut app = player();
    let idle = json!({ "ticks": 4, "hold": true, "commands": [] });
    launch_with(&mut app, idle);
    app.pending_menu_toggle = true;
    for _ in 0..2 {
        hold_everything(&mut app);
        assert_eq!(moved(&mut app, 2), glam::Vec3::ZERO);
        assert_eq!(app.camera.yaw, 0.0);
        let session = app.session.as_ref().unwrap();
        assert!(session.modal_stack.is_empty(), "the pause menu stays shut");
    }

    // `hold` gives the player back a window in which nothing is held down.
    assert_eq!(moved(&mut app, 2), glam::Vec3::ZERO);
    hold_everything(&mut app);
    assert!(moved(&mut app, 2).length() > 0.0);
}

#[test]
fn a_playing_timeline_ignores_the_windows_input_and_focus() {
    let device_id = DeviceId::dummy();
    let click = WindowEvent::MouseInput {
        device_id,
        state: ElementState::Pressed,
        button: MouseButton::Left,
    };
    let mut app = player();
    launch_with(&mut app, walk(2, json!([])));
    assert!(!app.play_input.ignores(&click), "not in play yet");
    frame(&mut app, 1);
    for event in [
        click,
        WindowEvent::Focused(false),
        WindowEvent::Focused(true),
    ] {
        assert!(app.play_input.ignores(&event), "{event:?}");
    }
    for event in [WindowEvent::CloseRequested, WindowEvent::RedrawRequested] {
        assert!(!app.play_input.ignores(&event), "{event:?}");
    }
}

#[test]
fn a_run_exits_well_after_its_last_pass_and_badly_before_it() {
    let mut app = player();
    let twice = json!({ "ticks": 3, "repeat": 2, "commands": [
        { "tick": 0, "aim": { "yaw_deg": 0.0, "pitch_deg": 0.0 } },
        { "tick": 2, "aim": { "yaw_deg": 90.0, "pitch_deg": 0.0 } },
    ] });
    launch_with(&mut app, twice.clone());
    frame(&mut app, 3);
    let exit = Exit::default();
    assert!(app.camera.yaw > 1.0);
    frame(&mut app, 1);
    assert_eq!(app.camera.yaw, 0.0, "the second pass starts over");
    assert!(!app.play_input_take_exit(&exit) && !exit.0.get());
    frame(&mut app, 5);
    assert!(app.play_input_take_exit(&exit) && exit.0.get());
    app.play_input_session_exits();
    assert!(app.exit_result.is_ok());

    let mut app = player();
    launch_with(&mut app, twice);
    frame(&mut app, 4);
    app.play_input_session_exits();
    let reason = app.exit_result.unwrap_err().to_string();
    assert!(
        reason.contains("walk.json cut short: 4 of 6 ticks"),
        "{reason}"
    );
}
