// Luau drain for the manifest's optional `input` block. Classifies raw Luau
// values; the shared resolver owns every rule and warning.
// See: context/lib/scripting.md §1 · context/lib/input.md §2

use super::super::input_block::{
    AuthoredValue, MAX_AUTHORED_LIST_LEN, MAX_INPUT_CONTAINER_DEPTH, ValueBudget, classify_bounded,
    resolve_authored_input_block,
};
use super::super::*;

/// Luau twin of [`drain_input_block_js`]. `input.commands` is a sequence, so
/// its entries keep authored order as they do in QuickJS.
pub fn drain_input_block_lua(
    table: &Table,
    scope: &str,
) -> Result<Option<ModInputBlock>, DescriptorError> {
    let raw: LuaValue = table.get("input").map_err(lua_err)?;
    let value = classify_bounded(scope, "input", |budget| authored_value_lua(raw, 0, budget))?;
    Ok(resolve_authored_input_block(scope, value))
}

/// Classify one Luau value, spending `budget` on it and everything inside it.
pub(crate) fn authored_value_lua(
    value: LuaValue,
    depth: usize,
    budget: &mut ValueBudget,
) -> Result<AuthoredValue, DescriptorError> {
    if !budget.spend() {
        return Ok(AuthoredValue::Other);
    }
    Ok(match value {
        LuaValue::Nil => AuthoredValue::Absent,
        LuaValue::Boolean(flag) => AuthoredValue::Bool(flag),
        LuaValue::Integer(number) => AuthoredValue::Number(number as f64),
        LuaValue::Number(number) => AuthoredValue::Number(number),
        LuaValue::String(string) => match string.to_str() {
            Ok(string) => AuthoredValue::String(string.to_string()),
            Err(_) => AuthoredValue::Other,
        },
        LuaValue::Table(table) if depth <= MAX_INPUT_CONTAINER_DEPTH => {
            authored_table_lua(table, depth, budget)?
        }
        _ => AuthoredValue::Other,
    })
}

/// Classify a table: no keys is [`AuthoredValue::EmptyTable`], all string keys
/// an object sorted by key (Luau tables carry no key order), and all positive
/// integer keys a list counted from 1, where a key missing below the largest is
/// a hole. Mixed keys, any other key, or an index past
/// [`MAX_AUTHORED_LIST_LEN`] is [`AuthoredValue::Other`].
fn authored_table_lua(
    table: Table,
    depth: usize,
    budget: &mut ValueBudget,
) -> Result<AuthoredValue, DescriptorError> {
    let mut keyed = Vec::new();
    let mut indexed = Vec::new();
    for pair in table.pairs::<LuaValue, LuaValue>() {
        if budget.exhausted() {
            return Ok(AuthoredValue::Other);
        }
        let (key, value) = pair.map_err(lua_err)?;
        match key {
            LuaValue::String(key) => {
                let Ok(key) = key.to_str() else {
                    return Ok(AuthoredValue::Other);
                };
                keyed.push((
                    key.to_string(),
                    authored_value_lua(value, depth + 1, budget)?,
                ));
            }
            // Checked before the value is classified, so a huge index costs
            // nothing and the list below is never sized past the cap.
            LuaValue::Integer(index) if (1..=MAX_AUTHORED_LIST_LEN as i64).contains(&index) => {
                indexed.push((
                    index as usize,
                    authored_value_lua(value, depth + 1, budget)?,
                ));
            }
            _ => return Ok(AuthoredValue::Other),
        }
    }
    Ok(match (keyed.is_empty(), indexed.is_empty()) {
        (true, true) => AuthoredValue::EmptyTable,
        (false, true) => {
            keyed.sort_by(|(a, _), (b, _)| a.cmp(b));
            AuthoredValue::Object(keyed)
        }
        (true, false) => {
            let len = indexed.iter().map(|(index, _)| *index).max().unwrap_or(0);
            // Each hole costs what a QuickJS hole does, since it takes a slot
            // all the same; charged before the list is allocated.
            if !budget.spend_many(len - indexed.len()) {
                return Ok(AuthoredValue::Other);
            }
            let mut items = vec![AuthoredValue::Absent; len];
            for (index, item) in indexed {
                items[index - 1] = item;
            }
            AuthoredValue::Array(items)
        }
        (false, false) => AuthoredValue::Other,
    })
}
