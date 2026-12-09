// Tests: manifest `input` block drains, QuickJS and Luau twins.

use super::super::*;
use super::common::*;
use log::Level;
use postretro_test_log_capture::LogCapture;

use super::super::input_block::{MAX_AUTHORED_LIST_LEN, MAX_AUTHORED_VALUES};

const SCOPE: &str = "test manifest";

fn drain_js(manifest: &str) -> Option<ModInputBlock> {
    eval_js(&format!("({manifest})"), |_, value| {
        let obj = Object::from_value(value).expect("fixture must evaluate to an object");
        drain_input_block_js(&obj, SCOPE).expect("an input block never rejects the manifest")
    })
}

fn drain_lua(manifest: &str) -> Option<ModInputBlock> {
    eval_lua(&format!("return {manifest}"), |value| {
        let LuaValue::Table(table) = value else {
            panic!("fixture must evaluate to a table");
        };
        drain_input_block_lua(&table, SCOPE).expect("an input block never rejects the manifest")
    })
}

fn drain_lua_chunk(chunk: &str) -> Option<ModInputBlock> {
    eval_lua(chunk, |value| {
        let LuaValue::Table(table) = value else {
            panic!("fixture must evaluate to a table");
        };
        drain_input_block_lua(&table, SCOPE).expect("an input block never rejects the manifest")
    })
}

fn warnings(capture: &LogCapture) -> Vec<String> {
    capture
        .records()
        .into_iter()
        .filter(|record| record.level == Level::Warn)
        .map(|record| record.message)
        .collect()
}

fn assert_not_warned(capture: &LogCapture) {
    let warnings = warnings(capture);
    assert!(
        warnings.is_empty(),
        "expected no warnings, got {warnings:?}"
    );
}

fn binding(input: &str, activator: Option<&str>, threshold: Option<f64>) -> ModInputBinding {
    ModInputBinding {
        input: input.to_string(),
        activator: activator.map(str::to_string),
        threshold,
    }
}

fn command(position: usize, id: &str) -> ModInputCommand {
    ModInputCommand {
        id: id.to_string(),
        position,
        ..ModInputCommand::default()
    }
}

fn infos(capture: &LogCapture) -> Vec<String> {
    capture
        .records()
        .into_iter()
        .filter(|record| record.level == Level::Info)
        .map(|record| record.message)
        .collect()
}

/// The `input` block of the brief's Scripting-surface example, as raw entries
/// in each runtime's syntax. Authored order differs from command-ID order.
const JS_EXAMPLE: &str = r#"{
    id: "acme.neon",
    input: {
        commands: [
            { command: "jump", label: "Jump", category: "MOVEMENT", order: 20 },
            {
                command: "dash", label: "Dash", category: "MOVEMENT", order: 31,
                keyboardMouse: [{ input: "ShiftLeft", activator: "tap", threshold: 0.2 }],
                gamepad: [{ input: "left_stick_press", activator: "tap", threshold: 0.2 }],
            },
            { command: "alt_fire", show: false },
        ],
        glyphs: { keyboardMouse: "ui/glyphs/kbm", xbox: "ui/glyphs/xbox",
                  playstation: "ui/glyphs/ps", nintendo: "ui/glyphs/nx" },
    },
}"#;

const LUAU_EXAMPLE: &str = r#"{
    id = "acme.neon",
    input = {
        commands = {
            { command = "jump", label = "Jump", category = "MOVEMENT", order = 20 },
            {
                command = "dash", label = "Dash", category = "MOVEMENT", order = 31,
                keyboardMouse = { { input = "ShiftLeft", activator = "tap", threshold = 0.2 } },
                gamepad = { { input = "left_stick_press", activator = "tap", threshold = 0.2 } },
            },
            { command = "alt_fire", show = false },
        },
        glyphs = { keyboardMouse = "ui/glyphs/kbm", xbox = "ui/glyphs/xbox",
                   playstation = "ui/glyphs/ps", nintendo = "ui/glyphs/nx" },
    },
}"#;

fn example_commands() -> Vec<ModInputCommand> {
    vec![
        ModInputCommand {
            label: Some("Jump".to_string()),
            category: Some("MOVEMENT".to_string()),
            order: Some(20.0),
            ..command(1, "jump")
        },
        ModInputCommand {
            label: Some("Dash".to_string()),
            category: Some("MOVEMENT".to_string()),
            order: Some(31.0),
            keyboard_mouse: Some(vec![binding("ShiftLeft", Some("tap"), Some(0.2))]),
            gamepad: Some(vec![binding("left_stick_press", Some("tap"), Some(0.2))]),
            ..command(2, "dash")
        },
        ModInputCommand {
            show: Some(false),
            ..command(3, "alt_fire")
        },
    ]
}

fn example_glyphs() -> ModInputGlyphs {
    ModInputGlyphs {
        keyboard_mouse: Some("ui/glyphs/kbm".to_string()),
        xbox: Some("ui/glyphs/xbox".to_string()),
        playstation: Some("ui/glyphs/ps".to_string()),
        nintendo: Some("ui/glyphs/nx".to_string()),
    }
}

#[test]
fn input_block_scripting_surface_example_drains_in_authored_order_in_both_runtimes() {
    let capture = LogCapture::start();
    let expected = Some(ModInputBlock {
        // `jump` before `dash`: list order, not command-ID order.
        commands: example_commands(),
        glyphs: example_glyphs(),
    });
    assert_eq!(drain_js(JS_EXAMPLE), expected);
    assert_eq!(drain_lua(LUAU_EXAMPLE), expected);
    assert_not_warned(&capture);
}

#[test]
fn input_block_absent_or_null_drains_to_none_silently() {
    let capture = LogCapture::start();
    for js in ["{ id: 'none' }", "{ input: undefined }", "{ input: null }"] {
        assert_eq!(drain_js(js), None, "QuickJS fixture `{js}`");
    }
    for luau in ["{ id = 'none' }", "{ input = nil }"] {
        assert_eq!(drain_lua(luau), None, "Luau fixture `{luau}`");
    }
    assert_not_warned(&capture);
}

#[test]
fn input_block_empty_device_list_unbinds_and_absent_list_keeps_the_engine_default() {
    let capture = LogCapture::start();
    let expected = Some(ModInputBlock {
        commands: vec![ModInputCommand {
            keyboard_mouse: Some(Vec::new()),
            gamepad: None,
            ..command(1, "jump")
        }],
        glyphs: ModInputGlyphs::default(),
    });
    assert_eq!(
        drain_js("{ input: { commands: [{ command: 'jump', keyboardMouse: [] }] } }"),
        expected
    );
    assert_eq!(
        drain_lua("{ input = { commands = { { command = 'jump', keyboardMouse = {} } } } }"),
        expected
    );
    assert_not_warned(&capture);
}

#[test]
fn input_block_without_commands_or_with_an_empty_list_drains_to_an_empty_block_silently() {
    let capture = LogCapture::start();
    let expected = Some(ModInputBlock::default());
    assert_eq!(drain_js("{ input: {} }"), expected);
    assert_eq!(drain_js("{ input: { commands: [] } }"), expected);
    assert_eq!(drain_lua("{ input = {} }"), expected);
    assert_eq!(drain_lua("{ input = { commands = {} } }"), expected);
    assert_not_warned(&capture);
}

#[test]
fn input_block_that_is_not_an_object_warns_once_and_drains_to_none() {
    let capture = LogCapture::start();
    for js in [
        "{ input: 5 }",
        "{ input: 'dash' }",
        "{ input: [] }",
        "{ input: () => 1 }",
    ] {
        capture.clear();
        assert_eq!(drain_js(js), None, "QuickJS fixture `{js}`");
        capture.assert_logged_once(Level::Warn, "`input` must be an object");
    }
    for luau in [
        "{ input = 5 }",
        "{ input = 'dash' }",
        "{ input = { 1, 2 } }",
    ] {
        capture.clear();
        assert_eq!(drain_lua(luau), None, "Luau fixture `{luau}`");
        capture.assert_logged_once(Level::Warn, "`input` must be an object");
    }
}

#[test]
fn input_block_retired_command_map_or_other_non_list_warns_once_and_applies_no_commands() {
    let capture = LogCapture::start();
    let expected = Some(ModInputBlock {
        commands: Vec::new(),
        glyphs: ModInputGlyphs {
            xbox: Some("ui/glyphs/xbox".to_string()),
            ..ModInputGlyphs::default()
        },
    });
    for js in [
        // The retired map form: refused, with no alias.
        "{ input: { commands: { dash: { label: 'Dash' }, jump: { show: true } }, glyphs: { xbox: 'ui/glyphs/xbox' } } }",
        "{ input: { commands: 3, glyphs: { xbox: 'ui/glyphs/xbox' } } }",
        "{ input: { commands: 'dash', glyphs: { xbox: 'ui/glyphs/xbox' } } }",
    ] {
        capture.clear();
        assert_eq!(drain_js(js), expected, "QuickJS fixture `{js}`");
        capture.assert_logged_once(Level::Warn, "`input.commands` must be a list");
        assert_eq!(warnings(&capture).len(), 1, "QuickJS fixture `{js}`");
    }
    for luau in [
        "{ input = { commands = { dash = { label = 'Dash' }, jump = { show = true } }, glyphs = { xbox = 'ui/glyphs/xbox' } } }",
        "{ input = { commands = 3, glyphs = { xbox = 'ui/glyphs/xbox' } } }",
        // A table mixing list entries and keys is neither form.
        "{ input = { commands = { { command = 'jump' }, dash = { label = 'Dash' } }, glyphs = { xbox = 'ui/glyphs/xbox' } } }",
    ] {
        capture.clear();
        assert_eq!(drain_lua(luau), expected, "Luau fixture `{luau}`");
        capture.assert_logged_once(Level::Warn, "`input.commands` must be a list");
        assert_eq!(warnings(&capture).len(), 1, "Luau fixture `{luau}`");
    }
}

#[test]
fn input_block_malformed_entry_warns_once_naming_its_position_and_its_neighbour_applies() {
    let capture = LogCapture::start();
    let cases = [
        (
            "'dash'",
            "'dash'",
            "`input.commands` entry 1 must be an object",
        ),
        (
            "{ label: 'Dash' }",
            "{ label = 'Dash' }",
            "`input.commands` entry 1 must name its command in a `command` string",
        ),
        (
            "{ command: 5, label: 'Dash' }",
            "{ command = 5, label = 'Dash' }",
            "`input.commands` entry 1 must name its command in a `command` string",
        ),
    ];
    for (js_entry, luau_entry, warning) in cases {
        let expected = Some(ModInputBlock {
            commands: vec![ModInputCommand {
                show: Some(true),
                ..command(2, "jump")
            }],
            glyphs: ModInputGlyphs::default(),
        });
        capture.clear();
        assert_eq!(
            drain_js(&format!(
                "{{ input: {{ commands: [{js_entry}, {{ command: 'jump', show: true }}] }} }}"
            )),
            expected,
            "QuickJS entry `{js_entry}`"
        );
        capture.assert_logged_once(Level::Warn, warning);
        let js_warnings = warnings(&capture);
        assert_eq!(js_warnings.len(), 1, "QuickJS entry `{js_entry}`");
        capture.clear();
        assert_eq!(
            drain_lua(&format!(
                "{{ input = {{ commands = {{ {luau_entry}, {{ command = 'jump', show = true }} }} }} }}"
            )),
            expected,
            "Luau entry `{luau_entry}`"
        );
        assert_eq!(
            warnings(&capture),
            js_warnings,
            "both runtimes log the same text"
        );
    }
}

#[test]
fn input_block_hole_between_entries_warns_once_with_the_same_text_in_both_runtimes() {
    let capture = LogCapture::start();
    let expected = Some(ModInputBlock {
        commands: vec![command(1, "jump"), command(3, "dash")],
        glyphs: ModInputGlyphs::default(),
    });
    assert_eq!(
        drain_js("{ input: { commands: [{ command: 'jump' }, undefined, { command: 'dash' }] } }"),
        expected
    );
    capture.assert_logged_once(Level::Warn, "`input.commands` entry 2 is empty");
    let js_warnings = warnings(&capture);
    assert_eq!(js_warnings.len(), 1);
    capture.clear();
    assert_eq!(
        drain_lua("{ input = { commands = { { command = 'jump' }, nil, { command = 'dash' } } } }"),
        expected
    );
    assert_eq!(warnings(&capture), js_warnings);
}

#[test]
fn input_block_list_opening_with_a_hole_names_the_same_positions_in_both_runtimes() {
    // P3: holes count from position 1, not from the smallest present key.
    let capture = LogCapture::start();
    let expected = Some(ModInputBlock {
        commands: vec![command(3, "jump")],
        glyphs: ModInputGlyphs::default(),
    });
    assert_eq!(
        drain_js("{ input: { commands: [undefined, 5, { command: 'jump' }] } }"),
        expected
    );
    capture.assert_logged_once(Level::Warn, "`input.commands` entry 1 is empty");
    capture.assert_logged_once(Level::Warn, "`input.commands` entry 2 must be an object");
    let js_warnings = warnings(&capture);
    assert_eq!(js_warnings.len(), 2);
    capture.clear();
    assert_eq!(
        drain_lua("{ input = { commands = { nil, 5, { command = 'jump' } } } }"),
        expected
    );
    assert_eq!(warnings(&capture), js_warnings);
}

#[test]
fn input_block_trailing_hole_warns_in_quickjs_only_and_the_entry_applies_in_both() {
    // P6: a JS `length` counts a trailing hole; Luau cannot see a trailing nil.
    let capture = LogCapture::start();
    let expected = Some(ModInputBlock {
        commands: vec![command(1, "jump")],
        glyphs: ModInputGlyphs::default(),
    });
    assert_eq!(
        drain_js("{ input: { commands: [{ command: 'jump' }, undefined] } }"),
        expected
    );
    capture.assert_logged_once(Level::Warn, "`input.commands` entry 2 is empty");
    assert_eq!(warnings(&capture).len(), 1);
    capture.clear();
    assert_eq!(
        drain_lua("{ input = { commands = { { command = 'jump' }, nil } } }"),
        expected
    );
    assert!(
        capture.records().is_empty(),
        "Luau logs nothing: {:?}",
        capture.records()
    );
}

#[test]
fn input_block_list_at_the_cap_plus_a_trailing_hole_is_refused_in_quickjs_and_applies_in_luau() {
    // P6, at the cap: the JS `length` is one past it; the Luau mirror's
    // largest key is at it.
    let capture = LogCapture::start();
    let js = drain_js(&format!(
        "(() => {{ const commands = Array.from({{ length: {MAX_AUTHORED_LIST_LEN} }}, () => ({{ command: 'jump' }})); commands.push(undefined); return {{ input: {{ commands }} }}; }})()"
    ))
    .expect("the block drains");
    assert!(js.commands.is_empty());
    capture.assert_logged_once(Level::Warn, "`input.commands` must be a list");
    capture.clear();
    let luau = drain_lua_chunk(&format!(
        "local commands = {{}}; for i = 1, {MAX_AUTHORED_LIST_LEN} do commands[i] = {{ command = 'jump' }} end; commands[{MAX_AUTHORED_LIST_LEN} + 1] = nil; return {{ input = {{ commands = commands }} }}"
    ))
    .expect("the block drains");
    assert_eq!(luau.commands.len(), MAX_AUTHORED_LIST_LEN);
    assert_not_warned(&capture);
}

#[test]
fn input_block_run_of_holes_warns_once_naming_its_range() {
    let capture = LogCapture::start();
    let expected = Some(ModInputBlock {
        commands: vec![command(1, "jump"), command(6, "dash")],
        glyphs: ModInputGlyphs::default(),
    });
    assert_eq!(
        drain_js("{ input: { commands: [{ command: 'jump' }, , , , , { command: 'dash' }] } }"),
        expected
    );
    capture.assert_logged_once(Level::Warn, "`input.commands` entries 2-5 are empty");
    let js_warnings = warnings(&capture);
    assert_eq!(js_warnings.len(), 1);
    capture.clear();
    assert_eq!(
        drain_lua(
            "{ input = { commands = { [1] = { command = 'jump' }, [6] = { command = 'dash' } } } }"
        ),
        expected
    );
    assert_eq!(warnings(&capture), js_warnings);
}

#[test]
fn input_block_list_past_the_cap_is_refused_without_allocating_and_one_at_the_cap_applies() {
    let capture = LogCapture::start();
    let cap = MAX_AUTHORED_LIST_LEN;
    // Exactly at the cap: one entry in the last slot applies, after one
    // warning for the run of holes before it.
    let at_cap = Some(ModInputBlock {
        commands: vec![command(cap, "jump")],
        glyphs: ModInputGlyphs::default(),
    });
    assert_eq!(
        drain_js(&format!(
            "(() => {{ const commands = []; commands[{cap} - 1] = {{ command: 'jump' }}; return {{ input: {{ commands }} }}; }})()"
        )),
        at_cap
    );
    capture.assert_logged_once(Level::Warn, &format!("entries 1-{} are empty", cap - 1));
    assert_eq!(warnings(&capture).len(), 1);
    capture.clear();
    assert_eq!(
        drain_lua(&format!(
            "{{ input = {{ commands = {{ [{cap}] = {{ command = 'jump' }} }} }} }}"
        )),
        at_cap
    );
    capture.assert_logged_once(Level::Warn, &format!("entries 1-{} are empty", cap - 1));
    assert_eq!(warnings(&capture).len(), 1);

    // One past the cap, and lengths an allocation sized to them could not
    // survive, including past an int32 (which `Array::len` panics on).
    for length in [
        format!("{}", cap + 1),
        "2 ** 31".to_string(),
        "2 ** 32 - 1".to_string(),
    ] {
        capture.clear();
        let block = drain_js(&format!(
            "(() => {{ const commands = [{{ command: 'jump' }}]; commands.length = {length}; return {{ input: {{ commands }} }}; }})()"
        ))
        .expect("the block drains");
        assert!(block.commands.is_empty(), "QuickJS length {length}");
        capture.assert_logged_once(Level::Warn, "`input.commands` must be a list");
        assert_eq!(warnings(&capture).len(), 1, "QuickJS length {length}");
    }
    for index in [format!("{}", cap + 1), "2147483648".to_string()] {
        capture.clear();
        let block = drain_lua(&format!(
            "{{ input = {{ commands = {{ {{ command = 'jump' }}, [{index}] = {{ command = 'dash' }} }} }} }}"
        ))
        .expect("the block drains");
        assert!(block.commands.is_empty(), "Luau index {index}");
        capture.assert_logged_once(Level::Warn, "`input.commands` must be a list");
        assert_eq!(warnings(&capture).len(), 1, "Luau index {index}");
    }
}

#[test]
fn input_block_wrongly_typed_entry_fields_drop_alone_with_one_warning_each() {
    let capture = LogCapture::start();
    let expected = Some(ModInputBlock {
        commands: vec![ModInputCommand {
            gamepad: Some(vec![binding("south", None, None)]),
            ..command(1, "jump")
        }],
        glyphs: ModInputGlyphs::default(),
    });
    let fields = [
        "`label` must be a string in `input.commands` entry 1 (`jump`); ignoring it",
        "`category` must be a string in `input.commands` entry 1 (`jump`); ignoring it",
        "`order` must be a number in `input.commands` entry 1 (`jump`); ignoring it",
        "`show` must be a boolean in `input.commands` entry 1 (`jump`); ignoring it",
    ];
    assert_eq!(
        drain_js(
            "{ input: { commands: [{ command: 'jump', label: 3, category: true, order: '30', show: 'yes', gamepad: [{ input: 'south' }] }] } }"
        ),
        expected
    );
    for field in fields {
        capture.assert_logged_once(Level::Warn, field);
    }
    assert_eq!(warnings(&capture).len(), fields.len());
    capture.clear();
    assert_eq!(
        drain_lua(
            "{ input = { commands = { { command = 'jump', label = 3, category = true, order = '30', show = 'yes', gamepad = { { input = 'south' } } } } } }"
        ),
        expected
    );
    for field in fields {
        capture.assert_logged_once(Level::Warn, field);
    }
    assert_eq!(warnings(&capture).len(), fields.len());
}

#[test]
fn input_block_replaced_copy_shape_problems_log_at_info_naming_it_replaced() {
    // The drain half of a replaced copy's trail: its shape findings log at
    // info, without a consequence, and nothing warns. Both copies drain; the
    // engine keeps the last.
    let capture = LogCapture::start();
    let expected = Some(ModInputBlock {
        commands: vec![
            ModInputCommand {
                keyboard_mouse: Some(vec![binding("KeyJ", None, Some(9.0))]),
                ..command(1, "jump")
            },
            command(2, "dash"),
            ModInputCommand {
                order: Some(4.0),
                ..command(3, "jump")
            },
        ],
        glyphs: ModInputGlyphs::default(),
    });
    let traces = [
        "`order` must be a number in `input.commands` entry 1 (`jump`, replaced by entry 3)",
        "`gamepad` must be an array of at most 4096 bindings in `input.commands` entry 1 (`jump`, replaced by entry 3)",
    ];
    assert_eq!(
        drain_js(
            "{ input: { commands: [
                { command: 'jump', order: '30', gamepad: 'south', keyboardMouse: [{ input: 'KeyJ', threshold: 9 }] },
                { command: 'dash' },
                { command: 'jump', order: 4 },
            ] } }"
        ),
        expected
    );
    for trace in traces {
        capture.assert_logged_once(Level::Info, trace);
    }
    let js_infos = infos(&capture);
    assert!(
        js_infos
            .iter()
            .all(|line| !line.contains("ignoring") && !line.contains("engine default")),
        "a replaced copy's trace states no consequence: {js_infos:?}"
    );
    assert_not_warned(&capture);
    capture.clear();
    assert_eq!(
        drain_lua(
            "{ input = { commands = {
                { command = 'jump', order = '30', gamepad = 'south', keyboardMouse = { { input = 'KeyJ', threshold = 9 } } },
                { command = 'dash' },
                { command = 'jump', order = 4 },
            } } }"
        ),
        expected
    );
    assert_eq!(infos(&capture), js_infos);
    assert_not_warned(&capture);
}

#[test]
fn input_block_device_class_that_is_not_an_array_warns_once_and_keeps_the_engine_default() {
    let capture = LogCapture::start();
    let expected = Some(ModInputBlock {
        commands: vec![ModInputCommand {
            keyboard_mouse: None,
            gamepad: Some(vec![binding("south", None, None)]),
            ..command(1, "jump")
        }],
        glyphs: ModInputGlyphs::default(),
    });
    let warning = "`keyboardMouse` must be an array of at most 4096 bindings in `input.commands` entry 1 (`jump`); the engine default applies";
    for js in [
        "{ input: { commands: [{ command: 'jump', keyboardMouse: 'Space', gamepad: [{ input: 'south' }] }] } }",
        "{ input: { commands: [{ command: 'jump', keyboardMouse: {}, gamepad: [{ input: 'south' }] }] } }",
        "{ input: { commands: [{ command: 'jump', keyboardMouse: { input: 'Space' }, gamepad: [{ input: 'south' }] }] } }",
    ] {
        capture.clear();
        assert_eq!(drain_js(js), expected, "QuickJS fixture `{js}`");
        capture.assert_logged_once(Level::Warn, warning);
        assert_eq!(warnings(&capture).len(), 1);
    }
    for luau in [
        "{ input = { commands = { { command = 'jump', keyboardMouse = 'Space', gamepad = { { input = 'south' } } } } } }",
        // A keyed table is an object, not a list.
        "{ input = { commands = { { command = 'jump', keyboardMouse = { input = 'Space' }, gamepad = { { input = 'south' } } } } } }",
    ] {
        capture.clear();
        assert_eq!(drain_lua(luau), expected, "Luau fixture `{luau}`");
        capture.assert_logged_once(Level::Warn, warning);
        assert_eq!(warnings(&capture).len(), 1);
    }
}

#[test]
fn input_block_luau_device_list_with_a_gap_keeps_a_hole_for_engine_diagnosis() {
    // A gapped device list is a list with a hole, which drains to an empty
    // input the engine diagnoses (falling back on that class), as a JS
    // `undefined` binding does. The drain itself stays silent.
    let capture = LogCapture::start();
    let expected = Some(ModInputBlock {
        commands: vec![ModInputCommand {
            keyboard_mouse: Some(vec![
                binding("Space", None, None),
                binding("", None, None),
                binding("KeyJ", None, None),
            ]),
            ..command(1, "jump")
        }],
        glyphs: ModInputGlyphs::default(),
    });
    assert_eq!(
        drain_lua(
            "{ input = { commands = { { command = 'jump', keyboardMouse = { [1] = { input = 'Space' }, [3] = { input = 'KeyJ' } } } } } }"
        ),
        expected
    );
    assert_eq!(
        drain_js(
            "{ input: { commands: [{ command: 'jump', keyboardMouse: [{ input: 'Space' }, undefined, { input: 'KeyJ' }] }] } }"
        ),
        expected
    );
    assert_not_warned(&capture);
}

/// Malformed binding entries keep their slot in a form the engine diagnoses,
/// so the drain itself stays silent: one diagnostic per malformed binding.
fn assert_malformed_bindings(bindings: Option<ModInputBlock>, runtime: &str) {
    let block = bindings.unwrap_or_else(|| panic!("{runtime}: block must drain"));
    let [jump] = block.commands.as_slice() else {
        panic!("{runtime}: expected one command, got {:?}", block.commands);
    };
    let entries = jump
        .keyboard_mouse
        .as_ref()
        .unwrap_or_else(|| panic!("{runtime}: keyboardMouse must drain"));
    assert_eq!(entries.len(), 6, "{runtime}: every entry keeps its slot");
    // Not an object.
    assert_eq!(entries[0], binding("", None, None), "{runtime}");
    // Missing input.
    assert_eq!(entries[1], binding("", Some("tap"), None), "{runtime}");
    // Input not a string.
    assert_eq!(entries[2], binding("", None, None), "{runtime}");
    // Activator not a string.
    assert_eq!(entries[3], binding("Space", Some(""), None), "{runtime}");
    // Threshold not a number.
    assert_eq!(entries[4].input, "Space", "{runtime}");
    assert_eq!(entries[4].activator.as_deref(), Some("hold"), "{runtime}");
    assert!(
        entries[4].threshold.is_some_and(f64::is_nan),
        "{runtime}: a non-number threshold drains to NaN, got {:?}",
        entries[4].threshold
    );
    // A well-formed neighbour is untouched.
    assert_eq!(entries[5], binding("KeyJ", None, Some(0.5)), "{runtime}");
}

#[test]
fn input_block_malformed_binding_entries_keep_their_slot_for_engine_diagnosis() {
    let capture = LogCapture::start();
    assert_malformed_bindings(
        drain_js(
            "{ input: { commands: [{ command: 'jump', keyboardMouse: [
                'Space',
                { activator: 'tap' },
                { input: 32 },
                { input: 'Space', activator: 1 },
                { input: 'Space', activator: 'hold', threshold: '0.3' },
                { input: 'KeyJ', threshold: 0.5 },
            ] }] } }",
        ),
        "QuickJS",
    );
    assert_malformed_bindings(
        drain_lua(
            "{ input = { commands = { { command = 'jump', keyboardMouse = {
                'Space',
                { activator = 'tap' },
                { input = 32 },
                { input = 'Space', activator = 1 },
                { input = 'Space', activator = 'hold', threshold = '0.3' },
                { input = 'KeyJ', threshold = 0.5 },
            } } } } }",
        ),
        "Luau",
    );
    assert_not_warned(&capture);
}

#[test]
fn input_block_malformed_glyphs_warn_once_and_drop_alone() {
    let capture = LogCapture::start();
    let not_an_object = Some(ModInputBlock::default());
    assert_eq!(
        drain_js("{ input: { glyphs: 'ui/glyphs' } }"),
        not_an_object
    );
    capture.assert_logged_once(Level::Warn, "`input.glyphs` must be an object");
    capture.clear();
    assert_eq!(
        drain_lua("{ input = { glyphs = 'ui/glyphs' } }"),
        not_an_object
    );
    capture.assert_logged_once(Level::Warn, "`input.glyphs` must be an object");

    let bad_family = Some(ModInputBlock {
        commands: Vec::new(),
        glyphs: ModInputGlyphs {
            keyboard_mouse: Some("ui/glyphs/kbm".to_string()),
            xbox: None,
            ..ModInputGlyphs::default()
        },
    });
    capture.clear();
    assert_eq!(
        drain_js("{ input: { glyphs: { keyboardMouse: 'ui/glyphs/kbm', xbox: 7 } } }"),
        bad_family
    );
    capture.assert_logged_once(Level::Warn, "`input.glyphs.xbox` must be a string");
    assert_eq!(warnings(&capture).len(), 1);
    capture.clear();
    assert_eq!(
        drain_lua("{ input = { glyphs = { keyboardMouse = 'ui/glyphs/kbm', xbox = 7 } } }"),
        bad_family
    );
    capture.assert_logged_once(Level::Warn, "`input.glyphs.xbox` must be a string");
    assert_eq!(warnings(&capture).len(), 1);
}

#[test]
fn input_block_cyclic_binding_value_terminates_as_an_empty_input() {
    let capture = LogCapture::start();
    let expected = Some(ModInputBlock {
        commands: vec![ModInputCommand {
            keyboard_mouse: Some(vec![binding("", None, None)]),
            ..command(1, "jump")
        }],
        glyphs: ModInputGlyphs::default(),
    });
    let js = eval_js(
        "const loop = {}; loop.input = loop; ({ input: { commands: [{ command: 'jump', keyboardMouse: [loop] }] } })",
        |_, value| {
            let obj = Object::from_value(value).expect("fixture must evaluate to an object");
            drain_input_block_js(&obj, SCOPE).expect("an input block never rejects the manifest")
        },
    );
    assert_eq!(js, expected);
    assert_eq!(
        drain_lua_chunk(
            "local loop = {}; loop.input = loop; return { input = { commands = { { command = 'jump', keyboardMouse = { loop } } } } }"
        ),
        expected
    );
    assert_not_warned(&capture);
}

#[test]
fn input_block_aliased_lists_past_the_value_budget_warn_once_and_drain_to_none() {
    // Every list is at the cap, but each entry reuses the same device list, so
    // the tree holds far more values than the VM heap does.
    let capture = LogCapture::start();
    let js = drain_js(&format!(
        "(() => {{ const kb = Array({MAX_AUTHORED_LIST_LEN}).fill({{ input: 'ShiftLeft' }}); const entry = {{ command: 'dash', keyboardMouse: kb, gamepad: kb }}; return {{ input: {{ commands: Array({MAX_AUTHORED_LIST_LEN}).fill(entry) }} }}; }})()"
    ));
    assert_eq!(js, None);
    let expected = format!("`input` holds more than {MAX_AUTHORED_VALUES} values; ignoring it");
    capture.assert_logged_once(Level::Warn, &expected);
    assert_eq!(warnings(&capture).len(), 1);
    capture.clear();
    let luau = drain_lua_chunk(&format!(
        "local kb = {{}}; for i = 1, {MAX_AUTHORED_LIST_LEN} do kb[i] = {{ input = 'ShiftLeft' }} end; local entry = {{ command = 'dash', keyboardMouse = kb, gamepad = kb }}; local commands = {{}}; for i = 1, {MAX_AUTHORED_LIST_LEN} do commands[i] = entry end; return {{ input = {{ commands = commands }} }}"
    ));
    assert_eq!(luau, None);
    capture.assert_logged_once(Level::Warn, &expected);
    assert_eq!(warnings(&capture).len(), 1);
}

#[test]
fn input_block_holes_spend_the_value_budget_alike_in_both_runtimes() {
    // A list holding one value in its last slot allocates every slot before
    // it. QuickJS reads each hole; Luau never visits them, so its holes are
    // charged up front, or a few aliased lists would allocate unbounded.
    let capture = LogCapture::start();
    let expected = format!("`input` holds more than {MAX_AUTHORED_VALUES} values; ignoring it");
    let js = drain_js(&format!(
        "(() => {{ const sparse = []; sparse[{MAX_AUTHORED_LIST_LEN} - 1] = {{ input: 'ShiftLeft' }}; const entry = {{ command: 'dash', keyboardMouse: sparse }}; return {{ input: {{ commands: Array(64).fill(entry) }} }}; }})()"
    ));
    assert_eq!(js, None);
    capture.assert_logged_once(Level::Warn, &expected);
    capture.clear();
    let luau = drain_lua_chunk(&format!(
        "local entry = {{ command = 'dash', keyboardMouse = {{ [{MAX_AUTHORED_LIST_LEN}] = {{ input = 'ShiftLeft' }} }} }}; local commands = {{}}; for i = 1, 64 do commands[i] = entry end; return {{ input = {{ commands = commands }} }}"
    ));
    assert_eq!(luau, None);
    capture.assert_logged_once(Level::Warn, &expected);
}

#[test]
fn input_block_lone_surrogate_string_or_key_degrades_in_quickjs_instead_of_failing() {
    // A lone surrogate has no UTF-8 form. As a value it degrades like any
    // other unusable value, and as a key it makes its object unusable, the
    // way Luau treats a non-UTF-8 string; the manifest never fails over it.
    let block = drain_js(
        r#"{ input: { commands: [{ command: 'jump', label: '\uD800', keyboardMouse: [{ input: 'KeyJ' }] }] } }"#,
    )
    .expect("the block drains");
    let [jump] = block.commands.as_slice() else {
        panic!("expected one command, got {:?}", block.commands);
    };
    assert_eq!(jump.keyboard_mouse, Some(vec![binding("KeyJ", None, None)]));
    assert!(
        drain_js(
            r#"{ input: { commands: [{ command: 'jump', '\uD800': 1 }, { command: '\uD800' }] } }"#
        )
        .is_some()
    );
}
