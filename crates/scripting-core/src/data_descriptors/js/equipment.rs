// Equipment's raw boundary preserves keys and refuses values the generic JSON
// bridge could erase or turn into null, especially defaulted weight and wield.
// See: context/lib/scripting.md §2 (Equipment set and gear declarations).

use super::super::*;
use postretro_entities::data_descriptors::EquipmentEntryDescriptor;
use rquickjs::{Atom, object::Filter};
use serde_json::Value;

pub(super) fn equipment_from_js<'js>(
    ctx: &Ctx<'js>,
    raw: JsValue<'js>,
    owner: &str,
    health: Option<&HealthDescriptor>,
) -> Result<Vec<EquipmentEntryDescriptor>, DescriptorError> {
    let path = format!("archetype `{owner}` equipment");
    equipment_entries_from_json(raw_json(ctx, raw, &path, 0)?, owner, health)
}

fn invalid(path: &str, reason: &str) -> DescriptorError {
    DescriptorError::InvalidShape {
        reason: format!("{path}: {reason}"),
    }
}

fn raw_json<'js>(
    ctx: &Ctx<'js>,
    raw: JsValue<'js>,
    path: &str,
    depth: usize,
) -> Result<Value, DescriptorError> {
    if depth >= 64 {
        return Err(invalid(
            path,
            "maximum equipment conversion depth of 64 exceeded",
        ));
    }
    if raw.is_function() {
        return Err(invalid(path, "must contain only finite JSON data"));
    }
    if let Some(number) = raw.as_number()
        && !number.is_finite()
    {
        return Err(invalid(path, "must contain only finite JSON data"));
    }
    if let Some(object) = raw.as_object() {
        let mut label = path.to_owned();
        for (field, kind) in [("set", "set"), ("layer", "layer")] {
            let handle: JsValue = object.get(field).map_err(js_err)?;
            if let Some(handle) = handle.as_object() {
                let name: JsValue = handle.get("name").map_err(js_err)?;
                if let Some(name) = name.as_string() {
                    label.push_str(&format!(" {kind} `{}`", name.to_string().map_err(js_err)?));
                }
            }
        }
        let path = label.as_str();
        if let Some(key) = object.own_keys::<Atom>(Filter::new().symbol()).next() {
            key.map_err(js_err)?;
            return Err(invalid(
                path,
                "must use string object keys or contiguous array indices",
            ));
        }
        if let Some(array) = raw.as_array() {
            for key in object.own_keys::<String>(Filter::new().string()) {
                let key = key.map_err(js_err)?;
                if key != "length"
                    && !key
                        .parse::<usize>()
                        .is_ok_and(|index| index < array.len() && index.to_string() == key)
                {
                    return Err(invalid(
                        path,
                        "must use string object keys or contiguous array indices",
                    ));
                }
            }
            let mut values = Vec::with_capacity(array.len());
            for index in 0..array.len() {
                values.push(raw_json(
                    ctx,
                    array.get(index).map_err(js_err)?,
                    &format!("{path}[{index}]"),
                    depth + 1,
                )?);
            }
            return Ok(Value::Array(values));
        }
        let mut values = serde_json::Map::new();
        let kind: JsValue = object.get("kind").map_err(js_err)?;
        let is_set = kind
            .as_string()
            .is_some_and(|kind| kind.to_string().is_ok_and(|kind| kind == "equipment"));
        let is_entry = object.contains_key("set").map_err(js_err)?;
        // A `defineDefenseLayer` handle hides its `current` and `capacity`
        // accessors; Luau keeps them on a metatable the raw walk never sees.
        let is_layer = kind
            .as_string()
            .is_some_and(|kind| kind.to_string().is_ok_and(|kind| kind == "defenseLayer"));
        let enumerable = if is_layer {
            object
                .own_keys::<String>(Filter::new().string().enum_only())
                .collect::<Result<Vec<_>, _>>()
                .map_err(js_err)?
        } else {
            Vec::new()
        };
        // Include non-enumerable and undefined own keys: unknown author keys
        // must survive to the closed schema. Known optional fields keep the
        // ordinary JS convention that undefined means omitted. Sorted, so the
        // first rejected key matches the Luau reader.
        let mut keys = object
            .own_keys::<String>(Filter::new().string())
            .collect::<Result<Vec<_>, _>>()
            .map_err(js_err)?;
        keys.sort();
        for key in keys {
            if is_layer
                && ["current", "capacity", "amount"].contains(&key.as_str())
                && !enumerable.contains(&key)
            {
                continue;
            }
            let value: JsValue = object.get(key.as_str()).map_err(js_err)?;
            if value.is_undefined()
                && ((is_entry && key == "weight")
                    || (is_set && ["weapons", "wield", "gear", "layers"].contains(&key.as_str())))
            {
                continue;
            }
            values.insert(
                key.clone(),
                raw_json(ctx, value, &format!("{path}.{key}"), depth + 1)?,
            );
        }
        return Ok(Value::Object(values));
    }
    if raw.is_null() || raw.is_undefined() || raw.is_bool() || raw.is_number() || raw.is_string() {
        return conv::js_to_json(ctx, raw).map_err(js_err);
    }
    Err(invalid(path, "must contain only finite JSON data"))
}
