//! `setSkyControl` and `playSkyControl` argument validation: the one judge
//! every source shares.
//! See: context/lib/scripting.md §10.4

use postretro_foundation::{PLAY_SKY_CONTROL, SET_SKY_CONTROL, SkyControlPlay, SkyControlSet};
use postretro_level_format::sky::is_sky_name;
use postretro_scripting_core::reaction_registry::{
    ReactionError, SystemReactionCommand, SystemReactionRegistry,
};
use serde_json::{Map, Value};

/// Register both verbs: a valid step queues its command, and a malformed one
/// fails its dispatch alone.
pub(crate) fn register_sky_control_primitives(registry: &mut SystemReactionRegistry) {
    registry.register(SET_SKY_CONTROL, |args, queue| {
        let set = parse_set_sky_control(args)
            .map_err(|reason| ReactionError::InvalidArgument { reason })?;
        queue.push(SystemReactionCommand::SetSkyControl(set));
        Ok(())
    });
    registry.register(PLAY_SKY_CONTROL, |args, queue| {
        let play = parse_play_sky_control(args)
            .map_err(|reason| ReactionError::InvalidArgument { reason })?;
        queue.push(SystemReactionCommand::PlaySkyControl(play));
        Ok(())
    });
}

/// Validate one `setSkyControl` call's `args`. The `Err` reason is the
/// author-facing warning; the dispatcher drops that step with it. A name no
/// level's sky carries is judged where the step is applied.
pub fn parse_set_sky_control(args: &Value) -> Result<SkyControlSet, String> {
    let verb = SET_SKY_CONTROL;
    let fields = fields(verb, args, &["control", "value", "periodMs"])?;
    let value = field(fields, "value")
        .and_then(Value::as_f64)
        // Judged in f64, so a value just past 1 is not rounded onto it.
        .filter(|value| (0.0..=1.0).contains(value))
        .ok_or_else(|| refused(verb, fields, "value", "a number in 0..=1"))?;
    let period_ms = match field(fields, "periodMs") {
        Some(_) => period(verb, fields)?,
        None => 0.0,
    };
    Ok(SkyControlSet {
        control: control(verb, fields)?,
        value: value as f32,
        period_ms,
    })
}

/// Validate one `playSkyControl` call's `args`, as [`parse_set_sky_control`] does.
pub fn parse_play_sky_control(args: &Value) -> Result<SkyControlPlay, String> {
    let verb = PLAY_SKY_CONTROL;
    let fields = fields(verb, args, &["control", "periodMs"])?;
    Ok(SkyControlPlay {
        control: control(verb, fields)?,
        period_ms: period(verb, fields)?,
    })
}

/// The authored fields, holding none but `known`. `null`, an omitted JS value,
/// reads as absent.
fn fields<'a>(
    verb: &str,
    args: &'a Value,
    known: &[&str],
) -> Result<&'a Map<String, Value>, String> {
    let Value::Object(fields) = args else {
        return Err(format!("{verb} takes a table of fields, got {args}"));
    };
    let unknown = fields
        .iter()
        .find(|(key, value)| !value.is_null() && !known.contains(&key.as_str()));
    match unknown {
        Some((key, _)) => Err(format!(
            "{verb} has no field `{key}`; expected {}",
            known.join(", ")
        )),
        None => Ok(fields),
    }
}

fn field<'a>(fields: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    fields.get(key).filter(|value| !value.is_null())
}

fn refused(verb: &str, fields: &Map<String, Value>, key: &str, wanted: &str) -> String {
    let got = fields.get(key).unwrap_or(&Value::Null);
    format!("{verb} `{key}` must be {wanted}, got {got}")
}

fn control(verb: &str, fields: &Map<String, Value>) -> Result<String, String> {
    field(fields, "control")
        .and_then(Value::as_str)
        .filter(|name| is_sky_name(name))
        .map(str::to_owned)
        .ok_or_else(|| refused(verb, fields, "control", "a sky control's name"))
}

fn period(verb: &str, fields: &Map<String, Value>) -> Result<f32, String> {
    field(fields, "periodMs")
        .and_then(Value::as_f64)
        .filter(|ms| *ms >= 0.0 && (*ms as f32).is_finite())
        .map(|ms| ms as f32)
        .ok_or_else(|| refused(verb, fields, "periodMs", "a finite number >= 0"))
}

#[cfg(test)]
#[path = "sky_control_command_tests.rs"]
mod tests;
