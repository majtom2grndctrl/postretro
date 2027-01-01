// `resources` manifest drain: both runtimes convert the `resources` list to
// JSON and parse it through one foundation parser (`ResourceVocabulary`).
// See: context/lib/items.md §1 · context/lib/scripting.md §2

use super::*;
use postretro_foundation::resources::ResourceVocabulary;

const KEY: &str = "resources";

/// Drain the manifest's `resources` array. Strict: items, weapons and grants
/// resolve their handles against this registered list, so a malformed entry
/// rejects the manifest naming its key path.
pub fn drain_resources_js<'js>(
    ctx: &rquickjs::Ctx<'js>,
    obj: &Object<'js>,
) -> Result<ResourceVocabulary, DescriptorError> {
    let value = if obj.contains_key(KEY).map_err(js_err)? {
        let raw: JsValue = obj.get(KEY).map_err(js_err)?;
        if raw.is_undefined() {
            None
        } else {
            Some(conv::js_to_json(ctx, raw).map_err(js_err)?)
        }
    } else {
        None
    };
    ResourceVocabulary::from_manifest(value.as_ref())
        .map_err(|reason| DescriptorError::InvalidShape { reason })
}

/// Luau twin of [`drain_resources_js`].
pub fn drain_resources_lua(table: &Table) -> Result<ResourceVocabulary, DescriptorError> {
    let raw: LuaValue = table.get(KEY).map_err(lua_err)?;
    let value = match raw {
        LuaValue::Nil => None,
        other => Some(conv::lua_to_json(other).map_err(lua_err)?),
    };
    ResourceVocabulary::from_manifest(value.as_ref())
        .map_err(|reason| DescriptorError::InvalidShape { reason })
}
