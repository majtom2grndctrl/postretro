//! A mod's prefab files, found from a map of the mod, and what makes one
//! unusable.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::path::{Path, PathBuf};

use postretro_level_format::content_root::content_root_for_map;

use super::name::{self, EXTENSION, FOLDER};
use crate::map::dialect::Dialect;
use crate::map::document::Document;
use crate::map::query::diff::textures::absolute;

/// The `prefabs/` folder of one mod.
pub(crate) struct Library {
    folder: PathBuf,
}

/// Why no instance can be compared with its prefab, or placed from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Unusable {
    /// No file: none was made, or it is gone.
    Missing,
    /// No prefab may have the name, so no file is looked for.
    BadName,
    /// The file cannot be read as a map, and why.
    Unread(String),
    /// The file states its faces in the format the map does not.
    OtherFormat { prefab: Dialect, map: Dialect },
    /// It holds what `place` refuses; the first such thing.
    Refused(String),
}

/// The prefab the map at `path` is the file of; `None` for any other map.
pub(crate) fn prefab_of_file(path: &Path) -> Option<String> {
    name::of_file(&absolute(path))
}

/// `path` as a caller in the working directory names it.
pub(crate) fn shown(path: &Path) -> String {
    let working = std::env::current_dir().unwrap_or_default();
    let near = path.strip_prefix(working).unwrap_or(path);
    near.display().to_string()
}

impl Library {
    /// The prefabs of the mod the map at `map` belongs to.
    pub(crate) fn of_map(map: &Path) -> Self {
        Self {
            folder: content_root_for_map(&absolute(map)).join(FOLDER),
        }
    }

    /// The mod's root: the maps under it are those that read these prefabs.
    pub(crate) fn mod_root(&self) -> &Path {
        self.folder.parent().unwrap_or(&self.folder)
    }

    pub(crate) fn path(&self, prefab: &str) -> PathBuf {
        self.folder.join(format!("{prefab}{EXTENSION}"))
    }

    /// The file of `prefab` as a caller in the working directory names it.
    pub(crate) fn shown(&self, prefab: &str) -> String {
        shown(&self.path(prefab))
    }

    /// The names of the mod's prefabs, sorted.
    pub(crate) fn names(&self) -> Vec<String> {
        let files = std::fs::read_dir(&self.folder).into_iter().flatten();
        let paths = files.flatten().map(|file| file.path());
        let mut names: Vec<String> = paths.filter_map(|path| name::of_file(&path)).collect();
        names.sort_unstable();
        names
    }

    /// The prefab as saved, its lines ending in `newline`. An instance's name
    /// may hold anything, one no prefab may have too.
    pub(crate) fn read(&self, prefab: &str, newline: &str) -> Result<Document, Unusable> {
        if !name::is_allowed(prefab) {
            return Err(Unusable::BadName);
        }
        let path = self.path(prefab);
        if !path.is_file() {
            return Err(Unusable::Missing);
        }
        let bytes = std::fs::read(&path).map_err(|error| Unusable::Unread(error.to_string()))?;
        let text = String::from_utf8(bytes)
            .map_err(|_| Unusable::Unread("it is not UTF-8 text".to_string()))?;
        let text = text.replace("\r\n", "\n").replace('\n', newline);
        Document::parse(text).map_err(|error| Unusable::Unread(error.to_string()))
    }
}
