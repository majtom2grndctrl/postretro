// Mod-wide entity declaration and guard-reference checks.
// See: context/lib/scripting.md §2, §11

use crate::data_descriptors::{
    EntityTypeDescriptor, ImpactEventDescriptor, ReactionDescriptor, ScopedReaction,
};
use postretro_foundation::{ActivationStepDescriptor, AuthoredHandle, WeaponActivationDescriptor};
use std::collections::BTreeMap;

/// Check every mod-manifest reaction's and impact-event policy's `grantResource`
/// and `takeResource` primitives against `resources`, naming the authored key
/// path on failure (AC 2).
pub(crate) fn check_manifest_resource_references(
    reactions: &[ScopedReaction],
    events: &[ImpactEventDescriptor],
    resources: &postretro_foundation::resources::ResourceVocabulary,
) -> Result<(), String> {
    for (index, scoped) in reactions.iter().enumerate() {
        match &scoped.reaction.descriptor {
            ReactionDescriptor::Primitive(primitive) => {
                check_primitive_resource_handle(
                    &primitive.primitive,
                    &primitive.args,
                    &format!("reactions[{index}].args.resource"),
                    resources,
                )?;
            }
            ReactionDescriptor::Sequence(steps) => {
                for (step_idx, step) in steps.iter().enumerate() {
                    check_primitive_resource_handle(
                        &step.primitive,
                        &step.args,
                        &format!("reactions[{index}].steps[{step_idx}].args.resource"),
                        resources,
                    )?;
                }
            }
            ReactionDescriptor::Progress(_) => {}
        }
    }
    for (event_idx, event) in events.iter().enumerate() {
        for (policy_idx, entry) in event.policy.iter().enumerate() {
            if let Some(effects) = entry.get("do").and_then(serde_json::Value::as_array) {
                for (effect_idx, effect) in effects.iter().enumerate() {
                    check_json_effect_resource_handle(
                        effect,
                        &format!(
                            "events[{event_idx}].policy[{policy_idx}].do[{effect_idx}].args.resource"
                        ),
                        resources,
                    )?;
                }
            } else {
                check_json_effect_resource_handle(
                    entry,
                    &format!("events[{event_idx}].policy[{policy_idx}].args.resource"),
                    resources,
                )?;
            }
        }
    }
    Ok(())
}

fn check_json_effect_resource_handle(
    effect: &serde_json::Value,
    path: &str,
    resources: &postretro_foundation::resources::ResourceVocabulary,
) -> Result<(), String> {
    let Some(primitive) = effect.get("primitive").and_then(serde_json::Value::as_str) else {
        return Ok(());
    };
    let args = effect.get("args").unwrap_or(&serde_json::Value::Null);
    check_primitive_resource_handle(primitive, args, path, resources)
}

fn check_primitive_resource_handle(
    primitive: &str,
    args: &serde_json::Value,
    path: &str,
    resources: &postretro_foundation::resources::ResourceVocabulary,
) -> Result<(), String> {
    if !matches!(primitive, "grantResource" | "takeResource") {
        return Ok(());
    }
    let Some(raw) = args.get("resource") else {
        return Err(format!("`{path}`: missing `resource` handle"));
    };
    resources.check_resource(path, &AuthoredHandle(raw.clone()))?;
    Ok(())
}

/// Check every descriptor's layer and resist names, every weapon's, strike's
/// and attack mode's damage type, and every attack's `draws`, against the
/// registered vocabularies, naming the failing key path. Runs the mod-wide
/// attack-mode merge first.
pub(crate) fn check_entity_defense_references(
    entities: &[EntityTypeDescriptor],
    vocabulary: &postretro_foundation::defense::DefenseVocabulary,
    attack_budgets: &postretro_foundation::attack_budget::AttackBudgetVocabulary,
    resources: &postretro_foundation::resources::ResourceVocabulary,
) -> Result<(), String> {
    check_attack_mode_declarations(entities)?;
    for (index, descriptor) in entities.iter().enumerate() {
        check_descriptor_references(index, descriptor, vocabulary, attack_budgets, resources)
            .map_err(|error| {
                let owner = descriptor.canonical_name.as_deref().unwrap_or("<unnamed>");
                format!("descriptor `{owner}`: {error}")
            })?;
    }
    Ok(())
}

fn check_descriptor_references(
    index: usize,
    descriptor: &EntityTypeDescriptor,
    vocabulary: &postretro_foundation::defense::DefenseVocabulary,
    attack_budgets: &postretro_foundation::attack_budget::AttackBudgetVocabulary,
    resources: &postretro_foundation::resources::ResourceVocabulary,
) -> Result<(), String> {
    let components = format!("entities[{index}].components");
    if let Some(health) = &descriptor.health {
        vocabulary.check_health(&format!("{components}.health"), health)?;
    }
    if let Some(touchable) = &descriptor.touchable {
        for (pos, entry) in touchable.gives.iter().enumerate() {
            if let postretro_foundation::GiveDescriptor::Resource { resource, .. } = entry {
                resources.check_resource(
                    &format!("{components}.touchable.gives[{pos}].resource"),
                    resource,
                )?;
            }
        }
    }
    if let Some(weapon) = &descriptor.weapon {
        if let Some(ammo) = &weapon.ammo {
            resources.check_resource(
                &format!("{components}.weapon.ammo.resource"),
                &ammo.resource,
            )?;
        }
        if let Some(handle) = &weapon.damage_type {
            vocabulary.check_damage_type(&format!("{components}.weapon.damageType"), handle)?;
        }
        check_strike_damage_types(
            &format!("{components}.weapon"),
            [Some(&weapon.primary), weapon.secondary.as_ref()],
            vocabulary,
        )?;
        for (position, mode) in weapon.modes.iter().enumerate() {
            let path = format!("{components}.weapon.modes[{position}]");
            if let Some(handle) = &mode.damage_type {
                vocabulary.check_damage_type(&format!("{path}.damageType"), handle)?;
            }
            check_strike_damage_types(
                &path,
                [mode.primary.as_ref(), mode.secondary.as_ref()],
                vocabulary,
            )?;
        }
    }
    if let Some(behavior) = &descriptor.behavior {
        // A brain guard's `defense(h)` reads the entity's own layer by name.
        if let Ok(graph) = serde_json::to_value(behavior) {
            check_guard_layer_reads(&graph, &format!("{components}.behavior"), vocabulary)?;
            // `attackTurnHeld(a)` and `attackTurnFree(a)` name one of the
            // archetype's own attacks.
            check_guard_attack_turn_reads(
                &graph,
                &format!("{components}.behavior"),
                &behavior.attacks,
            )?;
        }
        for (name, attack) in &behavior.attacks {
            if let Some(handle) = attack.strike.as_ref().and_then(|s| s.damage_type.as_ref()) {
                vocabulary.check_damage_type(
                    &format!("{components}.behavior.attacks.{name}.strike.damageType"),
                    handle,
                )?;
            }
            attack_budgets.check_draws(
                &format!("{components}.behavior.attacks.{name}.draws"),
                attack.draws.as_deref(),
            )?;
        }
    }
    Ok(())
}

/// The damage type of every strike in the `[primary, secondary]` actions of a
/// weapon or one of its modes; `path` names which.
fn check_strike_damage_types(
    path: &str,
    actions: [Option<&WeaponActivationDescriptor>; 2],
    vocabulary: &postretro_foundation::defense::DefenseVocabulary,
) -> Result<(), String> {
    for (lane, action) in ["primary", "secondary"].into_iter().zip(actions) {
        for (index, step) in action.into_iter().flat_map(|a| &a.steps).enumerate() {
            if let ActivationStepDescriptor::Strike(strike) = step
                && let Some(handle) = &strike.damage_type
            {
                vocabulary.check_damage_type(
                    &format!("{path}.{lane}.steps[{index}].damageType"),
                    handle,
                )?;
            }
        }
    }
    Ok(())
}

/// Load learns attack modes from weapons' lists: one name is one mode
/// game-wide, so every weapon listing a name must list an equal declaration.
/// A differing one fails load, naming both sites.
fn check_attack_mode_declarations(entities: &[EntityTypeDescriptor]) -> Result<(), String> {
    let mut first: BTreeMap<&str, (&postretro_foundation::AttackModeDescriptor, String)> =
        BTreeMap::new();
    for (index, descriptor) in entities.iter().enumerate() {
        let Some(weapon) = &descriptor.weapon else {
            continue;
        };
        let owner = descriptor.canonical_name.as_deref().unwrap_or("<unnamed>");
        for (position, mode) in weapon.modes.iter().enumerate() {
            let site =
                format!("entities[{index}].components.weapon.modes[{position}]` (`{owner}`)");
            match first.get(mode.name.as_str()) {
                Some((declared, at)) if *declared != mode => {
                    return Err(format!(
                        "`{site} declares attack mode \"{}\" differently from `{at}; one name is one mode, so every weapon listing it must list the same declaration",
                        mode.name
                    ));
                }
                Some(_) => {}
                None => {
                    first.insert(mode.name.as_str(), (mode, site));
                }
            }
        }
    }
    Ok(())
}

/// Fail load, naming the key path, on a `@defense.<layer>` guard input whose
/// layer no `defineMod` registers, or a `@status.<status>` input whose status
/// none registers.
fn check_guard_layer_reads(
    value: &serde_json::Value,
    path: &str,
    vocabulary: &postretro_foundation::defense::DefenseVocabulary,
) -> Result<(), String> {
    match value {
        serde_json::Value::Object(object) => {
            if object.get("op").and_then(serde_json::Value::as_str) == Some("input")
                && let Some(name) = object.get("name").and_then(serde_json::Value::as_str)
                && name.starts_with(postretro_foundation::defense::DEFENSE_INPUT_PREFIX)
            {
                let layer = postretro_foundation::defense::defense_input(name)
                    .map(|(layer, _)| layer)
                    .filter(|layer| vocabulary.layer_index(layer).is_some());
                if layer.is_none() {
                    return Err(format!(
                        "`{path}` reads `{name}`, which names no defense layer `defineMod` registers"
                    ));
                }
            }
            if object.get("op").and_then(serde_json::Value::as_str) == Some("input")
                && let Some(name) = object.get("name").and_then(serde_json::Value::as_str)
                && let Some(status) =
                    name.strip_prefix(postretro_foundation::status::STATUS_INPUT_PREFIX)
                && vocabulary.status_index(status).is_none()
            {
                return Err(format!(
                    "`{path}` reads `{name}`, which names no status `defineMod` registers"
                ));
            }
            for (key, child) in object {
                check_guard_layer_reads(child, &format!("{path}.{key}"), vocabulary)?;
            }
            Ok(())
        }
        serde_json::Value::Array(items) => {
            for (index, child) in items.iter().enumerate() {
                check_guard_layer_reads(child, &format!("{path}[{index}]"), vocabulary)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Fail load, naming the key path, on an `@attackTurnHeld.<attack>` or
/// `@attackTurnFree.<attack>` guard input whose attack the archetype's
/// `behavior.attacks` does not declare.
fn check_guard_attack_turn_reads(
    value: &serde_json::Value,
    path: &str,
    attacks: &std::collections::BTreeMap<String, postretro_foundation::AttackParams>,
) -> Result<(), String> {
    match value {
        serde_json::Value::Object(object) => {
            if object.get("op").and_then(serde_json::Value::as_str) == Some("input")
                && let Some(name) = object.get("name").and_then(serde_json::Value::as_str)
                && let Some(attack) = postretro_foundation::attack_turn_input(name)
                && !attacks.contains_key(attack)
            {
                return Err(format!(
                    "`{path}` reads `{name}`, which names no attack in this archetype's `behavior.attacks`"
                ));
            }
            for (key, child) in object {
                check_guard_attack_turn_reads(child, &format!("{path}.{key}"), attacks)?;
            }
            Ok(())
        }
        serde_json::Value::Array(items) => {
            for (index, child) in items.iter().enumerate() {
                check_guard_attack_turn_reads(child, &format!("{path}[{index}]"), attacks)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod guard_attack_turn_read_tests {
    use super::check_guard_attack_turn_reads;
    use postretro_foundation::AttackParams;
    use std::collections::BTreeMap;

    // `attackTurnHeld(a)` / `attackTurnFree(a)` naming no attack of the
    // archetype fails load naming the key path.
    #[test]
    fn attack_turn_reads_naming_no_archetype_attack_fail_load() {
        let attacks = BTreeMap::from([(
            "slam".to_string(),
            serde_json::from_value::<AttackParams>(serde_json::json!({
                "strike": { "name": "slam", "arc": 90, "reach": 2, "damage": 8 },
                "cooldownMs": 1000,
            }))
            .expect("a strike attack"),
        )]);
        let guard = |name: &str| {
            serde_json::json!({ "transitions": { "idle": [
                { "when": { "op": "and", "a": { "op": "input", "name": "@brain.hasTarget" }, "b": { "op": "input", "name": name } } }
            ] } })
        };
        for name in ["@attackTurnHeld.slam", "@attackTurnFree.slam"] {
            assert_eq!(
                check_guard_attack_turn_reads(&guard(name), "behavior", &attacks),
                Ok(())
            );
        }
        for name in ["@attackTurnHeld.jab", "@attackTurnFree.jab"] {
            let error =
                check_guard_attack_turn_reads(&guard(name), "behavior", &attacks).unwrap_err();
            assert!(
                error.starts_with("`behavior.transitions.idle[0].when.b` reads"),
                "{error}"
            );
            assert!(error.contains(name), "{error}");
        }
    }
}

#[cfg(test)]
mod guard_layer_read_tests {
    use super::check_guard_layer_reads;
    use postretro_foundation::defense::DefenseVocabulary;

    // A brain guard's `defense(h)` of an unregistered layer, or of a bad
    // reference, fails load naming the key path.
    #[test]
    fn brain_guard_layer_read_of_an_unregistered_layer_fails_load() {
        let vocabulary = DefenseVocabulary {
            layers: vec!["armor".to_string()],
            ..Default::default()
        };
        let guard = |name: &str| {
            serde_json::json!({ "graph": { "transitions": [
                { "when": { "op": "le", "a": { "op": "input", "name": name }, "b": { "op": "const", "value": 0 } } }
            ] } })
        };
        assert_eq!(
            check_guard_layer_reads(&guard("@defense.armor"), "behavior", &vocabulary),
            Ok(())
        );
        for name in ["@defense.shield", "@defense.@invalid.capacity"] {
            let error = check_guard_layer_reads(&guard(name), "behavior", &vocabulary).unwrap_err();
            assert!(
                error.starts_with("`behavior.graph.transitions[0].when.a` reads"),
                "{error}"
            );
        }
    }
    // A brain guard's `hasStatus(h)` of a status `defineMod` does not register
    // fails load naming the key path, as a bad layer read does.
    #[test]
    fn brain_guard_status_read_of_an_unregistered_status_fails_load() {
        let vocabulary = DefenseVocabulary {
            statuses: postretro_foundation::status::parse_statuses(
                Some(&serde_json::json!([
                    { "kind": "status", "name": "burning", "damage": 1, "tickMs": 500 }
                ])),
                |_| None,
            )
            .unwrap(),
            ..Default::default()
        };
        let guard = |name: &str| {
            serde_json::json!({ "graph": { "transitions": [
                { "when": { "op": "input", "name": name } }
            ] } })
        };
        assert_eq!(
            check_guard_layer_reads(&guard("@status.burning"), "behavior", &vocabulary),
            Ok(())
        );
        for name in ["@status.ice", "@status.@invalid"] {
            let error = check_guard_layer_reads(&guard(name), "behavior", &vocabulary).unwrap_err();
            assert!(
                error.starts_with("`behavior.graph.transitions[0].when` reads")
                    && error.contains("no status"),
                "{error}"
            );
        }
    }
}
