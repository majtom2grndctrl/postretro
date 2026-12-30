//! A development engine's own evaluation of a mod's sky module, for live
//! preview. Compiled out of a release engine, which evaluates no sky.
//!
//! The level compiler evaluates the same module through `scripts-build`
//! (`postretro_script_compiler::sky_document`). The two yield one document:
//! each pins the clock and random numbers with the same source and writes the
//! result out the same way. A TypeScript module is bundled by `scripts-build`
//! here too, so the engine links no TypeScript compiler.
//!
//! See: context/lib/scripting.md §2 (Sky declarations)

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use mlua::{Function as LuaFunction, Value as LuaValue};
use postretro_foundation::SCRIPT_STACK_LIMIT_BYTES;
use postretro_foundation::script_sandbox::{
    JS_DETERMINISM_PINS, LUAU_DETERMINISM_PINS, LUAU_JSON_ENCODE,
};
use postretro_sky::{SKY_DOCUMENT_VERSION, SkyDocument, sky_module};
use rquickjs::{CatchResultExt, Context as JsContext, Runtime as JsRuntime};

use crate::error::ScriptError;
use crate::luau::build_lua_state_then;
use crate::luau_require::LuauRequireTracker;
use crate::quickjs::{QuickJsConfig, evaluate_prelude};
use crate::watcher::{TsCompilerPath, run_ts_compiler_with_dependency_report};

/// One read of a mod's sky module.
#[derive(Debug)]
pub struct SkyModuleRead {
    /// What the level compiler reads from the same files.
    pub document: SkyDocument,
    /// The source files read: a change to one of them can change the document.
    pub dependencies: Vec<PathBuf>,
}

/// Evaluates the sky module at `mod_root` alone; `None` when the mod has none.
/// Fails when the module cannot be read or throws outside a layer function.
pub fn evaluate_sky_module(mod_root: &Path) -> Result<Option<SkyModuleRead>, ScriptError> {
    let compiler = TsCompilerPath::detect();
    evaluate_sky_module_with(mod_root, compiler.as_ref())
}

fn evaluate_sky_module_with(
    mod_root: &Path,
    compiler: Option<&TsCompilerPath>,
) -> Result<Option<SkyModuleRead>, ScriptError> {
    let Some(entry) = sky_module(mod_root).map_err(invalid)? else {
        return Ok(None);
    };
    let luau = entry.extension().is_some_and(|ext| ext == "luau");
    let (skies, dependencies) = if luau {
        evaluate_luau(&entry, mod_root)?
    } else {
        let compiler = compiler.ok_or_else(|| {
            invalid("cannot compile skies.ts: scripts-build not found".to_owned())
        })?;
        compiler.warn_if_stale();
        evaluate_quickjs(&entry, compiler)?
    };
    let text = format!("{{\"version\":{SKY_DOCUMENT_VERSION},\"skies\":{skies}}}");
    let document = SkyDocument::from_json(&text).map_err(invalid)?;
    Ok(Some(SkyModuleRead {
        document,
        dependencies,
    }))
}

fn invalid(reason: String) -> ScriptError {
    ScriptError::InvalidArgument { reason }
}

fn threw(entry: &Path, message: impl std::fmt::Display) -> ScriptError {
    ScriptError::ScriptThrew {
        msg: message.to_string(),
        source_name: entry.display().to_string(),
    }
}

/// The bundle `scripts-build` writes for `entry`, out of the mod's tree, and the
/// files it was made from.
fn bundle(entry: &Path, compiler: &TsCompilerPath) -> Result<(String, Vec<PathBuf>), ScriptError> {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let output = std::env::temp_dir().join(format!(
        "postretro-skies-{}-{sequence}.js",
        std::process::id()
    ));
    let read =
        run_ts_compiler_with_dependency_report(compiler, entry, &output).and_then(|report| {
            let source = std::fs::read_to_string(&output)
                .map_err(|error| format!("cannot read the bundle: {error}"))?;
            Ok((source, report.dependencies))
        });
    let _ = std::fs::remove_file(&output);
    read.map_err(|error| invalid(format!("failed to compile `{}`: {error}", entry.display())))
}

fn evaluate_quickjs(
    entry: &Path,
    compiler: &TsCompilerPath,
) -> Result<(String, Vec<PathBuf>), ScriptError> {
    let (source, dependencies) = bundle(entry, compiler)?;
    let runtime = JsRuntime::new().map_err(|error| invalid(error.to_string()))?;
    runtime.set_memory_limit(QuickJsConfig::default().memory_limit_bytes);
    runtime.set_max_stack_size(SCRIPT_STACK_LIMIT_BYTES);
    let context = JsContext::full(&runtime).map_err(|error| invalid(error.to_string()))?;
    let skies = context.with(|ctx| -> Result<String, ScriptError> {
        evaluate_prelude(&ctx)?;
        ctx.eval::<(), _>(JS_DETERMINISM_PINS)
            .catch(&ctx)
            .map_err(|caught| threw(entry, caught))?;
        ctx.eval::<(), _>(source)
            .catch(&ctx)
            .map_err(|caught| threw(entry, caught))?;
        ctx.eval::<String, _>(r#"JSON.stringify(globalThis.__postretroModManifest) ?? "null""#)
            .catch(&ctx)
            .map_err(|caught| threw(entry, caught))
    })?;
    Ok((skies, dependencies))
}

fn evaluate_luau(entry: &Path, mod_root: &Path) -> Result<(String, Vec<PathBuf>), ScriptError> {
    let source = std::fs::read_to_string(entry)
        .map_err(|error| invalid(format!("failed to read `{}`: {error}", entry.display())))?;
    let chunk = entry
        .file_name()
        .map_or_else(|| "skies.luau".into(), |name| name.to_string_lossy());
    let tracker = LuauRequireTracker::new(mod_root)?;
    let lua = build_lua_state_then(&[], None, Some(mod_root), Some(&tracker), |lua| {
        lua.load(LUAU_DETERMINISM_PINS).exec()
    })?;
    let encode: LuaFunction = lua
        .load(LUAU_JSON_ENCODE)
        .eval()
        .map_err(|error| invalid(error.to_string()))?;
    let returned: LuaValue = lua
        .load(source)
        .set_name(chunk)
        .eval()
        .map_err(|error| threw(entry, error))?;
    let skies: String = encode.call(returned).map_err(|error| threw(entry, error))?;
    let mut dependencies = tracker.dependency_paths();
    dependencies.push(entry.canonicalize().unwrap_or_else(|_| entry.to_path_buf()));
    dependencies.sort();
    Ok((skies, dependencies))
}

#[cfg(test)]
#[path = "sky_module_tests.rs"]
mod tests;
