// Equipment's raw boundary preserves keys and refuses values the generic JSON
// bridge could turn into null, especially an optional wield handle.
// See: context/lib/scripting.md §2 (Equipment set and gear declarations).

use super::super::*;
use postretro_entities::data_descriptors::EquipmentEntryDescriptor;
use serde_json::Value;

pub(super) fn equipment_from_lua(
    raw: LuaValue,
    owner: &str,
    health: Option<&HealthDescriptor>,
) -> Result<Vec<EquipmentEntryDescriptor>, DescriptorError> {
    let path = format!("archetype `{owner}` equipment");
    equipment_entries_from_json(raw_json(raw, &path, 0)?, owner, health)
}

fn invalid(path: &str, reason: &str) -> DescriptorError {
    DescriptorError::InvalidShape {
        reason: format!("{path}: {reason}"),
    }
}

fn raw_json(raw: LuaValue, path: &str, depth: usize) -> Result<Value, DescriptorError> {
    if depth >= 64 {
        return Err(invalid(
            path,
            "maximum equipment conversion depth of 64 exceeded",
        ));
    }
    match raw {
        LuaValue::Number(number) if !number.is_finite() => {
            Err(invalid(path, "must contain only finite JSON data"))
        }
        LuaValue::Table(table) => {
            let mut label = path.to_owned();
            for (field, kind) in [("set", "set"), ("layer", "layer")] {
                if let LuaValue::Table(handle) = table.raw_get(field).map_err(lua_err)?
                    && let LuaValue::String(name) = handle.raw_get("name").map_err(lua_err)?
                {
                    label.push_str(&format!(" {kind} `{}`", name.to_str().map_err(lua_err)?));
                }
            }
            let path = label.as_str();
            // Keys are gathered before recursing and walked sorted, so the
            // first rejected key matches the JS reader.
            let mut strings = std::collections::BTreeMap::new();
            let mut indices = std::collections::BTreeMap::new();
            for pair in table.pairs::<LuaValue, LuaValue>() {
                let (key, value) = pair.map_err(lua_err)?;
                match key {
                    LuaValue::String(key) => {
                        strings.insert(key.to_str().map_err(lua_err)?.to_string(), value);
                    }
                    LuaValue::Integer(index) if index >= 1 => {
                        indices.insert(index, value);
                    }
                    _ => {
                        return Err(invalid(
                            path,
                            "must use string object keys or contiguous array indices",
                        ));
                    }
                }
            }
            if !indices.is_empty() {
                if !strings.is_empty()
                    || indices
                        .keys()
                        .enumerate()
                        .any(|(offset, index)| *index as usize != offset + 1)
                {
                    return Err(invalid(
                        path,
                        "must use string object keys or contiguous array indices",
                    ));
                }
                let mut values = Vec::with_capacity(indices.len());
                for (index, value) in indices {
                    values.push(raw_json(
                        value,
                        &format!("{path}[{}]", index - 1),
                        depth + 1,
                    )?);
                }
                Ok(Value::Array(values))
            } else {
                // Keep an empty table as an object. The shared helper alone
                // knows which paths are ordered lists and normalizes those.
                let mut values = serde_json::Map::new();
                for (key, value) in strings {
                    let converted = raw_json(value, &format!("{path}.{key}"), depth + 1)?;
                    values.insert(key, converted);
                }
                Ok(Value::Object(values))
            }
        }
        LuaValue::Nil
        | LuaValue::Boolean(_)
        | LuaValue::Integer(_)
        | LuaValue::Number(_)
        | LuaValue::String(_) => conv::lua_to_json(raw).map_err(lua_err),
        _ => Err(invalid(path, "must contain only finite JSON data")),
    }
}
