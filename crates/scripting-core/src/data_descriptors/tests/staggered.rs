// `staggered` through both entity readers: what a staggered activity may not
// hold, the field's type, and the warning for one with no way out.
// See: context/lib/entity_model.md §7c (Pose ownership and stagger)

use postretro_test_log_capture::LogCapture;
use serde_json::{Value, json};

use super::super::*;
use super::common::*;

const DOWN: &str = "components.behavior.activities.down";

fn slam() -> Value {
    json!({ "kind": "attack", "name": "slam", "strike": { "kind": "strike", "name": "strike", "arc": 90, "reach": 3, "damage": 9 }, "cooldownMs": 1500 })
}

/// `slam` struck from the stance [`guard`], so a row may target it.
fn strike() -> Value {
    let mut strike = slam();
    strike["beginningStance"] = guard();
    strike["release"] = json!({ "animation": "smash" });
    strike
}

fn guard() -> Value {
    json!({ "kind": "stance", "name": "guard", "animation": "guard" })
}

fn always() -> Value {
    json!({ "op": "const", "value": true })
}

/// One value as a Luau literal. A handle is written out at each use, which
/// loads as equal copies of one declaration.
fn luau(value: &Value) -> String {
    match value {
        Value::Null => "nil".to_string(),
        Value::Array(items) => {
            let items: Vec<String> = items.iter().map(luau).collect();
            format!("{{ {} }}", items.join(", "))
        }
        Value::Object(fields) => {
            let fields: Vec<String> = fields
                .iter()
                .map(|(key, value)| format!("[{key:?}] = {}", luau(value)))
                .collect();
            format!("{{ {} }}", fields.join(", "))
        }
        scalar => scalar.to_string(),
    }
}

/// An enemy that walks and goes `down`, and gets up by the rows in `ways_out`.
fn enemy(down: Value, ways_out: Value) -> Value {
    json!({ "canonicalName": "brute", "components": { "behavior": {
        "initial": "engage",
        "moveSpeed": 3,
        "activities": { "engage": { "animation": "walk", "motion": "chaseTarget" }, "down": down },
        "transitions": { "engage": [{ "to": "down", "when": always() }], "down": ways_out },
    } } })
}

fn getting_up() -> Value {
    json!([{ "to": "engage", "when": always() }])
}

fn from_both(enemy: &Value) -> [Result<EntityTypeDescriptor, String>; 2] {
    [
        eval_js(&format!("({enemy})"), |ctx, value| {
            entity_descriptor_from_js(ctx, value).map_err(|error| error.to_string())
        }),
        eval_lua(&format!("return {}", luau(enemy)), |value| {
            entity_descriptor_from_lua(value).map_err(|error| error.to_string())
        }),
    ]
}

/// The one descriptor both runtimes load.
fn loaded(enemy: &Value) -> EntityTypeDescriptor {
    let [js, lua] = from_both(enemy).map(|loaded| loaded.expect("the enemy loads"));
    assert_eq!(js.behavior, lua.behavior);
    js
}

/// The one error both runtimes reject the enemy with.
fn rejection(enemy: &Value) -> String {
    let [js, lua] = from_both(enemy).map(|loaded| loaded.expect_err("the enemy rejects load"));
    assert_eq!(js, lua);
    js
}

/// A staggered `down` with one stage graph inside, holding `stages` and `rows`.
fn staged(initial: Value, stages: Value, rows: Value) -> Value {
    json!({ "staggered": true, "layers": { "stages": {
        "initial": initial, "activities": stages, "transitions": rows,
    } } })
}

/// `down` with `leaf` two graphs deep.
fn deep(leaf: Value) -> Value {
    staged(
        json!("fall"),
        json!({ "fall": { "layers": { "inner": {
            "initial": "sit", "activities": { "sit": leaf }, "transitions": {},
        } } } }),
        json!({}),
    )
}

#[test]
fn an_attack_a_stance_or_a_mark_in_a_staggered_activity_rejects_in_both_runtimes() {
    let stages = || json!({ "fall": { "animation": "fall" }, "sit": { "animation": "sit" } });
    for (down, field, does) in [
        (
            json!({ "staggered": true, "animation": "fall", "action": { "attack": slam() } }),
            ".action.attack",
            "attacks with \"slam\"",
        ),
        // The timed attack implies a mark; the error names the attack.
        (
            json!({ "staggered": true, "animation": "fall", "action": { "attack": slam(), "at": "hit" } }),
            ".action.attack",
            "attacks with \"slam\"",
        ),
        (
            json!({ "staggered": true, "animation": "fall", "attackTurn": slam() }),
            ".attackTurn",
            "marks \"slam\"",
        ),
        (
            json!({ "staggered": true, "animation": "fall",
                "layers": { "offense": [{ "when": always(), "action": { "attack": slam() } }] } }),
            ".layers.offense[0].action.attack",
            "attacks with \"slam\"",
        ),
        (
            deep(json!({ "animation": "sit", "action": { "attack": slam() } })),
            ".layers.stages.activities.fall.layers.inner.activities.sit.action.attack",
            "attacks with \"slam\"",
        ),
        (
            deep(json!({ "animation": "sit", "attackTurn": slam() })),
            ".layers.stages.activities.fall.layers.inner.activities.sit.attackTurn",
            "marks \"slam\"",
        ),
        (
            deep(json!({ "animation": "sit",
                "layers": { "offense": [{ "when": always(), "action": { "attack": slam() } }] } })),
            ".layers.stages.activities.fall.layers.inner.activities.sit.layers.offense[0].action.attack",
            "attacks with \"slam\"",
        ),
        (
            staged(guard(), stages(), json!({ "guard": [{ "to": "sit" }] })),
            ".layers.stages.initial",
            "takes stance \"guard\"",
        ),
        (
            staged(
                json!("fall"),
                stages(),
                json!({ "fall": [{ "to": "sit" }, { "to": guard() }], "guard": [{ "to": "sit" }] }),
            ),
            ".layers.stages.transitions.fall[1].to",
            "takes stance \"guard\"",
        ),
        (
            staged(
                json!("fall"),
                stages(),
                json!({ "*": [{ "to": strike() }] }),
            ),
            ".layers.stages.transitions.*[0].to",
            "attacks with \"slam\"",
        ),
    ] {
        let error = rejection(&enemy(down, getting_up()));
        for part in [
            format!("`{DOWN}{field}` {does} inside `{DOWN}`"),
            "`staggered: true`".to_string(),
        ] {
            assert!(error.contains(&part), "want `{part}` in: {error}");
        }
    }
}

#[test]
fn a_nested_staggered_activity_is_the_one_named() {
    let engage = json!({ "layers": { "body": {
        "initial": "down",
        "activities": { "down": { "staggered": true, "animation": "fall", "action": { "attack": slam() } } },
        "transitions": {},
    } } });
    let mut enemy = enemy(json!({ "animation": "fall" }), getting_up());
    enemy["components"]["behavior"]["activities"]["engage"] = engage;
    let error = rejection(&enemy);
    let nested = "components.behavior.activities.engage.layers.body.activities.down";
    assert!(
        error.contains(&format!(
            "`{nested}.action.attack` attacks with \"slam\" inside `{nested}`"
        )),
        "{error}"
    );
}

#[test]
fn a_staggered_activity_beside_stances_and_attacks_loads() {
    // The guard breaks into `down`, and `down` gets up into the guard: both
    // stances stand outside it.
    let mut brute = enemy(
        json!({ "staggered": true, "animation": "fall", "motion": "hold" }),
        json!([{ "to": guard(), "when": always() }]),
    );
    let mut breaking = guard();
    breaking["breakOn"] = json!({ "damage": 20, "to": "down" });
    let behavior = &mut brute["components"]["behavior"];
    behavior["transitions"]["down"][0]["to"] = breaking.clone();
    let mut strike = strike();
    strike["beginningStance"] = breaking;
    behavior["transitions"]["guard"] =
        json!([{ "to": strike }, { "to": "engage", "when": always() }]);
    let behavior = loaded(&brute).behavior.unwrap();
    assert!(behavior.envelope.activities["down"].staggered);
    assert!(
        behavior
            .envelope
            .activities
            .iter()
            .all(|(name, activity)| activity.staggered == (name == "down")),
        "only the activity that declares it is staggered"
    );
}

#[test]
fn a_wield_in_a_staggered_activity_loads() {
    let rifle = json!({ "canonicalName": "rifle", "components": { "weapon": {} } });
    let mut brute = enemy(
        json!({ "staggered": true, "animation": "fall", "action": { "wield": rifle } }),
        getting_up(),
    );
    brute["components"]["equipment"] =
        json!([{ "set": { "kind": "equipment", "name": "kit", "weapons": [rifle] } }]);
    let down = &loaded(&brute).behavior.unwrap().envelope.activities["down"];
    assert!(down.staggered && down.action.is_some());
}

#[test]
fn staggered_takes_a_boolean_in_both_runtimes() {
    for (value, found) in [
        (json!(1), "a number"),
        (json!("true"), "a string"),
        (json!({ "until": "up" }), "an object"),
    ] {
        for (down, path) in [
            (
                json!({ "staggered": value, "animation": "fall" }),
                DOWN.to_string(),
            ),
            (
                deep(json!({ "staggered": value, "animation": "sit" })),
                format!("{DOWN}.layers.stages.activities.fall.layers.inner.activities.sit"),
            ),
        ] {
            let error = rejection(&enemy(down, getting_up()));
            let want = format!("`{path}.staggered` must be a boolean, found {found}");
            assert!(error.contains(&want), "want `{want}` in: {error}");
        }
    }
}

#[test]
fn a_function_for_staggered_rejects_in_both_runtimes() {
    // The bridge would read a Luau function as an omitted field.
    let enemy = enemy(
        json!({ "staggered": "HERE", "animation": "fall" }),
        getting_up(),
    );
    let js = format!("({enemy})").replace("\"HERE\"", "() => true");
    eval_js(&js, |ctx, value| {
        entity_descriptor_from_js(ctx, value).expect_err("a function is no boolean")
    });
    let lua = format!("return {}", luau(&enemy)).replace("\"HERE\"", "function() return true end");
    let error = eval_lua(&lua, |value| {
        entity_descriptor_from_lua(value)
            .expect_err("a function is no boolean")
            .to_string()
    });
    let want = format!("`{DOWN}.staggered` must be a boolean, found a function");
    assert!(error.contains(&want), "{error}");
}

#[test]
fn an_activity_that_leaves_staggered_out_serializes_without_it() {
    let load = |down: Value| loaded(&enemy(down, getting_up())).behavior.unwrap();
    let omitted = load(json!({ "animation": "fall" }));
    let text = serde_json::to_string(&omitted).unwrap();
    assert!(!text.contains("staggered"), "{text}");
    // Both spell the default, `null` as a JS `undefined` bridges.
    assert_eq!(
        load(json!({ "animation": "fall", "staggered": false })),
        omitted
    );
    assert_eq!(
        load(json!({ "animation": "fall", "staggered": null })),
        omitted
    );

    let staggered = load(json!({ "animation": "fall", "staggered": true }));
    assert_ne!(staggered, omitted);
    assert!(
        serde_json::to_string(&staggered)
            .unwrap()
            .contains("\"staggered\":true")
    );
}

#[test]
fn a_staggered_activity_with_no_way_out_warns_once_naming_it() {
    let down = || {
        staged(
            json!("fall"),
            json!({ "fall": { "animation": "fall" }, "sit": { "staggered": true, "animation": "sit" } }),
            json!({ "fall": [{ "to": "sit" }], "sit": [{ "to": "fall" }] }),
        )
    };
    for (ways_out, expected) in [(json!([]), 1), (getting_up(), 0)] {
        let enemy = enemy(down(), ways_out);
        let capture = LogCapture::start();
        loaded(&enemy);
        let stuck = capture
            .records()
            .iter()
            .filter(|record| {
                record
                    .message
                    .contains(&format!("no row leads out of staggered activity `{DOWN}`"))
            })
            .count();
        // One load in each runtime.
        assert_eq!(stuck, expected * 2, "{:?}", capture.records());
    }
}
