//! What each machine shows its own player, which nothing the host works out may
//! read: the prompts and the weapon feed.

use serde_json::{Value, json};

use super::transactions::{sale, selling};
use super::{assert_both_reject, base_manifest, input_node, item, rifle};

/// Of each prompt, one reading of each type a wrong expression could pass as.
const NUMBERS: [&str; 2] = ["player.action.price", "player.trade.price"];
const BOOLS: [&str; 3] = [
    "player.action.trades",
    "player.trade.available",
    "player.assistAvailable",
];
/// An enum reads as neither, and is refused for what it is all the same.
const FEED: &str = "player.weaponFeed";

const REASON: &str = "local display state";

#[track_caller]
fn assert_refused(manifest: &Value, read: &str, path: &str) {
    assert_both_reject(manifest, read, path);
    assert_both_reject(manifest, read, REASON);
}

#[test]
fn no_limit_refill_or_amount_reads_a_prompt_or_the_feed() {
    for read in NUMBERS.into_iter().chain([FEED]) {
        for (pointer, value, path) in [
            ("max", input_node(read), "resources[0].max"),
            (
                "refill",
                json!({ "perSecond": input_node(read), "delayMs": 100 }),
                "resources[0].refill.perSecond",
            ),
            (
                "refill",
                json!({ "perSecond": 10, "delayMs": input_node(read) }),
                "resources[0].refill.delayMs",
            ),
        ] {
            let mut manifest = base_manifest();
            manifest["resources"][0][pointer] = value;
            assert_refused(&manifest, read, path);
        }

        for (components, path) in [
            (
                json!({ "health": { "max": input_node(read) } }),
                "components.health.max",
            ),
            (
                json!({ "inventory": { "slots": input_node(read) } }),
                "components.inventory.slots",
            ),
        ] {
            let mut manifest = base_manifest();
            let hero = json!({ "canonicalName": "hero", "components": components });
            manifest["entities"].as_array_mut().unwrap().push(hero);
            assert_refused(&manifest, read, path);
        }

        let health = json!([{ "kind": "health", "amount": input_node(read) }]);
        let cost = json!([{ "kind": "slot", "slot": "skills.xp", "amount": input_node(read) }]);
        for (manifest, path) in [
            (
                item(json!({ "gives": health })),
                "components.touchable.gives[0].amount",
            ),
            (
                rifle(json!({ "ifOwned": health })),
                "components.touchable.ifOwned[0].amount",
            ),
            (
                selling(vec![sale("vend", json!({ "cost": cost }))]),
                "transactions[0].cost[0].amount",
            ),
            (
                selling(vec![sale("vend", json!({ "gives": health }))]),
                "transactions[0].gives[0].amount",
            ),
        ] {
            assert_refused(&manifest, read, path);
        }
    }
}

#[test]
fn no_condition_of_an_item_a_sale_or_an_event_reads_a_prompt_or_the_feed() {
    let with_event = |event: Value| {
        let mut manifest = base_manifest();
        manifest["playerRequests"] = json!([{ "kind": "playerRequest", "name": "wave" }]);
        manifest["playerEvents"] = json!([event]);
        manifest
    };
    for read in BOOLS.into_iter().chain([FEED]) {
        for (manifest, path) in [
            (
                item(json!({ "takeWhen": input_node(read) })),
                "components.touchable.takeWhen",
            ),
            (
                selling(vec![sale("vend", json!({ "when": input_node(read) }))]),
                "transactions[0].when",
            ),
            (
                with_event(json!({ "edge": "becomes", "condition": input_node(read), "fire": [] })),
                "playerEvents[0].condition",
            ),
            (
                with_event(json!({
                    "edge": "requested", "request": "wave", "when": input_node(read), "fire": [],
                })),
                "playerEvents[0].when",
            ),
        ] {
            assert_refused(&manifest, read, path);
        }
    }
}
