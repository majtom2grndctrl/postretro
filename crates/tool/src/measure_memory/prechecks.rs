//! Everything the verb checks before it launches: the content the run reads,
//! the engine-owned trees and the reducer under the install root, and a
//! working `python3`. Each failure names its cause and stops the run before
//! the engine starts.
//!
//! See: context/lib/rendering_pipeline.md §12 (Memory Accounting, One command)

use std::path::{Path, PathBuf};
use std::process::Output;

use crate::engine_trees::INSTALL_ROOT_FLAG;
use crate::project::Project;

/// The reducer script and its package, under the install root's `tools/`.
pub(super) const REDUCER_SCRIPT: &str = "tools/playback_trace_reduce.py";
const REDUCER_PACKAGE: &str = "tools/playback_reduce/memory_input.py";

/// The content one run reads, resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Content {
    /// The compiled level on disk.
    pub(super) level: PathBuf,
}

/// The level must exist inside the mod, and its baked materials beside the
/// project, or every world texture loads as a placeholder and the memory read
/// is not the map's. A given route must exist; it is used unchanged.
///
/// `map` is a path from the working directory `cwd`, as the engine reads a map
/// argument; the resolved level is absolute, so the engine — launched from the
/// project root — opens the same file. Like the engine under `--mod`, a level
/// outside the mod folder is refused.
pub(super) fn check_content(
    project: &Project,
    cwd: &Path,
    map: &Path,
    route: Option<&Path>,
) -> Result<Content, String> {
    let level = std::path::absolute(cwd.join(map))
        .map_err(|error| format!("resolve {}: {error}", map.display()))?;
    let mod_root = project.mod_root();
    if !level.is_file() {
        // The likeliest miss is a path inside the mod folder, the form a level
        // argument took before it was read from the working directory.
        let in_mod = Path::new(project.mod_root_rel()).join(map);
        let hint = if map.is_relative() && project.root().join(&in_mod).is_file() {
            // Every host reads `/`, the separator the manifest's paths use.
            let in_mod = in_mod
                .display()
                .to_string()
                .replace(std::path::MAIN_SEPARATOR, "/");
            format!("; did you mean {in_mod}?")
        } else {
            String::new()
        };
        return Err(format!(
            "missing content: no compiled level at {}{hint}; the level is a path from the \
             working directory, such as {}/maps/<name>.prl, and is compiled from its .map by \
             prl-build",
            level.display(),
            project.mod_root_rel(),
        ));
    }
    let inside = level.starts_with(&mod_root)
        || std::fs::canonicalize(&level)
            .ok()
            .zip(std::fs::canonicalize(&mod_root).ok())
            .is_some_and(|(level, mod_root)| level.starts_with(mod_root));
    if !inside {
        return Err(format!(
            "missing content: {} is outside the mod `{}` at {}; the engine loads a level only \
             from inside the mod it runs",
            level.display(),
            project.mod_name(),
            mod_root.display(),
        ));
    }
    let materials = project.materials_root();
    if !materials.is_dir() {
        return Err(format!(
            "missing content: no baked materials at {}; without them every world texture \
             loads as a placeholder and the memory read is not the map's",
            materials.display()
        ));
    }
    if let Some(route) = route
        && !route.is_file()
    {
        return Err(format!(
            "missing content: the route {} is not a file",
            route.display()
        ));
    }
    Ok(Content { level })
}

/// The reducer the verb runs after the engine, under the install root.
pub(super) fn check_reducer(install_root: &Path) -> Result<PathBuf, String> {
    let script = install_root.join(REDUCER_SCRIPT);
    for needed in [&script, &install_root.join(REDUCER_PACKAGE)] {
        if !needed.is_file() {
            return Err(format!(
                "missing reducer: {} not found. The reducer ships in the install's tools/ \
                 tree; run from an install that carries it, or name the install with \
                 {INSTALL_ROOT_FLAG} <dir>.",
                needed.display()
            ));
        }
    }
    Ok(script)
}

/// The interpreter the reducer runs under.
pub(super) const PYTHON: &str = "python3";

/// `python3 --version` must run. Windows puts a Microsoft Store alias stub
/// named `python3` on PATH whose failure reads like a broken PATH rather than
/// a missing install, so that case is named.
pub(super) fn check_python(probe: std::io::Result<Output>) -> Result<(), String> {
    match probe {
        Ok(output) if output.status.success() => Ok(()),
        Ok(output) => Err(format!(
            "missing python3: `{PYTHON}` is on PATH but does not run (exit {}). On Windows \
             this is usually the Microsoft Store alias stub shadowing a real install. Install \
             Python (for example `uv python install --default`) so a bare `{PYTHON}` \
             resolves; the reducer needs it.\nstderr: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        )),
        Err(error) => Err(format!(
            "missing python3: no `{PYTHON}` interpreter found on PATH ({error}). The memory \
             reducer is a Python script; install Python, for example with \
             `uv python install --default`."
        )),
    }
}
