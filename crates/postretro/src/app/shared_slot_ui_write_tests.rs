// Who may write a slot the host shares from a button, a slider or a text field,
// and that the dev mod's own menus keep to it.
// See: context/lib/ui.md §4

use log::Level;
use postretro_entities::SlotValue;
use postretro_scripting_core::runtime::PressFaultPolicy::Refuse;
use postretro_scripting_core::ui::press_rules::{
    PressRules, SharedSlotWrites, button_sources, commit_sources, live_slot_owner,
};
use postretro_test_log_capture::LogCapture;
use postretro_ui::modal_stack::ScopeTier;
use serde_json::json;

use super::press_test_fixtures::*;
use super::window_modes::menu_tests::draw_data;
use crate::App;
use crate::input::{NavIntent, UiIntent, UiIntentPayload};
use crate::startup::lifecycle::tests::{connect_test_app_as_client, script_ctx};

const KEYBOARD: &str = "keyboard";

/// A menu that sets the host's option three ways, beside three that set this
/// machine's own.
fn options_mod() -> tempfile::TempDir {
    let field = |name: &str, slot: &str| {
        body(
            name,
            "showDialog",
            json!({ "tree": KEYBOARD, "commitTarget": slot }),
        )
    };
    let mut keyboard = tree(KEYBOARD, vec![button("done", "ui.commitTextEntry")]);
    keyboard["tree"]["textEntryTarget"] = json!("ui.textEntry");
    let mut direct = tree("direct", vec![button("done", "ui.commitTextEntry")]);
    direct["tree"]["textEntryTarget"] = json!("game.name");
    mod_root(
        &[
            tree(
                MENU,
                vec![
                    button("hard", "hard"),
                    slider("level", "game.difficulty"),
                    button("name", "editName"),
                    button("mute", "mute"),
                    slider("volume", "game.volume"),
                    button("nick", "editNick"),
                ],
            ),
            keyboard,
            direct,
        ],
        &[
            sequence("hard", vec![set_state("game.difficulty", json!(3))]),
            field("editName", "game.name"),
            sequence("mute", vec![set_state("game.volume", json!(3))]),
            field("editNick", "game.nick"),
        ],
    )
}

fn intents(app: &mut App, payloads: &[UiIntentPayload]) {
    let intents: Vec<UiIntent> = payloads
        .iter()
        .map(|payload| UiIntent {
            seq: 0,
            payload: payload.clone(),
        })
        .collect();
    draw_data(app);
    let consumed = app.resolve_text_entry_intents(&intents);
    app.run_ui_focus_step(&intents, consumed, "unused", 0.016);
    app.dispatch_system_commands();
}

/// Step the slider `id` once to the right.
fn step_slider(app: &mut App, id: &str) {
    let nav = |app: &mut App, nav| {
        intents(app, &[UiIntentPayload::Nav(nav)]);
        app.session.as_mut().unwrap().ui_focus.release_repeat();
    };
    for direction in [NavIntent::Up, NavIntent::Down] {
        for _ in 0..8 {
            if app.ui_focused_id.as_deref() != Some(id) {
                nav(app, direction);
            }
        }
    }
    assert_eq!(app.ui_focused_id.as_deref(), Some(id));
    nav(app, NavIntent::Right);
}

/// Open the field behind `id`, type into it and commit.
fn enter_text(app: &mut App, id: &str, text: &str) {
    press(app, id);
    intents(app, &[UiIntentPayload::Text(text.to_string())]);
    intents(app, &[UiIntentPayload::Enter]);
}

fn number(app: &App, name: &str) -> f32 {
    match slot(app, name) {
        Some(SlotValue::Number(value)) => value,
        other => panic!("`{name}` holds {other:?}"),
    }
}

fn text(app: &App, name: &str) -> String {
    match slot(app, name) {
        Some(SlotValue::String(value)) => value,
        other => panic!("`{name}` holds {other:?}"),
    }
}

fn host(app: &mut App) {
    app.session.as_mut().unwrap().net_endpoint =
        crate::netcode::NetEndpoint::from_role(&crate::netcode::NetRole::Host { port: 0 }, None)
            .unwrap();
}

/// A named arrangement of a booted app.
type Setting = (&'static str, fn(&mut App));

#[test]
fn button_slider_text_entry_allowed_at_solo_or_host_frontend_refused_on_guest_and_in_level_and_dev_menus_pass()
 {
    let log = LogCapture::start();
    let root = options_mod();
    let show_menu = |app: &mut App| {
        let stack = &mut app.session.as_mut().unwrap().modal_stack;
        if stack.active_name() != Some(MENU) {
            stack.push_named(MENU, None);
        }
    };

    let allowed: [Setting; 2] = [
        ("solo, over a backdrop", |app| {
            load_level(app, json!({}), true)
        }),
        ("host, over a backdrop", |app| {
            host(app);
            load_level(app, json!({}), true);
        }),
    ];
    for (setting, arrange) in allowed {
        let mut app = boot(&root, Refuse).expect("a game option is a mod's to set");
        arrange(&mut app);
        log.clear();
        press(&mut app, "hard");
        assert_eq!(number(&app, "game.difficulty"), 3.0, "{setting}");
        step_slider(&mut app, "level");
        assert_eq!(number(&app, "game.difficulty"), 4.0, "{setting}");
        enter_text(&mut app, "name", "Hades");
        assert_eq!(text(&app, "game.name"), "Hades", "{setting}");
        assert!(
            log.records().iter().all(|r| r.level > Level::Error),
            "{setting}: {:?}",
            log.records()
        );
    }

    let refused: [Setting; 4] = [
        ("solo in a level", |app| load_level(app, json!({}), false)),
        ("host in a level", |app| {
            host(app);
            load_level(app, json!({}), false);
        }),
        ("guest in a level", |app| {
            connect_test_app_as_client(app);
            load_level(app, json!({}), false);
        }),
        ("guest at the menu", |app| {
            connect_test_app_as_client(app);
            load_level(app, json!({}), true);
        }),
    ];
    for (setting, arrange) in refused {
        let mut app = boot(&root, Refuse).unwrap();
        arrange(&mut app);
        show_menu(&mut app);
        log.clear();
        press(&mut app, "hard");
        step_slider(&mut app, "level");
        enter_text(&mut app, "name", "Hades");
        assert_eq!(number(&app, "game.difficulty"), 1.0, "{setting}");
        assert_eq!(text(&app, "game.name"), "", "{setting}");
        assert_eq!(text(&app, "ui.textEntry"), "", "{setting}: nothing lingers");
        for error in [
            "button `hard` of tree `menu`: step 1 (`setState`) of reaction `hard` writes shared slot `game.difficulty`",
            "slider `level` of tree `menu` did nothing: it writes shared slot `game.difficulty`",
            "the text field of dialog `keyboard` did nothing: it writes shared slot `game.name`",
        ] {
            log.assert_logged_once(Level::Error, error);
        }

        // A tree typing straight into the slot is the same write.
        let stack = &mut app.session.as_mut().unwrap().modal_stack;
        stack.push_named("direct", None);
        for letter in ["H", "i"] {
            intents(&mut app, &[UiIntentPayload::Text(letter.to_string())]);
        }
        assert_eq!(text(&app, "game.name"), "", "{setting}");
        log.assert_logged_once(
            Level::Error,
            "the text field of dialog `direct` did nothing",
        );
        app.session.as_mut().unwrap().modal_stack.pop();

        // This machine's own slots are its own everywhere.
        log.clear();
        press(&mut app, "mute");
        assert_eq!(number(&app, "game.volume"), 3.0, "{setting}");
        step_slider(&mut app, "volume");
        assert_eq!(number(&app, "game.volume"), 4.0, "{setting}");
        enter_text(&mut app, "nick", "Ada");
        assert_eq!(text(&app, "game.nick"), "Ada", "{setting}");
        assert!(
            log.records().iter().all(|r| r.level > Level::Error),
            "{setting}: {:?}",
            log.records()
        );
    }

    drop(log);
    the_dev_menus_break_no_rule();
}

/// The shipped mod's menus: at the frontend, and every tree a pause opens onto.
fn the_dev_menus_break_no_rule() {
    let content = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/dev");
    let bundle = postretro_script_compiler::bundle_entry(&content.join("start-script.ts"))
        .expect("the dev mod bundles");
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("start-script.js"), bundle).unwrap();
    let app = boot(&root, Refuse).expect("no press in the dev mod changes the game");

    let ctx = script_ctx(&app);
    let slots = ctx.slot_table.borrow();
    let registry = ctx.data_registry.borrow();
    let reactions = || {
        registry
            .global_reactions
            .iter()
            .map(|scoped| &scoped.reaction)
    };
    let rules = PressRules::new(reactions(), |slot: &str| live_slot_owner(&slots, slot));
    let stack = &app.session.as_ref().unwrap().modal_stack;
    let trees = stack.resolved_trees_in(ScopeTier::Mod);
    let count_in = |tree: &str| {
        trees
            .iter()
            .filter(|(name, _)| *name == tree)
            .map(|(name, tree)| button_sources(name, tree).len())
            .sum::<usize>()
    };
    assert!(count_in(postretro_ui::demo::PAUSE_MENU_NAME) > 2);
    assert!(count_in(app.frontend_menu_tree_name()) > 2);
    let mut presses: Vec<_> = trees
        .iter()
        .flat_map(|(name, tree)| button_sources(name, tree))
        .collect();
    presses.extend(commit_sources(reactions()));
    assert!(presses.len() > 50, "the dev menus have their buttons");
    for shared in [SharedSlotWrites::Allowed, SharedSlotWrites::Refused] {
        assert_eq!(rules.faults(&presses, shared), Vec::<String>::new());
    }
}
