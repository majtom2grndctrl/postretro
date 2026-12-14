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

/// Errors here, in [`Opened::check`] and in [`Opened::replace_with`] leave
/// the file's name out: the caller reports it as the user typed it.
pub(crate) fn open(path: &Path) -> Result<Opened, String> {
    let real = fs::canonicalize(path).map_err(|error| error.to_string())?;
    let bytes = fs::read(&real).map_err(|error| error.to_string())?;
    let text = String::from_utf8(bytes)
        .map_err(|_| "not UTF-8 text; the compiler refuses it too".to_string())?;
    Ok(Opened { path: real, text })
}

/// Why a save left the map as it was, without the map's name.
struct Unwritten {
    reason: String,
    /// What to do about it, as a sentence after the message, or empty.
    advice: &'static str,
}

impl Unwritten {
    fn new(reason: impl ToString) -> Self {
        Self {
            reason: reason.to_string(),
            advice: "",
        }
    }

    /// For a run that writes nothing when one map refuses.
    fn nothing_written(&self) -> String {
        format!("{}; nothing written{}", self.reason, self.advice)
    }

    /// For a write partway through a batch, after earlier maps were
    /// written: only this map is left as it was.
    fn left_as_it_was(&self) -> String {
        format!("{}; left as it was{}", self.reason, self.advice)
    }
}

impl Opened {
    /// Replace the file with `text`. The new bytes go to a temporary file
    /// beside it, are synced, and are renamed over it, so a reader sees the
    /// old map or the new one, never a part of either. The directory entry
    /// is not synced: after a power loss the name may still hold the old
    /// map. Refuses when the file no longer holds what was read, and when
    /// it is read-only.
    pub(crate) fn replace_with(&self, text: &str) -> Result<(), String> {
        self.replace(text)
            .map_err(|unwritten| unwritten.nothing_written())
    }

    /// [`Opened::replace_with`] for a batch that may have written other
    /// maps already: a failure says this map was left as it was, not that
    /// nothing was written.
    fn replace_partway(&self, text: &str) -> Result<(), String> {
        self.replace(text)
            .map_err(|unwritten| unwritten.left_as_it_was())
    }

    fn replace(&self, text: &str) -> Result<(), Unwritten> {
        self.tested()?;
        self.write(text)
    }

    /// The tests a save runs before it writes: the file still holds what
    /// was read, and it is not read-only. Reads only, so a run over several
    /// maps can test each before writing any (`batch`).
    pub(crate) fn check(&self) -> Result<(), String> {
        self.tested()
            .map_err(|unwritten| unwritten.nothing_written())
    }

    fn tested(&self) -> Result<(), Unwritten> {
        let on_disk = fs::read(&self.path).map_err(Unwritten::new)?;
        if on_disk != self.text.as_bytes() {
            return Err(Unwritten {
                reason: "the file changed on disk while it was being edited".to_string(),
                advice: ". Close it in the editor and run the command again.",
            });
        }
        // A rename asks only the directory's permission, so it would replace
        // a file its owner marked read-only. The mode says so for every user,
        // root included; opening for writing asks the file's own permission,
        // and changes nothing.
        let read_only = || Unwritten::new("the file is read-only");
        if fs::metadata(&self.path)
            .map_err(Unwritten::new)?
            .permissions()
            .readonly()
        {
            return Err(read_only());
        }
        match fs::OpenOptions::new().write(true).open(&self.path) {
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::PermissionDenied => return Err(read_only()),
            Err(error) => return Err(Unwritten::new(error)),
        }
        Ok(())
    }

    /// Write `text` beside the file and rename it over the file. A folder
    /// that refuses the temporary file fails here, not in [`Opened::check`].
    fn write(&self, text: &str) -> Result<(), Unwritten> {
        let file_name = self
            .path
            .file_name()
            .ok_or_else(|| Unwritten::new("not a file path"))?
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
            Unwritten::new(error)
        })
    }
}
