// What a press sets off, as scripts write it: a button's `onPress`, and the
// `fire` and `onCommit` arguments that may hold a handle in place of a name.
// See: context/lib/ui.md §4 · context/lib/items.md §5

use postretro_entities::reactions::system_commands::SystemReactionKind;
use postretro_foundation::asks::{Ask, PressTarget};

use super::*;

fn invalid(field: &str, reason: &str) -> DescriptorError {
    DescriptorError::InvalidShape {
        reason: format!("`{field}`: {reason}"),
    }
}

/// Read a required press target: a bare name, or the handle of something to
/// ask for.
pub fn press_target_from_js<'js>(
    ctx: &Ctx<'js>,
    obj: &Object<'js>,
    field: &'static str,
) -> Result<PressTarget, DescriptorError> {
    let raw: JsValue = obj.get(field).map_err(js_err)?;
    if raw.is_null() || raw.is_undefined() {
        return Err(DescriptorError::MissingField { field });
    }
    let value = conv::js_to_json(ctx, raw).map_err(js_err)?;
    PressTarget::from_json(&value).map_err(|reason| invalid(field, &reason))
}

/// Luau twin of [`press_target_from_js`].
pub fn press_target_from_lua(
    table: &Table,
    field: &'static str,
) -> Result<PressTarget, DescriptorError> {
    let raw: LuaValue = table.get(field).map_err(lua_err)?;
    if raw.is_nil() {
        return Err(DescriptorError::MissingField { field });
    }
    let value = conv::lua_to_json(raw).map_err(lua_err)?;
    PressTarget::from_json(&value).map_err(|reason| invalid(field, &reason))
}

/// Check the handles a `fire` step or a `showDialog` carries, at load. Whether
/// the mod registers what they name is checked where that is known.
pub fn validate_press_args(
    reaction: &str,
    site: &str,
    primitive: &str,
    args: &serde_json::Value,
) -> Result<(), String> {
    let fail = |key: &str, error: String| format!("reaction `{reaction}` {site}: `{key}`: {error}");
    let held = |key: &str| args.get(key).filter(|value| !value.is_null());
    if primitive == "fire"
        && let Some(ask) = held("ask")
    {
        if held("event").is_some() {
            let error = "`fire` names a reaction or asks for something, not both";
            return Err(fail("ask", error.to_string()));
        }
        Ask::from_json(ask).map_err(|error| fail("ask", error))?;
    }
    if primitive == SystemReactionKind::ShowDialog.primitive_name()
        && let Some(on_commit) = held("onCommit")
    {
        PressTarget::from_json(on_commit).map_err(|error| fail("onCommit", error))?;
    }
    Ok(())
}
