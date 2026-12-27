// How a hit is answered, wherever it is authored: a surface's, a body's or the
// mod's `impact` block, and what a weapon does to it. Both runtimes convert to
// JSON and share these parsers.
// See: context/lib/entity_model.md §8 · context/lib/scripting.md §2

use std::collections::BTreeMap;

use super::conv::PARTICLES_KIND;
use super::declaration_list::{ConvertedEntry, EntryPath, shape};
use super::player_events::{js_conversion_error, lua_conversion_error};
use super::*;
use serde_json::Value;

pub(super) const IMPACT_KEY: &str = "impact";

/// Parse the block at `path`: `{ particles, byDamageType? }`. Whether each row's
/// type is registered is judged once the mod's damage types are known
/// ([`HitDeclarations`]).
pub(super) fn impact_block_from_json(
    path: &str,
    value: &Value,
) -> Result<ImpactBlock, DescriptorError> {
    let at = EntryPath::at(path);
    let block = at.open(value, "impact", &["particles", "byDamageType"])?;
    let any = response(&at, block)?;
    let mut by_damage_type = BTreeMap::new();
    match block.get("byDamageType") {
        None | Some(Value::Null) => {}
        Some(Value::Object(rows)) => {
            for (name, row) in rows.iter().filter(|(_, row)| !row.is_null()) {
                let at = EntryPath::at(at.field(&format!("byDamageType.{name}")));
                let row = at.open(row, "impact response", &["particles"])?;
                by_damage_type.insert(name.clone(), response(&at, row)?);
            }
        }
        Some(_) => {
            return Err(shape(format!(
                "`{}` must be an object keyed by damage type name",
                at.field("byDamageType")
            )));
        }
    }
    Ok(ImpactBlock {
        any,
        by_damage_type,
    })
}

fn response(
    at: &EntryPath,
    fields: &serde_json::Map<String, Value>,
) -> Result<ImpactResponse, DescriptorError> {
    let particles = match at.required(fields, "particles")? {
        Value::Bool(false) => None,
        effect => Some(effect_name(effect).ok_or_else(|| {
            shape(format!(
                "`{}` must be a `defineParticles` effect, or `false` to throw nothing",
                at.field("particles")
            ))
        })?),
    };
    Ok(ImpactResponse { particles })
}

/// The name of the effect an authored handle refers to. Only the manifest's own
/// list declares one, so whatever else the handle holds is ignored.
fn effect_name(handle: &Value) -> Option<String> {
    if handle.get("kind")?.as_str()? != PARTICLES_KIND {
        return None;
    }
    let name = handle.get("name")?.as_str()?;
    (!name.is_empty()).then(|| name.to_owned())
}

/// A `health` block from its converted JSON, its `impact` included.
pub(crate) fn health_descriptor_from_json(
    mut json: Value,
) -> Result<HealthDescriptor, DescriptorError> {
    let impact = take_impact(&mut json)
        .map(|value| impact_block_from_json("components.health.impact", &value))
        .transpose()?;
    let mut descriptor: HealthDescriptor =
        serde_json::from_value(json).map_err(|e| DescriptorError::InvalidShape {
            reason: format!("`components.health` invalid: {e}"),
        })?;
    descriptor.impact = impact;
    descriptor.validate()
}

/// Take a weapon's `impact` out of its converted JSON:
/// `{ particles: { add } }` or `{ particles: { replace } }`.
pub(crate) fn take_weapon_impact(
    weapon: &mut Value,
) -> Result<Option<WeaponImpactBlock>, DescriptorError> {
    let Some(value) = take_impact(weapon) else {
        return Ok(None);
    };
    let at = EntryPath::at("components.weapon.impact");
    let block = at.open(&value, "weapon impact", &["particles"])?;
    let throw = at.required(block, "particles")?;
    let at = EntryPath::at(at.field("particles"));
    let throw = at.open(throw, "weapon impact throw", &["add", "replace"])?;
    let effect = |key: &str| {
        throw
            .get(key)
            .filter(|value| !value.is_null())
            .map(|value| {
                effect_name(value).ok_or_else(|| {
                    shape(format!(
                        "`{}` must be a `defineParticles` effect",
                        at.field(key)
                    ))
                })
            })
            .transpose()
    };
    let particles = match (effect("add")?, effect("replace")?) {
        (Some(name), None) => WeaponImpactThrow::Add(name),
        (None, Some(name)) => WeaponImpactThrow::Replace(name),
        _ => {
            return Err(shape(
                "`components.weapon.impact.particles` must hold `add` or `replace`, and not both"
                    .to_owned(),
            ));
        }
    };
    Ok(Some(WeaponImpactBlock { particles }))
}

/// Take `impact` out of a component's JSON, so deserializing the rest never
/// meets it. `null` is omitted.
fn take_impact(component: &mut Value) -> Option<Value> {
    component
        .as_object_mut()?
        .remove(IMPACT_KEY)
        .filter(|value| !value.is_null())
}

/// The manifest's `impact` keys, each converted on its own so one that cannot
/// be costs no other. `None` is a value that is no object.
type ConvertedDefaults = Option<Vec<(String, ConvertedEntry)>>;

/// Drain the manifest's `impact: { surface?, body? }` from a QuickJS object. A
/// malformed key warns and keeps the engine's answer for that key alone. Never
/// rejects the manifest.
pub fn drain_impact_defaults_js<'js>(
    ctx: &Ctx<'js>,
    obj: &Object<'js>,
    scope: &str,
) -> Result<ImpactDefaults, DescriptorError> {
    let raw: JsValue = obj.get(IMPACT_KEY).map_err(js_err)?;
    if raw.is_null() || raw.is_undefined() {
        return Ok(ImpactDefaults::default());
    }
    let converted = match raw.as_object().filter(|_| !raw.is_array()) {
        None => None,
        Some(authored) => Some(
            authored
                .props::<String, JsValue>()
                .map(|entry| {
                    let (key, value) = entry.map_err(js_err)?;
                    let value = conv::js_to_json(ctx, value).map_err(js_conversion_error);
                    Ok((key, value))
                })
                .collect::<Result<Vec<_>, DescriptorError>>()?,
        ),
    };
    Ok(impact_defaults(scope, converted))
}

/// Drain the manifest's `impact` from a Luau table: the twin of
/// [`drain_impact_defaults_js`].
pub fn drain_impact_defaults_lua(
    table: &Table,
    scope: &str,
) -> Result<ImpactDefaults, DescriptorError> {
    let converted = match table.get::<LuaValue>(IMPACT_KEY).map_err(lua_err)? {
        LuaValue::Nil => return Ok(ImpactDefaults::default()),
        LuaValue::Table(authored) => Some(
            authored
                .pairs::<LuaValue, LuaValue>()
                .map(|entry| {
                    let (key, value) = entry.map_err(lua_err)?;
                    let key = key.to_string().map_err(lua_err)?;
                    let value = conv::lua_to_json(value).map_err(lua_conversion_error);
                    Ok((key, value))
                })
                .collect::<Result<Vec<_>, DescriptorError>>()?,
        ),
        _ => None,
    };
    Ok(impact_defaults(scope, converted))
}

fn impact_defaults(scope: &str, converted: ConvertedDefaults) -> ImpactDefaults {
    let mut defaults = ImpactDefaults::default();
    let Some(converted) = converted else {
        log::warn!("[Scripting] {scope}: `impact` must be an object; using the engine's defaults");
        return defaults;
    };
    for (key, value) in converted {
        let slot = match key.as_str() {
            "surface" => &mut defaults.surface,
            "body" => &mut defaults.body,
            _ => {
                log::warn!("[Scripting] {scope}: unknown impact field `impact.{key}`; ignoring it");
                continue;
            }
        };
        let path = format!("impact.{key}");
        match value.and_then(|value| match value {
            Value::Null => Ok(None),
            value => impact_block_from_json(&path, &value).map(Some),
        }) {
            Ok(block) => *slot = block,
            Err(error) => {
                let reason = match error {
                    DescriptorError::InvalidShape { reason } => reason,
                    other => other.to_string(),
                };
                log::warn!(
                    "[Scripting] {scope}: {path} is malformed and keeps the engine's default: {reason}"
                );
            }
        }
    }
    defaults
}
