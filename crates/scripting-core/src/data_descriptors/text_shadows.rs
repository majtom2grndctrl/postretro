// Text shadow authoring data: the theme's `textShadows` and the `textShadow` of
// `text`, `button`, `slider` and `glyph` widgets. Each VM converts its values to
// JSON; the shadow rules live in `TextShadow::from_json`, so the runtimes and
// JSON trees agree.
// See: context/lib/ui.md §2, §5

use serde_json::Value;

use super::*;
use crate::ui::descriptor::TextShadowValue;

type RawTokens = Vec<(String, Result<Value, DescriptorError>)>;

// --- Theme tokens -----------------------------------------------------------

/// Read a theme's `textShadows` from QuickJS. A bad token is skipped alone.
pub(crate) fn text_shadow_tokens_from_js<'js>(
    ctx: &Ctx<'js>,
    theme: &Object<'js>,
) -> Result<HashMap<String, TextShadow>, DescriptorError> {
    let raw: JsValue = theme.get("textShadows").map_err(js_err)?;
    if raw.is_null() || raw.is_undefined() {
        return Ok(HashMap::new());
    }
    let Some(shadows) = raw.as_object().filter(|_| !raw.is_array()) else {
        warn_not_a_map(raw.type_name());
        return Ok(HashMap::new());
    };
    let mut tokens = RawTokens::new();
    for entry in shadows.props::<String, JsValue>() {
        let (token, value) = entry.map_err(js_err)?;
        tokens.push((token, conv::js_to_json(ctx, value).map_err(js_err)));
    }
    Ok(text_shadow_tokens(tokens))
}

/// The Luau twin of [`text_shadow_tokens_from_js`].
pub(crate) fn text_shadow_tokens_from_lua(
    theme: &Table,
) -> Result<HashMap<String, TextShadow>, DescriptorError> {
    let raw: LuaValue = theme.get("textShadows").map_err(lua_err)?;
    let shadows = match raw {
        LuaValue::Nil => return Ok(HashMap::new()),
        LuaValue::Table(shadows) => shadows,
        other => {
            warn_not_a_map(other.type_name());
            return Ok(HashMap::new());
        }
    };
    let mut tokens = RawTokens::new();
    for pair in shadows.pairs::<LuaValue, LuaValue>() {
        let (key, value) = pair.map_err(lua_err)?;
        let token = match key {
            LuaValue::String(name) => name.to_string_lossy(),
            LuaValue::Integer(number) => number.to_string(),
            LuaValue::Number(number) => number.to_string(),
            other => format!("({})", other.type_name()),
        };
        tokens.push((token, conv::lua_to_json(value).map_err(lua_err)));
    }
    Ok(text_shadow_tokens(tokens))
}

fn warn_not_a_map(got: &str) {
    log::warn!(
        "[Scripting] theme `textShadows` must be a map of shadows, got {got}; skipping field"
    );
}

fn text_shadow_tokens(tokens: RawTokens) -> HashMap<String, TextShadow> {
    let mut out = HashMap::new();
    for (token, value) in tokens {
        let path = format!("textShadows.{token}");
        let shadow = check_token_name(&token)
            .and_then(|()| value.map_err(|error| error.to_string()))
            .and_then(|value| TextShadow::from_json(&value, &path));
        match shadow {
            Ok(shadow) => {
                out.insert(token, shadow);
            }
            Err(error) => {
                log::warn!("[Scripting] theme `{path}` is malformed and was skipped: {error}")
            }
        }
    }
    out
}

/// `defineTheme` refuses the same names, so no theme can hold a token that a
/// widget cannot name.
fn check_token_name(token: &str) -> Result<(), String> {
    if token == "none" {
        return Err("a widget's `\"none\"` means no shadow, so no token may use it".to_string());
    }
    if token.split('.').any(|part| part == "color") {
        return Err("`color` is a shadow's own field, so no token or group may use it".to_string());
    }
    Ok(())
}

// --- Widget prop ------------------------------------------------------------

pub(crate) fn text_shadow_from_js<'js>(
    ctx: &Ctx<'js>,
    widget: &Object<'js>,
) -> Result<Option<TextShadowValue>, DescriptorError> {
    let raw: JsValue = widget.get("textShadow").map_err(js_err)?;
    if raw.is_null() || raw.is_undefined() {
        return Ok(None);
    }
    widget_text_shadow(conv::js_to_json(ctx, raw).map_err(js_err)).map(Some)
}

/// The Luau twin of [`text_shadow_from_js`].
pub(crate) fn text_shadow_from_lua(
    widget: &Table,
) -> Result<Option<TextShadowValue>, DescriptorError> {
    let raw: LuaValue = widget.get("textShadow").map_err(lua_err)?;
    if raw.is_nil() {
        return Ok(None);
    }
    widget_text_shadow(conv::lua_to_json(raw).map_err(lua_err)).map(Some)
}

fn widget_text_shadow(
    value: Result<Value, DescriptorError>,
) -> Result<TextShadowValue, DescriptorError> {
    value
        .map_err(|error| format!("`textShadow`: {error}"))
        .and_then(|value| TextShadowValue::from_json(&value))
        .map_err(|reason| DescriptorError::InvalidShape { reason })
}
