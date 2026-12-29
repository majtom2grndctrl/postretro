//! Load-time check that a staggered activity holds no attack: no attack
//! action, no stance and no attack mark, at any depth.
//! See: context/lib/entity_model.md §7c (Pose ownership and stagger).

use super::{
    ActionVerb, BehaviorActivityDescriptor, BehaviorGraphEnvelope, BehaviorLayerDescriptor,
    BehaviorSelectorEntry,
};
use crate::data_descriptors::DescriptorError;

/// The rejection of `field`, which `does` something only an attacking enemy
/// does ("attacks with \"slam\""), inside the staggered activity at
/// `staggered`. Load-time lowering reports the stance and attack handles it is
/// about to rename through this too, so both layers word one rule alike.
pub fn attack_inside_staggered(field: &str, does: &str, staggered: &str) -> DescriptorError {
    DescriptorError::InvalidShape {
        reason: format!(
            "`{field}` {does} inside `{staggered}`, which is `staggered: true`; a staggered enemy never attacks, so move it out of that activity"
        ),
    }
}

/// Walk every envelope for staggered activities and reject an attack in one.
/// A `wield` action switches weapons and attacks nothing, so it stays legal.
pub(super) fn validate_staggered_activities(
    envelope: &BehaviorGraphEnvelope,
    path: &str,
) -> Result<(), DescriptorError> {
    walk_envelope(envelope, path, None)
}

/// `staggered` is the outermost staggered activity around this envelope.
fn walk_envelope(
    envelope: &BehaviorGraphEnvelope,
    path: &str,
    staggered: Option<&str>,
) -> Result<(), DescriptorError> {
    for (name, activity) in &envelope.activities {
        walk_activity(activity, &format!("{path}.activities.{name}"), staggered)?;
    }
    let Some(staggered) = staggered else {
        return Ok(());
    };
    for (source, rows) in &envelope.transitions {
        for (index, row) in rows.iter().enumerate() {
            if let Some(attack) = row.queue.as_deref() {
                return Err(attack_inside_staggered(
                    &format!("{path}.transitions.{source}[{index}].queue"),
                    &format!("waits in line for \"{attack}\""),
                    staggered,
                ));
            }
        }
    }
    Ok(())
}

fn walk_activity(
    activity: &BehaviorActivityDescriptor,
    path: &str,
    staggered: Option<&str>,
) -> Result<(), DescriptorError> {
    let staggered = staggered.or(activity.staggered.then_some(path));
    if let Some(staggered) = staggered {
        // A stance's hold carries a mark and its release an attack: the stance
        // is what they share, so it is named first.
        if let Some(pose) = activity.pose.as_deref() {
            return Err(attack_inside_staggered(
                &format!("{path}.pose"),
                &format!("takes stance \"{pose}\""),
                staggered,
            ));
        }
        reject_attack(
            activity.action.as_ref(),
            &format!("{path}.action"),
            staggered,
        )?;
        if let Some(attack) = activity.attack_turn.as_deref() {
            return Err(attack_inside_staggered(
                &format!("{path}.attackTurn"),
                &format!("marks \"{attack}\""),
                staggered,
            ));
        }
    }
    for (layer_name, layer) in &activity.layers {
        let layer_path = format!("{path}.layers.{layer_name}");
        match layer {
            BehaviorLayerDescriptor::Graph(envelope) => {
                walk_envelope(envelope, &layer_path, staggered)?;
            }
            BehaviorLayerDescriptor::Selector(entries) => {
                let Some(staggered) = staggered else {
                    continue;
                };
                for (index, entry) in entries.iter().enumerate() {
                    if let BehaviorSelectorEntry::Row(row) = entry {
                        reject_attack(
                            row.action.as_ref(),
                            &format!("{layer_path}[{index}].action"),
                            staggered,
                        )?;
                    }
                }
            }
        }
    }
    Ok(())
}

fn reject_attack(
    action: Option<&ActionVerb>,
    path: &str,
    staggered: &str,
) -> Result<(), DescriptorError> {
    match action {
        Some(ActionVerb::Attack { name, .. }) => Err(attack_inside_staggered(
            &format!("{path}.attack"),
            &format!("attacks with \"{name}\""),
            staggered,
        )),
        None | Some(ActionVerb::Wield { .. }) => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::super::BehaviorGraphDescriptor;

    const DOWN: &str = "components.behavior.activities.down";

    /// `down` beside a level that attacks, each part checked as a descriptor
    /// built past the scripts' lowering would be.
    fn load(down: Value) -> Result<BehaviorGraphDescriptor, String> {
        serde_json::from_value::<BehaviorGraphDescriptor>(json!({
            "initial": "engage",
            "moveSpeed": 3.0,
            "attacks": { "slam": { "strike": { "name": "strike", "arc": 90, "reach": 3, "damage": 9 }, "cooldownMs": 1500 } },
            "activities": {
                "engage": { "animation": "walk", "action": { "attack": "slam" }, "attackTurn": "slam" },
                "down": down,
            },
            "transitions": { "down": [{ "to": "engage" }], "engage": [{ "to": "down" }] },
        }))
        .expect("fixture deserializes")
        .validate()
        .map_err(|error| error.to_string())
    }

    fn nested(activities: Value, transitions: Value) -> Value {
        json!({ "stages": { "initial": "fall", "activities": activities, "transitions": transitions } })
    }

    #[test]
    fn an_attack_a_stance_or_a_mark_at_any_depth_rejects_naming_field_and_activity() {
        let deep = |leaf: Value| {
            json!({ "staggered": true, "layers": nested(
                json!({ "fall": { "layers": { "inner": {
                    "initial": "sit", "activities": { "sit": leaf }, "transitions": {}
                } } } }),
                json!({}),
            ) })
        };
        for (down, field) in [
            (
                json!({ "staggered": true, "animation": "fall", "action": { "attack": "slam" } }),
                ".action.attack",
            ),
            // The mark the timed attack implies is not what the author wrote.
            (
                json!({ "staggered": true, "animation": "fall", "action": { "attack": "slam", "at": "hit" } }),
                ".action.attack",
            ),
            (
                json!({ "staggered": true, "animation": "fall", "attackTurn": "slam" }),
                ".attackTurn",
            ),
            (
                json!({ "staggered": true, "animation": "fall", "layers": { "offense": [{ "action": { "attack": "slam" } }] } }),
                ".layers.offense[0].action.attack",
            ),
            (
                json!({ "staggered": true, "animation": "fall", "layers": { "taunt": ["hold", { "action": { "attack": "slam" } }] } }),
                ".layers.taunt[1].action.attack",
            ),
            (
                deep(json!({ "animation": "sit", "action": { "attack": "slam" } })),
                ".layers.stages.activities.fall.layers.inner.activities.sit.action.attack",
            ),
            (
                deep(json!({ "animation": "sit", "attackTurn": "slam" })),
                ".layers.stages.activities.fall.layers.inner.activities.sit.attackTurn",
            ),
            (
                deep(json!({ "animation": "sit", "pose": "guard" })),
                ".layers.stages.activities.fall.layers.inner.activities.sit.pose",
            ),
            (
                json!({ "staggered": true, "layers": nested(
                    json!({ "fall": { "animation": "fall" }, "sit": { "animation": "sit" } }),
                    json!({ "fall": [{ "to": "sit", "queue": "slam" }] }),
                ) }),
                ".layers.stages.transitions.fall[0].queue",
            ),
        ] {
            let error = load(down).expect_err(field);
            assert!(error.contains(&format!("`{DOWN}{field}`")), "{error}");
            assert!(error.contains(&format!("inside `{DOWN}`,")), "{error}");
            assert!(error.contains("staggered: true"), "{error}");
        }
    }

    #[test]
    fn a_staggered_activity_may_wield_and_may_sit_inside_an_attacking_one() {
        load(json!({ "staggered": true, "animation": "fall", "action": { "wield": "rifle" } }))
            .expect("a wield attacks nothing");
        load(json!({ "attackTurn": "slam", "layers": {
            "offense": [{ "action": { "attack": "slam" } }],
            "stages": {
                "initial": "fall",
                "activities": { "fall": { "staggered": true, "animation": "fall" } },
                "transitions": {},
            },
        } }))
        .expect("the attack and mark sit around the staggered activity");
        load(json!({ "staggered": false, "animation": "slam", "action": { "attack": "slam" } }))
            .expect("`staggered: false` is the default");
    }
}
