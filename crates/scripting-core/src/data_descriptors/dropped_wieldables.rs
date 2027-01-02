// The manifest's `droppedWieldables`, drained from either VM.
// See: context/lib/items.md §3

use postretro_foundation::DroppedWieldables;

use super::{Ctx, DescriptorError, JsValue, LuaValue, Object, Table};
use crate::conv;

const KEY: &str = "droppedWieldables";

/// Drain the optional block. A wrong value fails the load, naming its key.
pub fn drain_dropped_wieldables_js<'js>(
    ctx: &Ctx<'js>,
    obj: &Object<'js>,
) -> Result<DroppedWieldables, DescriptorError> {
    let raw: JsValue = obj.get(KEY).map_err(|error| invalid(&error))?;
    if raw.is_undefined() {
        return Ok(DroppedWieldables::default());
    }
    resolve(conv::js_to_json(ctx, raw).map_err(|error| invalid(&error))?)
}

/// Luau twin of [`drain_dropped_wieldables_js`].
pub fn drain_dropped_wieldables_lua(table: &Table) -> Result<DroppedWieldables, DescriptorError> {
    let raw: LuaValue = table.get(KEY).map_err(|error| invalid(&error))?;
    resolve(conv::lua_to_json(raw).map_err(|error| invalid(&error))?)
}

fn resolve(json: serde_json::Value) -> Result<DroppedWieldables, DescriptorError> {
    let authored: Option<DroppedWieldables> =
        serde_json::from_value(json).map_err(|error| invalid(&error))?;
    Ok(authored.unwrap_or_default())
}

fn invalid(error: &dyn std::fmt::Display) -> DescriptorError {
    DescriptorError::InvalidShape {
        reason: format!("`{KEY}` invalid: {error}"),
    }
}
