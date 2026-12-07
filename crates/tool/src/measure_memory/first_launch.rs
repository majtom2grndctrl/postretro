//! Whether the engine has ever closed its first-launch accessibility panel
//! under this project's app name. A profile that never has shows the panel
//! before any level loads, and a route waits behind it until the stall
//! timeout, so the verb stops before launch where it can tell. Where it
//! cannot, the run's own log names the panel (`watch.rs`).
//!
//! See: context/lib/boot_sequence.md §First-launch hold ·
//! context/lib/build_pipeline.md §Distribution packaging (§Player-data directory)

use std::path::{Path, PathBuf};

/// The `settings.toml` key the panel's first close writes, top level.
const PANEL_SHOWN_KEY: &str = "accessibility_panel_shown";
const SETTINGS_FILENAME: &str = "settings.toml";

/// The settings file the engine reads for `app_name`: the engine's own
/// resolution (`startup/app_dirs.rs`), repeated because the tool cannot
/// depend on the engine. `None` on a platform with no config directory.
pub(super) fn settings_path(app_name: &str) -> Option<PathBuf> {
    directories::ProjectDirs::from("", "", app_name)
        .map(|dirs| dirs.config_dir().join(SETTINGS_FILENAME))
}

/// What the pre-launch check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PanelRecord {
    /// The panel was closed before: the run will not wait on it.
    Closed,
    /// The verb cannot tell; the run's log will name the panel if it shows.
    Unknown(String),
}

/// Stop, naming the panel, when the settings at `path` hold no record of it
/// closing.
pub(super) fn check(path: Option<&Path>, app_name: &str) -> Result<PanelRecord, String> {
    let Some(path) = path else {
        return Ok(PanelRecord::Unknown(
            "this platform has no per-user config directory".to_string(),
        ));
    };
    let never = |why: String| {
        format!(
            "the engine has never closed its first-launch accessibility panel under app name \
             `{app_name}` ({why}). The panel shows before any level loads, and a route waits \
             behind it until the stall timeout. Start the engine once with `postretro run`, \
             close the panel, then rerun."
        )
    };
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(never(format!("no settings file at {}", path.display())));
        }
        Err(error) => {
            return Ok(PanelRecord::Unknown(format!(
                "{} is unreadable: {error}",
                path.display()
            )));
        }
    };
    let table = match text.parse::<toml::Table>() {
        Ok(table) => table,
        Err(error) => {
            return Ok(PanelRecord::Unknown(format!(
                "{} does not parse: {error}",
                path.display()
            )));
        }
    };
    match table.get(PANEL_SHOWN_KEY) {
        Some(toml::Value::Boolean(true)) => Ok(PanelRecord::Closed),
        _ => Err(never(format!(
            "{} holds no `{PANEL_SHOWN_KEY} = true`",
            path.display()
        ))),
    }
}
