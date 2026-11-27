//! Reading a map for editing and replacing it atomically.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// A map file as read, kept to prove nobody else wrote it before the save.
pub(crate) struct Opened {
    /// The real file: a symlink is followed once, here, so the save replaces
    /// its target and leaves the link a link.
    path: PathBuf,
    pub(crate) text: String,
}

pub(crate) fn open(path: &Path) -> Result<Opened, String> {
    let real = fs::canonicalize(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let bytes = fs::read(&real).map_err(|error| format!("{}: {error}", path.display()))?;
    let text = String::from_utf8(bytes).map_err(|_| {
        format!(
            "{}: not UTF-8 text; the compiler refuses it too",
            path.display()
        )
    })?;
    Ok(Opened { path: real, text })
}

impl Opened {
    /// Replace the file with `text`. The new bytes go to a temporary file
    /// beside it, reach the disk, and are renamed over it, so a reader sees
    /// the old map or the new one, never a part of either. Refuses when the
    /// file no longer holds what was read.
    pub(crate) fn replace_with(&self, text: &str) -> Result<(), String> {
        let name = self.path.display();
        let on_disk = fs::read(&self.path).map_err(|error| format!("{name}: {error}"))?;
        if on_disk != self.text.as_bytes() {
            return Err(format!(
                "{name} changed on disk while it was being edited; nothing written. \
                 Close it in the editor and run the command again."
            ));
        }

        let file_name = self
            .path
            .file_name()
            .ok_or_else(|| format!("{name}: not a file path"))?
            .to_string_lossy();
        let temporary = self
            .path
            .with_file_name(format!(".{file_name}.{}.tmp", std::process::id()));
        let written = (|| {
            let mut file = fs::File::create_new(&temporary)?;
            file.write_all(text.as_bytes())?;
            file.set_permissions(fs::metadata(&self.path)?.permissions())?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temporary, &self.path)
        })();
        written.map_err(|error| {
            // Best effort: the map itself is untouched either way.
            let _ = fs::remove_file(&temporary);
            format!("{name}: {error}; nothing written")
        })
    }
}
