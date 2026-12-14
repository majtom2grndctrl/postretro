//! Reading a map for editing and replacing it atomically, one map or
//! several as one run (`batch`).
//!
//! See: context/lib/build_pipeline.md §Map editing

pub(crate) mod batch;
#[cfg(test)]
mod batch_tests;

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

/// A map file as read, kept to prove nobody else wrote it before the save.
pub(crate) struct Opened {
    /// The real file: a symlink is followed once, here, so the save replaces
    /// its target and leaves the link a link.
    path: PathBuf,
    pub(crate) text: String,
}

/// Errors here and in [`Opened::replace_with`] leave the file's name out:
/// the caller reports it as the user typed it.
pub(crate) fn open(path: &Path) -> Result<Opened, String> {
    let real = fs::canonicalize(path).map_err(|error| error.to_string())?;
    let bytes = fs::read(&real).map_err(|error| error.to_string())?;
    let text = String::from_utf8(bytes)
        .map_err(|_| "not UTF-8 text; the compiler refuses it too".to_string())?;
    Ok(Opened { path: real, text })
}

/// An I/O error, saying the file was left as it was.
fn unwritten(error: std::io::Error) -> String {
    format!("{error}; nothing written")
}

impl Opened {
    /// Replace the file with `text`. The new bytes go to a temporary file
    /// beside it, are synced, and are renamed over it, so a reader sees the
    /// old map or the new one, never a part of either. The directory entry
    /// is not synced: after a power loss the name may still hold the old
    /// map. Refuses when the file no longer holds what was read, and when
    /// it is read-only.
    pub(crate) fn replace_with(&self, text: &str) -> Result<(), String> {
        self.check()?;
        self.write(text)
    }

    /// The tests a save runs before it writes: the file still holds what
    /// was read, and it is not read-only. Reads only, so a run over several
    /// maps can test each before writing any (`batch`).
    pub(crate) fn check(&self) -> Result<(), String> {
        let on_disk = fs::read(&self.path).map_err(unwritten)?;
        if on_disk != self.text.as_bytes() {
            return Err(
                "the file changed on disk while it was being edited; nothing written. \
                 Close it in the editor and run the command again."
                    .to_string(),
            );
        }
        // A rename asks only the directory's permission, so it would replace
        // a file its owner marked read-only. The mode says so for every user,
        // root included; opening for writing asks the file's own permission,
        // and changes nothing.
        let read_only = "the file is read-only; nothing written".to_string();
        if fs::metadata(&self.path)
            .map_err(unwritten)?
            .permissions()
            .readonly()
        {
            return Err(read_only);
        }
        match fs::OpenOptions::new().write(true).open(&self.path) {
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::PermissionDenied => return Err(read_only),
            Err(error) => return Err(unwritten(error)),
        }
        Ok(())
    }

    /// Write `text` beside the file and rename it over the file. A folder
    /// that refuses the temporary file fails here, not in [`Opened::check`].
    fn write(&self, text: &str) -> Result<(), String> {
        let file_name = self
            .path
            .file_name()
            .ok_or("not a file path; nothing written")?
            .to_string_lossy();
        let temporary = self
            .path
            .with_file_name(format!(".{file_name}.{}.tmp", std::process::id()));
        let mut created = false;
        let written = (|| {
            let permissions = fs::metadata(&self.path)?.permissions();
            let mut file = fs::File::create_new(&temporary)?;
            created = true;
            // Before any content: the map's bytes are never readable under
            // looser permissions than the map's own.
            file.set_permissions(permissions)?;
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temporary, &self.path)
        })();
        written.map_err(|error| {
            // Best effort, and only for a file this run made: the map itself
            // is untouched either way.
            if created {
                let _ = fs::remove_file(&temporary);
            }
            unwritten(error)
        })
    }
}
