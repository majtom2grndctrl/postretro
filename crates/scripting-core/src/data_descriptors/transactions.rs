// `transactions` manifest drain: both runtimes convert the `transactions` list to
// JSON and parse it through one foundation parser (`TransactionVocabulary`).
// See: context/lib/items.md §4 · context/lib/scripting.md §2

use super::*;
use postretro_foundation::transactions::TransactionVocabulary;

const KEY: &str = "transactions";

/// Drain the manifest's `transactions` array. Strict: a sale
/// that could not be read would sell the wrong thing or nothing, so a malformed
/// entry rejects the manifest naming its key path.
pub fn drain_transactions_js<'js>(
    ctx: &rquickjs::Ctx<'js>,
    obj: &Object<'js>,
) -> Result<TransactionVocabulary, DescriptorError> {
    let value = if obj.contains_key(KEY).map_err(js_err)? {
        let raw: JsValue = obj.get(KEY).map_err(js_err)?;
        if raw.is_undefined() {
            None
        } else {
            Some(conv::js_to_json(ctx, raw).map_err(|error| unreadable(&error))?)
        }
    } else {
        None
    };
    TransactionVocabulary::from_manifest(value.as_ref())
        .map_err(|reason| DescriptorError::InvalidShape { reason })
}

/// Luau twin of [`drain_transactions_js`].
pub fn drain_transactions_lua(table: &Table) -> Result<TransactionVocabulary, DescriptorError> {
    let raw: LuaValue = table.get(KEY).map_err(lua_err)?;
    let value = match raw {
        LuaValue::Nil => None,
        other => Some(conv::lua_to_json(other).map_err(|error| unreadable(&error))?),
    };
    TransactionVocabulary::from_manifest(value.as_ref())
        .map_err(|reason| DescriptorError::InvalidShape { reason })
}

/// A value JSON cannot hold, such as an infinite amount. The conversion names
/// it from the top of the list.
fn unreadable(error: &impl std::fmt::Display) -> DescriptorError {
    DescriptorError::InvalidShape {
        reason: format!("`{KEY}`: {error}"),
    }
}
