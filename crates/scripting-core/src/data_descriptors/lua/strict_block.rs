// Reads one Luau value into the raw tree a strict block validator judges.
// See: context/lib/scripting.md §1 (parser twins)

use super::super::*;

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
        LuaValue::String(text) => {
            return Ok(Some(
                text.to_str()
                    .map_or(RawValue::Other, |text| RawValue::Text(text.to_string())),
            ));
        }
        LuaValue::Table(table) if blocks_left > 0 => table,
        _ => return Ok(Some(RawValue::Other)),
    };
    if table.raw_len() > 0 {
        return list_from_lua(&table, blocks_left - 1).map(Some);
    }
    let mut block = RawBlock::default();
    for pair in table.pairs::<LuaValue, LuaValue>() {
        let (key, value) = pair.map_err(lua_err)?;
        // An array was read above; any other key but a string has no JS twin.
        let LuaValue::String(key) = key else {
            return Ok(Some(RawValue::Other));
        };
        let key = key.to_str().map_err(lua_err)?.to_string();
        if let Some(value) = raw_value_from_lua(value, blocks_left - 1)? {
            block.fields.insert(key, value);
        }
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

/// A table with array entries: a list when it holds nothing else.
fn list_from_lua(table: &Table, blocks_left: u8) -> Result<RawValue, DescriptorError> {
    let length = table.raw_len();
    if length > MAX_LIST_ENTRIES {
        return Ok(RawValue::Other);
    }
    for (index, pair) in table.pairs::<LuaValue, LuaValue>().enumerate() {
        pair.map_err(lua_err)?;
        // An entry past the length is a hole's far side or a named key.
        if index >= length {
            return Ok(RawValue::Other);
        }
    }
    let mut list = Vec::with_capacity(length);
    for index in 1..=length {
        let entry: LuaValue = table.raw_get(index).map_err(lua_err)?;
        let Some(entry) = raw_value_from_lua(entry, blocks_left)? else {
            return Ok(RawValue::Other);
        };
        list.push(entry);
    }
    Ok(RawValue::List(list))
}
