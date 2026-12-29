// Strike handles in an action's `steps`, knockback blocks, and the fields a
// melee weapon may not author: checks shared by the QuickJS and Luau weapon
// parsers, so both name the same key path for the same mistake.
// See: context/lib/scripting.md §1 (parser twins) · context/lib/entity_model.md §Components

use postretro_foundation::{
    MAX_ACTION_STRIKES, MAX_ACTIVATION_IR_DEPTH, MAX_ACTIVATION_STEPS, MAX_STRIKE_MS,
};
use serde_json::Value;

use super::strict_block::{Fields, Range, invalid, open_listed};
use super::weapon_clips_block::{body_entry, view_entry};
use super::{DescriptorError, RawValue, ir_node_from_json};

/// Well past the depth cap of an expression in `scale`, so one too deep is
/// refused as that and not as unreadable.
pub(crate) const STRIKE_BLOCK_DEPTH: u8 = 2 * MAX_ACTIVATION_IR_DEPTH as u8;
/// A knockback block and its `direction`.
pub(crate) const KNOCKBACK_BLOCK_DEPTH: u8 = 2;

const STRIKE_FIELDS: &[&str] = &[
    "kind",
    "name",
    "arc",
    "reach",
    "damage",
    "damageType",
    "swingMs",
    "window",
    "chain",
    "knockback",
    "scale",
    "view",
    "body",
];
const SPAN_FIELDS: &[&str] = &["startMs", "endMs"];
const KNOCKBACK_FIELDS: &[&str] = &["speed", "upwardBias", "direction"];
const DIRECTION_FIELDS: &[&str] = &["right", "up", "forward"];
const MAX_SCALE: f32 = 64.0;
const MAX_KNOCKBACK_SPEED: f32 = 1000.0;

/// Spread and bloom default to 0 on every weapon, so only the authored keys
/// tell a melee weapon that sets one from a weapon that leaves it out.
const SPREAD_FIELDS: [&str; 7] = [
    "spreadDegrees",
    "bloomPerShotDegrees",
    "bloomMaxDegrees",
    "bloomDecayDegreesPerSecond",
    "bloomDecayDelayMs",
    "movementSpreadDegrees",
    "spreadVerticalBias",
];

/// What a weapon settles for every action it and its modes list.
#[derive(Clone, Copy)]
pub(crate) struct WeaponFacts {
    /// Its `resolution` is `melee`.
    pub melee: bool,
    /// It names the viewmodel its first-person clips are of.
    pub has_viewmodel: bool,
}

impl WeaponFacts {
    /// For the actions of a mode, which weapons share: a clip of one's viewmodel is no
    /// mistake on another that has none.
    pub fn of_a_shared_mode(self) -> Self {
        Self {
            has_viewmodel: true,
            ..self
        }
    }
}

/// How many steps an action of the weapon may list, `melee` or not.
pub(crate) fn check_step_count(
    path: &str,
    count: usize,
    melee: bool,
) -> Result<(), DescriptorError> {
    let (most, steps) = if melee {
        (MAX_ACTION_STRIKES, "strikes")
    } else {
        (MAX_ACTIVATION_STEPS, "steps")
    };
    if (1..=most).contains(&count) {
        return Ok(());
    }
    Err(invalid(format!("`{path}` must contain 1–{most} {steps}")))
}

/// A step that is text where a handle belongs.
pub(crate) fn step_is_a_string(path: &str, text: &str) -> DescriptorError {
    invalid(format!(
        "`{path}`: `\"{text}\"` is a bare string; pass the strike handle `defineStrike` returned, or a step from `activation.shot()` or `activation.wait()`"
    ))
}

/// Whether a step's `kind` marks a handle [`check_strike_step`] judges. Any
/// kind no step has is refused here, naming the step.
pub(crate) fn step_is_a_strike(path: &str, kind: Option<&str>) -> Result<bool, DescriptorError> {
    match kind {
        Some("strike") => Ok(true),
        Some("shot" | "wait") => Ok(false),
        other => {
            let found = other.map_or("has no `kind`".to_string(), |kind| {
                format!("is a `{kind}` value, not a step")
            });
            Err(invalid(format!(
                "`{path}` {found}; list steps from `activation.shot()` and `activation.wait()`, or strike handles from `defineStrike`"
            )))
        }
    }
}

/// Judge one strike handle field by field. What holds between fields, such as
/// a window that ends inside its swing, is the descriptor's own check, but for
/// one rule: a chain that opens inside its window. Only here is a window known
/// to be authored. A host's tuning row carries the window its clip resolved to,
/// which may end after the chain opens.
pub(crate) fn check_strike_step(value: RawValue, path: &str) -> Result<(), DescriptorError> {
    let mut strike = open_listed(value, path.to_string(), "strike field", STRIKE_FIELDS)?;
    let name = strike.required_name("name")?;
    strike.required("arc", Range::positive(360.0))?;
    strike.number("reach", Range::above_zero())?;
    strike.number("damage", Range::non_negative())?;
    // Any readable value is the descriptor's to judge as a handle; an
    // unreadable one would cross to it as an omission.
    if let Some((RawValue::Other, path)) = strike.take("damageType") {
        return Err(invalid(format!(
            "`{path}` must be a damage type handle from `defineDamageType`"
        )));
    }
    whole_ms(&mut strike, "swingMs")?;
    let window = whole_ms_span(&mut strike, "window", "strike window field")?;
    let chain = whole_ms_span(&mut strike, "chain", "strike chain field")?;
    if let (Some([_, window_ends]), Some([chain_opens, _])) = (window, chain)
        && chain_opens < window_ends
    {
        return Err(invalid(format!(
            "`{}.startMs` must not precede `window.endMs` (strike `{name}`)",
            strike.path_of("chain")
        )));
    }
    if let Some((value, path)) = strike.take("knockback") {
        check_knockback(value, &path)?;
    }
    if let Some((value, path)) = strike.take("scale") {
        check_scale(value, path)?;
    }
    if let Some((value, path)) = strike.take("view") {
        view_entry(value, path)?;
    }
    if let Some((value, path)) = strike.take("body") {
        body_entry(value, path)?;
    }
    Ok(())
}

/// A direct hit's knockback, on a weapon or on a strike.
pub(crate) fn check_knockback(value: RawValue, path: &str) -> Result<(), DescriptorError> {
    let mut knockback = open_listed(value, path.to_string(), "knockback field", KNOCKBACK_FIELDS)?;
    knockback.required("speed", Range::closed(0.0, MAX_KNOCKBACK_SPEED))?;
    let biased = knockback.number("upwardBias", Range::unit())?.is_some();
    if let Some((value, path)) = knockback.take("direction") {
        if biased {
            return Err(invalid(format!(
                "`{path}` must be omitted beside `upwardBias`: both aim the push"
            )));
        }
        let mut direction = open_listed(value, path, "knockback direction", DIRECTION_FIELDS)?;
        for axis in DIRECTION_FIELDS {
            direction.number(axis, Range::finite())?;
        }
    }
    Ok(())
}

fn check_scale(value: RawValue, path: String) -> Result<(), DescriptorError> {
    let axes = [
        ("damage", Range::closed(0.0, MAX_SCALE)),
        ("range", Range::positive(MAX_SCALE)),
        ("knockbackSpeed", Range::closed(0.0, MAX_SCALE)),
        ("resourceCost", Range::positive(MAX_SCALE)),
    ];
    let mut scale = open_listed(value, path, "strike scale", &axes.map(|(axis, _)| axis))?;
    for (axis, range) in axes {
        match scale.take(axis) {
            None => {}
            Some((RawValue::Number(value), path)) => {
                range.check(&path, value)?;
            }
            Some((value, path)) => {
                let node = match value {
                    RawValue::Block(_) => json(&value),
                    _ => None,
                };
                let node = node.ok_or_else(|| {
                    invalid(format!("`{path}` must be a number or a runtime expression"))
                })?;
                ir_node_from_json(node, &path)?;
            }
        }
    }
    Ok(())
}

/// Both ends of the span `key`, if authored.
fn whole_ms_span(
    strike: &mut Fields,
    key: &str,
    kind: &'static str,
) -> Result<Option<[f64; 2]>, DescriptorError> {
    let Some((value, path)) = strike.take(key) else {
        return Ok(None);
    };
    let mut span = open_listed(value, path, kind, SPAN_FIELDS)?;
    let mut end = |key| {
        whole_ms(&mut span, key)?
            .ok_or_else(|| invalid(format!("`{}` is required", span.path_of(key))))
    };
    Ok(Some([end("startMs")?, end("endMs")?]))
}

/// Whole milliseconds a `u32` field can hold; JSON would refuse the rest
/// without naming the field.
fn whole_ms(fields: &mut Fields, key: &str) -> Result<Option<f64>, DescriptorError> {
    let path = fields.path_of(key);
    let value = fields.number(key, Range::closed(0.0, MAX_STRIKE_MS as f32))?;
    match value {
        Some(value) if value.fract() != 0.0 => Err(invalid(format!(
            "`{path}` must be whole milliseconds, got {value}"
        ))),
        value => Ok(value),
    }
}

/// The JSON an expression tree crosses as, or `None` when part of it is no
/// JSON value.
fn json(value: &RawValue) -> Option<Value> {
    Some(match value {
        RawValue::Number(value) => Value::Number(serde_json::Number::from_f64(*value)?),
        RawValue::Bool(value) => Value::Bool(*value),
        RawValue::Text(text) => Value::String(text.clone()),
        RawValue::List(list) => Value::Array(list.iter().map(json).collect::<Option<_>>()?),
        RawValue::Block(block) => Value::Object(
            block
                .fields
                .iter()
                .map(|(key, value)| Some((key.clone(), json(value)?)))
                .collect::<Option<_>>()?,
        ),
        RawValue::Other => return None,
    })
}

/// Drop the null fields of every strike a weapon or its modes list, of each
/// charge's clips, and of its `knockback`: the shared checks read one as omitted,
/// and serde refuses it without a path. Only the JS bridge leaves any.
pub(crate) fn drop_checked_nulls(weapon: &mut Value) {
    fn of_actions(parent: &mut Value) {
        for lane in ["primary", "secondary"] {
            let Some(action) = parent.get_mut(lane) else {
                continue;
            };
            if let Some(charge) = action.get_mut("charge") {
                for view in ["view", "body"] {
                    charge.get_mut(view).into_iter().for_each(drop_nulls);
                }
            }
            let steps = action.get_mut("steps").and_then(Value::as_array_mut);
            steps
                .into_iter()
                .flatten()
                .filter(|step| step.get("kind").and_then(Value::as_str) == Some("strike"))
                .for_each(drop_nulls);
        }
    }
    if let Some(knockback) = weapon.get_mut("knockback") {
        drop_nulls(knockback);
    }
    of_actions(weapon);
    let modes = weapon.get_mut("modes").and_then(Value::as_array_mut);
    modes.into_iter().flatten().for_each(of_actions);
}

/// Drop every null field of `value`, at any depth.
pub(crate) fn drop_nulls(value: &mut Value) {
    if let Value::Object(fields) = value {
        fields.retain(|_, value| !value.is_null());
        fields.values_mut().for_each(drop_nulls);
    }
}

/// Refuse a melee weapon that authors a spread or bloom field, whatever its
/// value. The other fields only a shot reads are the descriptor's own check.
pub(crate) fn refuse_spread_on_melee(weapon: &Value) -> Result<(), DescriptorError> {
    if weapon.get("resolution").and_then(Value::as_str) != Some("melee") {
        return Ok(());
    }
    match SPREAD_FIELDS
        .iter()
        .find(|field| weapon.get(**field).is_some_and(|value| !value.is_null()))
    {
        Some(field) => Err(invalid(format!(
            "`components.weapon.{field}` must be omitted when `components.weapon.resolution` is `melee`; a swing has no spread"
        ))),
        None => Ok(()),
    }
}
