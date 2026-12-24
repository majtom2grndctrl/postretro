// Reads one QuickJS value into the raw tree a strict block validator judges.
// See: context/lib/scripting.md §1 (parser twins)

use super::super::*;
use rquickjs::{Atom, object::Filter};

/// Read `parent`'s own `key` for a strict validator. A `key` that `parent`
/// inherits is rejected through `inherited` rather than read. `depth` is how
/// many blocks and lists may nest, the field's own table included.
pub(super) fn own_field_from_js(
    parent: &Object<'_>,
    key: &str,
    depth: u8,
    inherited: impl FnOnce() -> DescriptorError,
) -> Result<Option<RawValue>, DescriptorError> {
    let raw: JsValue = parent.get(key).map_err(js_err)?;
    if raw.is_null() || raw.is_undefined() {
        return Ok(None);
    }
    if !has_own_string_key_js(parent, key)? {
        return Err(inherited());
    }
    raw_value_from_js(raw, depth)
}

/// Read `parent`'s `key`, own or inherited, for a strict validator.
pub(super) fn field_from_js(
    parent: &Object<'_>,
    key: &str,
    depth: u8,
) -> Result<Option<RawValue>, DescriptorError> {
    raw_value_from_js(parent.get(key).map_err(js_err)?, depth)
}

/// Classify one value. `blocks_left` counts the blocks and lists that may
/// still nest here; one past it is not read.
pub(super) fn raw_value_from_js(
    raw: JsValue<'_>,
    blocks_left: u8,
) -> Result<Option<RawValue>, DescriptorError> {
    if raw.is_null() || raw.is_undefined() {
        return Ok(None);
    }
    if let Some(value) = raw.as_number() {
        return Ok(Some(RawValue::Number(value)));
    }
    if let Some(value) = raw.as_bool() {
        return Ok(Some(RawValue::Bool(value)));
    }
    if let Some(text) = raw.as_string() {
        return Ok(Some(
            text.to_string().map_or(RawValue::Other, RawValue::Text),
        ));
    }
    // Functions carry the object tag in QuickJS but are not a block of fields.
    if blocks_left == 0 || raw.is_function() {
        return Ok(Some(RawValue::Other));
    }
    if let Some(array) = raw.as_array() {
        if array.len() > MAX_LIST_ENTRIES {
            return Ok(Some(RawValue::Other));
        }
        let mut list = Vec::with_capacity(array.len());
        for index in 0..array.len() {
            let entry: JsValue = array.get(index).map_err(js_err)?;
            // A nullish entry is a hole, which Luau cannot hold in a list.
            let Some(entry) = raw_value_from_js(entry, blocks_left - 1)? else {
                return Ok(Some(RawValue::Other));
            };
            list.push(entry);
        }
        return Ok(Some(RawValue::List(list)));
    }
    let Some(obj) = raw.into_object() else {
        return Ok(Some(RawValue::Other));
    };
    // A symbol key is the JS twin of a Luau non-string key.
    if let Some(key) = obj.own_keys::<Atom>(Filter::new().symbol()).next() {
        key.map_err(js_err)?;
        return Ok(Some(RawValue::Other));
    }
    let mut block = RawBlock::default();
    for key in obj.own_keys::<String>(Filter::new().string()) {
        let key = key.map_err(js_err)?;
        let value: JsValue = obj.get(key.as_str()).map_err(js_err)?;
        if let Some(value) = raw_value_from_js(value, blocks_left - 1)? {
            block.fields.insert(key, value);
        }
    }
    // Enumerable, non-nullish prototype entries are what `for…in` and a
    // property read would see; built-in prototypes hold none.
    let mut proto = obj.get_prototype();
    for _ in 0..MAX_INHERITANCE_WALK {
        let Some(current) = proto else {
            break;
        };
        for key in current.own_keys::<String>(Filter::new().string().enum_only()) {
            let key = key.map_err(js_err)?;
            let value: JsValue = current.get(key.as_str()).map_err(js_err)?;
            if !value.is_null() && !value.is_undefined() {
                block.inherited.insert(key);
            }
        }
        proto = current.get_prototype();
    }
    block.inherits_unnamed = proto.is_some();
    Ok(Some(RawValue::Block(block)))
}

pub(super) fn has_own_string_key_js(
    obj: &Object<'_>,
    wanted: &str,
) -> Result<bool, DescriptorError> {
    obj.own_keys::<String>(Filter::new().string())
        .try_fold(false, |found, key| {
            Ok(found || key.map_err(js_err)? == wanted)
        })
}
