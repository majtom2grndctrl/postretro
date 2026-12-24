// Reads one Luau value into the raw tree a strict block validator judges.
// See: context/lib/scripting.md §1 (parser twins)

use super::super::*;
use std::collections::BTreeMap;

/// Read `parent`'s raw `key` entry for a strict validator, the twin of the JS
/// `own_field_from_js`. One that `parent` reaches through `__index` is
/// rejected through `inherited` rather than read.
pub(super) fn own_field_from_lua(
    parent: &Table,
    key: &str,
    depth: u8,
    inherited: impl FnOnce() -> DescriptorError,
) -> Result<Option<RawValue>, DescriptorError> {
    let raw: LuaValue = parent.raw_get(key).map_err(lua_err)?;
    if raw.is_nil() {
        if !parent.get::<LuaValue>(key).map_err(lua_err)?.is_nil() {
            return Err(inherited());
        }
        return Ok(None);
    }
    raw_value_from_lua(raw, depth)
}

/// Read `parent`'s `key`, own or through `__index`, for a strict validator.
pub(super) fn field_from_lua(
    parent: &Table,
    key: &str,
    depth: u8,
) -> Result<Option<RawValue>, DescriptorError> {
    raw_value_from_lua(parent.get(key).map_err(lua_err)?, depth)
}

/// Classify one value, the twin of the JS `raw_value_from_js`. `blocks_left`
/// counts the blocks and lists that may still nest here; a table past it is not
/// read.
pub(super) fn raw_value_from_lua(
    raw: LuaValue,
    blocks_left: u8,
) -> Result<Option<RawValue>, DescriptorError> {
    let table = match raw {
        LuaValue::Nil => return Ok(None),
        LuaValue::Integer(value) => return Ok(Some(RawValue::Number(value as f64))),
        LuaValue::Number(value) => return Ok(Some(RawValue::Number(value))),
        LuaValue::Boolean(value) => return Ok(Some(RawValue::Bool(value))),
        LuaValue::Table(table) if blocks_left > 0 => table,
        _ => return Ok(Some(RawValue::Other)),
    };
    let mut block = RawBlock::default();
    let mut list = BTreeMap::new();
    for pair in table.pairs::<LuaValue, LuaValue>() {
        let (key, value) = pair.map_err(lua_err)?;
        let Some(value) = raw_value_from_lua(value, blocks_left - 1)? else {
            continue;
        };
        match key {
            LuaValue::String(key) => {
                let key = key.to_str().map_err(lua_err)?.to_string();
                block.fields.insert(key, value);
            }
            LuaValue::Integer(index) => {
                list.insert(index, value);
            }
            _ => return Ok(Some(RawValue::Other)),
        }
    }
    if let (Some((&first, _)), Some((&last, _))) = (list.first_key_value(), list.last_key_value()) {
        // Keys are distinct, so 1 to n with n entries leaves no hole.
        let whole = first == 1 && usize::try_from(last) == Ok(list.len());
        if !whole || !block.fields.is_empty() || list.len() > MAX_LIST_ENTRIES {
            return Ok(Some(RawValue::Other));
        }
        return Ok(Some(RawValue::List(list.into_values().collect())));
    }
    // Walk the `__index` tables a read would fall through to. A function or
    // any other `__index` hides what it supplies, so it cannot be named.
    let mut current = table;
    let mut walked = 0;
    loop {
        let Some(metatable) = current.metatable() else {
            break;
        };
        match metatable.raw_get::<LuaValue>("__index").map_err(lua_err)? {
            LuaValue::Nil => break,
            LuaValue::Table(index) if walked < MAX_INHERITANCE_WALK => {
                for pair in index.pairs::<LuaValue, LuaValue>() {
                    match pair.map_err(lua_err)?.0 {
                        LuaValue::String(key) => {
                            block
                                .inherited
                                .insert(key.to_str().map_err(lua_err)?.to_string());
                        }
                        _ => block.inherits_unnamed = true,
                    }
                }
                current = index;
                walked += 1;
            }
            _ => {
                block.inherits_unnamed = true;
                break;
            }
        }
    }
    Ok(Some(RawValue::Block(block)))
}
