//! `defineMod({ transactions })`, and everything that names one.

use postretro_test_log_capture::LogCapture;
use serde_json::{Value, json};

use super::{assert_both_load, assert_both_reject, base_manifest, input_node, shells, with_stores};

fn slot(name: &str, amount: Value) -> Value {
    json!({ "kind": "slot", "slot": name, "amount": amount })
}

/// A sale named `name` with `fields` over one that loads.
pub(super) fn sale(name: &str, fields: Value) -> Value {
    let mut sale = json!({
        "kind": "transaction", "name": name,
        "cost": [shells()], "gives": [slot("skills.xp", json!(10))],
    });
    for (key, value) in fields.as_object().unwrap() {
        sale[key] = value.clone();
    }
    sale
}

pub(super) fn selling(sales: Vec<Value>) -> Value {
    let mut manifest = with_stores(base_manifest());
    manifest["transactions"] = Value::Array(sales);
    manifest
}

#[test]
fn a_sale_loads_with_every_key_it_has_and_everything_that_names_it() {
    let mut manifest = selling(vec![sale(
        "vend",
        json!({
            "cost": [shells(), slot("skills.xp", input_node("skills.pool"))],
            "gives": [
                { "kind": "weapon", "weapon": "rifle" },
                { "kind": "health", "amount": 5 },
                slot("skills.pool", json!(1)),
            ],
            "when": { "op": "ge", "a": input_node("player.health"), "b": { "op": "const", "value": 1 } },
            "credits": "everyone",
        }),
    )]);
    manifest["reactions"] = json!([{
        "name": "buy", "primitive": "transact", "target": "@player",
        "args": { "transaction": { "kind": "transaction", "name": "vend" } },
    }]);
    manifest["playerEvents"] = json!([
        { "edge": "transacted", "fire": ["buy"] },
        { "edge": "transacted", "transaction": "vend", "fire": ["buy"] },
        { "edge": "refused", "transaction": "vend", "fire": ["buy"] },
        { "edge": "refused", "item": "rifle", "fire": ["buy"] },
    ]);
    assert_both_load(&manifest, "a full sale");
}

#[test]
fn a_sale_that_cannot_be_paid_or_hands_over_nothing_fails_load_naming_key_path() {
    let armor = json!({ "kind": "defenseLayer", "name": "armor" });
    let shells_for = |amount: Value| json!({ "cost": [{ "kind": "resource", "resource": { "kind": "resource", "name": "shells" }, "amount": amount }] });
    for (label, fields, path) in [
        (
            "a weapon in cost",
            json!({ "cost": [{ "kind": "weapon", "weapon": "rifle" }] }),
            "transactions[0].cost[0]",
        ),
        (
            "a layer in cost",
            json!({ "cost": [{ "kind": "layer", "layer": armor, "amount": 1 }] }),
            "transactions[0].cost[0]",
        ),
        (
            "health in cost",
            json!({ "cost": [shells(), { "kind": "health", "amount": 1 }] }),
            "transactions[0].cost[1]",
        ),
        (
            "one resource twice",
            json!({ "cost": [shells(), shells()] }),
            "transactions[0].cost[1]",
        ),
        (
            "one slot twice",
            json!({ "cost": [slot("skills.xp", json!(1)), slot("skills.xp", json!(2))] }),
            "transactions[0].cost[1]",
        ),
        (
            "a zero cost",
            shells_for(json!(0)),
            "transactions[0].cost[0].amount",
        ),
        (
            "a negative cost",
            shells_for(json!(-1)),
            "transactions[0].cost[0].amount",
        ),
        (
            "a fraction of a shell",
            shells_for(json!(1.5)),
            "transactions[0].cost[0].amount",
        ),
        (
            "a zero slot cost",
            json!({ "cost": [slot("skills.xp", json!(0))] }),
            "transactions[0].cost[0].amount",
        ),
        (
            "a cost over the feed",
            shells_for(input_node("player.weaponFeed")),
            "transactions[0].cost[0].amount",
        ),
        (
            "an unregistered resource",
            json!({ "cost": [{ "kind": "resource", "resource": { "kind": "resource", "name": "ghost" }, "amount": 1 }] }),
            "transactions[0].cost[0].resource",
        ),
        (
            "a bare-string resource",
            json!({ "cost": [{ "kind": "resource", "resource": "shells", "amount": 1 }] }),
            "transactions[0].cost[0].resource",
        ),
        (
            "a negative amount to hand over",
            json!({ "gives": [{ "kind": "health", "amount": -1 }] }),
            "transactions[0].gives[0].amount",
        ),
        ("no gives", json!({ "gives": [] }), "transactions[0].gives"),
        (
            "an entity that is no weapon",
            json!({ "gives": [{ "kind": "weapon", "weapon": "ghost" }] }),
            "transactions[0].gives[0]",
        ),
        (
            "a number for when",
            json!({ "when": input_node("player.health") }),
            "transactions[0].when",
        ),
        (
            "when over the prompt",
            json!({ "when": input_node("player.trade.available") }),
            "transactions[0].when",
        ),
        (
            "unknown credits",
            json!({ "credits": "team" }),
            "transactions[0].credits",
        ),
        (
            "an unknown key",
            json!({ "price": 4 }),
            "transactions[0].price",
        ),
    ] {
        assert_both_reject(&selling(vec![sale("vend", fields)]), label, path);
    }
    let mut handing_nothing = sale("vend", json!({}));
    handing_nothing.as_object_mut().unwrap().remove("gives");
    let manifest = selling(vec![handing_nothing]);
    assert_both_reject(&manifest, "gives left out", "transactions[0].gives");
    for name in ["ready", "unbounded", "readonly", "global", "missing"] {
        let count = slot(&format!("skills.{name}"), json!(1));
        for key in ["cost", "gives"] {
            let path = format!("transactions[0].{key}[0].slot");
            let fields = json!({ key: [count.clone()] });
            assert_both_reject(&selling(vec![sale("vend", fields)]), name, &path);
        }
    }
}

#[test]
fn two_sales_of_one_name_and_a_257th_fail_load_naming_the_entry() {
    let twice = selling(vec![sale("vend", json!({})), sale("vend", json!({}))]);
    assert_both_reject(&twice, "one name twice", "transactions[1]");
    let many = |count: usize| {
        selling(
            (0..count)
                .map(|index| sale(&format!("s{index}"), json!({})))
                .collect(),
        )
    };
    assert_both_load(&many(256), "256 sales");
    assert_both_reject(&many(257), "a 257th sale", "transactions[256]");
}

#[test]
fn naming_a_sale_the_mod_does_not_register_fails_load_naming_key_path() {
    for (label, handle) in [
        (
            "unregistered",
            json!({ "kind": "transaction", "name": "ghost" }),
        ),
        ("a bare string", json!("vend")),
        (
            "another kind",
            json!({ "kind": "resource", "name": "shells" }),
        ),
    ] {
        let step = json!({
            "primitive": "transact", "target": "@player", "args": { "transaction": handle },
        });
        let mut manifest = selling(vec![sale("vend", json!({}))]);
        let mut reaction = step;
        reaction["name"] = json!("buy");
        manifest["reactions"] = json!([reaction]);
        assert_both_reject(&manifest, label, "args.transaction");
    }
    for edge in ["transacted", "refused"] {
        let mut manifest = selling(vec![sale("vend", json!({}))]);
        manifest["playerEvents"] = json!([{ "edge": edge, "transaction": "ghost", "fire": [] }]);
        assert_both_reject(&manifest, edge, "playerEvents[0].transaction");
    }
    let mut both = selling(vec![sale("vend", json!({}))]);
    both["playerEvents"] =
        json!([{ "edge": "refused", "transaction": "vend", "item": "rifle", "fire": [] }]);
    let log = LogCapture::start();
    assert_both_load(&both, "one bad event costs only itself");
    let reason = "playerEvents[0] is malformed and was skipped";
    let warned = log.records();
    let warned = warned.iter().filter(|record| {
        record.message.contains(reason)
            && record
                .message
                .contains("a transaction or an item, not both")
    });
    assert_eq!(warned.count(), 2, "once in each language");
}
