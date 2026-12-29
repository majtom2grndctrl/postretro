// The strike handle an attack names: its raw check and its load-time lowering.
// See: context/lib/scripting.md §2 (Attack and stance declarations)

use serde_json::{Map, Value};

use super::behavior_lowering::{found, shape};
use super::{DescriptorError, RawValue, check_strike_step, drop_nulls};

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
                label(attack.get("name").and_then(Value::as_str))
            )));
        }
    }
    Ok(())
}

/// Judge the strike of the attack handle at `path`, each field as a weapon's
/// strike is. Both VMs read it raw: past the JSON bridge a function is `null`
/// or an empty object, and would read as an omitted field.
pub(crate) fn check_attack_strike(
    attack: Option<&str>,
    strike: RawValue,
    path: &str,
) -> Result<(), DescriptorError> {
    let named = match &strike {
        RawValue::Block(block) => match block.fields.get("name") {
            Some(RawValue::Text(name)) => Some(name.clone()),
            _ => None,
        },
        _ => None,
    };
    check_strike_step(strike, &format!("{path}.strike")).map_err(|error| match error {
        DescriptorError::InvalidShape { reason } => shape(format!(
            "attack {}, strike {}: {reason}",
            label(attack),
            label(named.as_deref())
        )),
        other => other,
    })
}

/// Leave the inline declaration of an attack's `strike`, a handle `defineStrike`
/// returned and [`check_attack_strike`] judged. `path` names the attack handle.
/// Which fields may stand beside it is the descriptor's own check.
pub(crate) fn lower_attack_strike(
    attack: &mut Map<String, Value>,
    path: &str,
) -> Result<(), DescriptorError> {
    let Some(strike) = attack.get_mut("strike") else {
        return Ok(());
    };
    if strike.is_null() {
        attack.remove("strike");
        return Ok(());
    }
    if strike.get("kind").and_then(Value::as_str) != Some("strike") {
        return Err(shape(format!(
            "`{path}.strike`: {}; pass the strike handle `defineStrike` returned",
            found(strike)
        )));
    }
    drop_nulls(strike);
    if let Some(strike) = strike.as_object_mut() {
        strike.remove("kind");
    }
    Ok(())
}

/// A handle's name as a message quotes it.
fn label(name: Option<&str>) -> String {
    match name {
        Some(name) => format!("`{name}`"),
        None => "without a name".to_string(),
    }
}
