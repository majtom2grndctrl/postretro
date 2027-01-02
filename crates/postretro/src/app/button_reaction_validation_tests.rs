// What a button's `onPress` and a dialog's `onCommit` may run, from mod load and
// hot reload through level load to the press itself.
// See: context/lib/ui.md §4

use log::Level;
use postretro_entities::asks::PlayerAsk;
use postretro_entities::{PlayerKey, SlotValue};
use postretro_foundation::asks::{Ask, PressTarget};
use postretro_scripting_core::runtime::PressFaultPolicy::{LogAndRun, Refuse};
use postretro_test_log_capture::LogCapture;
use serde_json::{Value, json};

use super::press_test_fixtures::*;
use crate::startup::lifecycle::tests::{connect_test_app_as_client, script_ctx};

const CHANGES_GAME: &str = "changes the game";

/// Every step a press may not run, as the body a button fires directly, with
/// what the error says of it.
fn refused_steps() -> Vec<(&'static str, Value, &'static str)> {
    let step = |primitive: &'static str, tag: Option<&str>, args: Value| {
        let mut step = system(primitive, args);
        if let Some(tag) = tag {
            step["tag"] = json!(tag);
        }
        (primitive, step, CHANGES_GAME)
    };
    vec![
        step("grantHealth", Some("crew"), json!({ "amount": 5 })),
        step("applyDamage", Some("crew"), json!({ "amount": 5 })),
        step("moverStart", Some("door"), json!({})),
        step(
            "setSentiment",
            None,
            json!({ "from": "player", "to": "enemy", "value": 1 }),
        ),
        step(
            "setFriendlyFire",
            None,
            json!({ "from": "player", "to": "player", "damage": 1 }),
        ),
        step("setSkyControl", None, json!({ "name": "dusk", "value": 1 })),
        step("setGhostAudio", None, json!({ "volume": 0.2 })),
        (
            "setState",
            set_state("game.cash", json!(9)),
            "writes per-player slot `game.cash`",
        ),
    ]
}

/// `step` as the whole body of the reaction `name`.
fn whole_body(name: &str, step: &Value) -> Value {
    let mut reaction = step.clone();
    reaction["name"] = json!(name);
    reaction
}

/// A press that may run everywhere: it shows, sounds, and steers the game flow.
fn allowed_reactions() -> Vec<Value> {
    vec![
        sequence(
            "play",
            vec![
                system("playSound", json!({ "sound": "ui/click" })),
                fire("flicker"),
                set_state("game.volume", json!(0.5)),
                set_state("game.difficulty", json!(3)),
                wait(),
                system("checkpoint", json!({ "name": "door" })),
                system("saveRun", json!({})),
                system("leaveSession", json!({})),
                system("loadLevel", json!({ "map": "one" })),
            ],
        ),
        json!({
            "name": "flicker", "primitive": "setLightAnimation", "tag": "lamp",
            "args": { "periodMs": 200, "brightness": [1, 0] }, "onComplete": "click",
        }),
        body("click", "playSound", json!({ "sound": "ui/click" })),
    ]
}

fn allowed_menu() -> Value {
    tree(MENU, vec![button("play", "play")])
}

#[test]
fn debug_stops_boot_and_headless_rejects_hot_reload_release_disables_and_level_script_isolates() {
    let log = LogCapture::start();

    // Each refused step, reached four ways.
    for (primitive, step, rule) in refused_steps() {
        let mut completes = body("bad", "playSound", json!({ "sound": "a" }));
        completes["onComplete"] = json!("deep");
        let deep = whole_body("deep", &step);
        for (reactions, named) in [
            (
                vec![whole_body("bad", &step)],
                format!("`{primitive}` of reaction `bad` {rule}"),
            ),
            (
                vec![sequence("bad", vec![fire("deep")]), deep.clone()],
                format!("`{primitive}` of reaction `deep` {rule}"),
            ),
            (
                vec![completes, deep.clone()],
                format!("`{primitive}` of reaction `deep` {rule}"),
            ),
            (
                vec![sequence("bad", vec![wait(), fire("deep")]), deep.clone()],
                format!("`{primitive}` of reaction `deep` {rule}"),
            ),
        ] {
            let root = mod_root(&[tree(MENU, vec![button("go", "bad")])], &reactions);
            let error = boot(&root, Refuse).err().expect("the boot stops");
            assert!(
                error.contains("button `go` (root.children[0]) of tree `menu`")
                    && error.contains(&named),
                "{primitive}: {error}"
            );
        }
    }

    // One error names both bad buttons, each with its step.
    let heal = system("applyDamage", json!({ "amount": 5 }));
    let mut heal = heal;
    heal["tag"] = json!("crew");
    let bad_trees = [tree(
        MENU,
        vec![
            button("hurt", "hurt"),
            button("play", "play"),
            button("save", "late"),
        ],
    )];
    let mut bad_reactions = allowed_reactions();
    bad_reactions.extend([
        whole_body("hurt", &heal),
        sequence("late", vec![wait(), set_state("game.cash", json!(9))]),
    ]);
    let bad = mod_root(&bad_trees, &bad_reactions);
    let error = boot(&bad, Refuse).err().expect("the boot stops");
    for named in [
        "2 controls may not run",
        "button `hurt` (root.children[0]) of tree `menu`: `applyDamage` of reaction `hurt`",
        "button `save` (root.children[2]) of tree `menu`: step 2 (`setState`) of reaction `late`",
    ] {
        assert!(error.contains(named), "{named}: {error}");
    }
    assert!(!error.contains("`play`"), "{error}");

    // A mod whose buttons only present, save and steer boots and runs. Saving a
    // mistake over it changes nothing, and saving the fix commits.
    let root = mod_root(&[allowed_menu()], &allowed_reactions());
    let mut app = boot(&root, Refuse).expect("every press is allowed");
    load_level(&mut app, json!({}), true);
    press(&mut app, "play");
    assert_eq!(slot(&app, "game.volume"), Some(SlotValue::Number(0.5)));

    write_mod(&root, &bad_trees, &bad_reactions);
    let refused = hot_reload(&mut app, &root, &log).expect_err("the mistake is refused");
    assert!(refused.contains("button `hurt`") && refused.contains("button `save`"));
    press(&mut app, "play");
    let rects = app.session.as_ref().unwrap().ui_focus_rects.clone();
    let shown: Vec<_> = rects.unwrap().rects.into_iter().map(|r| r.id).collect();
    assert_eq!(shown, ["play"], "the old menu is still up");

    write_mod(
        &root,
        &[tree(MENU, vec![button("quiet", "quiet")])],
        &[sequence("quiet", vec![set_state("game.volume", json!(0))])],
    );
    hot_reload(&mut app, &root, &log).expect("the fix commits");
    press(&mut app, "quiet");
    assert_eq!(slot(&app, "game.volume"), Some(SlotValue::Number(0.0)));

    // In a release engine the same mistake is logged once and its button alone
    // is dead.
    log.clear();
    let mut app = boot(&bad, LogAndRun).expect("a release engine runs on");
    log.assert_logged_once(Level::Error, "2 controls may not run");
    load_level(&mut app, json!({}), true);
    press(&mut app, "save");
    log.assert_logged_once(
        Level::Error,
        "a press did nothing: button `save` of tree `menu`: step 2 (`setState`)",
    );
    press(&mut app, "play");
    assert_eq!(slot(&app, "game.volume"), Some(SlotValue::Number(0.5)));

    // A level script's bad button is an error as its level loads. It does
    // nothing, and its reaction still runs from what the host fires.
    let root = mod_root(&[allowed_menu()], &allowed_reactions());
    let mut app = boot(&root, Refuse).unwrap();
    log.clear();
    let own = sequence(
        "own",
        vec![
            set_state("game.nick", json!("opened")),
            set_state("game.difficulty", json!(7)),
        ],
    );
    load_level(
        &mut app,
        json!({ "uiTrees": [tree("console", vec![button("open", "own")])], "reactions": [own] }),
        false,
    );
    log.assert_logged_once(
        Level::Error,
        "button `open` (root.children[0]) of tree `console`: step 2 (`setState`) of reaction `own` writes shared slot `game.difficulty`",
    );
    press_in(&mut app, "console", "open");
    log.assert_logged_once(
        Level::Error,
        "a press did nothing: button `open` of tree `console`",
    );
    assert_eq!(
        slot(&app, "game.nick"),
        Some(SlotValue::String(String::new())),
        "no step of it ran"
    );
    fire_as_the_host(&app, "own");
    assert_eq!(slot(&app, "game.difficulty"), Some(SlotValue::Number(7.0)));
}

/// Fire a reaction as a trigger or player event of this machine's level does.
fn fire_as_the_host(app: &crate::App, name: &str) {
    let scripting = &app.session.as_ref().unwrap().scripting;
    let ctx = &scripting.script_ctx;
    postretro_scripting_core::reaction_dispatch::fire_named_event_with_sequences(
        name,
        &ctx.data_registry.borrow(),
        &scripting.sequence_registry,
        &scripting.reaction_registry,
        &scripting.system_registry,
        ctx,
        None,
    );
}

#[test]
fn mod_button_rechecked_against_level_reactions_on_level_load_and_hot_reload() {
    let log = LogCapture::start();
    let volume =
        |name: &str, value: f32| sequence(name, vec![set_state("game.volume", json!(value))]);
    let trees = [tree(
        MENU,
        vec![
            button("levelOnly", "levelOnly"),
            button("shared", "both"),
            button("deep", "chain"),
            button("fine", "fine"),
        ],
    )];
    let reactions = [
        volume("both", 0.1),
        sequence(
            "chain",
            vec![set_state("game.volume", json!(0.2)), fire("levelDeep")],
        ),
        volume("fine", 0.3),
    ];
    let level = json!({ "reactions": [
        body("levelOnly", "setGhostAudio", json!({ "volume": 0.2 })),
        body("both", "setGhostAudio", json!({ "volume": 0.2 })),
        body("levelDeep", "setGhostAudio", json!({ "volume": 0.2 })),
    ] });
    let faults = [
        ("levelOnly", "levelOnly"),
        ("shared", "both"),
        ("deep", "levelDeep"),
    ];

    // No name only the level answers is a fault of the mod on its own.
    let root = mod_root(&trees, &reactions);
    let mut app = boot(&root, Refuse).expect("the mod alone breaks no rule");

    log.clear();
    load_level(&mut app, level, false);
    for (child, (id, reaction)) in faults.iter().enumerate() {
        log.assert_logged_once(
            Level::Error,
            &format!(
                "button `{id}` (root.children[{child}]) of tree `menu`: `setGhostAudio` of reaction `{reaction}` changes the game"
            ),
        );
    }
    log.assert_logged_once(Level::Error, "3 controls may not run");
    for (id, _) in faults {
        press_in(&mut app, MENU, id);
        log.assert_logged_once(
            Level::Error,
            &format!("a press did nothing: button `{id}` of tree `menu`"),
        );
        assert_eq!(
            slot(&app, "game.volume"),
            Some(SlotValue::Number(1.0)),
            "{id}"
        );
    }
    press_in(&mut app, MENU, "fine");
    assert_eq!(slot(&app, "game.volume"), Some(SlotValue::Number(0.3)));

    // Saved again with the level loaded, the same buttons are the reload's fault.
    let refused = hot_reload(&mut app, &root, &log).expect_err("the level answers them still");
    for (id, reaction) in faults {
        assert!(
            refused.contains(&format!("button `{id}`"))
                && refused.contains(&format!("`setGhostAudio` of reaction `{reaction}`")),
            "{refused}"
        );
    }
    write_mod(
        &root,
        &[tree(MENU, vec![button("fine", "fine")])],
        &reactions,
    );
    hot_reload(&mut app, &root, &log).expect("the bad buttons are gone");

    // A scoped reaction of the mod counts only where its level composes it, and
    // a later level is judged afresh.
    let mut elsewhere = body("fine", "setGhostAudio", json!({ "volume": 0.2 }));
    elsewhere["levels"] = json!(["boss"]);
    write_mod(
        &root,
        &[tree(MENU, vec![button("fine", "fine")])],
        &[volume("fine", 0.4), elsewhere],
    );
    let refused = hot_reload(&mut app, &root, &log);
    assert!(
        refused.is_err_and(|error| error.contains("button `fine`")),
        "the mod's own check reads every level's reactions"
    );
}

#[test]
fn show_dialog_on_commit_validated_and_routes_requests_and_transactions_for_guest() {
    let log = LogCapture::start();
    let dialog = |name: &str, on_commit: &str| {
        body(
            name,
            "showDialog",
            json!({ "tree": "confirm", "onCommit": on_commit }),
        )
    };
    let trees = [
        tree(MENU, vec![button("ask", "ask")]),
        tree("confirm", vec![button("ok", "ui.commitTextEntry")]),
    ];
    let mut damage = body("hurt", "applyDamage", json!({ "amount": 5 }));
    damage["tag"] = json!("crew");

    // Whoever opens the dialog, its commit is a press.
    let reactions = [
        dialog("ask", "hurt"),
        dialog("askFromTrigger", "hurt"),
        sequence(
            "askFromPlayerEvent",
            vec![
                wait(),
                system(
                    "showDialog",
                    json!({ "tree": "confirm", "onCommit": "hurt" }),
                ),
            ],
        ),
        damage.clone(),
    ];
    let bad = mod_root(&trees, &reactions);
    let error = boot(&bad, Refuse).err().expect("the boot stops");
    for opener in ["ask", "askFromTrigger", "askFromPlayerEvent"] {
        assert!(
            error.contains(&format!(
                "`onCommit` of dialog `confirm`, opened by reaction `{opener}`: `applyDamage` of reaction `hurt`"
            )),
            "{opener}: {error}"
        );
    }

    // In a release engine that commit closes its dialog and does nothing else.
    let mut app = boot(&bad, LogAndRun).unwrap();
    load_level(&mut app, json!({}), true);
    log.clear();
    press(&mut app, "ask");
    assert_eq!(active_tree(&app), Some("confirm".to_string()));
    press(&mut app, "ok");
    assert_eq!(active_tree(&app), Some(MENU.to_string()));
    log.assert_logged_once(
        Level::Error,
        "a press did nothing: `onCommit` of dialog `confirm`: `applyDamage` of reaction `hurt`",
    );

    // The mod's own commit stays dead in a level that leaves the bad reaction
    // out, as its button does.
    let mut elsewhere = damage.clone();
    elsewhere["levels"] = json!(["boss"]);
    let scoped = [
        dialog("ask", "hurt"),
        sequence("hurt", vec![set_state("game.nick", json!("Ada"))]),
        elsewhere,
    ];
    let mut app = boot(&mod_root(&trees, &scoped), LogAndRun).unwrap();
    load_level(&mut app, json!({}), true);
    log.clear();
    press(&mut app, "ask");
    press(&mut app, "ok");
    assert_eq!(active_tree(&app), Some(MENU.to_string()));
    log.assert_logged_once(
        Level::Error,
        "a press did nothing: `onCommit` of dialog `confirm`: `applyDamage` of reaction `hurt`",
    );
    assert_eq!(
        slot(&app, "game.nick"),
        Some(SlotValue::String(String::new())),
        "no step of it ran"
    );

    // A commit that may run does, on a guest too.
    let allowed = [
        dialog("ask", "rename"),
        sequence("rename", vec![set_state("game.nick", json!("Ada"))]),
    ];
    for guest in [false, true] {
        let mut app = boot(&mod_root(&trees, &allowed), Refuse).unwrap();
        load_level(&mut app, json!({}), false);
        if guest {
            connect_test_app_as_client(&mut app);
        }
        press_in(&mut app, MENU, "ask");
        press(&mut app, "ok");
        assert_eq!(
            slot(&app, "game.nick"),
            Some(SlotValue::String("Ada".to_string())),
            "guest: {guest}"
        );
    }

    // One that asks is the host's to answer: on the host it waits for the next
    // tick, and a guest's own machine keeps none of it.
    for ask in [Ask::transaction("buy"), Ask::request("wave")] {
        let target = PressTarget::from(ask.clone());
        let opens = [body(
            "ask",
            "showDialog",
            json!({ "tree": "confirm", "onCommit": target }),
        )];
        let root = tempfile::tempdir().unwrap();
        write_mod_with(&root, &trees, &opens, sells_and_hears());
        for guest in [false, true] {
            let mut app = boot(&root, Refuse).unwrap();
            load_level(&mut app, json!({}), false);
            let pawn = spawn_local_player(&app);
            if guest {
                connect_test_app_as_client(&mut app);
            }
            press_in(&mut app, MENU, "ask");
            press(&mut app, "ok");
            let waiting = script_ctx(&app).asks.borrow_mut().take();
            let player = PlayerKey::Unseated(pawn);
            let asked = PlayerAsk {
                player,
                ask: ask.clone(),
            };
            let expected = if guest { vec![] } else { vec![asked] };
            assert_eq!(waiting, expected, "{ask}, guest: {guest}");
        }

        // What nobody registered stops the boot, naming the dialog.
        write_mod(&root, &trees, &opens);
        let error = boot(&root, Refuse).err().expect("the boot stops");
        assert!(
            error.contains("`onCommit` of dialog `confirm`") && error.contains(&ask.name),
            "{error}"
        );
    }

    // A level script's dialog is judged as its level loads.
    let root = mod_root(&[tree(MENU, vec![])], &[]);
    let mut app = boot(&root, Refuse).unwrap();
    log.clear();
    load_level(
        &mut app,
        json!({
            "uiTrees": [trees[1].clone()],
            "reactions": [dialog("levelLoad", "hurt"), damage],
        }),
        false,
    );
    log.assert_logged_once(
        Level::Error,
        "`onCommit` of dialog `confirm`, opened by reaction `levelLoad`: `applyDamage` of reaction `hurt`",
    );
    assert!(
        script_ctx(&app)
            .data_registry
            .borrow()
            .reactions
            .iter()
            .any(|reaction| reaction.name == "hurt"),
        "the reaction itself stays for what else fires it"
    );
}

fn active_tree(app: &crate::App) -> Option<String> {
    let stack = &app.session.as_ref().unwrap().modal_stack;
    stack.active_name().map(str::to_string)
}
