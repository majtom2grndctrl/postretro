//! Strike attacks: which fields the form takes, its reach and its built-in weapon.
use serde_json::{Value, json};

use super::*;

fn attack(fields: Value) -> AttackParams {
    serde_json::from_value(fields).expect("the attack deserializes")
}

/// A strike attack with `extra` fields on the attack and `strike` on its strike.
fn slam(extra: Value, strike: Value) -> AttackParams {
    let mut fields = json!({
        "cooldownMs": 800.0,
        "strike": { "name": "slam", "arc": 140.0, "reach": 3.0, "damage": 14.0 },
    });
    merge(&mut fields, extra);
    merge(&mut fields["strike"], strike);
    attack(fields)
}

/// Lay `extra` over `fields`; a null removes the field.
fn merge(fields: &mut Value, extra: Value) {
    let fields = fields.as_object_mut().expect("an object");
    for (key, value) in extra.as_object().expect("an object") {
        if value.is_null() {
            fields.remove(key);
        } else {
            fields.insert(key.clone(), value.clone());
        }
    }
}

fn check(attack: AttackParams) -> Result<(), String> {
    validate_attacks(&BTreeMap::from([("slam".to_string(), attack)]))
        .map_err(|error| error.to_string())
}

#[test]
fn a_strike_attack_takes_the_fields_of_its_form() {
    for extra in [
        json!({}),
        json!({ "cooldownMs": 0.0 }),
        json!({ "cooldownMs": 90000.0 }),
        json!({ "queueRange": 3.0 }),
        json!({ "queueRange": 50.0, "standoffDistance": 1.5, "engagementRadius": 3.0 }),
        json!({ "sound": "brute_slam" }),
    ] {
        check(slam(extra.clone(), json!({}))).unwrap_or_else(|error| panic!("{extra}: {error}"));
    }
    for strike in [
        json!({ "damage": 0.0 }),
        json!({ "window": { "startMs": 0, "endMs": 200 }, "damageType": "blunt" }),
        json!({ "swingMs": 400, "chain": { "startMs": 100, "endMs": 200 } }),
        json!({ "view": { "clip": "slam" }, "body": { "state": "slam" } }),
        json!({ "scale": { "reach": 2.0 } }),
    ] {
        check(slam(json!({}), strike.clone())).unwrap_or_else(|error| panic!("{strike}: {error}"));
    }
}

#[test]
fn a_strike_attack_refuses_what_its_form_does_not_take() {
    for (extra, strike, field, says) in [
        (
            json!({ "weapon": "blade" }),
            json!({}),
            "weapon",
            "must be omitted",
        ),
        (
            json!({ "mode": "high" }),
            json!({}),
            "mode",
            "must be omitted",
        ),
        (
            json!({ "cooldownMs": null }),
            json!({}),
            "cooldownMs",
            "is required",
        ),
        (
            json!({ "cooldownMs": -1.0 }),
            json!({}),
            "cooldownMs",
            "whole milliseconds",
        ),
        (
            json!({ "cooldownMs": 0.5 }),
            json!({}),
            "cooldownMs",
            "whole milliseconds",
        ),
        (
            json!({ "queueRange": 2.9 }),
            json!({}),
            "queueRange",
            "`components.behavior.attacks.slam.strike.reach` (3)",
        ),
        (
            json!({ "queueRange": 5.0 }),
            json!({ "scale": { "reach": 2.0 } }),
            "queueRange",
            "strike.reach` (3) times its `scale.reach`, which is 6,",
        ),
        (
            json!({ "engagementRadius": 3.1 }),
            json!({}),
            "engagementRadius",
            "must be <= `components.behavior.attacks.slam.strike.reach` (3), got 3.1",
        ),
        (
            json!({ "engagementRadius": 2.0 }),
            json!({ "scale": { "reach": 0.5 } }),
            "engagementRadius",
            "strike.reach` (3) times its `scale.reach`, which is 1.5,",
        ),
        (
            json!({}),
            json!({ "reach": null }),
            "strike.reach",
            "is required",
        ),
        (
            json!({}),
            json!({ "damage": null }),
            "strike.damage",
            "is required",
        ),
        (
            json!({}),
            json!({ "arc": 0.0 }),
            "strike.arc",
            "(strike `slam`)",
        ),
        (
            json!({}),
            json!({ "scale": { "reach": 0.0 } }),
            "strike.scale.reach",
            "",
        ),
        (
            json!({}),
            json!({ "scale": { "reach": { "op": "const", "value": 0.0 } } }),
            "strike.scale.reach",
            "must give a usable multiplier at charge 1",
        ),
    ] {
        let error = check(slam(extra, strike)).expect_err(field);
        assert!(
            error.contains(&format!("`components.behavior.attacks.slam.{field}`"))
                && error.contains(says),
            "{field}: {error}"
        );
    }
}

#[test]
fn an_attack_names_a_strike_or_a_weapon() {
    for (fields, says) in [
        (json!({}), "slam` needs a `strike`"),
        (json!({ "cooldownMs": 900.0 }), "slam` needs a `strike`"),
        (json!({ "mode": "burst" }), "slam.mode` needs"),
    ] {
        let error = check(attack(fields.clone())).expect_err("neither form");
        assert!(error.contains(says), "{fields}: {error}");
    }
}

#[test]
fn reach_queue_engagement_and_standoff_default_from_the_strike() {
    let mut graph: super::super::BehaviorGraphDescriptor = serde_json::from_value(json!({
        "initial": "chase",
        "moveSpeed": 3.0,
        "engagementRadius": 9.0,
        "activities": { "chase": { "animation": "walk", "motion": "chaseTarget" } },
        "transitions": {},
    }))
    .expect("the graph deserializes");
    let action = super::super::ActionVerb::attack("slam");
    let mut with = |attack: AttackParams| {
        let queue = attack.queue_distance();
        graph.attacks = BTreeMap::from([("slam".to_string(), attack)]);
        (
            queue,
            graph.engagement_radius_for_action(Some(&action)),
            graph.standoff_distance_for_action(Some(&action)),
        )
    };
    assert_eq!(with(slam(json!({}), json!({}))), (Some(3.0), 3.0, 3.0));
    let literal = json!({ "scale": { "reach": 0.5 } });
    assert_eq!(with(slam(json!({}), literal)), (Some(1.5), 1.5, 1.5));
    let at_full_charge = json!({ "scale": { "reach": {
        "op": "mul", "a": { "op": "input", "name": "charge" }, "b": { "op": "const", "value": 2.0 }
    } } });
    assert_eq!(with(slam(json!({}), at_full_charge)), (Some(6.0), 6.0, 6.0));
    let authored = json!({ "queueRange": 50.0, "engagementRadius": 2.5, "standoffDistance": 1.5 });
    assert_eq!(with(slam(authored, json!({}))), (Some(50.0), 2.5, 1.5));
}

#[test]
fn the_built_in_weapon_swings_the_strike_and_no_clip_or_chain() {
    let authored = slam(
        json!({ "cooldownMs": 0.0, "sound": "brute_slam" }),
        json!({
            "window": { "startMs": 50, "endMs": 200 },
            "swingMs": 400,
            "chain": { "startMs": 200, "endMs": 300 },
            "view": { "clip": "slam" },
            "body": { "state": "slam" },
        }),
    );
    let weapon = authored.built_in_weapon().expect("a strike has a weapon");
    let checked = weapon
        .clone()
        .validate()
        .expect("the weapon is a legal one");
    assert_eq!(checked.resolution, ResolutionMode::Melee);
    assert_eq!((checked.damage, checked.range), (14.0, 3.0));
    assert_eq!(checked.primary.recovery_ms, 0.0);
    assert!(checked.sounds.is_none() && checked.primary.sounds.is_none());
    let [ActivationStepDescriptor::Strike(strike)] = checked.primary.steps.as_slice() else {
        panic!("one strike");
    };
    assert_eq!(strike.weapon_only_fields().count(), 0);
    assert_eq!(strike.window_or_start().end_ms, 200);
    assert_eq!(strike.swing_or_window_ms(), 200);

    let carried = attack(json!({ "weapon": "blade" }));
    assert!(carried.built_in_weapon().is_none());
}

/// Longer than any action a weapon may author itself.
#[test]
fn the_built_in_weapon_recovers_for_a_cooldown_past_a_minute() {
    let weapon = slam(json!({ "cooldownMs": 90000.0 }), json!({}))
        .built_in_weapon()
        .expect("a strike has a weapon");
    let installed = crate::WeaponActivationPrograms::install(&weapon.primary, None);
    let program = installed.primary.expect("its action compiles");
    assert_eq!(program.recovery_ms, 90000.0);
    assert_eq!(program.timing.recovery_ticks, 5400);

    let error = weapon.primary.validate("components.weapon.primary");
    let error = error.expect_err("an author's own weapon keeps its cap");
    assert!(error.to_string().contains("recoveryMs"), "{error}");
}
