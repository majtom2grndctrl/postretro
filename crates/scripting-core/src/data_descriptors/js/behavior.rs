// Raw checks of the attack and stance handles a QuickJS behavior holds.
// See: context/lib/scripting.md §1 (parser twins), §2.

use super::super::*;
use super::strict_block::raw_value_from_js;

/// Check the declaration of every stance and attack handle reachable from
/// `value`, naming the path. A function crosses the JSON bridge as an empty
/// object, which a nested block reads as one with every field omitted. Runs
/// after that bridge, which has refused a cycle.
pub(super) fn validate_handle_fields_js(
    value: &JsValue<'_>,
    path: &str,
) -> Result<(), DescriptorError> {
    if value.is_function() {
        return Ok(());
    }
    if let Some(list) = value.as_array() {
        for index in 0..list.len() {
            let entry: JsValue = list.get(index).map_err(js_err)?;
            validate_handle_fields_js(&entry, &format!("{path}[{index}]"))?;
        }
        return Ok(());
    }
    let Some(object) = value.as_object() else {
        return Ok(());
    };
    match text_field(object, "kind")?.as_deref() {
        Some("attack") => {
            reject_functions(object, path, &["release", "recover"])?;
            validate_attack_strike(object, path)?;
        }
        Some("stance") => reject_functions(object, path, &["breakOn"])?,
        _ => {}
    }
    for entry in object.props::<String, JsValue>() {
        let (key, child) = entry.map_err(js_err)?;
        if child.is_object() {
            validate_handle_fields_js(&child, &format!("{path}.{key}"))?;
        }
    }
    Ok(())
}

/// Refuse a function among `handle`'s own fields and those of its `nested`
/// option blocks.
fn reject_functions(
    handle: &Object<'_>,
    path: &str,
    nested: &[&str],
) -> Result<(), DescriptorError> {
    for entry in handle.props::<String, JsValue>() {
        let (key, value) = entry.map_err(js_err)?;
        if value.is_function() {
            return Err(DescriptorError::InvalidShape {
                reason: format!(
                    "`{path}.{key}` must be a string, number, boolean or object, got function"
                ),
            });
        }
        if nested.contains(&key.as_str())
            && let Some(options) = value.as_object()
        {
            reject_functions(options, &format!("{path}.{key}"), &[])?;
        }
    }
    Ok(())
}

/// The strike handle an attack names; lowering names anything else there.
fn validate_attack_strike(attack: &Object<'_>, path: &str) -> Result<(), DescriptorError> {
    let raw: JsValue = attack.get("strike").map_err(js_err)?;
    let Some(strike) = raw.as_object() else {
        return Ok(());
    };
    if text_field(strike, "kind")?.as_deref() != Some("strike") {
        return Ok(());
    }
    let name = text_field(attack, "name")?;
    match raw_value_from_js(raw, STRIKE_BLOCK_DEPTH)? {
        Some(strike) => check_attack_strike(name.as_deref(), strike, path),
        None => Ok(()),
    }
}

fn text_field(object: &Object<'_>, key: &str) -> Result<Option<String>, DescriptorError> {
    let value: JsValue = object.get(key).map_err(js_err)?;
    let text = value.as_string().map(|text| text.to_string());
    text.transpose().map_err(js_err)
}
