// Luau virtual module registry: engine-owned modules resolved before mod files.
// See: context/lib/scripting.md

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use mlua::{Lua, Table, Value};

use super::error::ScriptError;

const MAX_VIRTUAL_MODULE_COPY_DEPTH: usize = 32;

/// VM-local registry for engine-owned Luau modules resolved before mod files.
///
/// Modules are stored as Lua table handles tied to the state that created this
/// registry. Registering from an export table deep-copies table values before
/// marking the owned copy read-only, so freezing a virtual module never mutates
/// the bare globals or SDK return tables it was built from. Aliases and cycles
/// are preserved in the copy, and metatables are copied and kept, so SDK fluent
/// leaves retain their methods.
#[derive(Clone, Debug, Default)]
pub struct LuauVirtualModuleRegistry {
    modules: Rc<RefCell<BTreeMap<String, Table>>>,
}

impl LuauVirtualModuleRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_from_table(
        &self,
        lua: &Lua,
        name: &str,
        exports: Table,
    ) -> Result<(), ScriptError> {
        if name.is_empty() {
            return Err(ScriptError::InvalidArgument {
                reason: "virtual Luau module name must not be empty".to_string(),
            });
        }

        let module = copy_owned_table(lua, exports, 0, &mut HashMap::new())?;
        let mut modules = self.modules.borrow_mut();
        if modules.contains_key(name) {
            return Err(ScriptError::InvalidArgument {
                reason: format!("virtual Luau module `{name}` is already registered"),
            });
        }
        modules.insert(name.to_string(), module);
        Ok(())
    }

    pub fn get(&self, name: &str) -> Option<Table> {
        self.modules.borrow().get(name).cloned()
    }
}

fn copy_owned_value(
    lua: &Lua,
    value: Value,
    depth: usize,
    copies: &mut HashMap<usize, Table>,
) -> Result<Value, ScriptError> {
    match value {
        Value::Table(table) => copy_owned_table(lua, table, depth + 1, copies).map(Value::Table),
        other => Ok(other),
    }
}

fn copy_owned_table(
    lua: &Lua,
    source: Table,
    depth: usize,
    copies: &mut HashMap<usize, Table>,
) -> Result<Table, ScriptError> {
    let identity = source.to_pointer() as usize;
    if let Some(copy) = copies.get(&identity) {
        return Ok(copy.clone());
    }
    if depth > MAX_VIRTUAL_MODULE_COPY_DEPTH {
        return Err(ScriptError::InvalidArgument {
            reason: format!(
                "virtual Luau module table nesting exceeds {MAX_VIRTUAL_MODULE_COPY_DEPTH} levels"
            ),
        });
    }

    let table = lua
        .create_table()
        .map_err(|e| invalid_argument("failed to allocate virtual Luau module table", e))?;
    // SDK fluent leaves carry methods on self-indexing metatables. Preserve
    // aliases/cycles while owning the copy, so module freezing neither drops
    // these methods nor exposes a mutable SDK-global metatable.
    copies.insert(identity, table.clone());
    for pair in source.pairs::<Value, Value>() {
        let (key, value) =
            pair.map_err(|e| invalid_argument("failed to read virtual Luau module export", e))?;
        let key = copy_owned_value(lua, key, depth, copies)?;
        let value = copy_owned_value(lua, value, depth, copies)?;
        table
            .set(key, value)
            .map_err(|e| invalid_argument("failed to set virtual Luau module export", e))?;
    }
    if let Some(metatable) = source.metatable() {
        let owned = copy_owned_table(lua, metatable, depth + 1, copies)?;
        table.set_metatable(Some(owned)).map_err(|error| {
            invalid_argument("failed to retain virtual Luau module metatable", error)
        })?;
    }
    table.set_readonly(true);
    Ok(table)
}

fn invalid_argument(action: &str, error: mlua::Error) -> ScriptError {
    ScriptError::InvalidArgument {
        reason: format!("{action}: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn virtual_module_copy_retains_fluent_metatables_aliases_and_owned_readonly_cycles() {
        let lua = Lua::new();
        let (exports, methods): (Table, Table) = lua
            .load(
                r#"
            local methods = {}
            methods.__index = methods
            function methods:read() return self.value end
            local leaf = setmetatable({ value = 7 }, methods)
            return { one = leaf, two = leaf }, methods
        "#,
            )
            .eval()
            .unwrap();
        let registry = LuauVirtualModuleRegistry::new();
        registry
            .register_from_table(&lua, "fluent", exports)
            .unwrap();
        lua.globals()
            .set("owned", registry.get("fluent").unwrap())
            .unwrap();
        let (value, alias, mutable): (u32, bool, bool) = lua
            .load(
                r#"
            return owned.one:read(), owned.one == owned.two, pcall(function()
                getmetatable(owned.one).read = nil
            end)
        "#,
            )
            .eval()
            .unwrap();
        assert_eq!(value, 7);
        assert!(alias);
        assert!(!mutable);
        methods
            .set("stillMutable", true)
            .expect("source metatable is not frozen");
    }
}
