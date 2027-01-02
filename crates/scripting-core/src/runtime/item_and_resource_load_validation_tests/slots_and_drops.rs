//! `inventory.whenFull`, `droppedWieldables`, `touchable.dropped` and `itemSpawns`.

use serde_json::{Value, json};

use super::{assert_both_load, assert_both_reject, base_manifest, item, rifle, shells};

fn with_dropped(rule: Value) -> Value {
    let mut manifest = base_manifest();
    manifest["droppedWieldables"] = rule;
    manifest
}

#[test]
fn slot_and_dropped_weapon_rules_load_with_every_key_they_have() {
    for when_full in ["leave", "trade"] {
        let mut manifest = base_manifest();
        manifest["entities"] = json!([{
            "canonicalName": "hero",
            "components": { "inventory": { "whenFull": when_full } },
        }]);
        assert_both_load(&manifest, when_full);
    }
    for (visible_to, keep) in [
        ("everyone", "never"),
        ("dropper", "level"),
        ("dropper", "run"),
    ] {
        let rule = json!({ "visibleTo": visible_to, "despawnMs": 0, "keep": keep });
        assert_both_load(&rifle(json!({ "dropped": rule.clone() })), keep);
        for max in [1, 1024] {
            let mut rule = rule.clone();
            rule["max"] = json!(max);
            assert_both_load(&with_dropped(rule), keep);
        }
    }
}

#[test]
fn bad_slot_and_dropped_weapon_rules_fail_load_naming_key_path() {
    for when_full in [json!("swap"), json!(true)] {
        let mut manifest = base_manifest();
        manifest["entities"] = json!([{
            "canonicalName": "hero",
            "components": { "inventory": { "whenFull": when_full } },
        }]);
        assert_both_reject(&manifest, "whenFull", "inventory.whenFull");
    }
    for max in [json!(0), json!(1025), json!(1.5), json!("many")] {
        let label = format!("max {max}");
        assert_both_reject(
            &with_dropped(json!({ "max": max })),
            &label,
            "droppedWieldables.max",
        );
    }
    for (key, value) in [
        ("visibleTo", json!("team")),
        ("despawnMs", json!(-1)),
        ("despawnMs", json!("soon")),
        ("keep", json!("forever")),
    ] {
        let label = format!("{key} {value}");
        assert_both_reject(
            &with_dropped(json!({ key: value.clone() })),
            &label,
            &format!("droppedWieldables.{key}"),
        );
        assert_both_reject(
            &rifle(json!({ "dropped": { key: value } })),
            &label,
            &format!("touchable.dropped.{key}"),
        );
    }
    assert_both_reject(
        &rifle(json!({ "dropped": { "max": 2 } })),
        "one weapon's own max",
        "touchable.dropped",
    );
    assert_both_reject(
        &item(json!({ "gives": [shells()], "dropped": { "keep": "run" } })),
        "dropped on an item that is no weapon",
        "touchable.dropped",
    );
}

#[test]
fn bad_item_point_rules_fail_load_naming_key_path() {
    let with_points = |rule: Value| {
        let mut manifest = base_manifest();
        manifest["itemSpawns"] = rule;
        manifest
    };
    assert_both_load(&with_points(json!({ "respawnMs": 0 })), "a timer off");
    for (key, value) in [
        ("respawnMs", json!(-1)),
        ("respawnMs", json!("soon")),
        ("perPlayer", json!(1)),
        ("keepTaken", json!("yes")),
        ("respawn", json!(1000)),
    ] {
        assert_both_reject(
            &with_points(json!({ key: value.clone() })),
            &format!("{key} {value}"),
            &format!("itemSpawns.{key}"),
        );
    }
    assert_both_reject(&with_points(json!(30_000)), "a bare number", "itemSpawns");
}

#[test]
fn an_unknown_quit_rule_or_saves_key_fails_load_naming_key_path() {
    let with_saves = |saves: Value| {
        let mut manifest = base_manifest();
        manifest["saves"] = saves;
        manifest
    };
    for rule in ["keep", "revert"] {
        assert_both_load(&with_saves(json!({ "onQuit": rule })), rule);
        let slots = json!({ "characterSlots": 2, "runSlots": 3, "onQuit": rule });
        assert_both_load(&with_saves(slots), rule);
    }
    assert_both_reject(
        &with_saves(json!({ "characterSlots": 2, "runSlot": 3 })),
        "a misspelt key",
        "`saves.runSlot`",
    );
    for rule in [
        json!("discard"),
        json!("Keep"),
        json!(true),
        json!(["keep"]),
    ] {
        assert_both_reject(
            &with_saves(json!({ "onQuit": rule })),
            &format!("onQuit {rule}"),
            "saves.onQuit",
        );
    }
}
