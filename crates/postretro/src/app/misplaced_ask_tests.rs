// A `fire` that asks the host for something where nobody pressed: refused as the
// mod loads, as it hot reloads and as a level loads, and passed over if it runs.
// See: context/lib/ui.md §4

use log::Level;
use postretro_scripting_core::runtime::PressFaultPolicy::{LogAndRun, Refuse};
use postretro_test_log_capture::LogCapture;
use serde_json::{Value, json};

use super::press_test_fixtures::*;
use crate::startup::lifecycle::tests::script_ctx;

/// [`sells_and_hears`], and `keys`.
fn with(keys: Value) -> Value {
    let mut all = sells_and_hears();
    for (key, value) in keys.as_object().unwrap() {
        all[key] = value.clone();
    }
    all
}

/// What sets reactions off with no press behind them, and how the error names it.
fn firings() -> [(Value, &'static str); 3] {
    [
        (
            json!({ "triggerEvents": [{ "tag": "plate", "event": "enter", "fire": ["asks"] }] }),
            "trigger event `enter` of tag `plate` runs it",
        ),
        (
            json!({ "playerEvents": [{ "edge": "pickedUp", "fire": ["asks"] }] }),
            "player event `pickedUp()` runs it",
        ),
        (
            json!({ "crossings": [{ "slot": "game.volume", "above": 1, "fire": ["asks"] }] }),
            "a crossing of `game.volume` runs it",
        ),
    ]
}

/// A reaction that asks for `ask` as its second step.
fn asks(name: &str, ask: &Value) -> Value {
    sequence(
        name,
        vec![
            set_state("game.nick", json!("asked")),
            fire_ask(ask.clone()),
        ],
    )
}

#[test]
fn a_misplaced_fire_stops_the_boot_and_a_hot_reload_naming_its_step_and_what_runs_it() {
    let log = LogCapture::start();
    let trees = [tree(MENU, vec![button("asks", "asks")])];
    for (ask, called) in [
        (handle("transaction", "buy"), "transaction `buy`"),
        (handle("playerRequest", "wave"), "player request `wave`"),
    ] {
        for (keys, source) in firings() {
            let root = tempfile::tempdir().unwrap();
            let reactions = [asks("asks", &ask)];
            let names_it = |error: &str| {
                assert!(
                    error.contains("step 2 (`fire`) of reaction `asks`")
                        && error.contains(called)
                        && error.contains(source),
                    "{source}: {error}"
                );
            };
            write_mod_with(&root, &trees, &reactions, with(keys.clone()));
            names_it(&boot(&root, Refuse).err().expect("the boot stops"));

            // The button alone may run it.
            write_mod_with(&root, &trees, &reactions, sells_and_hears());
            let mut app = boot(&root, Refuse).unwrap();
            write_mod_with(&root, &trees, &reactions, with(keys));
            names_it(&hot_reload(&mut app, &root, &log).expect_err("the reload is refused"));
        }

        let root = tempfile::tempdir().unwrap();
        write_mod_with(&root, &trees, &[asks("levelLoad", &ask)], sells_and_hears());
        let error = boot(&root, Refuse).err().expect("the boot stops");
        assert!(error.contains("a level load runs it"), "{error}");
    }
}

#[test]
fn a_level_scripts_misplaced_fire_is_an_error_as_it_loads_and_asks_for_nothing() {
    let root = tempfile::tempdir().unwrap();
    write_mod_with(&root, &[tree(MENU, vec![])], &[], sells_and_hears());
    let mut app = boot(&root, Refuse).unwrap();
    let log = LogCapture::start();
    let wave = handle("playerRequest", "wave");
    load_level(
        &mut app,
        json!({ "reactions": [asks("levelLoad", &wave)] }),
        false,
    );
    log.assert_logged_once(
        Level::Error,
        "step 2 (`fire`) of reaction `levelLoad` asks for player request `wave`, and a level load runs it",
    );
    assert!(script_ctx(&app).asks.borrow_mut().take().is_empty());
}

/// A release engine boots such a mod; the step beside the `fire` still runs.
#[test]
fn a_misplaced_fire_that_runs_is_passed_over() {
    let root = tempfile::tempdir().unwrap();
    let reactions = [asks("levelLoad", &handle("transaction", "buy"))];
    write_mod_with(&root, &[tree(MENU, vec![])], &reactions, sells_and_hears());
    let mut app = boot(&root, LogAndRun).unwrap();
    load_level(&mut app, json!({}), false);
    spawn_local_player(&app);
    app.dispatch_system_commands();
    assert_eq!(
        slot(&app, "game.nick"),
        Some(postretro_entities::SlotValue::String("asked".to_owned()))
    );
    assert!(script_ctx(&app).asks.borrow_mut().take().is_empty());
}
