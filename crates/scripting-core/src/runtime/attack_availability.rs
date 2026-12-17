// Mod-wide equipment and attack-availability checks for mod init and staged reload.
// See: context/lib/entity_model.md §7c (Equipment and switching)

use postretro_entities::EntityTypeDescriptor;
use postretro_entities::data_descriptors::validate_equipment_entries;
use postretro_foundation::{
    ActionVerb, AttackParams, BehaviorActivityDescriptor, BehaviorGraphEnvelope,
    BehaviorLayerDescriptor,
};
use std::collections::BTreeSet;

use super::equipment_checks::{
    DescriptorTable, check_equipment_declarations, descriptor_table, weapon,
};

mod references;

/// Judge one deduplicated snapshot at mod init: the equipment declaration and
/// mount rules, then each archetype's graph under every carried state. A
/// failure names the archetype, the set if any, and the rest or activity.
pub(super) fn check_attack_availability(entities: &[EntityTypeDescriptor]) -> Result<(), String> {
    let table = descriptor_table(entities);
    check_equipment_declarations(entities, &table)?;
    check_graphs(entities, &table, |_| String::new())
}

/// Judge a staged reload. The declaration and mount rules read `incoming`, the
/// authored mod the next level load installs. Graph availability reads
/// `active`, the union the reload deferral leaves running, its kept
/// descriptors and deferred `mesh` blocks included.
#[cfg(debug_assertions)]
pub(super) fn check_staged_attack_availability(
    incoming: &[EntityTypeDescriptor],
    active: &[EntityTypeDescriptor],
) -> Result<(), String> {
    check_equipment_declarations(incoming, &descriptor_table(incoming))?;
    let table = descriptor_table(active);
    check_graphs(active, &table, |descriptor| {
        deferral_note(descriptor, &table, incoming)
    })
}

fn check_graphs(
    entities: &[EntityTypeDescriptor],
    table: &DescriptorTable<'_>,
    note: impl Fn(&EntityTypeDescriptor) -> String,
) -> Result<(), String> {
    for descriptor in entities {
        check_graph(descriptor, table).map_err(|reason| format!("{reason}{}", note(descriptor)))?;
    }
    Ok(())
}

/// Name what the deferral kept from the previous snapshot among the
/// descriptors this verdict read, the archetype itself and the weapons it
/// names, as the life-state rejection does: the author did not write them.
#[cfg(debug_assertions)]
fn deferral_note(
    descriptor: &EntityTypeDescriptor,
    active: &DescriptorTable<'_>,
    incoming: &[EntityTypeDescriptor],
) -> String {
    let mut names: BTreeSet<&str> = descriptor.canonical_name.as_deref().into_iter().collect();
    if let Some(graph) = descriptor.behavior.as_ref() {
        names.extend(graph.attack_weapons());
    }
    names.extend(
        descriptor
            .equipment
            .iter()
            .flatten()
            .flat_map(|entry| entry.set.weapons.iter().map(String::as_str)),
    );
    // Deferral is the only edit between the two snapshots, so any difference
    // is a kept rig, kept weapon presentation or a kept removed descriptor.
    let kept: Vec<&str> = names
        .into_iter()
        .filter(|name| {
            active.get(*name).is_some_and(|kept| {
                incoming
                    .iter()
                    .find(|next| next.canonical_name.as_deref() == Some(*name))
                    != Some(*kept)
            })
        })
        .collect();
    if kept.is_empty() {
        return String::new();
    }
    format!(
        "; `{}` retained from the previous snapshot until the next level load by the reload deferral; reload the level to apply the authored descriptors",
        kept.join("`, `")
    )
}

fn check_graph(
    descriptor: &EntityTypeDescriptor,
    table: &DescriptorTable<'_>,
) -> Result<(), String> {
    let Some(graph) = descriptor.behavior.as_ref() else {
        return Ok(());
    };
    let owner = descriptor.canonical_name.as_deref().unwrap_or("<unnamed>");
    let builtin = |weapon: &str| {
        descriptor
            .mesh
            .as_ref()
            .is_some_and(|mesh| mesh.is_builtin_weapon(weapon))
    };
    check_hand_rules(descriptor, owner, &builtin)?;
    references::check_equipment_references(descriptor)?;
    // A contact attack names no weapon, so nothing can make it unfireable.
    let fireable = |attack: &AttackParams| {
        attack.weapon.as_deref().is_none_or(|name| {
            weapon(table, name).is_some_and(|weapon| {
                weapon
                    .resolve_projectile_attack_mode(attack.mode.as_deref())
                    .is_some()
            })
        })
    };
    let Some(entries) = descriptor.equipment.as_deref() else {
        let available: BTreeSet<&str> = graph
            .attacks
            .iter()
            .filter_map(|(name, attack)| fireable(attack).then_some(name.as_str()))
            .collect();
        let wielded = graph
            .attack_weapons()
            .into_iter()
            .find(|weapon| !builtin(weapon))
            .unwrap_or("<none>");
        return check_envelope(
            &graph.envelope,
            &available,
            &BTreeSet::new(),
            false,
            owner,
            wielded,
        );
    };
    for entry in entries {
        let carried: BTreeSet<&str> = entry
            .set
            .weapons
            .iter()
            .map(String::as_str)
            .filter(|name| weapon(table, name).is_some())
            .collect();
        let hand_candidates: Vec<&str> = carried
            .iter()
            .copied()
            .filter(|name| !builtin(name))
            .collect();
        // A set with no hand-held weapon is still judged once, empty-handed.
        for wielded in std::iter::once(None)
            .filter(|_| hand_candidates.is_empty())
            .chain(hand_candidates.iter().copied().map(Some))
        {
            let available: BTreeSet<&str> = graph
                .attacks
                .iter()
                .filter_map(|(name, attack)| {
                    (fireable(attack)
                        && attack.weapon.as_deref().is_none_or(|weapon| {
                            carried.contains(weapon) && (builtin(weapon) || wielded == Some(weapon))
                        }))
                    .then_some(name.as_str())
                })
                .collect();
            let switch_targets: BTreeSet<&str> = carried
                .iter()
                .copied()
                .filter(|weapon| !builtin(weapon) && wielded != Some(*weapon))
                .collect();
            check_envelope(
                &graph.envelope,
                &available,
                &switch_targets,
                false,
                owner,
                wielded.unwrap_or("<none>"),
            )
            .map_err(|reason| format!("{reason} in equipment set `{}`", entry.set.name))?;
        }
    }
    Ok(())
}

/// The readers run every cross-component rule on the authored descriptor.
/// Here run only the ones availability rests on, against the rig that will
/// run, since a deferred `mesh` can hold a weapon the authored rig builds in.
/// Presentation pair checks, such as a repeating release's looping state,
/// stay with the readers: the deferred rig would judge new behavior against
/// an old mesh the same reload already fixed.
fn check_hand_rules(
    descriptor: &EntityTypeDescriptor,
    owner: &str,
    builtin: &impl Fn(&str) -> bool,
) -> Result<(), String> {
    if let Some(entries) = descriptor.equipment.as_deref() {
        return validate_equipment_entries(owner, entries, descriptor.health.as_ref())
            .map_err(|error| error.to_string());
    }
    let Some(graph) = descriptor.behavior.as_ref() else {
        return Ok(());
    };
    let held: Vec<&str> = graph
        .attack_weapons()
        .into_iter()
        .filter(|&weapon| !builtin(weapon))
        .collect();
    if held.len() > 1 {
        return Err(format!(
            "archetype `{owner}` without equipment names multiple weapons not built into its rig: {}; only one may be wieldable",
            held.join(", ")
        ));
    }
    Ok(())
}

fn activity_available(
    activity: &BehaviorActivityDescriptor,
    available: &BTreeSet<&str>,
    switch_targets: &BTreeSet<&str>,
) -> bool {
    activity.action.as_ref().is_none_or(|action| match action {
        ActionVerb::Attack { name, .. } => available.contains(name.as_str()),
        ActionVerb::Wield { name, .. } => switch_targets.contains(name.as_str()),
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
    switch_targets: &BTreeSet<&str>,
) -> Option<&'a str> {
    // A row to a missing activity seats the initial instead, so name that.
    let Some((name, activity)) = envelope.activities.get_key_value(name) else {
        return Some(&envelope.initial);
    };
    if !activity_available(activity, available, switch_targets) {
        return Some(name);
    }
    activity.layers.values().find_map(|layer| match layer {
        BehaviorLayerDescriptor::Graph(child) => {
            unavailable_descent(child, &child.initial, available, switch_targets)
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
    switch_targets: &BTreeSet<&str>,
) -> bool {
    if source == target
        || unavailable_descent(envelope, target, available, switch_targets).is_some()
    {
        return false;
    }
    // The engine skips a `"*"` row into the pose the NPC already holds.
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
    switch_targets: &BTreeSet<&str>,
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
                && row_exit(
                    envelope,
                    source,
                    &row.to,
                    wildcard,
                    available,
                    switch_targets,
                )
        })
}

fn check_envelope(
    envelope: &BehaviorGraphEnvelope,
    available: &BTreeSet<&str>,
    switch_targets: &BTreeSet<&str>,
    ancestor_exit: bool,
    owner: &str,
    wielded: &str,
) -> Result<(), String> {
    if let Some(activity) =
        unavailable_descent(envelope, &envelope.initial, available, switch_targets)
    {
        return Err(format!(
            "archetype `{owner}` initial descent activity `{activity}` is unavailable while wielding `{wielded}`"
        ));
    }
    for (rest, targets) in &envelope.rest_exits {
        // The saved targets are authored rest rows only. A generated breakOn
        // must not let an enemy that nobody shoots hold a stuck stance forever.
        if !ancestor_exit
            && !has_row_exit(envelope, rest, true, available, switch_targets)
            && !targets
                .iter()
                .any(|target| row_exit(envelope, rest, target, false, available, switch_targets))
        {
            return Err(format!(
                "archetype `{owner}` rest `{rest}` has no available way out while wielding `{wielded}`"
            ));
        }
    }
    for (name, activity) in &envelope.activities {
        // An unavailable ancestor leaves through a row or the validated root
        // initial fallback, even when it authored no exit of its own.
        let can_leave = ancestor_exit
            || !activity_available(activity, available, switch_targets)
            || has_row_exit(envelope, name, false, available, switch_targets)
            || has_row_exit(envelope, name, true, available, switch_targets);
        for layer in activity.layers.values() {
            if let BehaviorLayerDescriptor::Graph(child) = layer {
                check_envelope(child, available, switch_targets, can_leave, owner, wielded)?;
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
            equipment: None,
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
    fn npc_availability_load_rejects_an_unfireable_rest_exit_beside_a_fireable_sibling_attack() {
        let mut source = graph();
        source["attacks"]["volley"] = json!({"weapon": "rifle", "mode": "bolt"});
        source["activities"]["volley"] =
            json!({"animation": "fire", "motion": "hold", "action": {"attack": "volley"}});
        source["transitions"]["idle"] = json!([{"to": "volley"}]);
        let error = check(source).unwrap_err();
        assert!(error.contains("rest `rest`"), "{error}");
    }
    #[test]
    fn npc_availability_load_ignores_break_rows_and_same_pose_wildcards() {
        let mut source = graph();
        // A `transitions.rest` row missing from `restExits` stands in for a
        // generated breakOn row, which never counts as a way out.
        source["transitions"]["rest"]
            .as_array_mut()
            .unwrap()
            .insert(0, json!({"to": "idle"}));
        source["activities"]["brace"] =
            json!({"animation": "idle", "motion": "hold", "pose": "rest"});
        source["transitions"]["*"] = json!([{"to": "brace"}]);
        let error = check(source.clone()).unwrap_err();
        assert!(error.contains("rest `rest`"), "{error}");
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

// The staged path and mod-init `start-script` compilation are debug-only.
#[cfg(all(test, debug_assertions))]
mod integration_tests;
