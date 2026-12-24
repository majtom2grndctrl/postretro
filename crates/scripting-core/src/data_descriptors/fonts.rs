// Font authoring data: the theme's `fontWeights`, a `text` widget's
// `fontWeight` and `fontStyle`, and `ModManifest.fonts`. Each VM converts its
// values to `FontValue`; the rules live here once, so the runtimes agree.
// See: context/lib/ui.md §2, §5

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::fmt;

use super::*;
use crate::ui::descriptor::FontWeightValue;

/// Maps nested in `fonts`: family → style → weight. Conversion stops there, so
/// a table that contains itself cannot recurse without end.
const FONTS_MAP_DEPTH: usize = 3;

/// One authored value, free of its VM.
enum FontValue {
    /// `null`, `undefined` or `nil`.
    Absent,
    Number(f64),
    Text(String),
    Map(Vec<(String, FontValue)>),
    /// Any other value, by its type name.
    Other(&'static str),
}

impl fmt::Display for FontValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Absent => f.write_str("nothing"),
            Self::Number(number) => write!(f, "{number}"),
            Self::Text(text) => write!(f, "\"{text}\""),
            Self::Map(_) => f.write_str("a map"),
            Self::Other(type_name) => f.write_str(type_name),
        }
    }
}

/// Convert a QuickJS value, following maps `map_depth` levels down. An array is
/// not a map: its indices would read as weights.
fn font_value_from_js(value: &JsValue, map_depth: usize) -> Result<FontValue, DescriptorError> {
    if value.is_null() || value.is_undefined() {
        return Ok(FontValue::Absent);
    }
    if let Some(number) = value.as_number() {
        return Ok(FontValue::Number(number));
    }
    if let Some(text) = value.as_string() {
        return Ok(text
            .to_string()
            .map_or(FontValue::Other("a malformed string"), FontValue::Text));
    }
    let Some(object) = value
        .as_object()
        .filter(|_| map_depth > 0 && !value.is_array())
    else {
        return Ok(FontValue::Other(value.type_name()));
    };
    let mut entries = Vec::new();
    for entry in object.props::<String, JsValue>() {
        let (key, value) = entry.map_err(js_err)?;
        entries.push((key, font_value_from_js(&value, map_depth - 1)?));
    }
    Ok(FontValue::Map(entries))
}

/// The Luau twin of [`font_value_from_js`]. A number key takes its decimal
/// spelling, the form a JS key already has. Number keys come first, so `[400]`
/// wins over a duplicate `["400"]` whatever order the table iterates in.
fn font_value_from_lua(value: LuaValue, map_depth: usize) -> Result<FontValue, DescriptorError> {
    let table = match value {
        LuaValue::Nil => return Ok(FontValue::Absent),
        LuaValue::Integer(number) => return Ok(FontValue::Number(number as f64)),
        LuaValue::Number(number) => return Ok(FontValue::Number(number)),
        LuaValue::String(text) => {
            return Ok(text
                .to_str()
                .map_or(FontValue::Other("a malformed string"), |text| {
                    FontValue::Text(text.to_string())
                }));
        }
        LuaValue::Table(table) if map_depth > 0 => table,
        other => return Ok(FontValue::Other(other.type_name())),
    };
    let mut entries = Vec::new();
    let mut named = Vec::new();
    for pair in table.pairs::<LuaValue, LuaValue>() {
        let (key, value) = pair.map_err(lua_err)?;
        let value = font_value_from_lua(value, map_depth - 1)?;
        match key {
            LuaValue::Integer(number) => entries.push((number.to_string(), value)),
            LuaValue::Number(number) => entries.push((number.to_string(), value)),
            LuaValue::String(name) => named.push((name.to_string_lossy(), value)),
            other => named.push((format!("({})", other.type_name()), value)),
        }
    }
    entries.append(&mut named);
    Ok(FontValue::Map(entries))
}

fn parse_font_weight(value: &FontValue) -> Result<FontWeight, String> {
    match value {
        FontValue::Number(number) => FontWeight::try_from(*number),
        other => Err(format!(
            "font weight must be a whole number from {} to {}, got {other}",
            FontWeight::MIN,
            FontWeight::MAX,
        )),
    }
}

// --- Theme tokens -----------------------------------------------------------

/// Read a theme's `fontWeights` from QuickJS. A bad token is skipped alone.
pub(crate) fn font_weight_tokens_from_js(
    theme: &Object,
) -> Result<HashMap<String, FontWeight>, DescriptorError> {
    let raw: JsValue = theme.get("fontWeights").map_err(js_err)?;
    Ok(font_weight_tokens(font_value_from_js(&raw, 1)?))
}

/// The Luau twin of [`font_weight_tokens_from_js`].
pub(crate) fn font_weight_tokens_from_lua(
    theme: &Table,
) -> Result<HashMap<String, FontWeight>, DescriptorError> {
    let raw: LuaValue = theme.get("fontWeights").map_err(lua_err)?;
    let LuaValue::Table(weights) = raw else {
        return Ok(font_weight_tokens(font_value_from_lua(raw, 0)?));
    };
    let mut tokens = Vec::new();
    for pair in weights.pairs::<LuaValue, LuaValue>() {
        let (key, value) = pair.map_err(lua_err)?;
        if let Some(token) = theme_token_name_from_lua(key, "fontWeights") {
            tokens.push((token, font_value_from_lua(value, 0)?));
        }
    }
    Ok(font_weight_tokens(FontValue::Map(tokens)))
}

fn font_weight_tokens(value: FontValue) -> HashMap<String, FontWeight> {
    let tokens = match value {
        FontValue::Absent => return HashMap::new(),
        FontValue::Map(tokens) => tokens,
        other => {
            log::warn!(
                "[Scripting] theme `fontWeights` must be a map of numbers, got {other}; skipping field"
            );
            return HashMap::new();
        }
    };
    let mut out = HashMap::new();
    for (token, value) in tokens {
        match parse_font_weight(&value) {
            Ok(weight) => {
                out.insert(token, weight);
            }
            Err(error) => log::warn!(
                "[Scripting] theme `fontWeights.{token}` is malformed and was skipped: {error}"
            ),
        }
    }
    out
}

// --- `text` widget fields ---------------------------------------------------

pub(crate) fn font_weight_from_js(
    widget: &Object,
) -> Result<Option<FontWeightValue>, DescriptorError> {
    let raw: JsValue = widget.get("fontWeight").map_err(js_err)?;
    widget_font_weight(font_value_from_js(&raw, 0)?)
}

pub(crate) fn font_weight_from_lua(
    widget: &Table,
) -> Result<Option<FontWeightValue>, DescriptorError> {
    let raw: LuaValue = widget.get("fontWeight").map_err(lua_err)?;
    widget_font_weight(font_value_from_lua(raw, 0)?)
}

fn widget_font_weight(value: FontValue) -> Result<Option<FontWeightValue>, DescriptorError> {
    match value {
        FontValue::Absent => Ok(None),
        FontValue::Text(token) => Ok(Some(FontWeightValue::Token(token))),
        literal => parse_font_weight(&literal)
            .map(|weight| Some(FontWeightValue::Literal(weight)))
            .map_err(|error| DescriptorError::InvalidShape {
                reason: format!("`fontWeight` must be a weight token or a number: {error}"),
            }),
    }
}

pub(crate) fn font_style_from_js(widget: &Object) -> Result<Option<FontStyle>, DescriptorError> {
    let raw: JsValue = widget.get("fontStyle").map_err(js_err)?;
    widget_font_style(font_value_from_js(&raw, 0)?)
}

pub(crate) fn font_style_from_lua(widget: &Table) -> Result<Option<FontStyle>, DescriptorError> {
    let raw: LuaValue = widget.get("fontStyle").map_err(lua_err)?;
    widget_font_style(font_value_from_lua(raw, 0)?)
}

fn widget_font_style(value: FontValue) -> Result<Option<FontStyle>, DescriptorError> {
    let style = match &value {
        FontValue::Absent => return Ok(None),
        FontValue::Text(name) => FontStyle::parse(name),
        _ => None,
    };
    style
        .map(Some)
        .ok_or_else(|| DescriptorError::InvalidShape {
            reason: format!("`fontStyle` must be \"normal\" or \"italic\", got {value}"),
        })
}

// --- `ModManifest.fonts` ----------------------------------------------------

/// Drain the optional `fonts` (family → files) map from a QuickJS manifest
/// object. Every malformed part warns and degrades to the smallest skip that
/// leaves a usable family.
pub fn drain_fonts_js(obj: &Object, scope: &str) -> Result<ModFontAssets, DescriptorError> {
    let raw: JsValue = obj.get("fonts").map_err(js_err)?;
    Ok(font_assets(
        font_value_from_js(&raw, FONTS_MAP_DEPTH)?,
        scope,
    ))
}

/// The Luau twin of [`drain_fonts_js`].
pub fn drain_fonts_lua(table: &Table, scope: &str) -> Result<ModFontAssets, DescriptorError> {
    let raw: LuaValue = table.get("fonts").map_err(lua_err)?;
    Ok(font_assets(
        font_value_from_lua(raw, FONTS_MAP_DEPTH)?,
        scope,
    ))
}

fn font_assets(value: FontValue, scope: &str) -> ModFontAssets {
    let families = match value {
        FontValue::Absent => return ModFontAssets::default(),
        FontValue::Map(families) => families,
        other => {
            log::warn!(
                "[Scripting] {scope}: `fonts` must be a map from family to files, got {other}; ignoring the field"
            );
            return ModFontAssets::default();
        }
    };
    let mut assets = ModFontAssets::default();
    for (family, value) in families {
        let path = format!("fonts.{family}");
        match font_family_files(value, &path, scope) {
            Ok(files) => {
                assets.families.insert(family, files);
            }
            Err(reason) => {
                log::warn!("[Scripting] {scope}: `{path}` {reason}; skipping the family")
            }
        }
    }
    assets
}

/// Judge one family. `Err` says why the whole family is skipped; a problem that
/// leaves the family usable warns here.
fn font_family_files(value: FontValue, path: &str, scope: &str) -> Result<FontFamilyFiles, String> {
    let entries = match value {
        FontValue::Text(file) => return Ok(FontFamilyFiles::single(file)),
        FontValue::Map(entries) => entries,
        other => return Err(format!("must be a path or a map of paths, got {other}")),
    };

    let (mut normal, mut italic) = (None, None);
    let mut by_weight = Vec::new();
    for (key, value) in entries {
        match FontStyle::parse(&key) {
            // `italic: undefined` is an unauthored key, not a bad one.
            Some(_) if matches!(value, FontValue::Absent) => {}
            Some(FontStyle::Normal) => normal = Some(value),
            Some(FontStyle::Italic) => italic = Some(value),
            None if weight_key(&key).is_some() => by_weight.push((key, value)),
            None => log::warn!(
                "[Scripting] {scope}: `{path}` key `{key}` is neither a style nor a weight from {} to {}; skipping the key",
                FontWeight::MIN,
                FontWeight::MAX,
            ),
        }
    }

    if normal.is_none() && italic.is_none() {
        return Ok(FontFamilyFiles {
            normal: files_by_weight(by_weight, path, scope).ok_or("has no usable key")?,
            italic: None,
        });
    }
    if !by_weight.is_empty() {
        return Err("mixes style keys with weight keys".to_string());
    }
    let normal = normal.ok_or("declares `italic` without `normal`")?;
    let normal = style_files(normal, FontStyle::Normal, path, scope)
        .ok_or("has no usable `normal` files")?;
    let italic = italic.and_then(|value| {
        let files = style_files(value, FontStyle::Italic, path, scope);
        if files.is_none() {
            log::warn!(
                "[Scripting] {scope}: `{path}` has no usable `italic` files; keeping the family upright-only"
            );
        }
        files
    });
    Ok(FontFamilyFiles { normal, italic })
}

fn style_files(value: FontValue, style: FontStyle, path: &str, scope: &str) -> Option<FontFiles> {
    match value {
        FontValue::Text(file) => Some(FontFiles::Single(file)),
        FontValue::Map(entries) => {
            files_by_weight(entries, &format!("{path}.{}", style.as_str()), scope)
        }
        _ => None,
    }
}

/// The usable entries of a weight → path map, or `None` when there are none.
fn files_by_weight(
    entries: Vec<(String, FontValue)>,
    path: &str,
    scope: &str,
) -> Option<FontFiles> {
    let mut files = BTreeMap::new();
    for (key, value) in entries {
        let problem = match (weight_key(&key), value) {
            (Some(weight), FontValue::Text(file)) => match files.entry(weight) {
                Entry::Vacant(slot) => {
                    slot.insert(file);
                    continue;
                }
                Entry::Occupied(_) => "repeats a weight".to_string(),
            },
            (Some(_), other) => format!("must hold a path, got {other}"),
            (None, _) => format!(
                "is not a weight from {} to {}",
                FontWeight::MIN,
                FontWeight::MAX
            ),
        };
        log::warn!("[Scripting] {scope}: `{path}` key `{key}` {problem}; skipping the key");
    }
    (!files.is_empty()).then_some(FontFiles::ByWeight(files))
}

/// The weight a map key names. Only the canonical decimal spelling counts, so
/// `0400` and `4e2` name none and two spellings cannot collide.
fn weight_key(key: &str) -> Option<FontWeight> {
    let weight = FontWeight::try_from(f64::from(key.parse::<u16>().ok()?)).ok()?;
    (weight.get().to_string() == key).then_some(weight)
}
