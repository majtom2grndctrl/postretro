// A mod on disk, its menus and one level over a windowless App, for tests of
// what a control may do: boot, hot reload and level load run the engine's own.
// See: context/lib/testing_guide.md

use std::time::{Duration, Instant};

use postretro_entities::{EntityId, SlotValue, Transform};
use postretro_level_format::data_script::DataScriptSection;
use postretro_scripting_core::primitives_registry::PrimitiveRegistry;
use postretro_scripting_core::runtime::{PressFaultPolicy, ScriptRuntime, ScriptRuntimeConfig};
use postretro_scripting_core::ui::expressions::retain_trees_with_bound_expressions;
use postretro_test_log_capture::LogCapture;
use postretro_ui::modal_stack::ScopeTier;
use postretro_ui::tree::FocusRect;
use serde_json::{Value, json};

use super::window_modes::menu_tests::draw_data;
use crate::App;
use crate::input::{PhysicalInput, PointerPos, UiCaptureMode, UiIntentPayload};
use crate::startup::lifecycle::tests::{
    install_capture_world_as, level_world, script_ctx, test_app,
};

pub(super) const MENU: &str = "menu";

/// The stores every mod here declares: a game option the host shares, one value
/// for each player, and two slots of this machine's own.
const STORES: &str = r#"{ namespace: "game", schema: {
  difficulty: { type: "number", default: 1, network: "shared" },
  name: { type: "string", default: "", network: "shared" },
  cash: { type: "number", default: 0, perOwner: true, network: "ownerPrivate" },
  belt: { type: "number", default: 0, perOwner: true, network: "ownerPrivate" },
  volume: { type: "number", default: 1 },
  nick: { type: "string", default: "" },
} }"#;

pub(super) fn button(id: &str, on_press: &str) -> Value {
    json!({ "kind": "button", "id": id, "label": id, "onPress": on_press })
}

pub(super) fn slider(id: &str, slot: &str) -> Value {
    json!({
        "kind": "slider", "id": id, "label": id, "min": 0, "max": 10, "step": 1,
        "bind": { "slot": slot }, "capturesNav": ["nav.left", "nav.right"],
    })
}

pub(super) fn tree(name: &str, children: Vec<Value>) -> Value {
    json!({
        "name": name,
        "tree": {
            "anchor": "center", "offset": [0, 0], "captureMode": "capture",
            "root": {
                "kind": "vstack", "gap": 8, "padding": 8, "align": "start",
                "focus": { "policy": "linear" }, "children": children,
            },
        },
    })
}

/// A reaction whose body is one step.
pub(super) fn body(name: &str, primitive: &str, args: Value) -> Value {
    json!({ "name": name, "primitive": primitive, "args": args })
}

pub(super) fn sequence(name: &str, steps: Vec<Value>) -> Value {
    json!({ "name": name, "sequence": steps })
}

pub(super) fn system(primitive: &str, args: Value) -> Value {
    json!({ "primitive": primitive, "args": args })
}

pub(super) fn fire(name: &str) -> Value {
    json!({ "id": "@fire", "primitive": "fire", "args": { "event": name } })
}

/// A `fire` step that asks for what `handle` names.
pub(super) fn fire_ask(handle: Value) -> Value {
    json!({ "id": "@fire", "primitive": "fire", "args": { "ask": handle } })
}

pub(super) fn wait() -> Value {
    json!({ "id": "@wait", "primitive": "wait", "args": { "durationMs": 50, "interruptible": false } })
}

pub(super) fn set_state(slot: &str, value: Value) -> Value {
    system("setState", json!({ "slot": slot, "value": value }))
}

/// A mod root whose start script declares `trees` and `reactions`.
pub(super) fn mod_root(trees: &[Value], reactions: &[Value]) -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    write_mod(&root, trees, reactions);
    root
}

pub(super) fn write_mod(root: &tempfile::TempDir, trees: &[Value], reactions: &[Value]) {
    write_mod_with(root, trees, reactions, json!({}));
}

/// What a mod must register before anything in it may ask: the transaction `buy`,
/// eight shells for 50 cash, and the player request `wave`.
pub(super) fn sells_and_hears() -> Value {
    let amount = |name: &str, amount: u32| {
        json!({
            "kind": "resource", "resource": { "kind": "resource", "name": name }, "amount": amount,
        })
    };
    json!({
        "transactions": [{
            "kind": "transaction", "name": "buy",
            "cost": [amount("cash", 50)], "gives": [amount("shells", 8)],
        }],
        "playerRequests": [handle("playerRequest", "wave")],
    })
}

pub(super) fn handle(kind: &str, name: &str) -> Value {
    json!({ "kind": kind, "name": name })
}

/// [`write_mod`], with `keys` beside the manifest's own.
pub(super) fn write_mod_with(
    root: &tempfile::TempDir,
    trees: &[Value],
    reactions: &[Value],
    keys: Value,
) {
    let mut manifest = json!({
        "name": "Menus", "id": "menus", "version": "1",
        "frontend": {
            "menuTree": MENU,
            "camera": { "position": [0, 0, 0], "yaw": 0, "pitch": 0 },
        },
        "resources": [
            { "kind": "resource", "name": "shells", "max": {
                "op": "add",
                "a": { "op": "const", "value": 8 },
                "b": { "op": "mul",
                    "a": { "op": "const", "value": 4 },
                    "b": { "op": "input", "name": "game.belt" },
                },
            } },
            { "kind": "resource", "name": "cash", "max": 999 },
        ],
        "uiTrees": trees,
        "reactions": reactions,
    });
    for (key, value) in keys.as_object().unwrap() {
        manifest[key] = value.clone();
    }
    let script =
        format!("globalThis.__postretroModManifest = {{ ...{manifest}, stores: [{STORES}] }};");
    std::fs::write(root.path().join("start-script.js"), script).unwrap();
}

/// Mod init and the boot drain over `root`, up to its menu on screen. An error
/// is what stops the boot.
pub(super) fn boot(
    root: &tempfile::TempDir,
    press_faults: PressFaultPolicy,
) -> Result<App, String> {
    let mut app = test_app();
    let ctx = script_ctx(&app);
    let mut primitives = PrimitiveRegistry::new();
    crate::scripting::primitives::register_all(&mut primitives, ctx.clone());
    crate::coop_fixture_tests::registries(&mut app, &ctx);
    let session = app.session.as_mut().unwrap();
    let scripting = &mut session.scripting;
    scripting.script_runtime = ScriptRuntime::new(
        &primitives,
        &ScriptRuntimeConfig {
            skip_identity_enforcement: true,
            press_faults,
            ..Default::default()
        },
        &ctx,
    )
    .unwrap();
    scripting
        .script_runtime
        .run_mod_init(root.path())
        .map_err(|error| error.to_string())?;
    let manifest = scripting.script_runtime.mod_manifest().unwrap();
    session.frontend = manifest.frontend.clone();
    let trees = manifest.ui_trees.clone();
    session.scripting.drain_manifest_registrations();
    let trees = retain_trees_with_bound_expressions(trees, &ctx);
    session
        .modal_stack
        .register_script_trees(trees, ScopeTier::Mod);
    assert!(app.present_frontend_menu(), "the mod's menu is up");
    Ok(app)
}

/// Let the running engine pick up what `root` holds now. An error is what refused
/// the reload, as `log` heard it.
pub(super) fn hot_reload(
    app: &mut App,
    root: &tempfile::TempDir,
    log: &LogCapture,
) -> Result<(), String> {
    log.clear();
    let runtime = &mut app.session.as_mut().unwrap().scripting.script_runtime;
    let generation = runtime
        .enqueue_staged_manifest_build(root.path())
        .unwrap()
        .expect("a debug build reloads");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        app.poll_staged_manifest_results();
        let runtime = &app.session.as_ref().unwrap().scripting.script_runtime;
        if runtime.committed_staged_manifest_generation() == Some(generation) {
            return Ok(());
        }
        let refused = log
            .records()
            .into_iter()
            .find(|record| record.message.contains("rejected before commit"));
        if let Some(refused) = refused {
            return Err(refused.message);
        }
        assert!(
            Instant::now() < deadline,
            "the reload answers: {:?}",
            log.records()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Load a level whose script returns `manifest`, as the one a session plays or,
/// when `backdrop` is set, as the one behind the frontend.
pub(super) fn load_level(app: &mut App, manifest: Value, backdrop: bool) {
    let dir = tempfile::tempdir().unwrap();
    let entry = dir.path().join("level.ts");
    std::fs::write(
        &entry,
        format!("export function setupLevel() {{ return {manifest}; }}"),
    )
    .unwrap();
    let mut world = level_world("press", 1);
    world.data_script = Some(DataScriptSection {
        compiled_bytes: postretro_script_compiler::bundle_entry(&entry)
            .expect("the level script bundles")
            .into_bytes(),
        source_path: "level.ts".to_string(),
    });
    let tags = app.active_level_tags.clone();
    install_capture_world_as(app, &world, &tags, backdrop);
    app.rebuild_active_system_reaction_bindings();
    let ctx = script_ctx(app);
    let session = app.session.as_mut().unwrap();
    session.session_players.begin_level(
        !backdrop,
        None,
        None,
        &ctx.registry.borrow(),
        &mut ctx.slot_table.borrow_mut(),
    );
    if !backdrop {
        session.modal_stack.clear_pushed();
    }
    app.level = Some(world);
}

/// A body for this machine's player, which a level with no start gives nobody.
pub(super) fn spawn_local_player(app: &App) -> EntityId {
    let ctx = script_ctx(app);
    let mut registry = ctx.registry.borrow_mut();
    let pawn = registry.spawn(Transform::default());
    registry.mark_local_player_pawn(pawn).unwrap();
    pawn
}

/// Put `name` on top and press `id` in it, then run what the press queued.
pub(super) fn press_in(app: &mut App, name: &str, id: &str) {
    let session = app.session.as_mut().unwrap();
    if session.modal_stack.active_name() != Some(name) {
        session.modal_stack.push_named(name, None);
    }
    press(app, id);
}

pub(super) fn press(app: &mut App, id: &str) {
    draw_data(app);
    app.fire_focused_button_activation(Some(id));
    app.dispatch_system_commands();
}

/// One frame of a menu, in production order: read last frame's input, step the
/// focus, run what was pressed, then draw.
pub(super) fn frame(app: &mut App) {
    let dispatch = &mut app.session.as_mut().unwrap().ui_dispatch;
    let intents = dispatch.take_ready();
    dispatch.advance_frame();
    app.run_ui_focus_step(&intents, false, "unused", 0.016);
    app.dispatch_system_commands();
    draw_data(app);
}

/// Press a key or a pad button once, as its device binds it.
pub(super) fn tap(app: &mut App, input: PhysicalInput) {
    let session = app.session.as_mut().unwrap();
    session.ui_dispatch.set_mode(UiCaptureMode::Capture);
    let context = session.ui_nav_context();
    let nav = session
        .bindings
        .ui_nav()
        .intent_for(input, context)
        .unwrap_or_else(|| panic!("{input:?} navigates"));
    session
        .ui_dispatch
        .dispatch_event(Some(UiIntentPayload::Nav(nav)));
    frame(app);
    frame(app);
    app.session.as_mut().unwrap().ui_focus.release_repeat();
}

/// Click the middle of the widget `id`, as last drawn.
pub(super) fn click(app: &mut App, id: &str) {
    let [x, y, w, h] = exported(app, id).rect;
    let pos = PointerPos {
        x: f64::from(x + w * 0.5),
        y: f64::from(y + h * 0.5),
    };
    app.cursor_pos = Some(pos);
    let dispatch = &mut app.session.as_mut().unwrap().ui_dispatch;
    dispatch.set_mode(UiCaptureMode::Capture);
    dispatch.press_pointer(Some(pos), true);
    dispatch.release_pointer(Some(pos));
    frame(app);
    frame(app);
    app.cursor_pos = None;
}

/// What the last drawn frame exported for the widget `id`.
pub(super) fn exported(app: &App, id: &str) -> FocusRect {
    let rects = app.session.as_ref().unwrap().ui_focus_rects.as_ref();
    rects
        .and_then(|rects| rects.rects.iter().find(|rect| rect.id == id))
        .unwrap_or_else(|| panic!("`{id}` is exported"))
        .clone()
}

pub(super) fn slot(app: &App, name: &str) -> Option<SlotValue> {
    let ctx = script_ctx(app);
    let slots = ctx.slot_table.borrow();
    slots
        .get(name)
        .unwrap_or_else(|| panic!("`{name}` is declared"))
        .value
        .clone()
}
