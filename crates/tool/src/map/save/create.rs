//! Writing a map that does not exist yet, never over a file that does.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::fs;
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};

use super::write_beside;

/// Why a new map was not written, without the map's name.
#[derive(Debug, PartialEq)]
pub(crate) enum Uncreated {
    /// Something already has the name: a file, a folder, or a link, whether
    /// or not the link leads anywhere.
    Exists,
    /// The folder it would go in is missing, or is no folder.
    NoFolder(PathBuf),
    Failed(String),
}

/// The tests [`create`] runs before it writes. Reads only; a folder that
/// refuses new files fails at the write, as it does for an edit's save.
pub(crate) fn check(path: &Path) -> Result<(), Uncreated> {
    let folder = path
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    match fs::metadata(folder) {
        Ok(found) if found.is_dir() => {}
        Ok(_) => return Err(Uncreated::NoFolder(folder.to_path_buf())),
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            return Err(Uncreated::NoFolder(folder.to_path_buf()));
        }
        Err(error) => return Err(Uncreated::Failed(error.to_string())),
    }
    match fs::symlink_metadata(path) {
        Ok(_) => Err(Uncreated::Exists),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(Uncreated::Failed(error.to_string())),
    }
}

/// Write `text` as a new file at `path`. The bytes go to a temporary file
/// beside it and are synced, then the file takes its name, so a reader sees
/// no file or the whole one. A file that takes the name meanwhile stays as
/// it is, and the run fails with [`Uncreated::Exists`].
pub(crate) fn create(path: &Path, text: &str) -> Result<(), Uncreated> {
    create_with(path, text, |from, to| fs::hard_link(from, to))
}

/// [`create`] with the hard link given, so a test can stand in for a file
/// system without them, or for another program's write.
pub(super) fn create_with(
    path: &Path,
    text: &str,
    link: impl FnOnce(&Path, &Path) -> io::Result<()>,
) -> Result<(), Uncreated> {
    check(path)?;
    let temporary =
        write_beside(path, text, None).map_err(|error| Uncreated::Failed(error.to_string()))?;
    // A rename replaces whatever holds the name, on every system; a hard link
    // never does.
    let placed = match link(&temporary, path) {
        Err(error) if error.kind() != ErrorKind::AlreadyExists => write_new(path, text),
        linked => linked,
    };
    // Best effort: the map stands, or was never made, either way.
    let _ = fs::remove_file(&temporary);
    placed.map_err(|error| match error.kind() {
        ErrorKind::AlreadyExists => Uncreated::Exists,
        _ => Uncreated::Failed(error.to_string()),
    })
}

/// For a file system with no hard links, such as exFAT: the name is taken
/// only if it is free, but a reader may see the file while it is written.
fn write_new(path: &Path, text: &str) -> io::Result<()> {
    let mut file = fs::File::create_new(path)?;
    let written = file
        .write_all(text.as_bytes())
        .and_then(|()| file.sync_all());
    drop(file);
    if written.is_err() {
        let _ = fs::remove_file(path);
    }
    written
}
