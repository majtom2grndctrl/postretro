// Shared identity-handle lowering for the two VM equipment readers.
// See: context/lib/scripting.md §2 (Equipment set and gear declarations).

use super::{DescriptorError, attack_mode_lowering::weapon_entity};
use postretro_entities::data_descriptors::{
    EquipmentEntryDescriptor, HealthDescriptor, validate_equipment_entries,
};
use postretro_foundation::AuthoredHandle;
use serde_json::Value;

fn invalid(reason: String) -> DescriptorError {
    DescriptorError::InvalidShape { reason }
}

fn array<'a>(value: &'a mut Value, path: &str) -> Result<&'a mut Vec<Value>, DescriptorError> {
    if value.as_object().is_some_and(|map| map.is_empty()) {
        *value = Value::Array(Vec::new());
    }
    value
        .as_array_mut()
        .ok_or_else(|| invalid(format!("{path} must be an ordered array")))
}
fn weapon_name(value: &Value, path: &str) -> Result<String, DescriptorError> {
    let object = value
        .as_object()
        .ok_or_else(|| invalid(format!("{path}: pass the weapon's defineEntity value")))?;
    weapon_entity(object, path).map(|(name, _)| name)
}
fn gear_name(value: &Value, path: &str) -> Result<String, DescriptorError> {
    let object = value
        .as_object()
        .filter(|object| object.get("kind").and_then(Value::as_str) == Some("gear"))
        .ok_or_else(|| invalid(format!("{path}: pass a defineGear handle")))?;
    if let Some(key) = object
        .keys()
        .find(|key| !["kind", "name"].contains(&key.as_str()))
    {
        return Err(invalid(format!(
            "{path}: gear handle has unknown key `{key}`"
        )));
    }
    object
        .get("name")
        .and_then(Value::as_str)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| invalid(format!("{path}: gear handle must have a nonempty name")))
}

/// Convert the common VM JSON representation into normalized declarations.
/// Readers must preserve raw unsupported VM values before their JSON bridge;
/// this function reads an empty object as an empty list only at known array
/// positions, since an empty Luau table cannot say which it is.
pub fn equipment_entries_from_json(
    mut value: Value,
    owner: &str,
    health: Option<&HealthDescriptor>,
) -> Result<Vec<EquipmentEntryDescriptor>, DescriptorError> {
    let path = format!("archetype `{owner}` equipment");
    let mut entries = Vec::new();
    for (index, entry) in array(&mut value, &path)?.iter_mut().enumerate() {
        let name = entry
            .get("set")
            .and_then(|set| set.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("<unnamed>")
            .to_owned();
        if entry.get("set").is_none()
            && entry.get("kind").and_then(Value::as_str) == Some("equipment")
        {
            let handle = entry
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("<unnamed>");
            return Err(invalid(format!(
                "{path}[{index}]: set `{handle}` is a bare defineEquipment handle; wrap it as `{{ set: handle, weight? }}`"
            )));
        }
        let path = format!("{path}[{index}] set `{name}`");
        let set = entry
            .get_mut("set")
            .and_then(Value::as_object_mut)
            .ok_or_else(|| invalid(format!("{path}: pass a defineEquipment handle")))?;
        if set.get("kind").and_then(Value::as_str) != Some("equipment") {
            return Err(invalid(format!("{path}: pass a defineEquipment handle")));
        }
        set.remove("kind");
        if let Some(weapons) = set.get_mut("weapons") {
            for (index, weapon) in array(weapons, &format!("{path}.weapons"))?
                .iter_mut()
                .enumerate()
            {
                *weapon = Value::String(weapon_name(weapon, &format!("{path}.weapons[{index}]"))?);
            }
        }
        if let Some(wield) = set.get_mut("wield")
            && !wield.is_null()
        {
            *wield = Value::String(weapon_name(wield, &format!("{path}.wield"))?);
        }
        if let Some(gear) = set.get_mut("gear") {
            for (index, item) in array(gear, &format!("{path}.gear"))?.iter_mut().enumerate() {
                *item = Value::String(gear_name(item, &format!("{path}.gear[{index}]"))?);
            }
        }
        if let Some(layers) = set.get_mut("layers") {
            for (index, layer) in array(layers, &format!("{path}.layers"))?
                .iter_mut()
                .enumerate()
            {
                let layer_path = format!("{path}.layers[{index}].layer");
                let raw = layer
                    .get_mut("layer")
                    .ok_or_else(|| invalid(format!("{layer_path} is required")))?;
                let handle = AuthoredHandle(raw.clone())
                    .handle(&layer_path)
                    .map_err(invalid)?;
                let name = handle
                    .expect_layer()
                    .map_err(|error| invalid(format!("{layer_path}: {error}")))?
                    .to_owned();
                *raw = Value::String(name.clone());
                // Serde would reject a string, IR object or missing capacity
                // without naming the layer; the validator words it the same.
                if !matches!(layer.get("capacity"), Some(Value::Number(_))) {
                    return Err(invalid(format!(
                        "{path} layer `{name}`: capacity must be a finite literal >= 0"
                    )));
                }
            }
        }
        let normalized = serde_json::from_value(entry.clone())
            .map_err(|error| invalid(format!("{path}: {error}")))?;
        entries.push(normalized);
    }
    validate_equipment_entries(owner, &entries, health)?;
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn rifle() -> Value {
        json!({"canonicalName": "rifle", "components": {"weapon": {}}})
    }
    fn source() -> Value {
        json!([{"set": {"kind": "equipment", "name": "kit", "weapons": [rifle()], "wield": rifle(),
            "gear": [{"kind": "gear", "name": "visor"}]}}])
    }
    #[test]
    fn npc_equipment_lowering_converts_identity_handles_and_layer_handles() {
        let mut source = source();
        source[0]["set"]["layers"] =
            json!([{"layer": {"kind": "defenseLayer", "name": "armor"}, "capacity": 40}]);
        let health = serde_json::from_value(json!({"max":100,"layers":[{"layer":{"kind":"defenseLayer","name":"armor"},"capacity":0}]})).unwrap();
        let lowered = equipment_entries_from_json(source, "grunt", Some(&health)).unwrap();
        assert_eq!(lowered[0].set.weapons, ["rifle"]);
        assert_eq!(lowered[0].set.wield.as_deref(), Some("rifle"));
        assert_eq!(lowered[0].set.gear, ["visor"]);
        assert_eq!(lowered[0].set.layers[0].layer, "armor");
        assert_eq!(lowered[0].set.layers[0].capacity, 40.0);
    }
    #[test]
    fn npc_equipment_lowering_normalizes_only_empty_ordered_containers() {
        let source =
            json!([{"set":{"kind":"equipment","name":"empty","weapons":{},"gear":{},"layers":{}}}]);
        let lowered = equipment_entries_from_json(source, "grunt", None).unwrap();
        assert!(lowered[0].set.weapons.is_empty());
        assert!(
            equipment_entries_from_json(json!({}), "grunt", None)
                .unwrap_err()
                .to_string()
                .contains("must not be empty")
        );
        let mut malformed = self::source();
        malformed[0]["set"]["gear"] = json!({"named": {}});
        assert!(
            equipment_entries_from_json(malformed, "grunt", None)
                .unwrap_err()
                .to_string()
                .contains("ordered array")
        );
    }
    #[test]
    fn npc_equipment_lowering_rejects_string_identities_and_wrong_handle_kinds() {
        for field in ["weapons", "wield", "gear"] {
            let mut source = source();
            source[0]["set"][field] = if field == "wield" {
                json!("rifle")
            } else {
                json!(["rifle"])
            };
            let reason = equipment_entries_from_json(source, "grunt", None)
                .unwrap_err()
                .to_string();
            for name in ["grunt", "kit", field, "define"] {
                assert!(reason.contains(name), "{reason}");
            }
        }
        let mut source = source();
        source[0]["set"]["kind"] = json!("gear");
        assert!(
            equipment_entries_from_json(source, "grunt", None)
                .unwrap_err()
                .to_string()
                .contains("defineEquipment")
        );
    }
    #[test]
    fn npc_equipment_lowering_preserves_closed_shapes_and_set_diagnostics() {
        for field in ["entry", "set", "gear"] {
            let mut source = source();
            let target = match field {
                "entry" => &mut source[0],
                "set" => &mut source[0]["set"],
                _ => &mut source[0]["set"]["gear"][0],
            };
            target["typo"] = json!(true);
            let reason = equipment_entries_from_json(source, "grunt", None)
                .unwrap_err()
                .to_string();
            for name in ["grunt", "kit", "typo"] {
                assert!(reason.contains(name), "{reason}");
            }
        }
    }
}
