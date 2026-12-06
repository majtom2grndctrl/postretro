//! NPC lifecycle fields shared by both authoring runtimes.
//! See: context/lib/scripting.md §12.

use super::*;
use mlua::Table as LuaTable;
use postretro_entities::{LifeStatesDescriptor, NpcEventDescriptor, NpcEventSource};
use serde_json::Value;

fn invalid(field: &str, error: impl std::fmt::Display) -> DescriptorError {
    DescriptorError::InvalidShape {
        reason: format!("`{field}` {error}"),
    }
}

fn events(value: Value) -> Result<Vec<NpcEventDescriptor>, DescriptorError> {
    if value.is_null() || value.as_object().is_some_and(|entries| entries.is_empty()) {
        return Ok(Vec::new());
    }
    let events: Vec<NpcEventDescriptor> =
        serde_json::from_value(value).map_err(|error| invalid("npcEvents", error))?;
    for event in &events {
        let NpcEventSource::EntersLifeState { state } = &event.source;
        postretro_foundation::validate_ascii_identifier("npcEvents.source.state", state)?;
    }
    Ok(events)
}

fn budget(value: Value) -> Result<Option<u32>, DescriptorError> {
    if value.is_null() {
        return Ok(None);
    }
    let fields = value
        .as_object()
        .ok_or_else(|| invalid("corpses", "must be an object"))?;
    if let Some(key) = fields.keys().find(|key| key.as_str() != "budget") {
        return Err(invalid(&format!("corpses.{key}"), "is not a supported key"));
    }
    let Some(value) = fields.get("budget") else {
        return Ok(None);
    };
    let bounded = value
        .as_f64()
        .filter(|value| *value >= 0.0 && *value <= f64::from(u32::MAX) && value.fract() == 0.0)
        .ok_or_else(|| invalid("corpses.budget", "must be an unsigned 32-bit integer"))?;
    Ok(Some(bounded as u32))
}

pub(crate) fn drain_npc_events_js<'js>(
    ctx: &Ctx<'js>,
    manifest: &Object<'js>,
) -> Result<Vec<NpcEventDescriptor>, DescriptorError> {
    let value: JsValue = manifest.get("npcEvents").map_err(js_err)?;
    if value.is_null() || value.is_undefined() {
        return Ok(Vec::new());
    }
    events(conv::js_to_json(ctx, value).map_err(js_err)?)
}

pub(crate) fn drain_npc_events_lua(
    manifest: &LuaTable,
) -> Result<Vec<NpcEventDescriptor>, DescriptorError> {
    let value: LuaValue = manifest.get("npcEvents").map_err(lua_err)?;
    events(conv::lua_to_json(value).map_err(lua_err)?)
}

type NpcModFields = (
    Option<LifeStatesDescriptor>,
    Option<u32>,
    Vec<NpcEventDescriptor>,
);

pub(crate) fn drain_npc_mod_js<'js>(
    ctx: &Ctx<'js>,
    manifest: &Object<'js>,
) -> Result<NpcModFields, DescriptorError> {
    let default: JsValue = manifest.get("defaultNpcLifeStates").map_err(js_err)?;
    let default = if default.is_undefined() || default.is_null() {
        None
    } else {
        Some(life_states::default_npc_life_states_from_js(default)?)
    };
    let corpses: JsValue = manifest.get("corpses").map_err(js_err)?;
    let budget = if corpses.is_undefined() || corpses.is_null() {
        None
    } else {
        budget(conv::js_to_json(ctx, corpses).map_err(js_err)?)?
    };
    Ok((default, budget, drain_npc_events_js(ctx, manifest)?))
}

pub(crate) fn drain_npc_mod_lua(manifest: &LuaTable) -> Result<NpcModFields, DescriptorError> {
    let default: LuaValue = manifest.get("defaultNpcLifeStates").map_err(lua_err)?;
    let default = if matches!(default, LuaValue::Nil) {
        None
    } else {
        Some(life_states::default_npc_life_states_from_lua(default)?)
    };
    let corpses: LuaValue = manifest.get("corpses").map_err(lua_err)?;
    let budget = match corpses {
        LuaValue::Table(ref table) if table.is_empty() => None,
        _ => budget(conv::lua_to_json(corpses).map_err(lua_err)?)?,
    };
    Ok((default, budget, drain_npc_events_lua(manifest)?))
}
