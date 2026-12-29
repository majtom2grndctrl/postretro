// Luau behavior raw-value validation and ordered-container normalization.
// See: context/lib/scripting.md §2, §11.

use super::super::*;
use super::entity::validate_optional_string_field_lua;
use super::strict_block::raw_value_from_lua;
use std::collections::HashSet;

/// Tables a raw-table walk has already checked, by identity. A handle shared
/// across rows is checked once, and a cyclic table ends the walk instead of
/// repeating it (the JSON bridge then rejects the cycle at its depth limit).
type VisitedTables = HashSet<*const std::ffi::c_void>;

/// Validate the behavior graph's raw Luau fields the JSON bridge would
/// launder into `null`, read as omitted: every stance and attack handle's
/// declaration, wherever the handle stands (the `attacks` list, an action, a
/// mark, a row, `initial`, another handle) with the strike an attack names, a
/// `wield` action's own fields, and each activity's `sound` and `staggered`
/// (every envelope, root and nested layers). Walks the raw tables directly,
/// before that bridge runs.
pub(super) fn validate_behavior_raw_fields_lua(behavior: &Table) -> Result<(), DescriptorError> {
    validate_handle_fields_lua(
        behavior,
        "components.behavior",
        0,
        &mut VisitedTables::new(),
    )?;
    validate_activity_fields_lua(behavior, "components.behavior", &mut VisitedTables::new())
}

/// Bounds the walk's recursion on deep nesting; the visited set stops cycles.
/// Anything deeper fails the JSON bridge's own depth limit.
const MAX_HANDLE_SEARCH_DEPTH: usize = 64;

/// Check the declaration of every stance and attack handle reachable from
/// `table`, and the own fields of every `wield` action, naming the path
/// (sequence entries as `[index]`, from 0). A function `at` would otherwise
/// read as omitted, so the weapon would switch on entry; QuickJS rejects it.
fn validate_handle_fields_lua(
    table: &Table,
    path: &str,
    depth: usize,
    visited: &mut VisitedTables,
) -> Result<(), DescriptorError> {
    if depth > MAX_HANDLE_SEARCH_DEPTH || !visited.insert(table.to_pointer()) {
        return Ok(());
    }
    match table.raw_get::<LuaValue>("kind").map_err(lua_err)? {
        LuaValue::String(kind) if kind == "attack" => {
            validate_handle_declaration_lua(table, path, &["release", "recover"])?;
            validate_attack_strike_lua(table, path)?;
        }
        LuaValue::String(kind) if kind == "stance" => {
            validate_handle_declaration_lua(table, path, &["breakOn"])?;
        }
        _ => {}
    }
    if let LuaValue::Table(action) = table.raw_get("action").map_err(lua_err)?
        && !matches!(
            action.raw_get::<LuaValue>("wield").map_err(lua_err)?,
            LuaValue::Nil
        )
    {
        reject_vm_values_lua(&action, &format!("{path}.action"))?;
    }
    for pair in table.pairs::<LuaValue, LuaValue>() {
        let (key, value) = pair.map_err(lua_err)?;
        let LuaValue::Table(child) = value else {
            continue;
        };
        let child_path = match key {
            LuaValue::Integer(index) => format!("{path}[{}]", index.saturating_sub(1)),
            other => format!("{path}.{}", lua_key_to_string(&other)),
        };
        validate_handle_fields_lua(&child, &child_path, depth + 1, visited)?;
    }
    Ok(())
}

/// One handle's declaration and the option tables nested in it (`nested`).
/// A function, userdata or thread value crosses the JSON bridge as `null`, so
/// an optional field would silently read as omitted (a function `release.at`
/// as the defaulted `hit`, a function `sound` as none); QuickJS rejects these.
fn validate_handle_declaration_lua(
    handle: &Table,
    path: &str,
    nested: &[&str],
) -> Result<(), DescriptorError> {
    validate_optional_string_field_lua(handle, "sound", &format!("{path}.sound"))?;
    reject_vm_values_lua(handle, path)?;
    for field in nested {
        if let LuaValue::Table(options) = handle.raw_get::<LuaValue>(*field).map_err(lua_err)? {
            reject_vm_values_lua(&options, &format!("{path}.{field}"))?;
        }
    }
    Ok(())
}

/// The strike handle an attack names; lowering names anything else there.
fn validate_attack_strike_lua(attack: &Table, path: &str) -> Result<(), DescriptorError> {
    let raw: LuaValue = attack.raw_get("strike").map_err(lua_err)?;
    let LuaValue::Table(strike) = &raw else {
        return Ok(());
    };
    match strike.raw_get::<LuaValue>("kind").map_err(lua_err)? {
        LuaValue::String(kind) if kind == "strike" => {}
        _ => return Ok(()),
    }
    let name = match attack.raw_get::<LuaValue>("name").map_err(lua_err)? {
        LuaValue::String(name) => name.to_str().ok().map(|name| name.to_string()),
        _ => None,
    };
    match raw_value_from_lua(raw, STRIKE_BLOCK_DEPTH)? {
        Some(strike) => check_attack_strike(name.as_deref(), strike, path),
        None => Ok(()),
    }
}

/// Whether the JSON bridge turns `value`, which is not nil, into `null`: a
/// function, userdata, thread, vector or buffer.
fn crosses_as_null(value: &LuaValue) -> bool {
    !matches!(
        value,
        LuaValue::Nil
            | LuaValue::Boolean(_)
            | LuaValue::Integer(_)
            | LuaValue::Number(_)
            | LuaValue::String(_)
            | LuaValue::Table(_)
    )
}

/// Reject any value among `table`'s own fields that [`crosses_as_null`].
pub(super) fn reject_vm_values_lua(table: &Table, path: &str) -> Result<(), DescriptorError> {
    for pair in table.pairs::<LuaValue, LuaValue>() {
        let (key, value) = pair.map_err(lua_err)?;
        if crosses_as_null(&value) {
            return Err(DescriptorError::InvalidShape {
                reason: format!(
                    "`{path}.{}` must be a string, number, boolean or table, got {}; the engine would read it as omitted",
                    lua_key_to_string(&key),
                    value.type_name()
                ),
            });
        }
    }
    Ok(())
}

/// Recurses through one behavior envelope's `activities` map, then into every
/// nested `layers` envelope, checking each activity's `sound` and `staggered`.
fn validate_activity_fields_lua(
    envelope: &Table,
    path: &str,
    visited: &mut VisitedTables,
) -> Result<(), DescriptorError> {
    if !visited.insert(envelope.to_pointer()) {
        return Ok(());
    }
    let LuaValue::Table(activities) = envelope.get::<LuaValue>("activities").map_err(lua_err)?
    else {
        return Ok(());
    };
    for pair in activities.pairs::<LuaValue, LuaValue>() {
        let (name, activity) = pair.map_err(lua_err)?;
        let LuaValue::Table(activity) = activity else {
            continue;
        };
        let activity_path = format!("{path}.activities.{}", lua_key_to_string(&name));
        validate_optional_string_field_lua(&activity, "sound", &format!("{activity_path}.sound"))?;
        let staggered = activity.raw_get::<LuaValue>("staggered").map_err(lua_err)?;
        if crosses_as_null(&staggered) {
            return Err(staggered_type_error(
                &activity_path,
                &format!("a {}", staggered.type_name()),
            ));
        }
        if let LuaValue::Table(layers) = activity.get::<LuaValue>("layers").map_err(lua_err)? {
            for pair in layers.pairs::<LuaValue, LuaValue>() {
                let (layer_name, layer) = pair.map_err(lua_err)?;
                let LuaValue::Table(layer) = layer else {
                    continue;
                };
                validate_activity_fields_lua(
                    &layer,
                    &format!("{activity_path}.layers.{}", lua_key_to_string(&layer_name)),
                    visited,
                )?;
            }
        }
    }
    Ok(())
}

/// Best-effort display form of a Luau table key for an error path. Authored
/// `attacks`/`activities`/`layers` maps are always string-keyed; a non-string
/// key is itself malformed data serde will reject downstream, so this only
/// needs to name the offending entry, not validate the key.
fn lua_key_to_string(key: &LuaValue) -> String {
    match key {
        LuaValue::String(s) => s.to_str().map(|s| s.to_string()).unwrap_or_default(),
        LuaValue::Integer(i) => i.to_string(),
        LuaValue::Number(f) => f.to_string(),
        other => format!("<{}>", other.type_name()),
    }
}

/// Re-seat empty Luau tables only where the recursive descriptor declares an
/// array. The `transitions` container is now an adjacency map, but every one
/// of its VALUES is an ordered row list; the map itself remains an object.
pub(super) fn normalize_behavior_selectors(
    json: &mut serde_json::Value,
) -> Result<(), DescriptorError> {
    fn visit(envelope: &mut serde_json::Value, path: &str) -> Result<(), DescriptorError> {
        if let Some(transitions) = envelope
            .get_mut("transitions")
            .and_then(|value| value.as_object_mut())
        {
            for (source, rows) in transitions.iter_mut() {
                let rows_path = format!("{path}.transitions.{source}");
                let Some(map) = rows.as_object() else {
                    continue;
                };
                if !map.is_empty() {
                    return Err(DescriptorError::InvalidShape {
                        reason: format!(
                            "`{rows_path}` must be an ordered array of guarded rows; found a table with named keys ({})",
                            map.keys().cloned().collect::<Vec<_>>().join(", "),
                        ),
                    });
                }
                *rows = serde_json::Value::Array(Vec::new());
            }
        }
        let Some(activities) = envelope
            .get_mut("activities")
            .and_then(|value| value.as_object_mut())
        else {
            return Ok(());
        };
        for (activity_name, activity) in activities.iter_mut() {
            let activity_path = format!("{path}.activities.{activity_name}");
            let Some(layers) = activity
                .get_mut("layers")
                .and_then(|value| value.as_object_mut())
            else {
                continue;
            };
            for (layer_name, layer) in layers.iter_mut() {
                let layer_path = format!("{activity_path}.layers.{layer_name}");
                let empty_table = layer.as_object().is_some_and(|map| map.is_empty());
                if empty_table && matches!(layer_name.as_str(), "move" | "offense") {
                    *layer = serde_json::Value::Array(Vec::new());
                    continue;
                }
                if layer.is_object() {
                    visit(layer, &layer_path)?;
                }
            }
        }
        Ok(())
    }

    visit(json, "components.behavior")
}
