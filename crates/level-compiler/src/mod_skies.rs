// The skies a mod defines: its sky module, evaluated by `scripts-build`.
// See: context/lib/resource_management.md §4.9

use std::fmt::Display;
use std::path::{Path, PathBuf};
use std::process::Command;

use postretro_sky::{SkyDocument, sky_module};

/// This mod's skies, or `None` when it defines none or they cannot be read.
/// Nothing here stops a build: what keeps the module from being read warns
/// here, and what is wrong with a sky in it is [`SkyDocument::check`]'s to say.
pub(crate) fn mod_skies(content_root: &Path) -> Option<SkyDocument> {
    mod_skies_with(content_root, crate::find_scripts_build)
}

/// [`mod_skies`], finding `scripts-build` with `scripts_build`, which a mod
/// with no sky module never asks.
fn mod_skies_with(
    content_root: &Path,
    scripts_build: impl FnOnce() -> Option<PathBuf>,
) -> Option<SkyDocument> {
    let module = match sky_module(content_root) {
        Ok(module) => module?,
        Err(reason) => {
            warn_unread(content_root, &reason);
            return None;
        }
    };
    let read = scripts_build()
        .ok_or_else(|| "scripts-build, which evaluates it, was not found".to_owned())
        .and_then(|scripts_build| evaluate(&scripts_build, &module, content_root));
    read.inspect_err(|error| warn_unread(&module, error)).ok()
}

/// The document `scripts-build` writes for `module`, which it evaluates alone.
fn evaluate(
    scripts_build: &Path,
    module: &Path,
    content_root: &Path,
) -> Result<SkyDocument, String> {
    let scratch = tempfile::tempdir().map_err(|error| format!("no scratch directory: {error}"))?;
    let document = scratch.path().join("skies.json");
    // Captured, never inherited: the reporter may own the terminal.
    let output = Command::new(scripts_build)
        .arg("--sky-document")
        .arg("--in")
        .arg(module)
        .arg("--out")
        .arg(&document)
        .arg("--mod-root")
        .arg(content_root)
        .output()
        .map_err(|error| format!("cannot run {}: {error}", scripts_build.display()))?;
    if !output.status.success() {
        // An old `scripts-build` says here that it knows no `--sky-document`.
        return Err(format!(
            "scripts-build failed ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    crate::log_captured_command_output(
        "sky module",
        &output.stdout,
        &output.stderr,
        log::Level::Info,
    );
    let text = std::fs::read_to_string(&document)
        .map_err(|error| format!("scripts-build wrote no document: {error}"))?;
    SkyDocument::from_json(&text)
}

fn warn_unread(path: &Path, error: &dyn Display) {
    log::warn!(
        "[prl-build] {}: cannot read the mod's skies: {error}; every sky texture draws its own \
         PNG as a wall",
        path.display()
    );
}

#[cfg(test)]
#[path = "mod_skies_tests.rs"]
mod tests;
