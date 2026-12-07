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
/// depend on the engine; the test below holds the two to one path. `None` on
/// a platform with no config directory.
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

#[cfg(test)]
mod tests {
    use super::*;

    // The engine's resolver and its settings file name, read as source: the
    // tool cannot depend on the engine, so this test holds the copy above to
    // what the engine states.
    const ENGINE_APP_DIRS: &str = include_str!("../../../postretro/src/startup/app_dirs.rs");
    const ENGINE_OPTIONS: &str = include_str!("../../../postretro/src/options/mod.rs");
    const APP_NAME_CASES: &str = include_str!("../../../postretro/src/startup/app_name_cases.toml");

    #[derive(serde::Deserialize)]
    struct Cases {
        accepted: Vec<String>,
    }

    /// The engine's settings path for `app_name`, by the rule its source
    /// states: `ProjectDirs::from("", "", <app name>)`, then the config
    /// directory joined to its settings file name.
    fn engine_settings_path(app_name: &str) -> Option<PathBuf> {
        assert!(
            ENGINE_APP_DIRS
                .contains("ProjectDirs::from(\"\", \"\", app_name.unwrap_or(DEFAULT_APP_NAME))"),
            "the engine's ProjectDirs call changed; change settings_path to match"
        );
        assert!(
            ENGINE_APP_DIRS.contains("dirs.config_dir().to_path_buf()")
                && ENGINE_APP_DIRS.contains("config_dir.join(SETTINGS_FILENAME)"),
            "the engine no longer keeps settings in its config directory"
        );
        let engine_file = ENGINE_OPTIONS
            .lines()
            .find_map(|line| {
                line.trim()
                    .strip_prefix("pub(crate) const SETTINGS_FILENAME: &str = ")
            })
            .and_then(|rest| rest.strip_suffix(';'))
            .map(|literal| literal.trim_matches('"'))
            .expect("the engine names its settings file in options/mod.rs");
        directories::ProjectDirs::from("", "", app_name)
            .map(|dirs| dirs.config_dir().join(engine_file))
    }

    /// What this test guards. The engine's side is rebuilt from its own
    /// source strings: the asserts in `engine_settings_path` pin the shape of
    /// its `ProjectDirs::from("", "", <app name>)` call and its config-directory
    /// join, and the settings file name is read from the engine's constant.
    /// Both sides then call the same `directories` function by design, so
    /// the loop does not test `directories`; it holds the tool's file name and
    /// call shape to the engine's, for every app name the engine accepts.
    #[test]
    fn settings_path_matches_the_engines_resolver_over_the_shared_cases() {
        let cases: Cases = toml::from_str(APP_NAME_CASES).expect("the shared case table parses");
        assert!(!cases.accepted.is_empty());
        for name in &cases.accepted {
            let tool = settings_path(name);
            assert!(tool.is_some(), "{name:?}: this host has a config directory");
            assert_eq!(tool, engine_settings_path(name), "{name:?}");
        }
    }
}
