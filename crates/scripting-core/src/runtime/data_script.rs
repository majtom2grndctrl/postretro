// Per-level data-script execution: short-lived QuickJS/Luau contexts that
// produce a `LevelManifest`, plus the hot-reload health-range follow hook.
// See: context/lib/scripting.md §2 (Data context lifecycle)

use std::path::Path;

use postretro_level_format::data_script::DataScriptSection;
use rquickjs::{
    CatchResultExt, Context as JsContext, Function as JsFunction, Object as JsObject,
    Value as JsValue,
};

use crate::data_descriptors::LevelManifest;
use crate::error::ScriptError;
use crate::quickjs::run_script;
#[cfg(debug_assertions)]
use crate::refresh_plan::{DescriptorRefreshAction, DescriptorRefreshPlan};

use super::level_vm::{BuiltVm, LevelScriptVm};
use super::types::ScriptRuntime;

impl ScriptRuntime {
    /// Evaluate a level's data script in a short-lived VM context and return
    /// the resulting `LevelManifest`. Errors are logged and converted to an
    /// empty manifest — the level loads with an empty reaction registry
    /// (per-level reactions are absent) rather than failing. The engine-global
    /// entity-type registry, populated at mod-init from the mod manifest's
    /// `entities` field, is unaffected.
    ///
    /// `mod_root` is forwarded to the Luau VM so `require("./shared/loot")`
    /// inside data scripts resolves against the mod root, matching the
    /// mod-init VM's resolver wiring. For `.js` scripts, `mod_root` is not
    /// used — the QuickJS data context has no `require` resolver.
    ///
    /// The context is created and dropped within this call.
    /// See: context/lib/scripting.md §2 (Data context lifecycle)
    pub fn run_data_script(&self, section: &DataScriptSection, mod_root: &Path) -> LevelManifest {
        self.run_data_script_in(None, section, mod_root)
    }

    /// As [`Self::run_data_script`], in the VM built ahead for this level, after
    /// whatever its build still lacks. The VM drops with this call. One built for
    /// another language or mod root goes unused.
    pub fn run_data_script_in(
        &self,
        vm: Option<LevelScriptVm>,
        section: &DataScriptSection,
        mod_root: &Path,
    ) -> LevelManifest {
        // Map-member queries (`getMapEntities`) succeed only while this marker
        // is held; anywhere else they raise naming the call.
        let _level_data_context = crate::level_data_context::LevelDataContext::enter();
        let vm = vm.filter(|vm| vm.serves(section, mod_root));
        let vm = vm.unwrap_or_else(|| LevelScriptVm::for_script(section, mod_root));
        match self.run_level_script(vm, section) {
            Ok(manifest) => manifest,
            Err(err) => {
                log::warn!(
                    "[Scripting] data script failed for `{}`: {err}",
                    section.source_path,
                );
                LevelManifest::default()
            }
        }
    }

    pub(super) fn run_level_script(
        &self,
        mut vm: LevelScriptVm,
        section: &DataScriptSection,
    ) -> Result<LevelManifest, ScriptError> {
        let source_path = section.source_path.as_str();
        let source = std::str::from_utf8(&section.compiled_bytes).map_err(|e| {
            ScriptError::InvalidArgument {
                reason: format!("data script `{source_path}` is not valid UTF-8: {e}"),
            }
        })?;
        while !vm.is_built() {
            self.build_level_vm_unit(&mut vm);
        }
        match vm.into_built()? {
            BuiltVm::QuickJs(ctx) => run_in_quickjs(&ctx, source, source_path),
            BuiltVm::Luau(lua) => run_in_luau(&lua, source, source_path),
        }
    }
}

/// Re-attach the `player.health` slot range `[0, max]` after a descriptor
/// hot-reload, when (and only when) the refresh replaced the pawn's `Health`
/// component.
///
/// "The pawn" is the marked local player pawn, falling back to the first entity
/// carrying `PlayerMovement` for older fixtures/maps (entity_model.md).
/// The function inspects `plan` for a `Replace` action carrying a `Health`
/// component on that pawn's entity; if found, it reads the post-apply `max`
/// from the live component and re-sets the range unconditionally (idempotent —
/// no `max`-delta detection). A plan that did not touch the pawn's health (or a
/// world with no resolved pawn / no pawn health) leaves the range unchanged.
///
/// Factored as a standalone function taking only the pieces it needs — the
/// plan, a read-only registry, and a mutable slot table — so the range-follow
/// is unit-testable without the file watcher or a `ScriptCtx`.
#[cfg(debug_assertions)]
pub(super) fn follow_pawn_health_range_after_refresh(
    plan: &DescriptorRefreshPlan,
    descriptors: &[crate::data_descriptors::EntityTypeDescriptor],
    registry: &crate::registry::EntityRegistry,
    slot_table: &mut crate::slot_table::SlotTable,
) {
    use crate::components::health::pawn_with_health;
    use crate::registry::ComponentValue;
    use crate::slot_table::NumericRange;
    use postretro_entities::provenance::DescriptorProvenance;

    let Some((pawn, health)) = pawn_with_health(registry) else {
        // No pawn or no pawn health: nothing to follow. The slot retains its
        // current range and value (slot-staleness contract).
        return;
    };

    let pawn_health_replaced = plan.actions.iter().any(|action| {
        matches!(
            action,
            DescriptorRefreshAction::Replace {
                entity,
                component: ComponentValue::Health(_),
            } if *entity == pawn
        )
    });
    if !pawn_health_replaced {
        return;
    }

    let has_dynamic_max = registry
        .get_component::<DescriptorProvenance>(pawn)
        .ok()
        .and_then(|provenance| {
            descriptors
                .iter()
                .rfind(|d| d.canonical_name.as_deref() == Some(provenance.canonical_name.as_str()))
        })
        .or_else(|| descriptors.iter().rfind(|d| d.movement.is_some()))
        .and_then(|d| d.health.as_ref())
        .is_some_and(|h| h.max_expr.is_some());

    let max = if has_dynamic_max {
        f32::INFINITY
    } else {
        health.max
    };

    if let Err(err) =
        slot_table.set_engine_numeric_range("player.health", NumericRange { min: 0.0, max })
    {
        log::warn!("[Scripting] failed to follow player.health range on hot reload: {err}");
    }
}

fn run_in_quickjs(
    ctx: &JsContext,
    source: &str,
    source_path: &str,
) -> Result<LevelManifest, ScriptError> {
    let mut manifest_out: Result<LevelManifest, ScriptError> = Err(ScriptError::InvalidArgument {
        reason: "data script did not produce a manifest".to_string(),
    });

    ctx.with(|ctx| {
        if let Err(e) = run_script::<()>(&ctx, source, source_path) {
            manifest_out = Err(e);
            return;
        }

        let globals = ctx.globals();
        let func: JsFunction = match globals.get("setupLevel") {
            Ok(f) => f,
            Err(e) => {
                manifest_out = Err(ScriptError::InvalidArgument {
                    reason: format!("data script `{source_path}` did not export `setupLevel`: {e}"),
                });
                return;
            }
        };

        // Pass an empty object as the context argument — descriptor-API
        // builders read no fields from it today; the parameter is reserved
        // for forward-compat (see scripting.md §2).
        let arg = match JsObject::new(ctx.clone()) {
            Ok(o) => o,
            Err(e) => {
                manifest_out = Err(ScriptError::InvalidArgument {
                    reason: format!("failed to allocate ctx argument: {e}"),
                });
                return;
            }
        };

        let returned: JsValue = match func.call((arg,)).catch(&ctx) {
            Ok(v) => v,
            Err(caught) => {
                let msg = caught.to_string();
                log::error!(
                    target: "script/quickjs",
                    "data script `{source_path}` setupLevel threw: {msg}",
                );
                manifest_out = Err(ScriptError::ScriptThrew {
                    msg,
                    source_name: source_path.to_string(),
                });
                return;
            }
        };

        match LevelManifest::from_js_value(&ctx, returned) {
            Ok(m) => manifest_out = Ok(m),
            Err(e) => {
                manifest_out = Err(ScriptError::InvalidArgument {
                    reason: e.to_string(),
                });
            }
        }
    });

    manifest_out
}

fn run_in_luau(
    lua: &mlua::Lua,
    source: &str,
    source_path: &str,
) -> Result<LevelManifest, ScriptError> {
    // Mirror `LuauSubsystem::run_source`'s compile+load shape so traceback
    // formatting stays consistent.
    let bytecode =
        mlua::chunk::Compiler::new()
            .compile(source)
            .map_err(|e| ScriptError::ScriptThrew {
                msg: e.to_string(),
                source_name: source_path.to_string(),
            })?;
    lua.load(&bytecode)
        .set_name(source_path)
        .set_mode(mlua::chunk::ChunkMode::Binary)
        .exec()
        .map_err(|e| ScriptError::ScriptThrew {
            msg: e.to_string(),
            source_name: source_path.to_string(),
        })?;

    let func: mlua::Function =
        lua.globals()
            .get("setupLevel")
            .map_err(|e| ScriptError::InvalidArgument {
                reason: format!("data script `{source_path}` did not export `setupLevel`: {e}"),
            })?;

    let arg = lua
        .create_table()
        .map_err(|e| ScriptError::InvalidArgument {
            reason: format!("failed to allocate ctx argument: {e}"),
        })?;

    let returned: mlua::Value = func.call(arg).map_err(|e| ScriptError::ScriptThrew {
        msg: e.to_string(),
        source_name: source_path.to_string(),
    })?;

    LevelManifest::from_lua_value(returned).map_err(|e| ScriptError::InvalidArgument {
        reason: e.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives_registry::PrimitiveRegistry;
    use crate::runtime::ScriptRuntimeConfig;

    /// Load a level script on the stack the engine leaves it on Windows: 1 MiB,
    /// less up to half for the engine's own frames.
    fn load_on_windows_stack(source: &'static str) -> Result<LevelManifest, ScriptError> {
        std::thread::Builder::new()
            .stack_size(512 * 1024)
            .spawn(move || {
                let runtime = ScriptRuntime::new(
                    &PrimitiveRegistry::new(),
                    &ScriptRuntimeConfig::default(),
                    &crate::ctx::ScriptCtx::new(),
                )
                .expect("the script runtime initializes");
                let section = DataScriptSection {
                    compiled_bytes: source.as_bytes().to_vec(),
                    source_path: "scripts/recursive.js".to_string(),
                };
                let vm = LevelScriptVm::for_script(&section, Path::new(""));
                runtime.run_level_script(vm, &section)
            })
            .expect("start level loader test thread")
            .join()
            .expect("level loader returns after recursion")
    }

    // Regression: an infinitely recursive `setupLevel` overflowed the native stack.
    #[test]
    fn quickjs_level_load_reports_recursive_script_with_source_name() {
        let result = load_on_windows_stack("function setupLevel(ctx) { return setupLevel(ctx); }");
        let Err(ScriptError::ScriptThrew { msg, source_name }) = result else {
            panic!("expected a script exception from recursive setupLevel");
        };
        assert_eq!(source_name, "scripts/recursive.js");
        assert!(msg.contains("Maximum call stack size exceeded"), "{msg}");
    }

    #[test]
    fn quickjs_level_load_allows_ordinary_recursion() {
        let result = load_on_windows_stack(
            "function f(n) { return n ? f(n - 1) : { reactions: [] }; }
             function setupLevel() { return f(40); }",
        );
        if let Err(error) = result {
            panic!("40 nested calls should load: {error}");
        }
    }
}
