//! Which maps a verb reads: one file, or every `*.map` under a directory,
//! skipping TrenchBroom's `autosave/` folders, each map once, and what makes
//! two paths one map.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::collections::HashSet;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

/// TrenchBroom writes its autosaves here, beside the map.
const AUTOSAVE: &str = "autosave";

/// Every map under `root`, in path order. A directory reached twice is
/// walked once ([`FileId`]); a map reached twice is listed once, under the
/// first path that reached it ([`MapId`]).
pub(crate) fn maps_under(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut walk = Walk::default();
    walk.visit(root)?;
    Ok(walk.maps)
}

/// What makes two paths one file or folder. On unix, the device and inode
/// every spelling shares: a symlink, a hard link, a firmlink such as macOS's
/// `/System/Volumes/Data`, a bind mount. Elsewhere, the canonical path. A
/// path that does not resolve is itself.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum FileId {
    #[cfg(unix)]
    Node {
        device: u64,
        inode: u64,
    },
    Path(PathBuf),
}

impl FileId {
    pub(crate) fn of(path: &Path) -> Self {
        #[cfg(unix)]
        if let Ok(metadata) = fs::metadata(path) {
            use std::os::unix::fs::MetadataExt;
            return Self::Node {
                device: metadata.dev(),
                inode: metadata.ino(),
            };
        }
        Self::Path(fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()))
    }
}

/// What makes two paths one map: the folder entry they name once symlinks
/// are followed, by its folder's [`FileId`] and its name. A save replaces
/// that entry, so two spellings of it, through a symlink, a firmlink or a
/// bind mount, are one map to read and write once. Two hard links are two
/// entries: a save through one leaves the other holding the old text, as
/// every save of a hard-linked map does, so each is a map of its own. A
/// path that does not resolve is itself: opening it says why.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum MapId {
    Entry { folder: FileId, name: OsString },
    Unresolved(PathBuf),
}

impl MapId {
    pub(crate) fn of(path: &Path) -> Self {
        let Ok(real) = fs::canonicalize(path) else {
            return Self::Unresolved(path.to_path_buf());
        };
        match (real.parent(), real.file_name()) {
            (Some(folder), Some(name)) => Self::Entry {
                folder: FileId::of(folder),
                name: name.to_os_string(),
            },
            _ => Self::Unresolved(real),
        }
    }
}

#[derive(Default)]
struct Walk {
    directories: HashSet<FileId>,
    files: HashSet<MapId>,
    maps: Vec<PathBuf>,
}

impl Walk {
    fn visit(&mut self, directory: &Path) -> Result<(), String> {
        if !self.directories.insert(FileId::of(directory)) {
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
                if self.files.insert(MapId::of(&path)) {
                    self.maps.push(path);
                }
            }
        }
        Ok(())
    }
}
