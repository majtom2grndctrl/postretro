//! The Luau SDK prelude's evaluation, one unit a call: each SDK module, then
//! each `require` module built from them.
//! See: context/lib/scripting.md §7 (SDK Library)

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use mlua::chunk::{ChunkMode, Compiler};
use mlua::{Lua, LuaSerdeExt as _, Table, Value};

use super::*;

/// One unit: an SDK module, with the bridges it needs and the globals it gives,
/// or a virtual module.
#[derive(Clone, Copy)]
enum Unit {
    /// Captures the engine's state references.
    GameState,
    Glow,
    /// A member-handle wrapper, for `map_entities.luau` to capture.
    MemberWrapper(usize),
    MapEntities,
    Gravity,
    Keyframes,
    /// Shared by the data, activation and UI-reaction builders.
    ExpressionRefs,
    DataScriptPart(usize),
    DataScript,
    Activation,
    UiReactions,
    UiTheme,
    UiWidgets,
    UiLayout,
    Runtime,
    Brain,
    /// A module only `require` serves, by path and source.
    ForRequire(&'static str, &'static str),
    /// A module `require` serves, by name, from the tables evaluated.
    Register(&'static str),
}

const UI_MODULE: &str = "postretro/ui";
const AUDIO_MODULE: &str = "postretro/audio";
const COMBAT_MODULE: &str = "postretro/combat";
const SKY_MODULE: &str = "postretro/sky";
const ROOT_MODULE: &str = "postretro";

/// The units, in order. A module that captures a bridge comes after the unit that
/// sets it. The virtual modules come last, in a state that has them.
fn units(with_virtual_modules: bool) -> Vec<Unit> {
    use Unit::*;
    let mut units = vec![GameState, Glow];
    units.extend((0..MEMBER_WRAPPER_SOURCES.len()).map(MemberWrapper));
    units.extend([MapEntities, Gravity, Keyframes, ExpressionRefs]);
    units.extend((0..DATA_SCRIPT_PART_SOURCES.len()).map(DataScriptPart));
    units.extend([
        DataScript,
        Activation,
        UiReactions,
        UiTheme,
        UiWidgets,
        UiLayout,
        ForRequire("ui/tree.luau", UI_TREE_LUAU_SRC),
        ForRequire("ui/presentation.luau", UI_PRESENTATION_LUAU_SRC),
        ForRequire("ui/state.luau", UI_STATE_LUAU_SRC),
        ForRequire("audio.luau", AUDIO_LUAU_SRC),
        ForRequire("sky.luau", SKY_LUAU_SRC),
        ForRequire("combat.luau", COMBAT_LUAU_SRC),
        Runtime,
        Brain,
    ]);
    if with_virtual_modules {
        units.extend(
            [
                UI_MODULE,
                AUDIO_MODULE,
                COMBAT_MODULE,
                SKY_MODULE,
                ROOT_MODULE,
            ]
            .map(Register),
        );
    }
    units
}

/// The SDK prelude part-way through its evaluation in one state.
///
/// It goes after the primitives, which the member and gravity modules call, and
/// before `sandbox(true)`, which freezes `_G`. Every temporary bridge it sets it
/// also clears, so author code sees none. The sources carry type annotations
/// declared in `postretro.d.luau` for luau-lsp; the runtime never loads that file.
pub(crate) struct LuauPrelude {
    units: std::vec::IntoIter<Unit>,
    virtual_modules: Option<LuauVirtualModuleRegistry>,
    /// What each module returned, by its path under `sdk/lib`.
    sdk: BTreeMap<&'static str, Table>,
}

impl LuauPrelude {
    pub(crate) fn new(virtual_modules: Option<LuauVirtualModuleRegistry>) -> Self {
        Self {
            units: units(virtual_modules.is_some()).into_iter(),
            virtual_modules,
            sdk: BTreeMap::new(),
        }
    }

    pub(crate) fn is_whole(&self) -> bool {
        self.units.len() == 0
    }

    /// Evaluate the next unit in `lua`, which every call names alike. Does nothing
    /// once whole.
    pub(crate) fn evaluate_unit(&mut self, lua: &Lua) -> Result<(), ScriptError> {
        let Some(unit) = self.units.next() else {
            return Ok(());
        };
        let globals = &lua.globals();
        match unit {
            Unit::GameState => {
                crate::game_state_refs::install_luau_bridge(lua)?;
                self.evaluate(lua, "game_state.luau", GAME_STATE_LUAU_SRC)?;
                self.lift(globals, "game_state.luau", GAME_STATE_FIELDS)
            }
            Unit::Glow => {
                let shapes = eval_sdk_table(lua, "util/glow_shapes.luau", GLOW_SHAPES_LUAU_SRC)?;
                set_global(globals, GLOW_SHAPES_GLOBAL, shapes)?;
                let glow = self.evaluate(lua, "glow.luau", GLOW_LUAU_SRC)?;
                set_global(globals, "glow", glow)
            }
            Unit::MemberWrapper(index) => {
                let (wrapper, source, path) = MEMBER_WRAPPER_SOURCES[index];
                let module = eval_sdk_table(lua, path, source)?;
                lift_fields(globals, &module, &[wrapper], path)
            }
            Unit::MapEntities => {
                set_global(globals, GLOW_SHAPES_GLOBAL, Value::Nil)?;
                self.evaluate(lua, "map_entities.luau", MAP_ENTITIES_LUAU_SRC)?;
                self.lift(globals, "map_entities.luau", MAP_ENTITIES_FIELDS)?;
                // The captured upvalues keep working.
                for (wrapper, _, _) in MEMBER_WRAPPER_SOURCES {
                    set_global(globals, wrapper, Value::Nil)?;
                }
                Ok(())
            }
            Unit::Gravity => {
                self.evaluate(lua, "gravity.luau", GRAVITY_LUAU_SRC)?;
                self.lift(globals, "gravity.luau", GRAVITY_FIELDS)
            }
            Unit::Keyframes => {
                self.evaluate(lua, "util/keyframes.luau", KEYFRAMES_LUAU_SRC)?;
                self.lift(globals, "util/keyframes.luau", KEYFRAMES_LUAU_FIELDS)
            }
            Unit::ExpressionRefs => {
                let refs =
                    eval_sdk_table(lua, "util/expression_refs.luau", EXPRESSION_REFS_LUAU_SRC)?;
                set_global(globals, EXPRESSION_REFS_GLOBAL, refs)?;
                // Lets pure builders tell empty descriptor arrays from empty maps
                // when the result crosses through serde.
                set_global(globals, ARRAY_METATABLE_GLOBAL, lua.array_metatable())?;
                open_data_script_parts(lua)
            }
            Unit::DataScriptPart(index) => evaluate_data_script_part(lua, index),
            Unit::DataScript => {
                let sdk = evaluate_data_script_main(lua)?;
                self.sdk.insert("data_script.luau", sdk);
                set_global(globals, ARRAY_METATABLE_GLOBAL, Value::Nil)?;
                self.lift(globals, "data_script.luau", DATA_SCRIPT_FIELDS)
            }
            Unit::Activation => {
                let activation = self.evaluate(lua, "activation.luau", ACTIVATION_LUAU_SRC)?;
                set_global(globals, "activation", activation)
            }
            Unit::UiReactions => {
                self.evaluate(lua, "ui/reactions.luau", UI_REACTIONS_LUAU_SRC)?;
                Ok(())
            }
            Unit::UiTheme => {
                let theme = self.evaluate(lua, "ui/theme.luau", UI_THEME_LUAU_SRC)?;
                // Widgets and layouts capture the validators, so author code cannot
                // forge a token record by its shape.
                for (field, bridge) in THEME_BRIDGES {
                    let validator: Value =
                        theme
                            .get(*field)
                            .map_err(|e| ScriptError::InvalidArgument {
                                reason: format!("ui/theme.luau missing internal `{field}`: {e}"),
                            })?;
                    set_global(globals, bridge, validator)?;
                }
                Ok(())
            }
            Unit::UiWidgets => {
                self.evaluate(lua, "ui/widgets.luau", UI_WIDGETS_LUAU_SRC)?;
                Ok(())
            }
            Unit::UiLayout => {
                self.evaluate(lua, "ui/layout.luau", UI_LAYOUT_LUAU_SRC)?;
                for (_, bridge) in THEME_BRIDGES {
                    set_global(globals, bridge, Value::Nil)?;
                }
                set_global(globals, EXPRESSION_REFS_GLOBAL, Value::Nil)
            }
            Unit::ForRequire(path, source) => {
                self.evaluate(lua, path, source)?;
                Ok(())
            }
            Unit::Runtime => {
                let runtime = self.evaluate(lua, "runtime.luau", RUNTIME_LUAU_SRC)?;
                set_global(globals, "runtime", runtime)
            }
            Unit::Brain => {
                self.evaluate(lua, "brain.luau", BRAIN_LUAU_SRC)?;
                self.lift(globals, "brain.luau", BRAIN_LUAU_FIELDS)
            }
            Unit::Register(name) => self.register(lua, name),
        }
    }

    fn evaluate(
        &mut self,
        lua: &Lua,
        path: &'static str,
        source: &'static str,
    ) -> Result<Table, ScriptError> {
        let table = eval_sdk_table(lua, path, source)?;
        self.sdk.insert(path, table.clone());
        Ok(table)
    }

    fn table(&self, path: &str) -> Result<&Table, ScriptError> {
        self.sdk
            .get(path)
            .ok_or_else(|| ScriptError::InvalidArgument {
                reason: format!("SDK prelude module `{path}` has not evaluated"),
            })
    }

    fn lift(&self, globals: &Table, path: &str, fields: &[&str]) -> Result<(), ScriptError> {
        lift_fields(globals, self.table(path)?, fields, path)
    }

    fn register(&self, lua: &Lua, name: &'static str) -> Result<(), ScriptError> {
        let Some(virtual_modules) = &self.virtual_modules else {
            return Ok(());
        };
        let module = lua
            .create_table()
            .map_err(|e| ScriptError::InvalidArgument {
                reason: format!("failed to allocate `{name}` virtual module inventory: {e}"),
            })?;
        let inventory: &[(&str, &[&str])] = match name {
            UI_MODULE => UI_MODULE_INVENTORY,
            AUDIO_MODULE => &[("audio.luau", AUDIO_FIELDS)],
            COMBAT_MODULE => &[("combat.luau", POSTRETRO_COMBAT_MODULE_EXPORTS)],
            SKY_MODULE => &[("sky.luau", POSTRETRO_SKY_MODULE_EXPORTS)],
            _ => ROOT_MODULE_INVENTORY,
        };
        for (path, fields) in inventory {
            copy_fields_to_table(&module, self.table(path)?, fields, path)?;
        }
        if name != ROOT_MODULE {
            return virtual_modules.register_from_table(lua, name, module);
        }
        for (export, path) in [("runtime", "runtime.luau"), ("glow", "glow.luau")] {
            set_global(&module, export, self.table(path)?.clone())?;
        }
        virtual_modules.register_from_table(lua, name, module)?;
        // Fluent refs use table identity. Keep this already-frozen namespace as
        // the same singleton as the bare global, rather than the registry's deep
        // copy, so `Postretro.activation.charge` lowers even without a method call.
        let module = virtual_modules
            .get(name)
            .ok_or_else(|| ScriptError::InvalidArgument {
                reason: format!("registered `{name}` virtual module is missing"),
            })?;
        module.set_readonly(false);
        let result = module.set("activation", self.table("activation.luau")?);
        module.set_readonly(true);
        result.map_err(|e| ScriptError::InvalidArgument {
            reason: format!("failed to set `{name}.activation` singleton export: {e}"),
        })
    }
}

/// `ui/theme.luau`'s internal validators, and the bridge each crosses by.
const THEME_BRIDGES: &[(&str, &str)] = &[
    ("__unwrapThemeToken", "__postretroUnwrapThemeToken"),
    ("__readTextShadowProp", "__postretroReadTextShadowProp"),
];

const UI_MODULE_INVENTORY: &[(&str, &[&str])] = &[
    ("ui/widgets.luau", UI_WIDGETS_FIELDS),
    ("ui/layout.luau", UI_LAYOUT_FIELDS),
    ("ui/tree.luau", UI_TREE_FIELDS),
    ("ui/presentation.luau", UI_PRESENTATION_FIELDS),
    ("data_script.luau", UI_DATA_SCRIPT_FIELDS),
    ("ui/state.luau", UI_STATE_MODULE_FIELDS),
    ("ui/reactions.luau", UI_REACTIONS_FIELDS),
    ("game_state.luau", GAME_STATE_FIELDS),
    ("ui/theme.luau", UI_THEME_FIELDS),
];

/// `runtime`, `glow` and `activation` join it whole.
const ROOT_MODULE_INVENTORY: &[(&str, &[&str])] = &[
    ("map_entities.luau", MAP_ENTITIES_FIELDS),
    ("gravity.luau", GRAVITY_FIELDS),
    ("game_state.luau", GAME_STATE_FIELDS),
    ("brain.luau", BRAIN_LUAU_FIELDS),
    ("util/keyframes.luau", KEYFRAMES_LUAU_FIELDS),
    ("data_script.luau", DATA_SCRIPT_FIELDS),
];

/// Evaluate the Luau SDK prelude in `lua`, whole.
pub fn evaluate_prelude(
    lua: &Lua,
    virtual_modules: Option<&LuauVirtualModuleRegistry>,
) -> Result<(), ScriptError> {
    let mut prelude = LuauPrelude::new(virtual_modules.cloned());
    while !prelude.is_whole() {
        prelude.evaluate_unit(lua)?;
    }
    Ok(())
}

/// Evaluate `data_script.luau` and its part chunks alone, returning the merged
/// builder table. The caller owns any other temporary bridges the module
/// captures (`__postretroExpressionRefs`, `__postretroArrayMetatable`).
#[cfg(test)]
pub(crate) fn evaluate_data_script_sdk(lua: &Lua) -> Result<Table, ScriptError> {
    open_data_script_parts(lua)?;
    for index in 0..DATA_SCRIPT_PART_SOURCES.len() {
        evaluate_data_script_part(lua, index)?;
    }
    evaluate_data_script_main(lua)
}

fn open_data_script_parts(lua: &Lua) -> Result<(), ScriptError> {
    let parts = lua
        .create_table()
        .map_err(|e| ScriptError::InvalidArgument {
            reason: format!("failed to allocate data-script part bridge: {e}"),
        })?;
    set_global(&lua.globals(), DATA_SCRIPT_PARTS_GLOBAL, parts)
}

fn evaluate_data_script_part(lua: &Lua, index: usize) -> Result<(), ScriptError> {
    let (key, source, path) = DATA_SCRIPT_PART_SOURCES[index];
    let part = eval_sdk_table(lua, path, source)?;
    let parts: Result<Table, _> = lua.globals().get(DATA_SCRIPT_PARTS_GLOBAL);
    parts
        .and_then(|parts| parts.set(key, part))
        .map_err(|e| ScriptError::InvalidArgument {
            reason: format!("failed to publish data-script part `{path}`: {e}"),
        })
}

fn evaluate_data_script_main(lua: &Lua) -> Result<Table, ScriptError> {
    let sdk = eval_sdk_table(lua, "data_script.luau", DATA_SCRIPT_LUAU_SRC)?;
    set_global(&lua.globals(), DATA_SCRIPT_PARTS_GLOBAL, Value::Nil)?;
    Ok(sdk)
}

/// Evaluate one SDK library chunk that returns a table.
fn eval_sdk_table(
    lua: &Lua,
    path: &'static str,
    source: &'static str,
) -> Result<Table, ScriptError> {
    bytecode(path, source)
        .and_then(|bytecode| {
            lua.load(&bytecode[..])
                .set_name(format!("postretro/sdk/{path}"))
                .set_mode(ChunkMode::Binary)
                .eval()
        })
        .map_err(|e| ScriptError::ScriptThrew {
            msg: format!("failed to evaluate SDK prelude `{path}`: {e}"),
            source_name: format!("sdk/lib/{path}"),
        })
}

/// An SDK module's bytecode. Each compiles once a process, for the first state
/// that evaluates it, and compiling is most of what a state costs.
fn bytecode(path: &'static str, source: &'static str) -> mlua::Result<Arc<[u8]>> {
    static COMPILED: Mutex<BTreeMap<&'static str, Arc<[u8]>>> = Mutex::new(BTreeMap::new());
    let mut compiled = COMPILED.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(bytecode) = compiled.get(path) {
        return Ok(Arc::clone(bytecode));
    }
    let bytecode: Arc<[u8]> = Compiler::new().compile(source)?.into();
    compiled.insert(path, Arc::clone(&bytecode));
    Ok(bytecode)
}

fn set_global(globals: &Table, name: &str, value: impl mlua::IntoLua) -> Result<(), ScriptError> {
    globals
        .set(name, value)
        .map_err(|e| ScriptError::InvalidArgument {
            reason: format!("failed to set global `{name}`: {e}"),
        })
}

/// Promote `fields` of an evaluated SDK table to bare globals.
fn lift_fields(
    globals: &Table,
    source: &Table,
    fields: &[&str],
    source_name: &str,
) -> Result<(), ScriptError> {
    for field in fields {
        let value: Value = source
            .get(*field)
            .map_err(|e| ScriptError::InvalidArgument {
                reason: format!("{source_name} missing `{field}`: {e}"),
            })?;
        set_global(globals, field, value)?;
    }
    Ok(())
}

fn copy_fields_to_table(
    target: &Table,
    source: &Table,
    fields: &[&str],
    source_name: &str,
) -> Result<(), ScriptError> {
    for field in fields {
        let value: Value = source
            .get(*field)
            .map_err(|e| ScriptError::InvalidArgument {
                reason: format!("{source_name} missing virtual module export `{field}`: {e}"),
            })?;
        target
            .set(*field, value)
            .map_err(|e| ScriptError::InvalidArgument {
                reason: format!("failed to set virtual module export `{field}`: {e}"),
            })?;
    }
    Ok(())
}
