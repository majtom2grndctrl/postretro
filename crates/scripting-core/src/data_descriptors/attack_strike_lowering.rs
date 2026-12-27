// Load-time lowering of the strike handle an attack names.
// See: context/lib/scripting.md §2 (Attack and stance declarations)

use serde_json::{Map, Value};

use super::behavior_lowering::{found, shape};
use super::strict_block::RawBlock;
use super::{DescriptorError, RawValue, check_strike_step};

/// Refuse the fields that sat on an attack before its strike held them: each
/// names the attack and the strike field that takes its place.
pub(crate) fn refuse_strike_fields(
    attack: &Map<String, Value>,
    path: &str,
) -> Result<(), DescriptorError> {
    for (field, on_strike) in [
        ("damage", "damage"),
        ("maxRange", "reach"),
        ("damageType", "damageType"),
    ] {
        if attack.get(field).is_some_and(|value| !value.is_null()) {
            return Err(shape(format!(
                "attack {}: `{path}.{field}` is not an attack field; put `{on_strike}` on a strike from `defineStrike`, and name that strike as the attack's `strike`",
                label(attack.get("name"))
            )));
        }
    }
    Ok(())
}

/// Judge an attack declaration's `strike`, a handle `defineStrike` returned,
/// and leave its inline declaration in place. `path` names the attack handle.
/// Which fields may stand beside it is the descriptor's own check.
pub(crate) fn lower_attack_strike(
    attack: &mut Map<String, Value>,
    path: &str,
) -> Result<(), DescriptorError> {
    let attack_name = attack.get("name").cloned();
    let Some(strike) = attack.get_mut("strike") else {
        return Ok(());
    };
    if strike.is_null() {
        attack.remove("strike");
        return Ok(());
    }
    let path = format!("{path}.strike");
    if strike.get("kind").and_then(Value::as_str) != Some("strike") {
        return Err(shape(format!(
            "`{path}`: {}; pass the strike handle `defineStrike` returned",
            found(strike)
        )));
    }
    drop_nulls(strike);
    let named = strike.get("name").cloned();
    check_strike_step(raw(strike), &path).map_err(|error| match error {
        DescriptorError::InvalidShape { reason } => shape(format!(
            "attack {}, strike {}: {reason}",
            label(attack_name.as_ref()),
            label(named.as_ref())
        )),
        other => other,
    })?;
    if let Some(strike) = strike.as_object_mut() {
        strike.remove("kind");
    }
    Ok(())
}

/// A handle's name as a message quotes it.
fn label(name: Option<&Value>) -> String {
    match name.and_then(Value::as_str) {
        Some(name) => format!("`{name}`"),
        None => "without a name".to_string(),
    }
}

/// A nil field reads as omitted at any depth, as Luau can hold no other.
fn drop_nulls(value: &mut Value) {
    if let Value::Object(fields) = value {
        fields.retain(|_, value| !value.is_null());
        fields.values_mut().for_each(drop_nulls);
    }
}

fn raw(value: &Value) -> RawValue {
    match value {
        Value::Null => RawValue::Other,
        Value::Bool(value) => RawValue::Bool(*value),
        Value::Number(value) => value.as_f64().map_or(RawValue::Other, RawValue::Number),
        Value::String(text) => RawValue::Text(text.clone()),
        Value::Array(list) => RawValue::List(list.iter().map(raw).collect()),
        Value::Object(fields) => RawValue::Block(RawBlock {
            fields: fields
                .iter()
                .map(|(key, value)| (key.clone(), raw(value)))
                .collect(),
            ..RawBlock::default()
        }),
    }
}
