//! Evaluates a mod's sky module alone and writes the document `crates/sky` reads.
//!
//! Nothing else of the mod runs, so a fault in its start script leaves its
//! skies. The engine evaluates the same module itself for live preview
//! (`postretro_scripting_core::sky_module`); the two read the script alike.
//!
//! See: context/lib/scripting.md §2 (Sky declarations)

use std::path::Path;

use anyhow::{Context as _, Result, anyhow};
use mlua::{Function as LuaFunction, Lua, Table as LuaTable, Value as LuaValue};
use postretro_foundation::SCRIPT_STACK_LIMIT_BYTES;
use postretro_foundation::script_sandbox::{LUAU_JSON_ENCODE, LUAU_STRICT_GLOBALS_INDEX};
use postretro_sky::SKY_DOCUMENT_VERSION;
use rquickjs::{CatchResultExt, Context as JsContext, Runtime as JsRuntime};

use crate::light_membership::{
    install_js_determinism, install_js_game_state, install_lua_denylist, install_lua_determinism,
    install_lua_game_state, install_lua_prelude,
};
use crate::{bundle_entry, bundle_prelude};

const SKY_LUAU: &str = include_str!("../../../sdk/lib/sky.luau");

/// `require("postretro/sky")` for the build's Luau evaluators.
pub(crate) fn lua_module(lua: &Lua) -> mlua::Result<LuaTable> {
    lua.load(SKY_LUAU).set_name("sdk/lib/sky.luau").eval()
}

/// The sky document of the module at `entry`, a `.ts`, `.js` or `.luau` file.
/// `mod_root` is what a Luau `require` resolves against. `sdk_root` is the SDK
/// library directory holding `prelude.ts`, which a TypeScript module needs.
///
/// Fails when the module cannot be read or throws outside a layer function.
/// What the skies in it say is left to the document's reader.
pub fn evaluate_sky_document(
    entry: &Path,
    mod_root: &Path,
    sdk_root: Option<&Path>,
) -> Result<String> {
    let luau = entry
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("luau"));
    let skies = if luau {
        evaluate_luau(entry, mod_root)?
    } else {
        let sdk_root = sdk_root.ok_or_else(|| {
            anyhow!("a TypeScript sky module needs the SDK library directory holding `prelude.ts`")
        })?;
        evaluate_quickjs(entry, sdk_root)?
    };
    Ok(format!(
        "{{\"version\":{SKY_DOCUMENT_VERSION},\"skies\":{skies}}}"
    ))
}

/// The module's default export, as JSON.
fn evaluate_quickjs(entry: &Path, sdk_root: &Path) -> Result<String> {
    let source = bundle_entry(entry)?;
    let prelude =
        bundle_prelude(sdk_root).context("failed to assemble the TypeScript SDK prelude")?;
    let runtime = JsRuntime::new().context("failed to create the QuickJS sky runtime")?;
    runtime.set_max_stack_size(SCRIPT_STACK_LIMIT_BYTES);
    let context = JsContext::full(&runtime).context("failed to create the QuickJS sky context")?;
    context.with(|ctx| -> Result<String> {
        install_js_determinism(&ctx)?;
        install_js_game_state(&ctx)?;
        ctx.eval::<(), _>(prelude)
            .catch(&ctx)
            .map_err(|caught| anyhow!("SDK prelude threw: {caught}"))?;
        ctx.eval::<(), _>(source)
            .catch(&ctx)
            .map_err(|caught| anyhow!("the sky module threw: {caught}"))?;
        ctx.eval::<String, _>(r#"JSON.stringify(globalThis.__postretroModManifest) ?? "null""#)
            .catch(&ctx)
            .map_err(|caught| anyhow!("the sky module's default export is not data: {caught}"))
    })
}

/// The module's returned value, as JSON.
fn evaluate_luau(entry: &Path, mod_root: &Path) -> Result<String> {
    let source = std::fs::read_to_string(entry)
        .with_context(|| format!("failed to read `{}`", entry.display()))?;
    let chunk = entry
        .file_name()
        .map_or_else(|| "skies.luau".into(), |name| name.to_string_lossy());
    let lua = Lua::new();
    let prepared = || -> mlua::Result<LuaFunction> {
        install_lua_denylist(&lua)?;
        install_lua_determinism(&lua)?;
        install_lua_game_state(&lua)?;
        install_lua_prelude(&lua, mod_root)?;
        let encode = lua.load(LUAU_JSON_ENCODE).eval()?;
        lua.sandbox(true)?;
        install_strict_globals(&lua)?;
        Ok(encode)
    };
    let encode = prepared().map_err(|error| anyhow!("failed to prepare the Luau VM: {error}"))?;
    let returned: LuaValue = lua
        .load(source)
        .set_name(chunk)
        .eval()
        .map_err(|error| anyhow!("the sky module threw: {error}"))?;
    encode
        .call(returned)
        .map_err(|error| anyhow!("what the sky module returns is not data: {error}"))
}

/// The engine's data-script VMs raise on a read of an undeclared global, so this
/// one does too.
fn install_strict_globals(lua: &Lua) -> mlua::Result<()> {
    let globals = lua.globals();
    let sandboxed = globals.metatable().ok_or_else(|| {
        mlua::Error::RuntimeError("the sandboxed globals have no metatable".into())
    })?;
    let fallback: LuaTable = sandboxed.get("__index")?;
    let raise: LuaFunction = fallback.get("error")?;
    let describe: LuaFunction = fallback.get("tostring")?;
    let index: LuaFunction = lua
        .load(LUAU_STRICT_GLOBALS_INDEX)
        .set_name("postretro/strict_globals")
        .call((fallback, raise, describe))?;
    let metatable = lua.create_table()?;
    metatable.set("__index", index)?;
    metatable.set_readonly(true);
    globals.set_metatable(Some(metatable))
}

#[cfg(test)]
#[path = "sky_document_tests.rs"]
mod tests;
