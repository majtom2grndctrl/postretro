//! `defineMod({ playerRequests })`, and every button, dialog, step and event
//! that names a request or a transaction.

use serde_json::{Value, json};

use super::transactions::{sale, selling};
use super::{assert_both_load, assert_both_reject, input_node};

fn request(name: &str) -> Value {
    json!({ "kind": "playerRequest", "name": name })
}

fn transaction(name: &str) -> Value {
    json!({ "kind": "transaction", "name": name })
}

/// A mod that sells `vend` and hears `wave`, with `keys` beside its own.
fn hearing(keys: Value) -> Value {
    let mut manifest = selling(vec![sale("vend", json!({}))]);
    manifest["playerRequests"] = json!([request("wave")]);
    for (key, value) in keys.as_object().unwrap() {
        manifest[key] = value.clone();
    }
    manifest
}

/// A menu whose one button asks for, or fires, `on_press`.
fn menu(on_press: Value) -> Value {
    json!([{
        "name": "shop",
        "tree": {
            "anchor": "center", "offset": [0, 0], "captureMode": "capture",
            "root": {
                "kind": "vstack", "gap": 8, "padding": 8, "align": "start",
                "focus": { "policy": "linear" },
                "children": [{ "kind": "button", "id": "buy", "label": "Buy", "onPress": on_press }],
            },
        },
    }])
}

/// A reaction that plays a click and then asks for what `handle` names.
fn fires(handle: &Value) -> Value {
    json!([{ "name": "press", "sequence": [
        { "primitive": "playSound", "args": { "sound": "click" } },
        { "id": "@fire", "primitive": "fire", "args": { "ask": handle } },
    ] }])
}

fn opens_dialog_for(handle: &Value) -> Value {
    json!([{
        "name": "offer", "primitive": "showDialog",
        "args": { "tree": "confirm", "onCommit": handle },
    }])
}

fn requested(name: &str, when: Option<Value>) -> Value {
    let mut event = json!({ "edge": "requested", "request": name, "fire": [] });
    if let Some(when) = when {
        event["when"] = when;
    }
    json!([event])
}

#[test]
fn everything_that_may_ask_loads_when_the_mod_registers_what_it_asks_for() {
    for handle in [transaction("vend"), request("wave")] {
        for keys in [
            json!({ "uiTrees": menu(handle.clone()) }),
            json!({ "uiTrees": menu(json!("press")), "reactions": fires(&handle) }),
            json!({ "reactions": opens_dialog_for(&handle) }),
        ] {
            assert_both_load(&hearing(keys), &handle.to_string());
        }
    }
    let alive = json!({
        "op": "gt", "a": input_node("player.health"), "b": { "op": "const", "value": 0 },
    });
    for when in [None, Some(alive)] {
        assert_both_load(
            &hearing(json!({ "playerEvents": requested("wave", when) })),
            "a request heard",
        );
    }
}

#[test]
fn asking_for_what_the_mod_does_not_register_fails_load_naming_the_control_or_step() {
    for handle in [transaction("ghost"), request("ghost")] {
        // A transaction and a request do not answer for each other.
        let crossed = match handle["kind"].as_str() {
            Some("transaction") => transaction("wave"),
            _ => request("vend"),
        };
        for handle in [handle, crossed] {
            let label = handle.to_string();
            let button = hearing(json!({ "uiTrees": menu(handle.clone()) }));
            assert_both_reject(&button, &label, "button `buy`");
            assert_both_reject(&button, &label, "`onPress`");

            let step = json!({ "uiTrees": menu(json!("press")), "reactions": fires(&handle) });
            assert_both_reject(&hearing(step), &label, "reactions[0].steps[1].args.ask");

            let dialog = hearing(json!({ "reactions": opens_dialog_for(&handle) }));
            assert_both_reject(&dialog, &label, "dialog `confirm`");
            assert_both_reject(&dialog, &label, "`onCommit`: ");
        }
    }
    for name in ["ghost", "vend"] {
        assert_both_reject(
            &hearing(json!({ "playerEvents": requested(name, None) })),
            name,
            "playerEvents[0].request",
        );
    }
}

#[test]
fn a_request_heard_on_a_when_that_is_no_bool_fails_load_naming_key_path() {
    for when in [
        input_node("player.health"),
        json!({ "op": "const", "value": 1 }),
        input_node("skills.missing"),
    ] {
        assert_both_reject(
            &hearing(json!({ "playerEvents": requested("wave", Some(when.clone())) })),
            &when.to_string(),
            "playerEvents[0].when",
        );
    }
}

#[test]
fn two_requests_of_one_name_and_a_257th_fail_load_naming_the_entry() {
    let twice = json!({ "playerRequests": [request("wave"), request("wave")] });
    assert_both_reject(&hearing(twice), "one name twice", "playerRequests[1]");
    let many = |count: usize| {
        let requests: Vec<Value> = (0..count)
            .map(|index| request(&format!("r{index}")))
            .collect();
        hearing(json!({ "playerRequests": requests }))
    };
    assert_both_load(&many(256), "256 requests");
    assert_both_reject(&many(257), "a 257th request", "playerRequests[256]");
}
