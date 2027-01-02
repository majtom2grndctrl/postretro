// The manifest's `itemSpawns`, drained from either VM.
// See: context/lib/items.md §3

use postretro_foundation::ItemSpawns;

use super::{Ctx, DescriptorError, JsValue, LuaValue, Object, Table};
use crate::conv;

const KEY: &str = "itemSpawns";

/// Drain the optional block. A wrong value fails the load, naming its key.
pub fn drain_item_spawns_js<'js>(
    ctx: &Ctx<'js>,
    obj: &Object<'js>,
) -> Result<ItemSpawns, DescriptorError> {
    let raw: JsValue = obj.get(KEY).map_err(|error| invalid(&error))?;
    if raw.is_undefined() {
        return Ok(ItemSpawns::default());
    }
    resolve(conv::js_to_json(ctx, raw).map_err(|error| invalid(&error))?)
}

/// Luau twin of [`drain_item_spawns_js`].
pub fn drain_item_spawns_lua(table: &Table) -> Result<ItemSpawns, DescriptorError> {
    let raw: LuaValue = table.get(KEY).map_err(|error| invalid(&error))?;
    resolve(conv::lua_to_json(raw).map_err(|error| invalid(&error))?)
}

fn resolve(json: serde_json::Value) -> Result<ItemSpawns, DescriptorError> {
    let authored: Option<ItemSpawns> =
        serde_json::from_value(json).map_err(|error| invalid(&error))?;
    Ok(authored.unwrap_or_default())
}

fn invalid(error: &dyn std::fmt::Display) -> DescriptorError {
    DescriptorError::InvalidShape {
        reason: format!("`{KEY}` invalid: {error}"),
    }
}
