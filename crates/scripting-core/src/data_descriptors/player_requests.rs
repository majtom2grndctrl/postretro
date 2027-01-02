// `playerRequests` manifest drain: both runtimes convert the list to JSON and
// parse it through one foundation parser (`PlayerRequestVocabulary`).
// See: context/lib/items.md §5 · context/lib/scripting.md §2

use super::*;
use postretro_foundation::player_requests::PlayerRequestVocabulary;

const KEY: &str = "playerRequests";

/// Drain the manifest's `playerRequests` array. Strict: a button that asks for
/// a lost request would press for nothing, so a malformed entry rejects the
/// manifest naming its key path.
pub fn drain_player_requests_js<'js>(
    ctx: &Ctx<'js>,
    obj: &Object<'js>,
) -> Result<PlayerRequestVocabulary, DescriptorError> {
    let raw: JsValue = obj.get(KEY).map_err(js_err)?;
    let value = if raw.is_undefined() {
        None
    } else {
        Some(conv::js_to_json(ctx, raw).map_err(js_err)?)
    };
    PlayerRequestVocabulary::from_manifest(value.as_ref())
        .map_err(|reason| DescriptorError::InvalidShape { reason })
}

/// Luau twin of [`drain_player_requests_js`].
pub fn drain_player_requests_lua(
    table: &Table,
) -> Result<PlayerRequestVocabulary, DescriptorError> {
    let raw: LuaValue = table.get(KEY).map_err(lua_err)?;
    let value = match raw {
        LuaValue::Nil => None,
        other => Some(conv::lua_to_json(other).map_err(lua_err)?),
    };
    PlayerRequestVocabulary::from_manifest(value.as_ref())
        .map_err(|reason| DescriptorError::InvalidShape { reason })
}
