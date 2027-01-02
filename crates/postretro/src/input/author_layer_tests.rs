use log::Level;
use postretro_scripting_core::runtime::{ModInputBinding, ModInputBlock, ModInputCommand};
use postretro_test_log_capture::LogCapture;
use winit::keyboard::KeyCode;

use super::binding_state::{BindingSources, BindingState};
use super::binding_table::{EffectiveTable, PlayerLayer};
use super::commands::Command;
use super::input_names::DeviceClass;
use super::relevance::{Relevance, RelevanceFacts};
use super::types::{Action, ActivatorKind, ButtonState, PhysicalInput};
use super::{InputSystem, author_layer_from_block, default_bindings};

const KBM: DeviceClass = DeviceClass::KeyboardMouse;
const PAD: DeviceClass = DeviceClass::Gamepad;

pub(super) fn bind(input: &str) -> ModInputBinding {
    ModInputBinding {
        input: input.to_string(),
        activator: None,
        threshold: None,
    }
}

pub(super) fn bind_with(input: &str, activator: &str, threshold: Option<f64>) -> ModInputBinding {
    ModInputBinding {
        input: input.to_string(),
        activator: Some(activator.to_string()),
        threshold,
    }
}

pub(super) fn command(
    id: &str,
    keyboard_mouse: Option<Vec<ModInputBinding>>,
    gamepad: Option<Vec<ModInputBinding>>,
) -> ModInputCommand {
    ModInputCommand {
        id: id.to_string(),
        keyboard_mouse,
        gamepad,
        ..ModInputCommand::default()
    }
}

/// A block of `commands` at list positions 1, 2, 3, …
pub(super) fn block(commands: Vec<ModInputCommand>) -> ModInputBlock {
    ModInputBlock {
        commands: commands
            .into_iter()
            .enumerate()
            .map(|(index, command)| ModInputCommand {
                position: index + 1,
                ..command
            })
            .collect(),
        ..ModInputBlock::default()
    }
}

fn all_facts() -> RelevanceFacts {
    RelevanceFacts {
        quick_melee: false,
        dash: true,
        crouch: true,
        magazine: true,
        secondary: true,
        assistable: true,
        weapon_pickup: true,
        attack_modes: 0,
    }
}

fn table_for(block: &ModInputBlock) -> EffectiveTable {
    EffectiveTable::build(
        &author_layer_from_block(Some(block)),
        &PlayerLayer::default(),
        all_facts(),
        false,
    )
}

fn key(code: KeyCode) -> PhysicalInput {
    PhysicalInput::Key(code)
}

fn pad(button: gilrs::Button) -> PhysicalInput {
    PhysicalInput::GamepadButton(button)
}

// --- An author block rebinds one command onto another's key ---

#[test]
fn shift_dash_with_an_empty_sprint_keyboard_list_drives_dash_and_never_runs() {
    let table = table_for(&block(vec![
        command(
            "dash",
            Some(vec![bind_with("ShiftLeft", "tap", Some(0.2))]),
            None,
        ),
        command("sprint", Some(vec![]), None),
    ]));
    let mut sys = InputSystem::new(table.gameplay_bindings());
    sys.handle_keyboard_event_at(KeyCode::ShiftLeft, true, 0.0);
    sys.handle_keyboard_event_at(KeyCode::ShiftLeft, false, 0.05);
    assert_eq!(
        sys.snapshot_at(0.06).button(Action::Dash),
        ButtonState::Pressed
    );
    sys.handle_keyboard_event_at(KeyCode::KeyF, true, 0.1);
    let held = sys.snapshot_at(0.11);
    assert!(!held.button(Action::Dash).is_active(), "F drives nothing");
    sys.handle_keyboard_event_at(KeyCode::ShiftLeft, true, 0.2);
    assert!(!sys.snapshot_at(1.0).button(Action::Sprint).is_active());
}

// --- Accepted activators per command ---

#[test]
fn each_command_accepts_its_activators_and_diagnoses_the_rest() {
    let capture = LogCapture::start();
    let table = table_for(&block(vec![
        command("shoot", Some(vec![bind_with("KeyT", "tap", None)]), None),
        command(
            "alt_fire",
            Some(vec![bind_with("KeyY", "press", None)]),
            None,
        ),
        command("sprint", Some(vec![bind_with("KeyU", "hold", None)]), None),
        command("crouch", Some(vec![bind_with("KeyI", "tap", None)]), None),
    ]));
    capture.assert_logged_once(Level::Warn, "`shoot` does not accept the `tap` activator");
    capture.assert_logged_once(Level::Warn, "`crouch` does not accept the `tap` activator");
    capture.assert_not_logged(Level::Warn, "`alt_fire` does not accept");
    capture.assert_not_logged(Level::Warn, "`sprint` does not accept");
    // A diagnosed entry falls back for that command and device class only.
    assert_eq!(
        table.inputs(Command::Shoot, KBM),
        vec![PhysicalInput::MouseButton(winit::event::MouseButton::Left)]
    );
    assert_eq!(
        table.inputs(Command::Shoot, PAD),
        vec![pad(gilrs::Button::RightTrigger2)]
    );
    assert_eq!(
        table.inputs(Command::AltFire, KBM),
        vec![key(KeyCode::KeyY)]
    );
    let sprint = table
        .entries()
        .iter()
        .find(|e| e.command == Command::Sprint && e.class == KBM)
        .unwrap();
    assert_eq!(sprint.input, key(KeyCode::KeyU));
    assert_eq!(sprint.activator.kind, ActivatorKind::Hold);
    assert_eq!(table.inputs(Command::Crouch, KBM), vec![key(KeyCode::KeyC)]);
}

// --- The guard over author defaults ---

#[test]
fn defaults_that_unbind_a_guarded_command_are_diagnosed_and_fall_back() {
    let capture = LogCapture::start();
    let table = table_for(&block(vec![command("nav_cancel", None, Some(vec![]))]));
    capture.assert_logged_once(Level::Warn, "leaves `nav_cancel` unbound on gamepad");
    assert_eq!(
        table.inputs(Command::NavCancel, PAD),
        vec![pad(gilrs::Button::East)]
    );

    capture.clear();
    let table = table_for(&block(vec![command(
        "nav_confirm",
        None,
        Some(vec![bind("north")]),
    )]));
    capture.assert_not_logged(Level::Warn, "unbound on");
    assert_eq!(
        table.inputs(Command::NavConfirm, PAD),
        vec![pad(gilrs::Button::North)]
    );
    assert!(table.guard_violations().is_empty());
}

// Regression: an author `use` on `start` beat menu's engine default, and the
// guard diagnosis had no menu entry to remove, so the pad could not pause.
#[test]
fn an_author_binding_on_menus_default_input_is_unbound_there_and_menu_keeps_it() {
    let capture = LogCapture::start();
    let table = table_for(&block(vec![command(
        "use",
        Some(vec![bind("Escape"), bind("KeyE")]),
        Some(vec![bind("start"), bind("west")]),
    )]));
    capture.assert_logged_once(
        Level::Warn,
        "`use` on `start` would leave `nav_menu` unbound on gamepad; `use` is unbound there",
    );
    capture.assert_logged_once(
        Level::Warn,
        "`use` on `Escape` would leave `nav_menu` unbound on keyboardMouse",
    );
    assert_eq!(
        table.inputs(Command::NavMenu, PAD),
        vec![pad(gilrs::Button::Start)]
    );
    assert_eq!(
        table.inputs(Command::NavMenu, KBM),
        vec![key(KeyCode::Escape)]
    );
    assert_eq!(
        table.inputs(Command::Use, PAD),
        vec![pad(gilrs::Button::West)],
        "use keeps its other binding"
    );
    assert_eq!(table.inputs(Command::Use, KBM), vec![key(KeyCode::KeyE)]);
    assert!(table.guard_violations().is_empty());
}

#[test]
fn an_author_cancel_on_escape_shares_menus_key_with_the_swap_off_and_on() {
    // The swap exchanges gamepad confirm and cancel only, so keyboard cancel
    // stays cancel, and menu and cancel may share a key.
    let capture = LogCapture::start();
    let layer = author_layer_from_block(Some(&block(vec![command(
        "nav_cancel",
        Some(vec![bind("Escape")]),
        None,
    )])));
    capture.assert_not_logged(Level::Warn, "would leave");
    capture.assert_not_logged(Level::Warn, "using the engine default");
    for swap in [false, true] {
        let table = EffectiveTable::build(&layer, &PlayerLayer::default(), all_facts(), swap);
        assert_eq!(
            table.inputs(Command::NavCancel, KBM),
            vec![key(KeyCode::Escape)]
        );
        assert_eq!(
            table.inputs(Command::NavMenu, KBM),
            vec![key(KeyCode::Escape)]
        );
    }
}

// Regression: validation ran with the swap off only, where cancel on `start`
// shares menu's button; with the swap on that binding drives confirm, which
// took `start` from menu, and the pad could not pause.
#[test]
fn an_author_cancel_on_start_is_unbound_there_because_the_swap_makes_it_confirm() {
    let capture = LogCapture::start();
    let layer = author_layer_from_block(Some(&block(vec![command(
        "nav_cancel",
        None,
        Some(vec![bind("north"), bind("start")]),
    )])));
    capture.assert_logged_once(
        Level::Warn,
        "`nav_cancel` on `start` would leave `nav_menu` unbound on gamepad with the \
         confirm/cancel swap on; `nav_cancel` is unbound there",
    );
    for swap in [false, true] {
        let table = EffectiveTable::build(&layer, &PlayerLayer::default(), all_facts(), swap);
        assert_eq!(
            table.inputs(Command::NavMenu, PAD),
            vec![pad(gilrs::Button::Start)],
            "swap {swap}"
        );
        // Cancel's row keeps `north`; with the swap on it drives confirm.
        let shown = if swap {
            Command::NavConfirm
        } else {
            Command::NavCancel
        };
        assert_eq!(
            table.inputs(shown, PAD),
            vec![pad(gilrs::Button::North)],
            "swap {swap}"
        );
        assert!(table.guard_violations().is_empty(), "swap {swap}");
    }
}

#[test]
fn a_gameplay_binding_on_menus_input_is_unbound_there_with_the_swap_on_too() {
    let layer = author_layer_from_block(Some(&block(vec![command(
        "use",
        Some(vec![bind("Escape"), bind("KeyE")]),
        Some(vec![bind("start"), bind("west")]),
    )])));
    let table = EffectiveTable::build(&layer, &PlayerLayer::default(), all_facts(), true);
    assert_eq!(
        table.inputs(Command::NavMenu, PAD),
        vec![pad(gilrs::Button::Start)]
    );
    assert_eq!(
        table.inputs(Command::NavMenu, KBM),
        vec![key(KeyCode::Escape)]
    );
    assert_eq!(
        table.inputs(Command::Use, PAD),
        vec![pad(gilrs::Button::West)]
    );
    assert_eq!(table.inputs(Command::Use, KBM), vec![key(KeyCode::KeyE)]);
    assert!(table.guard_violations().is_empty());
}

#[test]
fn a_guarded_entry_that_takes_menus_input_falls_back_once_it_is_emptied() {
    // Confirm on Start takes menu's only pad input. Start is dropped from
    // confirm, which leaves confirm's entry empty, so it falls back too. The
    // swap-on pass may see the empty entry first (it drives cancel there); the
    // warning names the entry either way.
    let capture = LogCapture::start();
    let table = table_for(&block(vec![command(
        "nav_confirm",
        None,
        Some(vec![bind("start")]),
    )]));
    capture.assert_logged_once(
        Level::Warn,
        "`nav_confirm` on `start` would leave `nav_menu`",
    );
    capture.assert_logged_once(Level::Warn, "leaves `nav_confirm` unbound on gamepad");
    assert_eq!(
        table.inputs(Command::NavMenu, PAD),
        vec![pad(gilrs::Button::Start)]
    );
    assert_eq!(
        table.inputs(Command::NavConfirm, PAD),
        vec![pad(gilrs::Button::South)]
    );
    assert!(table.guard_violations().is_empty());
}

// --- Unknown inputs and command IDs ---

#[test]
fn an_unknown_input_falls_back_for_that_entry_alone_and_unknown_commands_are_ignored() {
    let capture = LogCapture::start();
    let table = table_for(&block(vec![
        command(
            "dash",
            Some(vec![bind("KeyNope")]),
            Some(vec![bind("west")]),
        ),
        command("sprint", Some(vec![bind_with("KeyV", "hold", None)]), None),
        command("grapple", Some(vec![bind("KeyB")]), None),
        command("postretro.dev.dash", Some(vec![bind("KeyN")]), None),
    ]));
    capture.assert_logged_once(
        Level::Warn,
        "`dash` on keyboardMouse: `KeyNope` is not a known input",
    );
    capture.assert_logged_once(Level::Warn, "`grapple` is an unknown command");
    capture.assert_logged_once(Level::Warn, "`postretro.dev.dash` is an unknown command");
    assert_eq!(table.inputs(Command::Dash, KBM), vec![key(KeyCode::KeyF)]);
    assert_eq!(
        table.inputs(Command::Dash, PAD),
        vec![pad(gilrs::Button::West)]
    );
    assert_eq!(table.inputs(Command::Sprint, KBM), vec![key(KeyCode::KeyV)]);
    assert!(table.inputs(Command::Jump, KBM) == vec![key(KeyCode::Space)]);
}

// --- Fallbacks and conflicts between entries ---

#[test]
fn a_fallback_that_would_collide_unbinds_and_the_later_conflicting_entry_loses() {
    let capture = LogCapture::start();
    let table = table_for(&block(vec![
        command(
            "dash",
            Some(vec![bind_with("ShiftLeft", "tap", None)]),
            None,
        ),
        command("sprint", Some(vec![bind("ShiftLeftt")]), None),
    ]));
    capture.assert_logged_once(Level::Warn, "`sprint` on keyboardMouse: `ShiftLeftt`");
    capture.assert_logged_once(
        Level::Warn,
        "`sprint` on `ShiftLeft` conflicts with `dash`; `sprint` is unbound there",
    );
    assert!(table.inputs(Command::Sprint, KBM).is_empty());

    capture.clear();
    let table = table_for(&block(vec![
        command("reload", Some(vec![bind("KeyV")]), None),
        command("use", Some(vec![bind("KeyV")]), None),
    ]));
    capture.assert_logged_once(Level::Warn, "`use` on `KeyV` conflicts with `reload`");
    assert_eq!(table.inputs(Command::Reload, KBM), vec![key(KeyCode::KeyV)]);
    assert!(table.inputs(Command::Use, KBM).is_empty());
}

// --- Device classes left out or emptied ---

#[test]
fn a_keyboard_only_entry_keeps_gamepad_defaults_and_an_empty_gamepad_list_unbinds() {
    let table = table_for(&block(vec![command(
        "jump",
        Some(vec![bind("KeyJ")]),
        None,
    )]));
    assert_eq!(
        table.inputs(Command::Jump, PAD),
        vec![pad(gilrs::Button::South)]
    );
    let table = table_for(&block(vec![command(
        "jump",
        Some(vec![bind("KeyJ")]),
        Some(vec![]),
    )]));
    assert!(table.inputs(Command::Jump, PAD).is_empty());
}

// --- `show` on UI commands ---

#[test]
fn hiding_nav_confirm_is_diagnosed_and_it_stays_bound_and_listed() {
    let capture = LogCapture::start();
    let mut confirm = command("nav_confirm", None, None);
    confirm.show = Some(false);
    let table = table_for(&block(vec![confirm]));
    capture.assert_logged_once(Level::Warn, "`nav_confirm` cannot be shown or hidden");
    assert_eq!(table.relevance(Command::NavConfirm), Relevance::Relevant);
    assert!(!table.inputs(Command::NavConfirm, PAD).is_empty());
}

// --- Inputs that cannot drive the command ---

#[test]
fn a_key_on_an_analog_command_or_an_axis_on_a_digital_one_is_diagnosed() {
    let capture = LogCapture::start();
    let table = table_for(&block(vec![
        command("look_x", Some(vec![bind("KeyL")]), None),
        command("jump", None, Some(vec![bind("left_stick_y")])),
    ]));
    capture.assert_logged_once(Level::Warn, "`KeyL` cannot drive `look_x` on keyboardMouse");
    capture.assert_logged_once(Level::Warn, "`left_stick_y` cannot drive `jump` on gamepad");
    assert_eq!(
        table.inputs(Command::LookX, KBM),
        vec![PhysicalInput::MouseAxisX]
    );
    assert_eq!(
        table.inputs(Command::Jump, PAD),
        vec![pad(gilrs::Button::South)]
    );
}

#[test]
fn a_tap_max_past_the_hold_min_on_one_input_is_diagnosed() {
    let capture = LogCapture::start();
    let table = table_for(&block(vec![
        command(
            "dash",
            Some(vec![bind_with("ShiftLeft", "tap", Some(0.4))]),
            None,
        ),
        command(
            "sprint",
            Some(vec![bind_with("ShiftLeft", "hold", Some(0.3))]),
            None,
        ),
    ]));
    capture.assert_logged_once(
        Level::Warn,
        "`dash` on keyboardMouse taps `ShiftLeft` for up to 0.4s",
    );
    assert_eq!(table.inputs(Command::Dash, KBM), vec![key(KeyCode::KeyF)]);
}

#[test]
fn a_non_positive_threshold_or_an_unknown_activator_falls_back() {
    let capture = LogCapture::start();
    let table = table_for(&block(vec![
        command(
            "dash",
            Some(vec![bind_with("KeyV", "tap", Some(f64::NAN))]),
            None,
        ),
        command("use", Some(vec![bind_with("KeyB", "double", None)]), None),
    ]));
    capture.assert_logged_once(Level::Warn, "`threshold` must be a positive number");
    capture.assert_logged_once(Level::Warn, "activator `double` is unknown");
    assert_eq!(table.inputs(Command::Dash, KBM), vec![key(KeyCode::KeyF)]);
    assert_eq!(table.inputs(Command::Use, KBM), vec![key(KeyCode::KeyE)]);
}

// --- Hot reload ---

#[test]
fn a_hot_reload_of_the_block_recomputes_bindings_and_keeps_player_overrides() {
    let mut state = BindingState::default();
    let mut input = InputSystem::new(default_bindings());
    let sources = BindingSources {
        entity_types_generation: 1,
        tuning: None,
    };
    state.set_author_layer(author_layer_from_block(Some(&block(vec![command(
        "reload",
        Some(vec![bind("KeyV")]),
        None,
    )]))));
    let mut player = PlayerLayer::default();
    player
        .rows
        .insert((Command::Jump, KBM), vec![Some(key(KeyCode::KeyJ))]);
    state.set_player_layer(player);
    state.rebuild(sources, all_facts(), &mut input);
    assert_eq!(
        state.table().inputs(Command::Reload, KBM),
        vec![key(KeyCode::KeyV)]
    );

    state.set_author_layer(author_layer_from_block(Some(&block(vec![command(
        "reload",
        Some(vec![bind("KeyB")]),
        None,
    )]))));
    assert!(state.needs_rebuild(sources), "a changed block rebuilds");
    state.rebuild(sources, all_facts(), &mut input);
    assert_eq!(
        state.table().inputs(Command::Reload, KBM),
        vec![key(KeyCode::KeyB)]
    );
    assert_eq!(
        state.table().inputs(Command::Jump, KBM),
        vec![key(KeyCode::KeyJ)]
    );
}

#[test]
fn no_block_is_the_engine_table() {
    let none = author_layer_from_block(None);
    let table = EffectiveTable::build(&none, &PlayerLayer::default(), all_facts(), false);
    assert_eq!(table.inputs(Command::Dash, KBM), vec![key(KeyCode::KeyF)]);
    assert!(table.conflicting_pairs().is_empty());
}

// Regression: 1e-50 and 1e300 rounded to 0 and infinity as f32 and were
// refused as non-positive instead of clamped, and 0.01 s let a tap expire
// within one frame.
#[test]
fn a_threshold_out_of_range_clamps_to_a_twentieth_of_a_second_to_five_seconds() {
    let capture = LogCapture::start();
    let table = table_for(&block(vec![
        command(
            "dash",
            Some(vec![bind_with("KeyV", "tap", Some(1e-50))]),
            Some(vec![bind_with("west", "tap", Some(1e300))]),
        ),
        command(
            "use",
            Some(vec![bind_with("KeyB", "hold", Some(0.001))]),
            Some(vec![bind_with("north", "hold", Some(60.0))]),
        ),
    ]));
    capture.assert_not_logged(Level::Warn, "`threshold` must be a positive number");
    let threshold = |command: Command, input: PhysicalInput| {
        table
            .entries()
            .iter()
            .find(|e| e.command == command && e.input == input)
            .map(|e| e.activator.threshold)
            .expect("the clamped binding is kept")
    };
    for (command, input, expected) in [
        (Command::Dash, key(KeyCode::KeyV), 0.05),
        (Command::Dash, pad(gilrs::Button::West), 5.0),
        (Command::Use, key(KeyCode::KeyB), 0.05),
        (Command::Use, pad(gilrs::Button::North), 5.0),
    ] {
        let got = threshold(command, input);
        assert!((got - expected).abs() < 1e-6, "{input:?}: {got}");
    }
    capture.assert_logged_once(Level::Warn, "`dash` on keyboardMouse: `threshold`");
    capture.assert_logged_once(Level::Warn, "`dash` on gamepad: `threshold`");
    capture.assert_logged(Level::Warn, "is outside 0.05s..=5s; using 0.05s");
    capture.assert_logged(Level::Warn, "is outside 0.05s..=5s; using 5s");
    capture.assert_logged(
        Level::Warn,
        "`use` on keyboardMouse: `threshold` 0.001s is outside",
    );
}

#[test]
fn a_binding_that_is_not_an_object_is_named_as_such() {
    let capture = LogCapture::start();
    let table = table_for(&block(vec![command("dash", Some(vec![bind("")]), None)]));
    capture.assert_logged_once(
        Level::Warn,
        "`dash` on keyboardMouse: a binding must be an object with an `input` string",
    );
    assert_eq!(table.inputs(Command::Dash, KBM), vec![key(KeyCode::KeyF)]);
}

// --- The list form, drained from both runtimes ---

/// The Luau spelling of a JS `commands` literal in the subset these tests
/// write: arrays, objects with `key: value` pairs, single-quoted strings,
/// numbers, booleans, and `undefined` holes. A plain text rewrite: no string
/// in the fixture may contain `[`, `]`, `: ` or `undefined`.
fn luau_of(js: &str) -> String {
    js.replace('[', "{")
        .replace(']', "}")
        .replace("undefined", "nil")
        .replace(": ", " = ")
}

/// Drain a `commands` list from QuickJS and from its Luau spelling, check the
/// two agree, and return each runtime's block for the author layer.
pub(super) fn drained(js_commands: &str) -> [(&'static str, ModInputBlock); 2] {
    use postretro_scripting_core::data_descriptors::{drain_input_block_js, drain_input_block_lua};

    let runtime = rquickjs::Runtime::new().unwrap();
    let context = rquickjs::Context::full(&runtime).unwrap();
    let js = context.with(|ctx| {
        let manifest: rquickjs::Object = ctx
            .eval(format!("({{ input: {{ commands: {js_commands} }} }})"))
            .expect("the QuickJS fixture evaluates");
        drain_input_block_js(&manifest, "test manifest").expect("an input block never rejects")
    });
    let lua = mlua::Lua::new();
    let manifest: mlua::Table = lua
        .load(format!(
            "return {{ input = {{ commands = {} }} }}",
            luau_of(js_commands)
        ))
        .eval()
        .expect("the Luau fixture evaluates");
    let luau =
        drain_input_block_lua(&manifest, "test manifest").expect("an input block never rejects");
    assert_eq!(js, luau, "both runtimes drain `{js_commands}` alike");
    [
        ("QuickJS", js.expect("the fixture carries an input block")),
        ("Luau", luau.expect("the fixture carries an input block")),
    ]
}

pub(super) fn warnings(capture: &LogCapture) -> Vec<String> {
    capture
        .records()
        .into_iter()
        .filter(|record| record.level == Level::Warn)
        .map(|record| record.message)
        .collect()
}

fn infos(capture: &LogCapture) -> Vec<String> {
    capture
        .records()
        .into_iter()
        .filter(|record| record.level == Level::Info)
        .map(|record| record.message)
        .collect()
}

fn assert_no_warnings(capture: &LogCapture, runtime: &str) {
    let warnings = warnings(capture);
    assert!(
        warnings.is_empty(),
        "{runtime}: expected no warnings, got {warnings:?}"
    );
}

/// A replaced copy's trail never states a consequence: nothing it set applies.
fn assert_traces_state_no_consequence(capture: &LogCapture, runtime: &str) {
    for line in infos(capture) {
        assert!(
            !line.contains("unbound") && !line.contains("engine default"),
            "{runtime}: an info line states a consequence: {line}"
        );
    }
}

fn panel_order(block: &ModInputBlock, category: &str) -> Vec<Command> {
    let author = author_layer_from_block(Some(block));
    let table = EffectiveTable::build(&author, &PlayerLayer::default(), all_facts(), false);
    crate::app::controls_panel::controls_rows(&table, &author)
        .into_iter()
        .filter(|row| row.category == category)
        .map(|row| row.command)
        .collect()
}

#[test]
fn of_two_conflicting_entries_the_later_in_the_list_is_unbound_in_both_runtimes() {
    // By command ID `reload` sorts first; listed second, it loses.
    let capture = LogCapture::start();
    for (runtime, block) in drained(
        "[{ command: 'use', keyboardMouse: [{ input: 'KeyV' }] }, { command: 'reload', keyboardMouse: [{ input: 'KeyV' }] }]",
    ) {
        capture.clear();
        let table = table_for(&block);
        assert_eq!(
            table.inputs(Command::Use, KBM),
            vec![key(KeyCode::KeyV)],
            "{runtime}"
        );
        assert!(table.inputs(Command::Reload, KBM).is_empty(), "{runtime}");
        capture.assert_logged_once(
            Level::Warn,
            "`reload` on `KeyV` conflicts with `use`; `reload` is unbound there",
        );
    }
}

#[test]
fn controls_panel_rows_with_equal_order_list_in_list_order_in_both_runtimes() {
    // By command ID `reload` sorts first; listed second, it lists second.
    for (runtime, block) in drained(
        "[{ command: 'use', category: 'TIE', order: 1 }, { command: 'reload', category: 'TIE', order: 1 }]",
    ) {
        assert_eq!(
            panel_order(&block, "TIE"),
            vec![Command::Use, Command::Reload],
            "{runtime}"
        );
    }
}

#[test]
fn a_command_listed_twice_takes_the_later_entry_whole_with_one_info_line() {
    // The earlier entry's visibility, label and keyboard bindings do not
    // survive: the later entry leaves keyboard unset, which keeps the engine
    // default there.
    let capture = LogCapture::start();
    for (runtime, block) in drained(
        "[{ command: 'dash', label: 'Old', show: false, keyboardMouse: [{ input: 'KeyV' }] }, { command: 'dash', gamepad: [{ input: 'left_stick_press' }] }]",
    ) {
        capture.clear();
        let layer = author_layer_from_block(Some(&block));
        assert_eq!(
            infos(&capture),
            vec![
                "[Input] input block: `dash` is listed 2 times (entries 1, 2); entry 2 applies \
                 in entry 1's place"
                    .to_string()
            ],
            "{runtime}"
        );
        assert_no_warnings(&capture, runtime);
        assert_eq!(layer.manifest_order, vec![Command::Dash], "{runtime}");
        assert_eq!(layer.show.get(&Command::Dash), None, "{runtime}");
        assert_eq!(layer.presentation[&Command::Dash].label, None, "{runtime}");
        let table = table_for(&block);
        assert_eq!(
            table.inputs(Command::Dash, KBM),
            vec![key(KeyCode::KeyF)],
            "{runtime}"
        );
        assert_eq!(
            table.inputs(Command::Dash, PAD),
            vec![pad(gilrs::Button::LeftThumb)],
            "{runtime}"
        );
    }
}

#[test]
fn an_invalid_entry_then_a_valid_override_applies_the_override_and_traces_the_copy() {
    let capture = LogCapture::start();
    for (runtime, block) in drained(
        "[{ command: 'dash', keyboardMouse: [{ input: 'KeyNope' }] }, { command: 'dash', keyboardMouse: [{ input: 'KeyV' }], gamepad: [{ input: 'west' }] }]",
    ) {
        capture.clear();
        let table = table_for(&block);
        assert_eq!(
            table.inputs(Command::Dash, KBM),
            vec![key(KeyCode::KeyV)],
            "{runtime}"
        );
        assert_eq!(
            table.inputs(Command::Dash, PAD),
            vec![pad(gilrs::Button::West)],
            "{runtime}"
        );
        capture.assert_logged(
            Level::Info,
            "`dash` (entry 1, replaced by entry 2) on keyboardMouse: `KeyNope` is not a known input",
        );
        assert_no_warnings(&capture, runtime);
        assert_traces_state_no_consequence(&capture, runtime);
    }
}

#[test]
fn a_replaced_copy_with_a_bad_order_and_threshold_logs_both_at_info() {
    let capture = LogCapture::start();
    let blocks = drained(
        "[{ command: 'dash', order: '3', keyboardMouse: [{ input: 'KeyV', activator: 'tap', threshold: 9 }] }, { command: 'dash' }]",
    );
    // The drain traces the `order`, once per runtime; nothing warns.
    assert_eq!(
        infos(&capture)
            .iter()
            .filter(|line| line.contains(
                "`order` must be a number in `input.commands` entry 1 (`dash`, replaced by entry 2)"
            ))
            .count(),
        2
    );
    assert_no_warnings(&capture, "drains");
    for (runtime, block) in blocks {
        capture.clear();
        let table = table_for(&block);
        assert_eq!(
            table.inputs(Command::Dash, KBM),
            vec![key(KeyCode::KeyF)],
            "{runtime}"
        );
        capture.assert_logged(
            Level::Info,
            "`dash` (entry 1, replaced by entry 2) on keyboardMouse: `threshold` 9.0s is outside 0.05s..=5s",
        );
        assert_no_warnings(&capture, runtime);
        assert_traces_state_no_consequence(&capture, runtime);
    }
}

#[test]
fn a_conflict_only_the_first_copies_have_traces_at_info_and_unbinds_nothing() {
    // P2: `dash` on `KeyC` beside `crouch` on `KeyC`, then `dash` moves away.
    let capture = LogCapture::start();
    for (runtime, block) in drained(
        "[{ command: 'dash', keyboardMouse: [{ input: 'KeyC' }] }, { command: 'crouch', keyboardMouse: [{ input: 'KeyC' }] }, { command: 'dash', keyboardMouse: [{ input: 'KeyB' }] }]",
    ) {
        capture.clear();
        let table = table_for(&block);
        assert_eq!(
            table.inputs(Command::Crouch, KBM),
            vec![key(KeyCode::KeyC)],
            "{runtime}"
        );
        assert_eq!(
            table.inputs(Command::Dash, KBM),
            vec![key(KeyCode::KeyB)],
            "{runtime}"
        );
        capture.assert_logged_once(
            Level::Info,
            "before its overrides: `crouch` on `KeyC` conflicts with `dash` (entry 1, replaced by entry 3)",
        );
        assert_no_warnings(&capture, runtime);
        assert_traces_state_no_consequence(&capture, runtime);
    }

    // The surviving copy's own conflict warns and unbinds as usual.
    for (runtime, block) in drained(
        "[{ command: 'dash', keyboardMouse: [{ input: 'KeyV' }] }, { command: 'crouch', keyboardMouse: [{ input: 'KeyC' }] }, { command: 'dash', keyboardMouse: [{ input: 'KeyC' }] }]",
    ) {
        capture.clear();
        let table = table_for(&block);
        assert!(table.inputs(Command::Crouch, KBM).is_empty(), "{runtime}");
        assert_eq!(
            table.inputs(Command::Dash, KBM),
            vec![key(KeyCode::KeyC)],
            "{runtime}"
        );
        capture.assert_logged_once(
            Level::Warn,
            "`crouch` on `KeyC` conflicts with `dash`; `crouch` is unbound there",
        );
        capture.assert_not_logged(Level::Info, "before its overrides");
    }
}

#[test]
fn overrides_trace_only_conflicts_the_first_copies_have_and_the_final_layer_lacks() {
    let capture = LogCapture::start();
    // P4: only the override creates the conflict. It warns; nothing traces.
    for (runtime, block) in drained(
        "[{ command: 'dash', keyboardMouse: [{ input: 'KeyC' }] }, { command: 'crouch', keyboardMouse: [{ input: 'KeyB' }] }, { command: 'crouch', keyboardMouse: [{ input: 'KeyC' }] }]",
    ) {
        capture.clear();
        let table = table_for(&block);
        assert!(table.inputs(Command::Crouch, KBM).is_empty(), "{runtime}");
        capture.assert_logged_once(Level::Warn, "`crouch` on `KeyC` conflicts with `dash`");
        capture.assert_not_logged(Level::Info, "before its overrides");
        capture.assert_logged_once(Level::Info, "`crouch` is listed 2 times");
    }
    // P5: both base copies conflict and both are overridden apart.
    for (runtime, block) in drained(
        "[{ command: 'dash', keyboardMouse: [{ input: 'KeyC' }] }, { command: 'crouch', keyboardMouse: [{ input: 'KeyC' }] }, { command: 'dash', keyboardMouse: [{ input: 'KeyB' }] }, { command: 'crouch', keyboardMouse: [{ input: 'KeyN' }] }]",
    ) {
        capture.clear();
        let table = table_for(&block);
        assert_eq!(
            table.inputs(Command::Crouch, KBM),
            vec![key(KeyCode::KeyN)],
            "{runtime}"
        );
        capture.assert_logged_once(
            Level::Info,
            "before its overrides: `crouch` (entry 2, replaced by entry 4) on `KeyC` conflicts \
             with `dash` (entry 1, replaced by entry 3)",
        );
        assert_no_warnings(&capture, runtime);
        assert_traces_state_no_consequence(&capture, runtime);
    }
    // P7: neither layer conflicts, though the replaced `dash` and the final
    // `crouch` share `KeyC`. No conflict logs at any level; the overrides'
    // own lines still do.
    for (runtime, block) in drained(
        "[{ command: 'dash', keyboardMouse: [{ input: 'KeyC' }] }, { command: 'crouch', keyboardMouse: [{ input: 'KeyB' }] }, { command: 'dash', keyboardMouse: [{ input: 'KeyN' }] }, { command: 'crouch', keyboardMouse: [{ input: 'KeyC' }] }]",
    ) {
        capture.clear();
        let _ = table_for(&block);
        assert!(
            capture
                .records()
                .iter()
                .all(|record| !record.message.contains("conflicts")),
            "{runtime}: {:?}",
            capture.records()
        );
        capture.assert_logged_once(Level::Info, "`dash` is listed 2 times");
        capture.assert_logged_once(Level::Info, "`crouch` is listed 2 times");
        assert_no_warnings(&capture, runtime);
    }
}

#[test]
fn a_finding_both_layers_share_warns_once_and_is_not_traced() {
    let capture = LogCapture::start();
    // `use` and `reload` conflict in both layers; only `dash` is overridden.
    for (runtime, block) in drained(
        "[{ command: 'reload', keyboardMouse: [{ input: 'KeyV' }] }, { command: 'use', keyboardMouse: [{ input: 'KeyV' }] }, { command: 'dash', keyboardMouse: [{ input: 'KeyB' }] }, { command: 'dash', keyboardMouse: [{ input: 'KeyN' }] }]",
    ) {
        capture.clear();
        let _ = table_for(&block);
        capture.assert_logged_once(Level::Warn, "`use` on `KeyV` conflicts with `reload`");
        assert_eq!(warnings(&capture).len(), 1, "{runtime}");
        capture.assert_not_logged(Level::Info, "before its overrides");
    }
    // A command listed once with an out-of-range threshold warns once, and
    // nothing reports a repeat.
    for (runtime, block) in drained(
        "[{ command: 'dash', keyboardMouse: [{ input: 'KeyV', activator: 'tap', threshold: 9 }] }]",
    ) {
        capture.clear();
        let _ = table_for(&block);
        capture.assert_logged_once(
            Level::Warn,
            "`dash` on keyboardMouse: `threshold` 9.0s is outside 0.05s..=5s; using 5s",
        );
        assert_eq!(warnings(&capture).len(), 1, "{runtime}");
        assert!(
            infos(&capture).is_empty(),
            "{runtime}: {:?}",
            infos(&capture)
        );
    }
}

#[test]
fn a_replaced_copys_hold_that_would_fail_another_tap_traces_and_changes_nothing() {
    let capture = LogCapture::start();
    for (runtime, block) in drained(
        "[{ command: 'dash', keyboardMouse: [{ input: 'KeyV', activator: 'hold', threshold: 0.3 }] }, { command: 'reload', keyboardMouse: [{ input: 'KeyV', activator: 'tap', threshold: 0.5 }] }, { command: 'dash', keyboardMouse: [{ input: 'KeyB' }] }]",
    ) {
        capture.clear();
        let table = table_for(&block);
        assert_eq!(
            table.inputs(Command::Reload, KBM),
            vec![key(KeyCode::KeyV)],
            "{runtime}"
        );
        capture.assert_logged_once(
            Level::Info,
            "before its overrides: `reload` on keyboardMouse taps `KeyV` for up to 0.5s, past \
             the 0.3s hold `dash` (entry 1, replaced by entry 3) sets on it",
        );
        assert_no_warnings(&capture, runtime);
        assert_traces_state_no_consequence(&capture, runtime);
    }
}

#[test]
fn three_commands_on_one_key_then_an_override_warn_what_applies_and_trace_the_rest() {
    let capture = LogCapture::start();
    for (runtime, block) in drained(
        "[{ command: 'dash', keyboardMouse: [{ input: 'KeyC' }] }, { command: 'crouch', keyboardMouse: [{ input: 'KeyC' }] }, { command: 'jump', keyboardMouse: [{ input: 'KeyC' }] }, { command: 'dash', keyboardMouse: [{ input: 'KeyB' }] }]",
    ) {
        capture.clear();
        let table = table_for(&block);
        assert_eq!(
            table.inputs(Command::Crouch, KBM),
            vec![key(KeyCode::KeyC)],
            "{runtime}"
        );
        assert!(table.inputs(Command::Jump, KBM).is_empty(), "{runtime}");
        capture.assert_logged_once(
            Level::Warn,
            "`jump` on `KeyC` conflicts with `crouch`; `jump` is unbound there",
        );
        assert_eq!(warnings(&capture).len(), 1, "{runtime}");
        for traced in ["crouch", "jump"] {
            capture.assert_logged_once(
                Level::Info,
                &format!(
                    "before its overrides: `{traced}` on `KeyC` conflicts with `dash` (entry 1, replaced by entry 4)"
                ),
            );
        }
        assert_traces_state_no_consequence(&capture, runtime);
    }

    // A base finding with no replaced copy as a party: in the first copies,
    // `dash`'s hold makes `reload`'s tap fall back to `KeyR`, which collides
    // with `jump`. The override removes the hold, so neither applies.
    for (runtime, block) in drained(
        "[{ command: 'dash', keyboardMouse: [{ input: 'KeyV', activator: 'hold', threshold: 0.3 }] }, { command: 'reload', keyboardMouse: [{ input: 'KeyV', activator: 'tap', threshold: 0.5 }] }, { command: 'jump', keyboardMouse: [{ input: 'KeyR' }] }, { command: 'dash', keyboardMouse: [{ input: 'KeyB' }] }]",
    ) {
        capture.clear();
        let table = table_for(&block);
        assert_eq!(
            table.inputs(Command::Reload, KBM),
            vec![key(KeyCode::KeyV)],
            "{runtime}"
        );
        assert_eq!(
            table.inputs(Command::Jump, KBM),
            vec![key(KeyCode::KeyR)],
            "{runtime}"
        );
        capture.assert_logged_once(
            Level::Info,
            "before its overrides: `reload` on `KeyR` conflicts with `jump`",
        );
        assert_no_warnings(&capture, runtime);
        assert_traces_state_no_consequence(&capture, runtime);
    }
}

#[test]
fn an_override_leaving_a_class_unset_matches_listing_only_the_override() {
    // The override leaves keyboard unset, so `dash` takes its engine default
    // `KeyF`, which collides with `jump`'s author binding there.
    let capture = LogCapture::start();
    let [(_, only_override), _] = drained(
        "[{ command: 'dash', gamepad: [{ input: 'west' }] }, { command: 'jump', keyboardMouse: [{ input: 'KeyF' }] }]",
    );
    capture.clear();
    let expected_table = table_for(&only_override);
    let expected_warnings = warnings(&capture);
    for (runtime, block) in drained(
        "[{ command: 'dash', keyboardMouse: [{ input: 'KeyNope' }] }, { command: 'jump', keyboardMouse: [{ input: 'KeyF' }] }, { command: 'dash', gamepad: [{ input: 'west' }] }]",
    ) {
        capture.clear();
        let table = table_for(&block);
        assert_eq!(table.entries(), expected_table.entries(), "{runtime}");
        assert_eq!(warnings(&capture), expected_warnings, "{runtime}");
        assert_traces_state_no_consequence(&capture, runtime);
    }
}

#[test]
fn the_copy_that_applies_warns_as_it_would_listed_alone() {
    // The surviving copy's own findings warn as usual, in the same words as
    // when it is the command's only entry.
    let capture = LogCapture::start();
    let [(_, alone), _] = drained(
        "[{ command: 'jump' }, { command: 'dash', keyboardMouse: [{ input: 'KeyNope' }] }]",
    );
    capture.clear();
    author_layer_from_block(Some(&alone));
    let expected = warnings(&capture);
    assert_eq!(expected.len(), 1, "{expected:?}");
    for (runtime, block) in drained(
        "[{ command: 'dash', label: 'Dash' }, { command: 'jump' }, { command: 'dash', keyboardMouse: [{ input: 'KeyNope' }] }]",
    ) {
        capture.clear();
        author_layer_from_block(Some(&block));
        assert_eq!(warnings(&capture), expected, "{runtime}");
    }
}

#[test]
fn a_command_listed_three_times_applies_its_last_copy_at_its_first_position() {
    // P1.
    let capture = LogCapture::start();
    for (runtime, block) in drained(
        "[{ command: 'dash', show: false, keyboardMouse: [{ input: 'KeyV' }] }, { command: 'crouch' }, { command: 'dash', gamepad: [{ input: 'north' }] }, { command: 'dash', label: 'Dash' }]",
    ) {
        capture.clear();
        let layer = author_layer_from_block(Some(&block));
        assert_eq!(
            layer.manifest_order,
            vec![Command::Dash, Command::Crouch],
            "{runtime}"
        );
        assert_eq!(
            layer.presentation[&Command::Dash].label.as_deref(),
            Some("Dash"),
            "{runtime}"
        );
        assert_eq!(layer.show.get(&Command::Dash), None, "{runtime}");
        assert!(
            !layer.defaults.contains_key(&(Command::Dash, KBM)),
            "{runtime}"
        );
        assert!(
            !layer.defaults.contains_key(&(Command::Dash, PAD)),
            "{runtime}"
        );
        capture.assert_logged_once(
            Level::Info,
            "`dash` is listed 3 times (entries 1, 3, 4); entry 4 applies in entry 1's place",
        );
        assert_no_warnings(&capture, runtime);
    }
}

#[test]
fn an_override_keeps_its_first_place_ahead_of_an_earlier_sorting_command() {
    // `crouch` sorts before `dash` by ID and sits between the copies. The
    // override, in the first copy's place, wins the conflict and the tie.
    let capture = LogCapture::start();
    for (runtime, block) in drained(
        "[{ command: 'dash' }, { command: 'crouch', category: 'TIE', order: 1, keyboardMouse: [{ input: 'KeyV' }] }, { command: 'dash', category: 'TIE', order: 1, keyboardMouse: [{ input: 'KeyV' }] }]",
    ) {
        capture.clear();
        let table = table_for(&block);
        assert_eq!(
            table.inputs(Command::Dash, KBM),
            vec![key(KeyCode::KeyV)],
            "{runtime}"
        );
        assert!(table.inputs(Command::Crouch, KBM).is_empty(), "{runtime}");
        capture.assert_logged_once(Level::Warn, "`crouch` on `KeyV` conflicts with `dash`");
        assert_eq!(
            panel_order(&block, "TIE"),
            vec![Command::Dash, Command::Crouch],
            "{runtime}"
        );
    }
}

#[test]
fn a_luau_device_list_with_a_gap_falls_back_to_the_engine_default_on_that_class() {
    use postretro_scripting_core::data_descriptors::drain_input_block_lua;

    let capture = LogCapture::start();
    let lua = mlua::Lua::new();
    let manifest: mlua::Table = lua
        .load(
            "return { input = { commands = { { command = 'jump', keyboardMouse = { [1] = { input = 'KeyJ' }, [3] = { input = 'KeyK' } }, gamepad = { { input = 'north' } } } } } }",
        )
        .eval()
        .unwrap();
    let block = drain_input_block_lua(&manifest, "test manifest")
        .unwrap()
        .expect("the block drains");
    let table = table_for(&block);
    assert_eq!(table.inputs(Command::Jump, KBM), vec![key(KeyCode::Space)]);
    assert_eq!(
        table.inputs(Command::Jump, PAD),
        vec![pad(gilrs::Button::North)]
    );
    capture.assert_logged_once(
        Level::Warn,
        "`jump` on keyboardMouse: a binding must be an object with an `input` string; using the engine default there",
    );
}

/// The dev mod's `input` block as the retired map form drained it, entries in
/// the map's key order, which QuickJS kept. Quick melee's two entries came
/// after the map form.
const DEV_INPUT_BEFORE_MIGRATION: &str = "[
    { command: 'move_forward', label: 'Forward', category: 'Movement', order: 10 },
    { command: 'move_back', label: 'Back', category: 'Movement', order: 11 },
    { command: 'move_left', label: 'Strafe left', category: 'Movement', order: 12 },
    { command: 'move_right', label: 'Strafe right', category: 'Movement', order: 13 },
    { command: 'look_x', label: 'Look left / right', category: 'Movement', order: 14 },
    { command: 'look_y', label: 'Look up / down', category: 'Movement', order: 15 },
    { command: 'jump', label: 'Jump', category: 'Movement', order: 20 },
    { command: 'crouch', label: 'Crouch', category: 'Movement', order: 21 },
    { command: 'sprint', label: 'Sprint', category: 'Movement', order: 30,
      keyboardMouse: [{ input: 'ShiftLeft', activator: 'hold' }],
      gamepad: [{ input: 'left_stick_press', activator: 'hold' }] },
    { command: 'dash', label: 'Dash', category: 'Movement', order: 31,
      keyboardMouse: [{ input: 'ShiftLeft', activator: 'tap', threshold: 0.2 }],
      gamepad: [{ input: 'left_stick_press', activator: 'tap', threshold: 0.2 }] },
    { command: 'shoot', label: 'Fire', category: 'Combat', order: 40 },
    { command: 'alt_fire', label: 'Alt fire', category: 'Combat', order: 41 },
    { command: 'quick_melee', label: 'Melee', category: 'Combat', order: 46,
      keyboardMouse: [{ input: 'KeyV' }], gamepad: [{ input: 'right_shoulder' }] },
    { command: 'reload', label: 'Reload', category: 'Combat', order: 42 },
    { command: 'use', label: 'Use', category: 'Combat', order: 43 },
    { command: 'drop', label: 'Drop weapon', category: 'Combat', order: 44 },
    { command: 'assist', label: 'Revive teammate', category: 'Combat', order: 45 },
    { command: 'trade_wieldable', label: 'Trade weapon', category: 'Combat', order: 47,
      keyboardMouse: [{ input: 'KeyE', activator: 'hold', threshold: 1 }],
      gamepad: [{ input: 'west', activator: 'hold', threshold: 1 }] },
    { command: 'cycle_wieldable_next', label: 'Next weapon', category: 'Weapons', order: 50 },
    { command: 'cycle_wieldable_previous', label: 'Previous weapon', category: 'Weapons', order: 51 },
    { command: 'toggle_last_wieldable', label: 'Last weapon', category: 'Weapons', order: 52 },
    { command: 'cycle_attack_mode_next', gamepad: [] },
    { command: 'nav_confirm', label: 'Select', category: 'Menus', order: 60 },
    { command: 'nav_cancel', label: 'Back', category: 'Menus', order: 61 },
    { command: 'nav_menu', label: 'Pause', category: 'Menus', order: 62 },
]";

/// The `input` block the dev mod's own start script declares.
pub(super) fn dev_mod_input() -> ModInputBlock {
    use postretro_scripting_core::staged_manifest::{
        StagedManifestBuildConfig, StagedManifestBuildStatus, build_staged_manifest,
    };

    let workspace = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let entry = workspace.join("content/dev/start-script.ts");
    let bundled = postretro_script_compiler::bundle_entry(&entry).expect("the dev mod bundles");
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("start-script.js"), bundled).unwrap();
    let result = build_staged_manifest(root.path(), 1, &StagedManifestBuildConfig::default());
    let StagedManifestBuildStatus::Built(manifest) = result.status else {
        panic!("dev manifest did not build: {:?}", result.diagnostics);
    };
    manifest.input.expect("the dev mod declares an input block")
}

#[test]
fn dev_mod_input_block_resolves_to_the_layer_its_pre_migration_map_did() {
    let migrated = dev_mod_input();
    let [(_, before), _] = drained(DEV_INPUT_BEFORE_MIGRATION);
    let before = ModInputBlock {
        glyphs: migrated.glyphs.clone(),
        ..before
    };
    assert_eq!(
        author_layer_from_block(Some(&migrated)),
        author_layer_from_block(Some(&before))
    );
    assert!(
        migrated.glyphs.keyboard_mouse.is_some(),
        "glyph art still resolves"
    );
}
