//! Carrying out an install's steps. An entry is replaced, never written
//! through: a link at an entry's path is removed as a link before anything
//! lands there, and its target keeps its bytes.
//!
//! See: context/lib/build_pipeline.md §The project marker

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::marker::Marker;
use super::preferences::path_key;

pub(super) enum Step {
    CreateFolder {
        path: PathBuf,
    },
    /// The install marker, written before the folder's other entries and
    /// again once the entries have settled.
    Marker {
        path: PathBuf,
        marker: Marker,
    },
    Write {
        path: PathBuf,
        bytes: Vec<u8>,
    },
    /// A link to `target`, or a copy of it where the platform refuses one.
    Link {
        path: PathBuf,
        target: PathBuf,
        dir: bool,
    },
    /// One of the install's own entries: a link goes as a link, a copy or a
    /// file whole.
    Remove {
        path: PathBuf,
    },
    Preferences {
        path: PathBuf,
        bytes: Vec<u8>,
        game: String,
        content: String,
        removed: Vec<String>,
    },
}

impl Step {
    pub(super) fn describe(&self) -> String {
        match self {
            Self::CreateFolder { path } => format!("create {}", path.display()),
            Self::Marker { path, .. } => format!("write  {} (the install marker)", path.display()),
            Self::Write { path, .. } => format!("write  {}", path.display()),
            Self::Link { path, target, .. } => {
                format!("link   {} -> {}", path.display(), target.display())
            }
            Self::Remove { path } => format!("remove {}", path.display()),
            Self::Preferences {
                path,
                game,
                content,
                removed,
                ..
            } => {
                let mut text = format!(
                    "set    {} = {content} in {}",
                    path_key(game),
                    path.display()
                );
                for name in removed {
                    text.push_str(&format!("\n       and remove {}", path_key(name)));
                }
                text
            }
        }
    }
}

/// Makes a link at `link` to `target`. Tests substitute one that refuses.
pub(super) trait Linker {
    fn link(&self, target: &Path, link: &Path, dir: bool) -> io::Result<()>;
}

/// Symbolic links; on Windows a directory junction for a folder, which needs
/// no rights, and a file symlink, which needs Developer Mode.
pub(super) struct SystemLinker;

impl Linker for SystemLinker {
    fn link(&self, target: &Path, link: &Path, dir: bool) -> io::Result<()> {
        #[cfg(unix)]
        {
            let _ = dir;
            std::os::unix::fs::symlink(target, link)
        }
        #[cfg(windows)]
        {
            if dir {
                junction(target, link)
            } else {
                std::os::windows::fs::symlink_file(target, link)
            }
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = (target, link, dir);
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "no links on this platform",
            ))
        }
    }
}

#[cfg(windows)]
fn junction(target: &Path, link: &Path) -> io::Result<()> {
    let status = std::process::Command::new("cmd")
        .arg("/C")
        .arg("mklink")
        .arg("/J")
        .arg(link)
        .arg(target)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other("mklink /J refused"))
    }
}

pub(super) struct Applied {
    pub(super) written: usize,
    /// Entries copied because a link was refused.
    pub(super) copies: Vec<PathBuf>,
}

/// Run `steps` in order. `before_step` runs ahead of each, by index: a
/// test's way to stop a run partway.
pub(super) fn apply(
    steps: &[Step],
    linker: &dyn Linker,
    before_step: &dyn Fn(usize) -> Result<(), String>,
) -> Result<Applied, String> {
    let mut copies = Vec::new();
    // Each link's outcome, by entry name: a copy or a link. Every marker
    // written records them, and the last one written is rewritten before the
    // preference when a later link's outcome differs from what it recorded.
    let mut outcomes: Vec<(String, bool)> = Vec::new();
    let mut marker: Option<(PathBuf, Marker)> = None;
    let mut written = 0;
    for (index, step) in steps.iter().enumerate() {
        before_step(index)?;
        if matches!(step, Step::Preferences { .. }) {
            settle_marker(&mut marker, &outcomes)?;
        }
        let failed = |error: io::Error| format!("{}: {error}", step.describe());
        match step {
            Step::CreateFolder { path } => fs::create_dir_all(path).map_err(failed)?,
            Step::Marker {
                path,
                marker: wanted,
            } => {
                let recorded = with_outcomes(wanted, &outcomes);
                write_entry(path, &recorded.to_bytes()?).map_err(failed)?;
                marker = Some((path.clone(), recorded));
            }
            Step::Write { path, bytes } | Step::Preferences { path, bytes, .. } => {
                write_entry(path, bytes).map_err(failed)?;
            }
            Step::Link { path, target, dir } => {
                remove_entry(path).map_err(failed)?;
                let copied = match linker.link(target, path, *dir) {
                    Ok(()) => false,
                    Err(_) => {
                        copy_tree(target, path).map_err(failed)?;
                        copies.push(path.clone());
                        true
                    }
                };
                outcomes.push((file_name(path), copied));
            }
            Step::Remove { path } => remove_entry(path).map_err(failed)?,
        }
        written += 1;
    }
    settle_marker(&mut marker, &outcomes)?;
    Ok(Applied { written, copies })
}

/// `marker` with each link's outcome in its copies.
fn with_outcomes(marker: &Marker, outcomes: &[(String, bool)]) -> Marker {
    let mut recorded = marker.clone();
    for (name, copied) in outcomes {
        recorded.copies.retain(|entry| entry != name);
        if *copied {
            recorded.copies.push(name.clone());
        }
    }
    recorded
}

fn settle_marker(
    marker: &mut Option<(PathBuf, Marker)>,
    outcomes: &[(String, bool)],
) -> Result<(), String> {
    let Some((path, recorded)) = marker.as_mut() else {
        return Ok(());
    };
    let settled = with_outcomes(recorded, outcomes);
    if settled != *recorded {
        write_entry(path, &settled.to_bytes()?)
            .map_err(|error| format!("write {}: {error}", path.display()))?;
        *recorded = settled;
    }
    Ok(())
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Write `bytes` at `path` whole: through a scratch file renamed into place,
/// after removing whatever link or folder stood there.
fn write_entry(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    if fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink() || meta.is_dir()) {
        remove_entry(path)?;
    }
    let scratch = path.with_file_name(format!(".{}.{}.tmp", file_name(path), std::process::id()));
    fs::write(&scratch, bytes)?;
    fs::rename(&scratch, path).inspect_err(|_| {
        let _ = fs::remove_file(&scratch);
    })
}

/// Remove what stands at `path`: a link as a link, never walking into its
/// target; a folder with its contents; a file. Nothing there is no error.
pub(super) fn remove_entry(path: &Path) -> io::Result<()> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if meta.file_type().is_symlink() {
        // Windows removes a directory link or junction as a directory.
        return fs::remove_file(path).or_else(|error| {
            if cfg!(windows) {
                fs::remove_dir(path)
            } else {
                Err(error)
            }
        });
    }
    if meta.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

/// Copy `from`, a file or a folder, to `to`, following links inside it.
fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    if from.is_dir() {
        fs::create_dir_all(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            copy_tree(&entry.path(), &to.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        fs::copy(from, to).map(|_| ())
    }
}

/// Whether `copy` holds what `source` does: the same bytes, or the same
/// names holding the same bytes, all the way down.
pub(super) fn same_tree(source: &Path, copy: &Path) -> bool {
    if fs::symlink_metadata(copy).is_ok_and(|meta| meta.file_type().is_symlink()) {
        return false;
    }
    if source.is_dir() {
        let names = |dir: &Path| -> Option<Vec<std::ffi::OsString>> {
            let mut names = fs::read_dir(dir)
                .ok()?
                .map(|entry| entry.map(|entry| entry.file_name()))
                .collect::<Result<Vec<_>, _>>()
                .ok()?;
            names.sort();
            Some(names)
        };
        match (names(source), copy.is_dir().then(|| names(copy)).flatten()) {
            (Some(left), Some(right)) if left == right => left
                .iter()
                .all(|name| same_tree(&source.join(name), &copy.join(name))),
            _ => false,
        }
    } else {
        copy.is_file()
            && matches!((fs::read(source), fs::read(copy)), (Ok(left), Ok(right)) if left == right)
    }
}
