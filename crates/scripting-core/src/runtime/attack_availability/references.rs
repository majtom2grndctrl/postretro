// Graph `wield` and `carries`/`wields` guard references against declared weapons.
// See: context/lib/entity_model.md §7c (Equipment and switching)

use postretro_entities::EntityTypeDescriptor;
use postretro_foundation::{CARRIES_INPUT_PREFIX, WIELDS_INPUT_PREFIX};
use serde_json::Value;
use std::collections::BTreeSet;

/// Judge references against declared names, not effective availability: an
/// unresolved but listed weapon is still a legitimate authored reference.
pub(super) fn check_equipment_references(descriptor: &EntityTypeDescriptor) -> Result<(), String> {
    let Some(graph) = descriptor.behavior.as_ref() else {
        return Ok(());
    };
    let listed: BTreeSet<&str> = if let Some(entries) = descriptor.equipment.as_deref() {
        entries
            .iter()
            .flat_map(|entry| entry.set.weapons.iter().map(String::as_str))
            .collect()
    } else {
        graph.attack_weapons().into_iter().collect()
    };
    let owner = descriptor.canonical_name.as_deref().unwrap_or("<unnamed>");
    let graph = serde_json::to_value(graph).map_err(|error| error.to_string())?;
    check(
        &graph,
        &format!("archetype `{owner}` components.behavior"),
        &listed,
        descriptor.equipment.is_some(),
    )
}

fn check(
    value: &Value,
    path: &str,
    listed: &BTreeSet<&str>,
    equipment: bool,
) -> Result<(), String> {
    match value {
        Value::Object(object) => {
            if let Some(name) = object
                .get("action")
                .and_then(|action| action.get("wield"))
                .and_then(Value::as_str)
            {
                if !equipment {
                    return Err(format!(
                        "{path}.action.wield names `{name}` but a graph wield requires equipment"
                    ));
                }
                if !listed.contains(name) {
                    return Err(format!(
                        "{path}.action.wield names `{name}`, which no equipment set lists"
                    ));
                }
            }
            if object.get("op").and_then(Value::as_str) == Some("input")
                && let Some(input) = object.get("name").and_then(Value::as_str)
                // Not `equipment_input`: it drops an empty name, which this
                // check must still report as an unlisted weapon.
                && let Some(name) = input
                    .strip_prefix(CARRIES_INPUT_PREFIX)
                    .or_else(|| input.strip_prefix(WIELDS_INPUT_PREFIX))
                && !listed.contains(name)
            {
                let source = if equipment {
                    "equipment set lists"
                } else {
                    "archetype attack names"
                };
                return Err(format!("{path} reads `{input}`, which no {source}"));
            }
            for (key, child) in object {
                check(child, &format!("{path}.{key}"), listed, equipment)?;
            }
        }
        Value::Array(items) => {
            for (index, child) in items.iter().enumerate() {
                check(child, &format!("{path}[{index}]"), listed, equipment)?;
            }
        }
        _ => {}
    }
    Ok(())
}
