// The checks of `staggered` that need the authored behavior: the field's type,
// and stance and attack handles inside a staggered activity.
// See: context/lib/entity_model.md §7c (Pose ownership and stagger)

use postretro_foundation::attack_inside_staggered;
use serde_json::{Map, Value};

use super::{
    DescriptorError, attack_handle, handle_kind, handle_name, kind_of, shape, stance_handle,
};

/// Check every activity's `staggered`, then reject a stance or attack handle an
/// `initial` or a row places inside a staggered activity. Expansion turns those
/// handles into activities with generated names, so this runs before it, while
/// the error can still name the field and handle the author wrote. Attack
/// actions and marks keep their place through lowering, and the descriptor's
/// own validation rejects them by the same rule.
pub(super) fn check_staggered_activities(
    envelope: &mut Map<String, Value>,
    path: &str,
) -> Result<(), DescriptorError> {
    check_envelope(envelope, path, None)
}

/// `staggered` is the outermost staggered activity around this envelope.
fn check_envelope(
    envelope: &mut Map<String, Value>,
    path: &str,
    staggered: Option<&str>,
) -> Result<(), DescriptorError> {
    if let Some(staggered) = staggered {
        reject_handles(envelope, path, staggered)?;
    }
    let activities = envelope
        .get_mut("activities")
        .and_then(Value::as_object_mut);
    for (name, activity) in activities.into_iter().flatten() {
        let Some(activity) = activity.as_object_mut() else {
            continue;
        };
        let activity_path = format!("{path}.activities.{name}");
        let declared = take_null_or_read(activity, &activity_path)?;
        let staggered = staggered.or(declared.then_some(activity_path.as_str()));
        let layers = activity.get_mut("layers").and_then(Value::as_object_mut);
        for (layer_name, layer) in layers.into_iter().flatten() {
            if let Some(nested) = layer.as_object_mut() {
                let layer_path = format!("{activity_path}.layers.{layer_name}");
                check_envelope(nested, &layer_path, staggered)?;
            }
        }
    }
    Ok(())
}

/// Whether the activity declares `staggered`. A null is what a JS `undefined`
/// bridges to; it is removed, since the descriptor's field takes no null.
fn take_null_or_read(
    activity: &mut Map<String, Value>,
    path: &str,
) -> Result<bool, DescriptorError> {
    match activity.get("staggered") {
        None => Ok(false),
        Some(Value::Bool(staggered)) => Ok(*staggered),
        Some(Value::Null) => {
            activity.remove("staggered");
            Ok(false)
        }
        Some(other) => Err(staggered_type_error(path, kind_of(other))),
    }
}

/// The rejection of an activity whose `staggered` is `found`, not a boolean.
pub(crate) fn staggered_type_error(activity_path: &str, found: &str) -> DescriptorError {
    shape(format!(
        "`{activity_path}.staggered` must be a boolean, found {found}"
    ))
}

fn reject_handles(
    envelope: &Map<String, Value>,
    path: &str,
    staggered: &str,
) -> Result<(), DescriptorError> {
    if let Some(initial) = envelope.get("initial") {
        reject_handle(initial, &format!("{path}.initial"), staggered)?;
    }
    let transitions = envelope.get("transitions").and_then(Value::as_object);
    for (source, rows) in transitions.into_iter().flatten() {
        for (index, row) in rows.as_array().into_iter().flatten().enumerate() {
            if let Some(target) = row.get("to") {
                let target_path = format!("{path}.transitions.{source}[{index}].to");
                reject_handle(target, &target_path, staggered)?;
            }
        }
    }
    Ok(())
}

fn reject_handle(value: &Value, path: &str, staggered: &str) -> Result<(), DescriptorError> {
    let does = match handle_kind(value) {
        Some("stance") => format!(
            "takes stance \"{}\"",
            handle_name(stance_handle(value, path)?)
        ),
        Some("attack") => format!(
            "attacks with \"{}\"",
            handle_name(attack_handle(value, path)?)
        ),
        _ => return Ok(()),
    };
    Err(attack_inside_staggered(path, &does, staggered))
}
