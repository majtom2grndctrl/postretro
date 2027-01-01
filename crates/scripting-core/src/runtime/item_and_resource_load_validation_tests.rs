//! Load-time validation for carried resources, weapon `ammo`/`heat` blocks,
//! `health.max`, and forbidden local-display reads across QuickJS and Luau
//! (AC 2, Task 2 subset).
//! See: context/lib/items.md §1 · context/lib/scripting.md §2, §5, §11

use postretro_entities::ScriptCtx;
use serde_json::{Value, json};

use super::mod_root_test_fixtures::{ModRoot, runtime};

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
