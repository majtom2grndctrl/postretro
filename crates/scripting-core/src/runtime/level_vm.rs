// A level script's VM, built one unit at a time: everything of it that is not the
// level's own, so that running the script only loads and calls it.
// See: context/lib/scripting.md §2 (Data context lifecycle)

use std::path::{Path, PathBuf};

use mlua::Lua;
use postretro_level_format::data_script::DataScriptSection;
use rquickjs::Context as JsContext;

use super::types::ScriptRuntime;
use crate::error::ScriptError;
use crate::luau::LuaStateBuild;
use crate::quickjs::{PRELUDE_UNITS, QuickJsSubsystem, evaluate_prelude_unit};

/// One level's VM, in the language of its script: primitives, prelude, sandbox
/// and strict globals. It serves one run of one script, then drops.
///
/// Nothing in it is read from the mod's files, so an edit to a script while one
/// waits reaches the run as it would a fresh VM's.
pub struct LevelScriptVm {
    /// Where Luau's `require` looks.
    mod_root: PathBuf,
    build: VmBuild,
    /// What stopped the build. The script's run reports it.
    failed: Option<ScriptError>,
}

enum VmBuild {
    QuickJs(QuickJsVm),
    Luau(LuauVm),
}

/// A fresh context against the existing runtime: it shares the GC heap and the
/// memory limit with the long-lived one.
#[derive(Default)]
struct QuickJsVm {
    ctx: Option<JsContext>,
    /// Units of the prelude evaluated.
    evaluated: usize,
}

/// Built as the mod-init state is, so the deny-list, print redirect, prelude,
/// primitives, strict globals and mod-rooted `require` match it. It has no
/// archetype sink: data scripts don't drive it.
#[derive(Default)]
enum LuauVm {
    #[default]
    Unopened,
    Building(Box<LuaStateBuild>),
    Whole(Lua),
}

impl LevelScriptVm {
    /// The VM `script` runs in, with none of it built yet.
    pub fn for_script(script: &DataScriptSection, mod_root: &Path) -> Self {
        Self {
            mod_root: mod_root.to_path_buf(),
            build: match is_luau(script) {
                true => VmBuild::Luau(LuauVm::default()),
                false => VmBuild::QuickJs(QuickJsVm::default()),
            },
            failed: None,
        }
    }

    /// `script`, run with `mod_root`, could run in it.
    pub(super) fn serves(&self, script: &DataScriptSection, mod_root: &Path) -> bool {
        matches!(self.build, VmBuild::Luau(_)) == is_luau(script) && self.mod_root == mod_root
    }

    /// Nothing is left to build. A build that failed is over too.
    pub fn is_built(&self) -> bool {
        self.failed.is_some()
            || match &self.build {
                VmBuild::QuickJs(vm) => vm.ctx.is_some() && vm.evaluated == PRELUDE_UNITS,
                VmBuild::Luau(vm) => matches!(vm, LuauVm::Whole(_)),
            }
    }

    /// The finished context or state, or what stopped its build.
    pub(super) fn into_built(self) -> Result<BuiltVm, ScriptError> {
        if let Some(error) = self.failed {
            return Err(error);
        }
        match self.build {
            VmBuild::QuickJs(QuickJsVm { ctx: Some(ctx), .. }) => Ok(BuiltVm::QuickJs(ctx)),
            VmBuild::Luau(LuauVm::Whole(lua)) => Ok(BuiltVm::Luau(lua)),
            VmBuild::QuickJs(_) | VmBuild::Luau(_) => Err(ScriptError::InvalidArgument {
                reason: "the level script's VM is not built".to_string(),
            }),
        }
    }
}

pub(super) enum BuiltVm {
    QuickJs(JsContext),
    Luau(Lua),
}

/// Anything that isn't `.luau` runs through QuickJS, mirroring
/// `run_script_file`'s policy: prl-build emits `.js` from `.ts`, so the on-disk
/// extension is the only signal available at runtime.
fn is_luau(script: &DataScriptSection) -> bool {
    Path::new(&script.source_path)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("luau"))
}

impl ScriptRuntime {
    /// Build one unit of `vm`: a caller may look at a clock before the next. Does
    /// nothing once it is built.
    pub fn build_level_vm_unit(&self, vm: &mut LevelScriptVm) {
        if vm.is_built() {
            return;
        }
        self.level_vm_units.set(self.level_vm_units.get() + 1);
        let built = match &mut vm.build {
            VmBuild::QuickJs(build) => build.build_unit(&self.quickjs),
            VmBuild::Luau(build) => build.build_unit(self.luau.primitives(), &vm.mod_root),
        };
        vm.failed = built.err();
    }

    /// How many units of level VMs this runtime has built.
    pub fn level_vm_units_built(&self) -> u64 {
        self.level_vm_units.get()
    }
}

impl QuickJsVm {
    fn build_unit(&mut self, subsystem: &QuickJsSubsystem) -> Result<(), ScriptError> {
        let Some(ctx) = &self.ctx else {
            let ctx =
                JsContext::full(subsystem.runtime()).map_err(|e| ScriptError::InvalidArgument {
                    reason: format!("failed to create data context: {e}"),
                })?;
            ctx.with(|ctx| {
                subsystem.primitives().iter().try_for_each(|primitive| {
                    (primitive.quickjs_installer)(&ctx).map_err(|e| ScriptError::InvalidArgument {
                        reason: format!("failed to install primitive `{}`: {e}", primitive.name),
                    })
                })
            })?;
            self.ctx = Some(ctx);
            return Ok(());
        };
        ctx.with(|ctx| evaluate_prelude_unit(&ctx, self.evaluated))?;
        self.evaluated += 1;
        Ok(())
    }
}

impl LuauVm {
    fn build_unit(
        &mut self,
        primitives: &[crate::primitives_registry::ScriptPrimitive],
        mod_root: &Path,
    ) -> Result<(), ScriptError> {
        *self = match std::mem::take(self) {
            Self::Unopened => {
                let state = LuaStateBuild::open(primitives, None, Some(mod_root), None)?;
                Self::Building(Box::new(state))
            }
            Self::Building(state) if state.prelude_is_whole() => {
                Self::Whole(state.freeze(|_| Ok(()))?)
            }
            Self::Building(mut state) => {
                state.evaluate_prelude_unit()?;
                Self::Building(state)
            }
            Self::Whole(lua) => Self::Whole(lua),
        };
        Ok(())
    }
}

#[cfg(test)]
#[path = "level_vm_tests.rs"]
mod tests;
