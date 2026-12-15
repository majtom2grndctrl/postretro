// Mod-wide attack availability checks over the descriptors that will run.
// See: context/lib/entity_model.md §7c (Equipment and switching)

use postretro_entities::EntityTypeDescriptor;
use postretro_foundation::{
    ActionVerb, BehaviorActivityDescriptor, BehaviorGraphEnvelope, BehaviorLayerDescriptor,
};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn check_attack_availability(entities: &[EntityTypeDescriptor]) -> Result<(), String> {
    let mut weapons = BTreeMap::new();
    for descriptor in entities {
        if let (Some(name), Some(weapon)) = (
            descriptor.canonical_name.as_deref(),
            descriptor.weapon.as_ref(),
        ) {
            weapons.entry(name).or_insert(weapon);
        }
    }
    for descriptor in entities {
        let Some(graph) = descriptor.behavior.as_ref() else {
            continue;
        };
        // Visual deferral can retain a different mount table than the parser
        // saw. Judge the one-wieldable rule against this effective descriptor.
        descriptor
            .validate_across_components()
            .map_err(|error| error.to_string())?;
        let available: BTreeSet<&str> = graph
            .attacks
            .iter()
            .filter_map(|(name, attack)| {
                let fireable = attack.weapon.as_deref().is_none_or(|weapon| {
                    weapons.get(weapon).is_some_and(|weapon| {
                        weapon
                            .resolve_projectile_attack_mode(attack.mode.as_deref())
                            .is_some()
                    })
                });
                fireable.then_some(name.as_str())
            })
            .collect();
        let wielded = graph
            .attack_weapons()
            .into_iter()
            .find(|weapon| {
                !descriptor
                    .mesh
                    .as_ref()
                    .is_some_and(|mesh| mesh.is_builtin_weapon(weapon))
            })
            .unwrap_or("<none>");
        let owner = descriptor.canonical_name.as_deref().unwrap_or("<unnamed>");
        check_envelope(&graph.envelope, &available, false, owner, wielded)?;
    }
    Ok(())
}

fn activity_available(activity: &BehaviorActivityDescriptor, available: &BTreeSet<&str>) -> bool {
    activity.action.as_ref().is_none_or(|action| match action {
        ActionVerb::Attack { name, .. } => available.contains(name.as_str()),
    }) && activity
        .attack_turn
        .as_deref()
        .is_none_or(|name| available.contains(name))
}

/// Return the actual unavailable activity, including a nested initial, for a
/// useful load diagnostic. Selectors do not own their enclosing activity.
fn unavailable_descent<'a>(
    envelope: &'a BehaviorGraphEnvelope,
    name: &str,
    available: &BTreeSet<&str>,
) -> Option<&'a str> {
    let Some((name, activity)) = envelope.activities.get_key_value(name) else {
        return Some(&envelope.initial);
    };
    if !activity_available(activity, available) {
        return Some(name);
    }
    activity.layers.values().find_map(|layer| match layer {
        BehaviorLayerDescriptor::Graph(child) => {
            unavailable_descent(child, &child.initial, available)
        }
        BehaviorLayerDescriptor::Selector(_) => None,
    })
}

fn row_exit(
    envelope: &BehaviorGraphEnvelope,
    source: &str,
    target: &str,
    wildcard: bool,
    available: &BTreeSet<&str>,
) -> bool {
    if source == target || unavailable_descent(envelope, target, available).is_some() {
        return false;
    }
    if wildcard
        && envelope
            .activities
            .get(source)
            .and_then(|activity| activity.pose.as_deref())
            .is_some_and(|pose| {
                envelope
                    .activities
                    .get(target)
                    .and_then(|activity| activity.pose.as_deref())
                    == Some(pose)
            })
    {
        return false;
    }
    true
}

fn has_row_exit(
    envelope: &BehaviorGraphEnvelope,
    source: &str,
    wildcard: bool,
    available: &BTreeSet<&str>,
) -> bool {
    envelope
        .transitions
        .get(if wildcard { "*" } else { source })
        .into_iter()
        .flatten()
        .any(|row| {
            row.queue
                .as_deref()
                .is_none_or(|attack| available.contains(attack))
                && row_exit(envelope, source, &row.to, wildcard, available)
        })
}

fn check_envelope(
    envelope: &BehaviorGraphEnvelope,
    available: &BTreeSet<&str>,
    ancestor_exit: bool,
    owner: &str,
    wielded: &str,
) -> Result<(), String> {
    if let Some(activity) = unavailable_descent(envelope, &envelope.initial, available) {
        return Err(format!(
            "archetype `{owner}` initial descent activity `{activity}` is unavailable while wielding `{wielded}`"
        ));
    }
    for (rest, targets) in &envelope.rest_exits {
        // The saved targets are authored rest rows only. A generated breakOn
        // must not let an enemy that nobody shoots hold a stuck stance forever.
        if !ancestor_exit
            && !has_row_exit(envelope, rest, true, available)
            && !targets
                .iter()
                .any(|target| row_exit(envelope, rest, target, false, available))
        {
            return Err(format!(
                "archetype `{owner}` rest `{rest}` has no available way out while wielding `{wielded}`"
            ));
        }
    }
    for (name, activity) in &envelope.activities {
        let can_leave = ancestor_exit
            || has_row_exit(envelope, name, false, available)
            || has_row_exit(envelope, name, true, available);
        for layer in activity.layers.values() {
            if let BehaviorLayerDescriptor::Graph(child) = layer {
                check_envelope(child, available, can_leave, owner, wielded)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn descriptor(name: &str) -> EntityTypeDescriptor {
        EntityTypeDescriptor {
            canonical_name: Some(name.into()),
            faction: None,
            tolerance: None,
            ghost: false,
            inventory: None,
            light: None,
            emitter: None,
            movement: None,
            life_states: None,
            weapon: None,
            touchable: None,
            mesh: None,
            health: None,
            behavior: None,
        }
    }
    fn rifle() -> EntityTypeDescriptor {
        let mut descriptor = descriptor("rifle");
        descriptor.weapon = Some(
            serde_json::from_value(json!({"damage": 1, "range": 20, "resolution": "hitscan",
                "primary": {"trigger": "press", "recoveryMs": 100, "steps": [{"kind": "shot"}]},
                "modes": [{"name": "semi", "label": "SEMI"}, {"name": "bolt", "label": "BOLT",
                    "projectile": {"speed": 20, "radius": 0.1, "lifetimeMs": 1000,
                        "visual": {"body": {"kind": "sprite", "sprite": "fx/bolt.png"}}}}]
            }))
            .unwrap(),
        );
        descriptor
    }
    fn graph() -> Value {
        json!({"moveSpeed": 1, "initial": "rest", "activities": {
            "rest": {"animation": "idle", "motion": "hold", "pose": "rest"},
            "hold": {"animation": "idle", "motion": "hold", "pose": "rest", "attackTurn": "shot"},
            "shot": {"animation": "fire", "motion": "hold", "action": {"attack": "shot"}},
            "idle": {"animation": "idle", "motion": "hold"}},
            "transitions": {"rest": [{"to": "hold", "queue": "shot"}]},
            "restExits": {"rest": ["hold"]}, "attacks": {"shot": {"weapon": "rifle", "mode": "semi"}}})
    }
    fn guard(graph: Value) -> EntityTypeDescriptor {
        let mut descriptor = descriptor("guard");
        descriptor.behavior = Some(serde_json::from_value(graph).unwrap());
        descriptor
    }
    fn check(graph: Value) -> Result<(), String> {
        check_attack_availability(&[guard(graph), rifle()])
    }

    #[test]
    fn npc_availability_load_checks_fireability_per_mode_and_preserve_other_exits() {
        let error = check(graph()).unwrap_err();
        for name in ["guard", "rest", "rifle"] {
            assert!(error.contains(name), "{error}");
        }
        let mut fireable = graph();
        fireable["attacks"]["shot"]["mode"] = json!("bolt");
        check(fireable).unwrap();
        let mut fallback = graph();
        fallback["restExits"]["rest"] = json!(["hold", "idle"]);
        fallback["transitions"]["rest"]
            .as_array_mut()
            .unwrap()
            .push(json!({"to": "idle"}));
        check(fallback).unwrap();
    }
    #[test]
    fn npc_availability_load_rejects_root_and_nested_initial_attacks() {
        let mut root = graph();
        root["initial"] = json!("shot");
        let error = check(root).unwrap_err();
        assert!(error.contains("initial descent activity `shot`"), "{error}");
        let mut nested = graph();
        nested["initial"] = json!("outer");
        nested["activities"]["outer"] = json!({"layers": {"offense": {"initial": "nestedShot", "activities": {
            "nestedShot": {"animation": "fire", "motion": "hold", "action": {"attack": "shot"}}}, "transitions": {}}}});
        let error = check(nested).unwrap_err();
        assert!(error.contains("nestedShot"), "{error}");
    }
    #[test]
    fn npc_availability_load_ignores_break_rows_and_same_pose_wildcards() {
        let mut source = graph();
        source["transitions"]["rest"]
            .as_array_mut()
            .unwrap()
            .insert(0, json!({"to": "idle"}));
        source["transitions"]["*"] = json!([{"to": "hold"}]);
        assert!(check(source.clone()).unwrap_err().contains("rest `rest`"));
        source["transitions"]["*"] = json!([{"to": "idle"}]);
        check(source).unwrap();
    }
    #[test]
    fn npc_availability_load_counts_only_enterable_ancestor_exits() {
        let mut source = graph();
        source["initial"] = json!("outer");
        source["restExits"] = json!({});
        source["transitions"] = json!({"outer": [{"to": "shot"}]});
        source["activities"]["outer"] = json!({"layers": {"offense": {"initial": "innerRest", "activities": {
            "innerRest": {"animation": "idle", "motion": "hold"}}, "transitions": {}, "restExits": {"innerRest": []}}}});
        assert!(check(source.clone()).unwrap_err().contains("innerRest"));
        source["transitions"]["outer"] = json!([{"to": "idle"}]);
        check(source).unwrap();
    }
    #[test]
    fn npc_availability_load_keeps_contact_attacks_available_without_weapons() {
        let mut source = graph();
        source["attacks"]["shot"] = json!({"damage": 5, "maxRange": 2});
        check_attack_availability(&[guard(source)]).unwrap();
    }
}

#[cfg(all(test, debug_assertions))]
mod integration_tests;
