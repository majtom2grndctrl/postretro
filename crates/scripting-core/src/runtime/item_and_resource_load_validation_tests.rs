//! Load-time validation for carried resources, weapon `ammo`/`heat` blocks,
//! `health.max`, what an item gives, and forbidden local-display reads across
//! QuickJS and Luau.
//! See: context/lib/items.md §1 · context/lib/scripting.md §2, §5, §11

use postretro_entities::ScriptCtx;
use postretro_test_log_capture::LogCapture;
use serde_json::{Value, json};

use super::mod_root_test_fixtures::{ModRoot, runtime};

mod asks;
mod display_reads;
mod slots_and_drops;
mod transactions;

fn base_manifest() -> Value {
    json!({
        "name": "validation-mod",
        "id": "postretro.validation",
        "version": "1",
        "resources": [
            { "kind": "resource", "name": "shells", "max": 50 }
        ],
        "entities": [
            {
                "canonicalName": "rifle",
                "components": {
                    "weapon": {
                        "damage": 10,
                        "range": 64,
                        "resolution": "hitscan",
                        "primary": { "trigger": "press", "recoveryMs": 100, "steps": [{ "kind": "shot" }] },
                        "ammo": { "resource": { "kind": "resource", "name": "shells" }, "costPerShot": 1 }
                    }
                }
            }
        ],
    })
}

fn load_both(manifest: &Value, label: &str) -> [Result<(), String>; 2] {
    [false, true].map(|lua| {
        let root = ModRoot::new(manifest, lua);
        let ctx = ScriptCtx::new();
        let mut rt = runtime(&ctx);
        rt.run_mod_init(&root.0).map_err(|error| {
            format!(
                "{} ({label}): {error}",
                if lua { "Luau" } else { "QuickJS" }
            )
        })
    })
}

#[track_caller]
fn assert_both_reject(manifest: &Value, label: &str, key_path: &str) {
    for outcome in load_both(manifest, label) {
        let err = outcome
            .unwrap_err_or_else(|_| panic!("{label}: expected load error naming `{key_path}`"));
        assert!(
            err.contains(key_path),
            "{label}: expected error naming `{key_path}`, got:\n{err}"
        );
    }
}

trait UnwrapErrOrElse<E> {
    fn unwrap_err_or_else(self, f: impl FnOnce(()) -> E) -> E;
}

impl<E> UnwrapErrOrElse<E> for Result<(), E> {
    fn unwrap_err_or_else(self, f: impl FnOnce(()) -> E) -> E {
        match self {
            Ok(()) => f(()),
            Err(err) => err,
        }
    }
}

fn input_node(name: &str) -> Value {
    json!({ "op": "input", "name": name })
}

#[test]
fn weapon_resource_key_and_ammo_beside_heat_fail_load_naming_key_path() {
    let mut retired = base_manifest();
    retired["entities"][0]["components"]["weapon"]
        .as_object_mut()
        .unwrap()
        .remove("ammo");
    retired["entities"][0]["components"]["weapon"]["resource"] =
        json!({ "kind": "ammo", "type": "shells", "magazine": 4 });
    assert_both_reject(
        &retired,
        "retired weapon.resource",
        "components.weapon.resource",
    );

    let mut both = base_manifest();
    both["entities"][0]["components"]["weapon"]["heat"] =
        json!({ "perShot": 10, "overheatAt": 100, "coolPerSecond": 20 });
    assert_both_reject(&both, "ammo beside heat", "components.weapon");
}

#[test]
fn bare_string_and_unregistered_resources_fail_load_across_all_surfaces() {
    // 1. weapon.ammo.resource
    for (label, handle) in [
        ("weapon bare string", json!("shells")),
        (
            "weapon unregistered",
            json!({ "kind": "resource", "name": "ghost" }),
        ),
    ] {
        let mut m = base_manifest();
        m["entities"][0]["components"]["weapon"]["ammo"]["resource"] = handle;
        assert_both_reject(&m, label, "components.weapon.ammo.resource");
    }

    // 2. touchable.gives[0].resource
    for (label, handle) in [
        ("gives bare string", json!("shells")),
        (
            "gives unregistered",
            json!({ "kind": "resource", "name": "ghost" }),
        ),
    ] {
        let mut m = base_manifest();
        m["entities"].as_array_mut().unwrap().push(json!({
            "canonicalName": "box",
            "components": {
                "touchable": {
                    "gives": [{ "kind": "resource", "resource": handle, "amount": 4 }]
                }
            }
        }));
        assert_both_reject(&m, label, "components.touchable.gives[0].resource");
    }

    // 3. reactions grantResource / takeResource
    for verb in ["grantResource", "takeResource"] {
        for (label, handle, expected_path) in [
            ("reaction bare string", json!("shells"), "args.resource"),
            (
                "reaction unregistered",
                json!({ "kind": "resource", "name": "ghost" }),
                "reactions[0].args.resource",
            ),
        ] {
            let mut m = base_manifest();
            m["reactions"] = json!([{
                "name": "r",
                "primitive": verb,
                "target": "@player",
                "args": { "resource": handle, "amount": 2 }
            }]);
            assert_both_reject(&m, &format!("{verb} {label}"), expected_path);
        }

        // 4. events impact policy grantResource / takeResource
        for (label, handle) in [
            ("event bare string", json!("shells")),
            (
                "event unregistered",
                json!({ "kind": "resource", "name": "ghost" }),
            ),
        ] {
            let mut m = base_manifest();
            m["events"] = json!([{
                "id": "e",
                "kind": "impact",
                "filter": {},
                "policy": [{
                    "when": { "op": "const", "value": true },
                    "do": [{
                        "primitive": verb,
                        "target": "@source",
                        "args": { "resource": handle, "amount": 2 }
                    }]
                }]
            }]);
            assert_both_reject(
                &m,
                &format!("{verb} {label}"),
                "events[0].policy[0].do[0].args.resource",
            );
        }
    }
}

#[test]
fn resource_duplicates_cap_bounds_and_reload_without_magazine_fail_load() {
    // Duplicate resource name
    let mut dup = base_manifest();
    dup["resources"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "kind": "resource", "name": "shells" }));
    assert_both_reject(&dup, "duplicate resource", "resources[1]");

    // 257th resource
    let mut too_many = base_manifest();
    let entries: Vec<Value> = (0..=256)
        .map(|i| json!({ "kind": "resource", "name": format!("r{i}") }))
        .collect();
    too_many["resources"] = Value::Array(entries);
    assert_both_reject(&too_many, "257th resource", "resources[256]");

    // reloadMs / reloadStyle without magazine
    let mut reload_ms = base_manifest();
    reload_ms["entities"][0]["components"]["weapon"]["ammo"]["reloadMs"] = json!(500);
    assert_both_reject(
        &reload_ms,
        "reloadMs without magazine",
        "components.weapon.ammo.reloadMs",
    );
    let mut reload_style = base_manifest();
    reload_style["entities"][0]["components"]["weapon"]["ammo"]["reloadStyle"] = json!("perShell");
    assert_both_reject(
        &reload_style,
        "reloadStyle without magazine",
        "components.weapon.ammo.reloadStyle",
    );

    // Bad literal max
    for bad_max in [json!(0), json!(-1), json!(1.5), json!(16_777_217)] {
        let mut m = base_manifest();
        m["resources"][0]["max"] = bad_max.clone();
        assert_both_reject(&m, &format!("max={bad_max}"), "resources[0].max");
    }

    // Bad literal refill
    for bad_rate in [json!(0), json!(-1)] {
        let mut m = base_manifest();
        m["resources"][0]["refill"] = json!({ "perSecond": bad_rate, "delayMs": 100 });
        assert_both_reject(
            &m,
            &format!("perSecond={bad_rate}"),
            "resources[0].refill.perSecond",
        );
    }
    let mut bad_delay = base_manifest();
    bad_delay["resources"][0]["refill"] = json!({ "perSecond": 10, "delayMs": -1 });
    assert_both_reject(&bad_delay, "delayMs=-1", "resources[0].refill.delayMs");

    // Literal health.max < 1
    for bad_hp in [json!(0), json!(-5)] {
        let mut m = base_manifest();
        m["entities"].as_array_mut().unwrap().push(json!({
            "canonicalName": "pawn",
            "components": { "health": { "max": bad_hp } }
        }));
        assert_both_reject(&m, &format!("health.max={bad_hp}"), "components.health.max");
    }
}

#[test]
fn local_display_slots_and_quick_melee_magazine_fail_load_naming_key_path() {
    for forbidden in [
        "player.action.kind",
        "player.trade.available",
        "player.assistAvailable",
        "player.weaponFeed",
    ] {
        // resource max
        let mut m = base_manifest();
        m["resources"][0]["max"] = input_node(forbidden);
        assert_both_reject(
            &m,
            &format!("resource max reads {forbidden}"),
            "resources[0].max",
        );

        // resource refill.perSecond
        let mut m = base_manifest();
        m["resources"][0]["refill"] = json!({ "perSecond": input_node(forbidden), "delayMs": 100 });
        assert_both_reject(
            &m,
            &format!("resource refill reads {forbidden}"),
            "resources[0].refill.perSecond",
        );

        // touchable give amount
        let mut m = base_manifest();
        m["entities"].as_array_mut().unwrap().push(json!({
            "canonicalName": "box",
            "components": {
                "touchable": {
                    "gives": [{
                        "kind": "resource",
                        "resource": { "kind": "resource", "name": "shells" },
                        "amount": input_node(forbidden)
                    }]
                }
            }
        }));
        assert_both_reject(
            &m,
            &format!("give amount reads {forbidden}"),
            "components.touchable.gives[0].amount",
        );

        // playerEvents condition
        let mut m = base_manifest();
        m["playerEvents"] = json!([{
            "edge": "becomes",
            "condition": input_node(forbidden),
            "fire": []
        }]);
        assert_both_reject(
            &m,
            &format!("playerEvents condition reads {forbidden}"),
            "playerEvents[0].condition",
        );
    }

    // quickMelee weapon declaring magazine
    let mag_blade = super::melee_load_tests::weapon_entity(
        "blade",
        super::melee_load_tests::blade(json!({
            "ammo": { "resource": { "kind": "resource", "name": "shells" }, "magazine": 4, "reloadMs": 500 }
        })),
    );
    let mut m = base_manifest();
    m["entities"] = json!([
        mag_blade.clone(),
        {
            "canonicalName": "player",
            "components": {
                "inventory": { "quickMelee": mag_blade }
            }
        }
    ]);
    assert_both_reject(
        &m,
        "quickMelee declaring magazine",
        "components.weapon.ammo.magazine",
    );
}

#[test]
fn invalid_inventory_slots_fail_load_naming_key_path() {
    for bad in [json!(0), json!(-1), json!(65), json!(2.5)] {
        let mut m = base_manifest();
        m["entities"].as_array_mut().unwrap().push(json!({
            "canonicalName": "player",
            "components": {
                "inventory": { "slots": bad }
            }
        }));
        assert_both_reject(
            &m,
            &format!("inventory.slots={bad}"),
            "components.inventory.slots",
        );
    }

    let mut bad_read = base_manifest();
    bad_read["entities"].as_array_mut().unwrap().push(json!({
        "canonicalName": "player",
        "components": {
            "inventory": { "slots": input_node("player.weaponFeed") }
        }
    }));
    assert_both_reject(
        &bad_read,
        "inventory.slots reads player.weaponFeed",
        "components.inventory.slots",
    );
}

/// Stores with one slot an item may give, and one of each kind it may not.
fn with_stores(mut manifest: Value) -> Value {
    manifest["defenseLayers"] = json!([{ "kind": "defenseLayer", "name": "armor" }]);
    manifest["stores"] = json!([{
        "namespace": "skills",
        "schema": {
            "xp": { "type": "number", "default": 0, "range": [0, 1000], "perOwner": true, "network": "ownerPrivate" },
            "pool": { "type": "number", "default": 0, "range": [0, 1000], "network": "shared" },
            "ready": { "type": "boolean", "default": false },
            "unbounded": { "type": "number", "default": 0, "perOwner": true },
            "readonly": { "type": "number", "default": 0, "range": [0, 10], "perOwner": true, "readonly": true },
            "global": { "type": "number", "default": 0, "range": [0, 10] },
        },
    }]);
    manifest
}

/// A manifest with one item, `box`, holding `touchable`.
fn item(touchable: Value) -> Value {
    let mut manifest = with_stores(base_manifest());
    manifest["entities"].as_array_mut().unwrap().push(json!({
        "canonicalName": "box",
        "components": { "touchable": touchable }
    }));
    manifest
}

/// A manifest whose rifle holds `touchable`.
fn rifle(touchable: Value) -> Value {
    let mut manifest = with_stores(base_manifest());
    manifest["entities"][0]["components"]["touchable"] = touchable;
    manifest
}

fn shells() -> Value {
    json!({ "kind": "resource", "resource": { "kind": "resource", "name": "shells" }, "amount": 4 })
}

#[track_caller]
fn assert_both_load(manifest: &Value, label: &str) {
    for outcome in load_both(manifest, label) {
        outcome.unwrap_or_else(|error| panic!("{label}: {error}"));
    }
}

#[test]
fn every_kind_of_give_and_each_touchable_rule_loads() {
    let armor = json!({ "kind": "defenseLayer", "name": "armor" });
    assert_both_load(
        &item(json!({
            "gives": [
                { "kind": "health", "amount": 25 },
                shells(),
                { "kind": "layer", "layer": armor, "amount": input_node("skills.xp") },
                { "kind": "weapon", "weapon": "rifle" },
                { "kind": "slot", "slot": "skills.xp", "amount": 10 },
                { "kind": "slot", "slot": "skills.pool", "amount": input_node("player.resource.shells") },
            ],
            "takeWhen": { "op": "lt", "a": input_node("player.health"), "b": { "op": "const", "value": 50 } },
            "credits": "everyone",
        })),
        "a full item",
    );
    assert_both_load(
        &rifle(json!({
            "ifOwned": [shells()],
            "takeWhen": { "op": "const", "value": true },
            "credits": "taker",
        })),
        "a full weapon",
    );
}

#[test]
fn an_empty_list_loads_in_both_languages_and_a_keyed_one_does_not() {
    for key in [
        "resources",
        "transactions",
        "playerRequests",
        "defenseLayers",
        "damageTypes",
        "attackTokens",
    ] {
        let mut manifest = json!({ "name": "empty", "id": "empty", "version": "1" });
        manifest[key] = json!([]);
        assert_both_load(&manifest, key);
        manifest[key] = json!({ "first": shells() });
        assert_both_reject(&manifest, key, key);
    }
    assert_both_load(&item(json!({ "gives": [] })), "an item that gives nothing");
    assert_both_load(&rifle(json!({ "ifOwned": [] })), "nothing for an owner");
    let keyed = json!({ "first": shells() });
    assert_both_reject(&item(json!({ "gives": keyed.clone() })), "gives", "gives");
    assert_both_reject(&rifle(json!({ "ifOwned": keyed })), "ifOwned", "ifOwned");
}

#[test]
fn a_literal_part_of_a_resource_warns_that_it_gives_nothing() {
    let some = |amount: f32| {
        let mut entry = shells();
        entry["amount"] = json!(amount);
        json!([entry])
    };
    let sale = |gives: Value| {
        let sale = transactions::sale("vend", json!({ "cost": [], "gives": gives }));
        transactions::selling(vec![sale])
    };
    for (manifest, path) in [
        (
            item(json!({ "gives": some(0.5) })),
            "components.touchable.gives[0].amount` is 0.5",
        ),
        (
            rifle(json!({ "ifOwned": some(0.5) })),
            "components.touchable.ifOwned[0].amount` is 0.5",
        ),
        (sale(some(0.5)), "`transactions[0].gives[0].amount` is 0.5"),
    ] {
        let log = LogCapture::start();
        assert_both_load(&manifest, path);
        let warned = log
            .records()
            .iter()
            .filter(|record| record.level == log::Level::Warn && record.message.contains(path))
            .count();
        assert_eq!(
            warned,
            2,
            "{path}, once in each language: {:?}",
            log.records()
        );
    }
    for amount in [0.0, 1.0, 2.5] {
        let log = LogCapture::start();
        assert_both_load(&item(json!({ "gives": some(amount) })), "a count");
        assert!(
            !log.records()
                .iter()
                .any(|record| record.message.contains("gives nothing")),
            "{amount}: {:?}",
            log.records()
        );
    }
}

#[test]
fn a_slot_the_engine_cannot_give_fails_load_naming_key_path() {
    for (slot, why) in [
        ("skills.ready", "not a number"),
        ("skills.unbounded", "`range`"),
        ("skills.readonly", "readonly"),
        ("skills.global", "shared"),
        ("skills.missing", "no store slot"),
        // An engine slot is the engine's to write.
        ("player.health", "`player.health`"),
    ] {
        let give = json!([shells(), { "kind": "slot", "slot": slot, "amount": 1 }]);
        for (manifest, key) in [
            (item(json!({ "gives": give })), "gives"),
            (rifle(json!({ "ifOwned": give })), "ifOwned"),
        ] {
            let path = format!("components.touchable.{key}[1].slot");
            assert_both_reject(&manifest, slot, &path);
            assert_both_reject(&manifest, slot, why);
        }
    }
}

#[test]
fn gives_that_do_not_suit_their_item_fail_load_naming_key_path() {
    for (label, manifest, path) in [
        (
            "a weapon inside ifOwned",
            rifle(json!({ "ifOwned": [shells(), { "kind": "weapon", "weapon": "rifle" }] })),
            "components.touchable.ifOwned[1]",
        ),
        (
            "an entity that is not a weapon",
            item(json!({ "gives": [{ "kind": "weapon", "weapon": "box" }] })),
            "components.touchable.gives[0]",
        ),
        (
            "an unregistered weapon",
            item(json!({ "gives": [{ "kind": "weapon", "weapon": "ghost" }] })),
            "components.touchable.gives[0]",
        ),
        (
            "an unregistered layer",
            item(json!({ "gives": [
                { "kind": "layer", "layer": { "kind": "defenseLayer", "name": "ghost" }, "amount": 1 }
            ] })),
            "components.touchable.gives[0].layer",
        ),
        (
            "ifOwned without weapon",
            item(json!({ "ifOwned": [shells()] })),
            "components.touchable.ifOwned",
        ),
        (
            "gives beside weapon",
            rifle(json!({ "gives": [shells()] })),
            "components.touchable.gives",
        ),
        (
            "credits everyone beside weapon",
            rifle(json!({ "credits": "everyone" })),
            "components.touchable.credits",
        ),
        (
            "an unknown kind",
            item(json!({ "gives": [shells(), { "kind": "xp", "amount": 1 }] })),
            "gives[1]",
        ),
        (
            "an unknown kind in ifOwned",
            rifle(json!({ "ifOwned": [{ "kind": "xp", "amount": 1 }] })),
            "ifOwned[0]",
        ),
        (
            "gives that is no list",
            item(json!({ "gives": 3 })),
            "gives",
        ),
    ] {
        assert_both_reject(&manifest, label, path);
    }
}

#[test]
fn bad_amounts_and_take_when_fail_load_naming_key_path() {
    let health = |amount: Value| json!([{ "kind": "health", "amount": amount }]);
    let compare =
        json!({ "op": "gt", "a": input_node("player.health"), "b": { "op": "const", "value": 1 } });
    for (amount, label) in [
        (json!(-1), "a negative amount"),
        (compare, "a Bool amount"),
        (
            input_node("player.weaponFeed"),
            "an amount over the weapon feed",
        ),
        (input_node("skills.missing"), "an amount over no slot"),
    ] {
        assert_both_reject(
            &item(json!({ "gives": health(amount.clone()) })),
            label,
            "components.touchable.gives[0].amount",
        );
        assert_both_reject(
            &rifle(json!({ "ifOwned": health(amount) })),
            label,
            "components.touchable.ifOwned[0].amount",
        );
    }
    for (take_when, label) in [
        (json!(3), "a number"),
        (input_node("player.health"), "a Number expression"),
        (input_node("player.weaponFeed"), "the weapon feed"),
        (input_node("player.action.kind"), "the action prompt"),
        (input_node("player.trade.available"), "the trade prompt"),
        (input_node("player.assistAvailable"), "the assist prompt"),
    ] {
        assert_both_reject(
            &item(json!({ "gives": [shells()], "takeWhen": take_when })),
            &format!("takeWhen reads {label}"),
            "takeWhen",
        );
    }
}

/// JSON has no such number, so the manifests are written by hand.
#[test]
fn a_non_finite_literal_amount_fails_load_naming_key_path() {
    let health = json!([{ "kind": "health", "amount": 77 }]);
    let mut cost = shells();
    cost["amount"] = json!(77);
    for (manifest, path) in [
        (
            item(json!({ "gives": health })),
            "touchable.gives[0].amount",
        ),
        (
            rifle(json!({ "ifOwned": health })),
            "touchable.ifOwned[0].amount",
        ),
        (
            transactions::selling(vec![transactions::sale("vend", json!({ "gives": health }))]),
            "transactions[0].gives[0].amount",
        ),
        (
            transactions::selling(vec![transactions::sale("vend", json!({ "cost": [cost] }))]),
            "transactions[0].cost[0].amount",
        ),
    ] {
        for (lua, infinity) in [(false, "Infinity"), (true, "math.huge")] {
            let (file, source) = if lua {
                (
                    "start-script.luau",
                    format!(
                        "return {}",
                        super::mod_root_test_fixtures::luau_table(&manifest)
                    ),
                )
            } else {
                (
                    "start-script.js",
                    format!("globalThis.__postretroModManifest = {manifest};"),
                )
            };
            assert_eq!(source.matches("77").count(), 1, "{path}");
            let root = ModRoot::with_script(file, &source.replace("77", infinity));
            let ctx = ScriptCtx::new();
            let error = runtime(&ctx)
                .run_mod_init(&root.0)
                .expect_err("a non-finite amount must reject")
                .to_string();
            assert!(error.contains(path), "lua={lua}: {error}");
        }
    }
}
