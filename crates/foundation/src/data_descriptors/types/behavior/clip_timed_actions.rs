//! Load-time checks for an activity's action: `action.at`, an attack fired at
//! clip events, and the turn mark it implies; `validate_action`; and wield
//! rejection where a wield cannot start a switch.
//! See: context/lib/entity_model.md §7c (Clip-timed attacks, Equipment and switching).

use super::{ActionVerb, AttackParams, BehaviorActivityDescriptor, ClipMoments};
use crate::data_descriptors::DescriptorError;
use std::collections::BTreeMap;

/// `at` must name an event a clip could carry, so a typo rejects at load
/// instead of never matching. `atDefault` marks a defaulted `at`, so it
/// needs one beside it.
pub(super) fn validate_at_name(action: &ActionVerb, path: &str) -> Result<(), DescriptorError> {
    let problem = match action {
        ActionVerb::Attack {
            at: None,
            at_default: true,
            ..
        } => Some(format!(
            "`{path}.atDefault` marks a defaulted `at`, but `{path}.at` is absent"
        )),
        ActionVerb::Attack { at, .. } => at
            .as_ref()
            .and_then(|moments| moments.problem(&format!("{path}.at"))),
        ActionVerb::Wield { at, .. } => at
            .as_deref()
            .and_then(|event| ClipMoments::from(event).problem(&format!("{path}.at"))),
    };
    problem.map_or(Ok(()), |reason| {
        Err(DescriptorError::InvalidShape { reason })
    })
}

/// A selector row selects no animation, so it has no clip to time an attack
/// by, and its implied mark would span its owner's whole life. A selector row
/// also rejects a wield, since it cannot start a switch.
pub(super) fn reject_row_at(action: &ActionVerb, path: &str) -> Result<(), DescriptorError> {
    let ActionVerb::Attack { at, .. } = action else {
        return Err(DescriptorError::InvalidShape {
            reason: format!(
                "`{path}.wield` belongs only to an activity's own action; a selector row cannot start a switch"
            ),
        });
    };
    if at.is_some() {
        return Err(DescriptorError::InvalidShape {
            reason: format!(
                "`{path}.at` belongs to an activity's own action; a selector row selects no animation"
            ),
        });
    }
    Ok(())
}

/// An activity whose own action fires `at` a clip event holds that attack's
/// turn from entry, as if marked `attackTurn` for it: otherwise its turn would
/// be requested only at the moment, after the swing has played. Writing the
/// mark here, before mark validation, lets the implied mark join the ordinary
/// mark-agreement rules. An explicit mark for the same attack is the same
/// mark, so a validated descriptor re-parses unchanged.
pub(super) fn imply_attack_turn(
    activity: &mut BehaviorActivityDescriptor,
    path: &str,
) -> Result<(), DescriptorError> {
    let Some(ActionVerb::Attack {
        name, at: Some(_), ..
    }) = activity.action.as_ref()
    else {
        return Ok(());
    };
    match activity.attack_turn.as_deref() {
        None => activity.attack_turn = Some(name.clone()),
        Some(mark) if mark == name => {}
        Some(mark) => {
            return Err(DescriptorError::InvalidShape {
                reason: format!(
                    "`{path}.attackTurn` marks \"{mark}\", but `{path}.action.at` fires \"{name}\" and so holds \"{name}\"'s turn; an activity's marks must agree"
                ),
            });
        }
    }
    Ok(())
}

/// Weapon identity resolves in the mod-wide equipment pass, not here; this
/// checks only the action's own shape and declared attack.
pub(super) fn validate_action(
    action: &ActionVerb,
    path: &str,
    attacks: &BTreeMap<String, AttackParams>,
) -> Result<(), DescriptorError> {
    let ActionVerb::Attack { name, .. } = action else {
        if let ActionVerb::Wield { name, .. } = action
            && name.is_empty()
        {
            return Err(DescriptorError::InvalidShape {
                reason: format!("`{path}.wield` must name a non-empty weapon"),
            });
        }
        return validate_at_name(action, path);
    };
    if attacks.is_empty() {
        return Err(DescriptorError::InvalidShape {
            reason: format!(
                "`{path}.attack` names \"{name}\", so `components.behavior.attacks` must declare at least one entry"
            ),
        });
    }
    if !attacks.contains_key(name) {
        return Err(DescriptorError::InvalidShape {
            reason: format!(
                "`{path}.attack` names \"{name}\", which is not declared in `components.behavior.attacks`"
            ),
        });
    }
    validate_at_name(action, path)
}

#[cfg(test)]
mod tests {
    use super::super::BehaviorGraphDescriptor;
    use super::*;

    fn graph(activities: serde_json::Value) -> serde_json::Value {
        serde_json::json!({
            "initial": "stalk",
            "moveSpeed": 3.0,
            "attacks": {
                "jab": { "strike": { "name": "strike", "arc": 90, "reach": 2, "damage": 4 }, "cooldownMs": 500 },
                "slam": { "strike": { "name": "strike", "arc": 90, "reach": 3, "damage": 9 }, "cooldownMs": 1500 }
            },
            "activities": activities,
            "transitions": {}
        })
    }

    fn load(activities: serde_json::Value) -> Result<BehaviorGraphDescriptor, String> {
        serde_json::from_value::<BehaviorGraphDescriptor>(graph(activities))
            .map_err(|error| error.to_string())?
            .validate()
            .map_err(|error| error.to_string())
    }

    fn rejection(activities: serde_json::Value) -> String {
        load(activities).expect_err("the descriptor rejects")
    }

    fn jab_at_hit() -> serde_json::Value {
        serde_json::json!({
            "stalk": { "animation": "walk" },
            "jab": { "animation": "attack_jab", "action": { "attack": "jab", "at": "hit" } }
        })
    }

    #[test]
    fn action_at_parses_and_round_trips_through_its_authored_shape() {
        let graph = load(jab_at_hit()).expect("`at` on an activity's own action loads");
        let jab = &graph.envelope.activities["jab"];
        assert_eq!(jab.action, Some(ActionVerb::attack_at("jab", "hit")));

        let json = serde_json::to_value(&graph).expect("the descriptor serializes");
        assert_eq!(
            json["activities"]["jab"]["action"],
            serde_json::json!({ "attack": "jab", "at": "hit" })
        );
        assert_eq!(
            json["activities"]["stalk"]["action"],
            serde_json::Value::Null,
            "an activity without an action serializes none"
        );
        let reparsed = serde_json::from_value::<BehaviorGraphDescriptor>(json)
            .expect("the serialized descriptor parses")
            .validate()
            .expect("the serialized descriptor, its implied mark now explicit, loads");
        assert_eq!(reparsed, graph);
    }

    #[test]
    fn action_at_takes_a_list_and_refuses_a_malformed_one_with_its_path() {
        let jab_at = |at: serde_json::Value| {
            load(serde_json::json!({
                "stalk": { "animation": "attack_jab", "action": { "attack": "jab", "at": at } }
            }))
        };
        let listed = serde_json::json!(["hit_2", "hit"]);
        let graph = jab_at(listed.clone()).expect("a list loads");
        let stalk = &graph.envelope.activities["stalk"];
        assert_eq!(stalk.attack_turn.as_deref(), Some("jab"));
        let json = serde_json::to_value(&graph).expect("serializes");
        assert_eq!(json["activities"]["stalk"]["action"]["at"], listed);
        for (at, says) in [
            (serde_json::json!([]), "action.at` lists no clip event"),
            (serde_json::json!(["hit", "hit"]), "action.at[1]` names"),
            (
                serde_json::json!(["hit", "hit-2"]),
                "action.at[1]` (\"hit-2\")",
            ),
        ] {
            let error = jab_at(at).expect_err("refused");
            assert!(
                error.contains(&format!("components.behavior.activities.stalk.{says}")),
                "{error}"
            );
        }
        let wield = serde_json::json!({ "wield": "rifle", "at": ["drawn", "drawn_2"] });
        let error = serde_json::from_value::<ActionVerb>(wield).unwrap_err();
        assert!(error.to_string().contains("one clip event"), "{error}");
    }

    #[test]
    fn action_without_at_serializes_as_the_bare_attack_shape() {
        let action = ActionVerb::attack("jab");
        assert_eq!(
            serde_json::to_value(&action).unwrap(),
            serde_json::json!({ "attack": "jab" })
        );
    }

    #[test]
    fn action_with_an_unknown_key_rejects() {
        let error = serde_json::from_value::<ActionVerb>(
            serde_json::json!({ "attack": "jab", "when": "hit" }),
        )
        .expect_err("unknown action keys reject");
        assert!(error.to_string().contains("when"), "{error}");
    }

    // The implied mark is the activity's own `attackTurn` after load.
    #[test]
    fn action_at_implies_its_attacks_turn_mark_after_load() {
        let graph = load(jab_at_hit()).expect("loads");
        assert_eq!(
            graph.envelope.activities["jab"].attack_turn.as_deref(),
            Some("jab")
        );
        assert_eq!(
            graph.envelope.activities["stalk"].attack_turn, None,
            "an activity without `at` gains no mark"
        );

        let untimed = load(serde_json::json!({
            "stalk": { "animation": "walk", "action": { "attack": "jab" } }
        }))
        .expect("loads");
        assert_eq!(
            untimed.envelope.activities["stalk"].attack_turn, None,
            "an action without `at` implies no mark"
        );
    }

    #[test]
    fn action_at_with_an_explicit_mark_for_the_same_attack_loads() {
        let graph = load(serde_json::json!({
            "stalk": {
                "animation": "attack_jab",
                "action": { "attack": "jab", "at": "hit" },
                "attackTurn": "jab"
            }
        }))
        .expect("an explicit mark naming the `at` attack agrees");
        assert_eq!(
            graph.envelope.activities["stalk"].attack_turn.as_deref(),
            Some("jab")
        );
    }

    #[test]
    fn action_at_with_an_explicit_mark_for_another_attack_rejects() {
        let error = rejection(serde_json::json!({
            "stalk": {
                "animation": "attack_jab",
                "action": { "attack": "jab", "at": "hit" },
                "attackTurn": "slam"
            }
        }));
        assert!(
            error.contains("components.behavior.activities.stalk.attackTurn"),
            "{error}"
        );
        assert!(
            error.contains("components.behavior.activities.stalk.action.at"),
            "{error}"
        );
        assert!(
            error.contains("\"slam\"") && error.contains("\"jab\""),
            "{error}"
        );
    }

    #[test]
    fn action_at_under_an_enclosing_mark_for_another_attack_rejects() {
        let error = rejection(serde_json::json!({
            "stalk": { "attackTurn": "slam", "layers": { "offense": {
                "initial": "jab",
                "activities": {
                    "jab": { "animation": "attack_jab", "action": { "attack": "jab", "at": "hit" } }
                },
                "transitions": {}
            } } }
        }));
        assert!(
            error.contains("components.behavior.activities.stalk.attackTurn"),
            "{error}"
        );
        assert!(
            error.contains(
                "components.behavior.activities.stalk.layers.offense.activities.jab.action.at"
            ),
            "{error}"
        );
    }

    #[test]
    fn action_at_on_a_selector_row_rejects() {
        for (layer, row_path) in [
            (
                "offense",
                "components.behavior.activities.stalk.layers.offense[0].action.at",
            ),
            (
                "aux",
                "components.behavior.activities.stalk.layers.aux[0].action.at",
            ),
        ] {
            let error = rejection(serde_json::json!({
                "stalk": { "animation": "walk", "layers": {
                    layer: [{
                        "when": { "op": "const", "value": true },
                        "action": { "attack": "jab", "at": "hit" }
                    }]
                } }
            }));
            assert!(error.contains(row_path), "{layer}: {error}");
            assert!(error.contains("selector row"), "{layer}: {error}");
        }
    }

    #[test]
    fn action_at_with_an_invalid_event_name_rejects() {
        for event in ["", "2hit", "hit-1", "hit point"] {
            let error = rejection(serde_json::json!({
                "stalk": { "animation": "attack_jab", "action": { "attack": "jab", "at": event } }
            }));
            assert!(
                error.contains("components.behavior.activities.stalk.action.at"),
                "{event:?}: {error}"
            );
        }
    }

    // `at` on an activity whose path selects no animation is unreachable as a
    // separate check: only a leaf authors an action, a leaf must author an
    // animation, and a leaf's own animation is the one its path selects.
    #[test]
    fn action_at_on_a_leaf_without_an_animation_rejects() {
        let error = rejection(serde_json::json!({
            "stalk": { "action": { "attack": "jab", "at": "hit" } }
        }));
        assert!(
            error.contains("components.behavior.activities.stalk.animation"),
            "{error}"
        );
    }

    // Stance lowering's default-`at` marker rides inside the action object,
    // serializes only when set, and binds the same implied mark as `at`.
    #[test]
    fn at_default_round_trips_beside_at_and_implies_the_same_mark() {
        let graph = load(serde_json::json!({
            "stalk": { "animation": "walk" },
            "jab": {
                "animation": "attack_jab",
                "action": { "attack": "jab", "at": "hit", "atDefault": true }
            }
        }))
        .expect("a defaulted `at` loads");
        let jab = &graph.envelope.activities["jab"];
        assert_eq!(
            jab.action,
            Some(ActionVerb::Attack {
                name: "jab".to_string(),
                at: Some("hit".into()),
                at_default: true,
            })
        );
        assert_eq!(jab.attack_turn.as_deref(), Some("jab"));
        let json = serde_json::to_value(&graph).expect("serializes");
        assert_eq!(
            json["activities"]["jab"]["action"],
            serde_json::json!({ "attack": "jab", "at": "hit", "atDefault": true })
        );
        assert_eq!(
            serde_json::to_value(ActionVerb::attack_at("jab", "hit")).unwrap(),
            serde_json::json!({ "attack": "jab", "at": "hit" }),
            "an authored `at` serializes no marker"
        );
    }

    #[test]
    fn at_default_without_at_rejects_with_its_path() {
        let error = rejection(serde_json::json!({
            "stalk": { "animation": "attack_jab", "action": { "attack": "jab", "atDefault": true } }
        }));
        assert!(
            error.contains("components.behavior.activities.stalk.action.atDefault"),
            "{error}"
        );
    }
    #[test]
    fn npc_equipment_wield_schema_round_trips_without_attack_turn_implication() {
        for (action, expected) in [
            (
                ActionVerb::wield("rifle"),
                serde_json::json!({"wield":"rifle"}),
            ),
            (
                ActionVerb::wield_at("rifle", "drawn"),
                serde_json::json!({"wield":"rifle","at":"drawn"}),
            ),
        ] {
            assert_eq!(serde_json::to_value(&action).unwrap(), expected);
            assert_eq!(
                serde_json::from_value::<ActionVerb>(expected.clone()).unwrap(),
                action
            );
            let graph = load(
                serde_json::json!({"stalk":{"animation":"draw","motion":"hold","action":expected}}),
            )
            .unwrap();
            assert_eq!(graph.envelope.activities["stalk"].attack_turn, None);
        }
        for invalid in [
            serde_json::json!({"wield":"rifle","attack":"jab"}),
            serde_json::json!({"wield":"rifle","attack":null}),
            serde_json::json!({"wield":"rifle","atDefault":false}),
            serde_json::json!({"wield":"rifle","typo":1}),
            serde_json::json!({"wield":null}),
            serde_json::json!({}),
        ] {
            assert!(
                serde_json::from_value::<ActionVerb>(invalid.clone()).is_err(),
                "{invalid}"
            );
        }
        for action in [
            serde_json::json!({"wield":""}),
            serde_json::json!({"wield":"rifle","at":"bad.event"}),
        ] {
            assert!(
                load(serde_json::json!({"stalk":{"animation":"draw","action":action}})).is_err()
            );
        }
    }

    #[test]
    fn npc_equipment_wield_rejects_every_selector_and_position_goal_action() {
        for layer in ["offense", "presentation", "custom"] {
            let mut activities = serde_json::json!({"stalk":{"layers":{}}});
            activities["stalk"]["layers"][layer] =
                serde_json::json!([{"action":{"wield":"rifle"}}]);
            let error = rejection(activities);
            assert!(
                error.contains("selector row cannot start a switch"),
                "{error}"
            );
        }
        let error = rejection(
            serde_json::json!({"stalk":{"animation":"draw","motion":"moveToAnchor","action":{"wield":"rifle"}}}),
        );
        assert!(error.contains("position-goal"), "{error}");
    }
}
