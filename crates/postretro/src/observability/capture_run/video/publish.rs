// Gives a take's two files their names together, or neither.
// See: context/lib/rendering_pipeline.md §7.8

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::capture::CaptureTempFile;

/// A whole file under a temporary name, and the name it is for.
pub(super) struct Staged {
    pub(super) file: CaptureTempFile,
    pub(super) output: PathBuf,
}

impl Staged {
    pub(super) fn publish(self) -> Result<()> {
        self.file.publish(&self.output)
    }
}

/// Publishes both, or leaves both names as they were. What `first` replaces is
/// copied until `last` has its name, so the smaller file goes first.
pub(super) fn publish_both(first: Staged, last: Staged) -> Result<()> {
    let output = first.output.clone();
    let replaced = set_aside(&output)?;
    first.publish()?;
    last.publish()
        .map_err(|error| match put_back(&output, replaced) {
            Ok(()) => error,
            Err(second) => error.context(second),
        })
}

/// A copy of the file at `output`, if there is one.
fn set_aside(output: &Path) -> Result<Option<CaptureTempFile>> {
    if !output.exists() {
        return Ok(None);
    }
    let copy = CaptureTempFile::beside(output)?;
    fs::copy(output, copy.path())
        .with_context(|| format!("failed to set aside `{}`", output.display()))?;
    Ok(Some(copy))
}

/// Undoes a publication at `output` that replaced `replaced`.
fn put_back(output: &Path, replaced: Option<CaptureTempFile>) -> Result<()> {
    let Some(copy) = replaced else {
        return fs::remove_file(output)
            .with_context(|| format!("`{}` could not be removed again", output.display()));
    };
    let restored = fs::rename(copy.path(), output).with_context(|| {
        format!(
            "`{}` could not be put back; its old bytes are in `{}`",
            output.display(),
            copy.path().display()
        )
    });
    // Renamed, or the only copy of what was there.
    copy.persist();
    restored
}

#[cfg(test)]
mod tests {
    use super::*;

    fn staged(folder: &Path, name: &str, bytes: &[u8]) -> Staged {
        let output = folder.join(name);
        let file = CaptureTempFile::beside(&output).expect("a temporary file");
        fs::write(file.path(), bytes).expect("the finished file");
        Staged { file, output }
    }

    /// Every file under `folder`, by name, with its bytes.
    fn files(folder: &Path) -> Vec<(String, Vec<u8>)> {
        let mut files: Vec<_> = fs::read_dir(folder)
            .expect("the folder reads")
            .map(|entry| entry.expect("an entry").path())
            .filter(|path| path.is_file())
            .map(|path| {
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                (name, fs::read(&path).expect("the file reads"))
            })
            .collect();
        files.sort();
        files
    }

    fn file(name: &str, bytes: &[u8]) -> (String, Vec<u8>) {
        (name.to_string(), bytes.to_vec())
    }

    #[test]
    fn both_files_take_their_names_over_what_was_there() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let folder = directory.path();
        fs::write(folder.join("a.png"), b"old sheet").expect("an existing sheet");
        publish_both(
            staged(folder, "a.png", b"sheet"),
            staged(folder, "a.mp4", b"video"),
        )
        .expect("both publish");
        assert_eq!(
            files(folder),
            [file("a.mp4", b"video"), file("a.png", b"sheet")]
        );
    }

    #[test]
    fn a_last_file_that_cannot_take_its_name_gives_the_first_back_what_it_was() {
        for old in [None, Some(b"old sheet")] {
            let directory = tempfile::tempdir().expect("temporary directory");
            let folder = directory.path();
            let before: Vec<_> = old.map(|old| file("a.png", old)).into_iter().collect();
            for (name, bytes) in &before {
                fs::write(folder.join(name), bytes).expect("an existing sheet");
            }
            // No file takes the name of a folder.
            fs::create_dir(folder.join("a.mp4")).expect("a folder in the way");
            let error = publish_both(
                staged(folder, "a.png", b"sheet"),
                staged(folder, "a.mp4", b"video"),
            )
            .expect_err("the second rename fails");
            assert!(format!("{error:#}").contains("a.mp4"), "{error:#}");
            // Its temporary files are gone too.
            assert_eq!(files(folder), before);
        }
    }

    #[test]
    fn a_first_file_that_cannot_take_its_name_leaves_the_last_ones_alone() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let folder = directory.path();
        fs::create_dir(folder.join("a.png")).expect("a folder in the way");
        fs::write(folder.join("a.mp4"), b"old video").expect("an existing video");
        publish_both(
            staged(folder, "a.png", b"sheet"),
            staged(folder, "a.mp4", b"video"),
        )
        .expect_err("the first rename fails");
        assert_eq!(files(folder), [file("a.mp4", b"old video")]);
    }
}
