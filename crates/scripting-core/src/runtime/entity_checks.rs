// Mod-wide entity declaration and guard-reference checks.
// See: context/lib/scripting.md §2, §11

use crate::data_descriptors::EntityTypeDescriptor;
use std::collections::BTreeMap;

/// Check every descriptor's layer and resist names, every weapon's and attack
/// mode's damage type, and every attack's `draws`, against the registered
/// vocabularies, naming the failing key path. Runs the mod-wide attack-mode
/// merge first.
pub(crate) fn check_entity_defense_references(
    entities: &[EntityTypeDescriptor],
    vocabulary: &postretro_foundation::defense::DefenseVocabulary,
    attack_budgets: &postretro_foundation::attack_budget::AttackBudgetVocabulary,
) -> Result<(), String> {
    check_attack_mode_declarations(entities)?;
    for (index, descriptor) in entities.iter().enumerate() {
        let components = format!("entities[{index}].components");
        if let Some(health) = &descriptor.health {
            vocabulary.check_health(&format!("{components}.health"), health)?;
        }
        if let Some(weapon) = &descriptor.weapon {
            if let Some(handle) = &weapon.damage_type {
                vocabulary.check_damage_type(&format!("{components}.weapon.damageType"), handle)?;
            }
            for (position, mode) in weapon.modes.iter().enumerate() {
                if let Some(handle) = &mode.damage_type {
                    vocabulary.check_damage_type(
                        &format!("{components}.weapon.modes[{position}].damageType"),
                        handle,
                    )?;
                }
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
                if let Some(handle) = &attack.damage_type {
                    vocabulary.check_damage_type(
                        &format!("{components}.behavior.attacks.{name}.damageType"),
                        handle,
                    )?;
                }
                attack_budgets.check_draws(
                    &format!("{components}.behavior.attacks.{name}.draws"),
                    attack.draws.as_deref(),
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
pub(super) fn check_guard_layer_reads(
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
pub(super) fn check_guard_attack_turn_reads(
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
