//! Which maps a verb reads: one file, or every `*.map` under a directory,
//! skipping TrenchBroom's `autosave/` folders, each map once.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

/// TrenchBroom writes its autosaves here, beside the map.
const AUTOSAVE: &str = "autosave";

/// Every map under `root`, in path order. A directory reached twice
/// through a link is walked once; a map reached twice is listed once.
pub(crate) fn maps_under(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut walk = Walk::default();
    walk.visit(root)?;
    Ok(walk.maps)
}

#[derive(Default)]
struct Walk {
    directories: HashSet<PathBuf>,
    files: HashSet<PathBuf>,
    maps: Vec<PathBuf>,
}

impl Walk {
    fn visit(&mut self, directory: &Path) -> Result<(), String> {
        let real = fs::canonicalize(directory)
            .map_err(|error| format!("{}: {error}", directory.display()))?;
        if !self.directories.insert(real) {
            return Ok(());
        }
        let mut entries: Vec<PathBuf> = fs::read_dir(directory)
            .map_err(|error| format!("{}: {error}", directory.display()))?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<Result<_, _>>()
            .map_err(|error| format!("{}: {error}", directory.display()))?;
        entries.sort();
        for path in entries {
            if path.is_dir() {
                if path.file_name().is_some_and(|name| name == AUTOSAVE) {
                    continue;
                }
                self.visit(&path)?;
            } else if path.extension().is_some_and(|extension| extension == "map") {
                // A dangling link names no map; reading it reports it.
                let real = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
                if self.files.insert(real) {
                    self.maps.push(path);
                }
            }
        }
        Ok(())
    }
}
