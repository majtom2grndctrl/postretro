//! Carrying out an install's steps. An entry is replaced, never written
//! through: a link at an entry's path is removed as a link before anything
//! lands there, and its target keeps its bytes.
//!
//! See: context/lib/build_pipeline.md §The project marker

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::marker::Marker;
use super::preferences::{self, path_key};

pub(super) enum Step {
    CreateFolder {
        path: PathBuf,
    },
    /// The install marker: written before the folder's other entries, again
    /// once the entries have settled, and, after a rename within the folder,
    /// once more after the preference, recording the new name.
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
    /// `game`'s path set and each `removed` name's key gone. The file is
    /// read again when the step runs, so a write TrenchBroom made since the
    /// plan is kept; `path` is where the plan found it.
    Preferences {
        user_folder: PathBuf,
        path: PathBuf,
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

/// A junction through `cmd`'s `mklink /J`. `cmd` parses its own command
/// line, so each path is quoted here, verbatim; a path `cmd` would misread
/// (a `"`, or a `%` it expands even inside quotes) is an error, and the
/// entry falls back to a copy. `/D` skips any AutoRun command, and `/V:OFF`
/// keeps delayed expansion from reading a `!` in a path.
#[cfg(windows)]
fn junction(target: &Path, link: &Path) -> io::Result<()> {
    use std::os::windows::process::CommandExt;

    let quoted = |path: &Path| -> io::Result<String> {
        let text = path
            .to_str()
            .ok_or_else(|| io::Error::other("a path that is not Unicode"))?;
        // The plain form of a canonical path, as a user would type it.
        let text = super::plan::without_verbatim_prefix(text);
        if text.contains(['"', '%']) {
            return Err(io::Error::other("a path cmd cannot quote"));
        }
        Ok(format!("\"{text}\""))
    };
    let command = format!("mklink /J {} {}", quoted(link)?, quoted(target)?);
    let status = std::process::Command::new("cmd")
        .args(["/D", "/V:OFF", "/C"])
        .raw_arg(command)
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
    /// Steps that wrote: all of them, less a preference step that found
    /// the file already as wanted.
    pub(super) written: usize,
    /// Entries copied because a link was refused.
    pub(super) copies: Vec<PathBuf>,
}

/// A run that failed partway: the steps before `done` ran. `done` equal to
/// the step count means every step ran and recording their outcome in the
/// marker failed.
pub(super) struct Stopped {
    pub(super) done: usize,
    pub(super) error: String,
    /// Entries copied before the stop because a link was refused.
    pub(super) copies: Vec<PathBuf>,
}

/// Run `steps` in order. `before_step` runs ahead of each, by index: a
/// test's way to stop a run partway.
pub(super) fn apply(
    steps: &[Step],
    linker: &dyn Linker,
    before_step: &dyn Fn(usize) -> Result<(), String>,
) -> Result<Applied, Stopped> {
    let mut applied = Applied {
        written: 0,
        copies: Vec::new(),
    };
    match run_steps(steps, linker, before_step, &mut applied) {
        Ok(()) => Ok(applied),
        Err(mut stopped) => {
            stopped.copies = applied.copies;
            Err(stopped)
        }
    }
}

fn run_steps(
    steps: &[Step],
    linker: &dyn Linker,
    before_step: &dyn Fn(usize) -> Result<(), String>,
    applied: &mut Applied,
) -> Result<(), Stopped> {
    // Each link's outcome, by entry name: a copy or a link. Every marker
    // written records them, and the last one written is rewritten before the
    // preference when a later link's outcome differs from what it recorded.
    let mut outcomes: Vec<(String, bool)> = Vec::new();
    let mut marker: Option<(PathBuf, Marker)> = None;
    for (index, step) in steps.iter().enumerate() {
        let stopped = |error: String| Stopped {
            done: index,
            error,
            copies: Vec::new(),
        };
        // Settled ahead of the stop hook too, so a run stopped at the
        // preference has recorded every copy it made.
        if matches!(step, Step::Preferences { .. }) {
            settle_marker(&mut marker, &outcomes).map_err(stopped)?;
        }
        before_step(index).map_err(stopped)?;
        let failed = |error: io::Error| stopped(format!("{}: {error}", step.describe()));
        match step {
            Step::CreateFolder { path } => fs::create_dir_all(path).map_err(failed)?,
            Step::Marker {
                path,
                marker: wanted,
            } => {
                let recorded = with_outcomes(wanted, &outcomes);
                let bytes = recorded.to_bytes().map_err(stopped)?;
                write_entry(path, &bytes).map_err(failed)?;
                marker = Some((path.clone(), recorded));
            }
            Step::Write { path, bytes } => write_entry(path, bytes).map_err(failed)?,
            Step::Link { path, target, dir } => {
                remove_entry(path).map_err(failed)?;
                let copied = match linker.link(target, path, *dir) {
                    Ok(()) => false,
                    Err(_) => {
                        copy_into_place(target, path).map_err(failed)?;
                        applied.copies.push(path.clone());
                        true
                    }
                };
                outcomes.push((file_name(path), copied));
            }
            Step::Remove { path } => remove_entry(path).map_err(failed)?,
            Step::Preferences {
                user_folder,
                game,
                content,
                removed,
                ..
            } => {
                let current = preferences::read(user_folder)
                    .map_err(|error| stopped(format!("{}: {error}", step.describe())))?;
                // Already as wanted: TrenchBroom, or another run, wrote it.
                let Some(bytes) = current.updated(game, content, removed) else {
                    continue;
                };
                write_entry(&current.path, &bytes).map_err(failed)?;
            }
        }
        applied.written += 1;
    }
    settle_marker(&mut marker, &outcomes).map_err(|error| Stopped {
        done: steps.len(),
        error,
        copies: Vec::new(),
    })
}

/// `marker` with each link's outcome in its copies, kept sorted as `plan`
/// keeps them, so a run that changes nothing compares equal.
fn with_outcomes(marker: &Marker, outcomes: &[(String, bool)]) -> Marker {
    let mut recorded = marker.clone();
    for (name, copied) in outcomes {
        recorded.copies.retain(|entry| entry != name);
        if *copied {
            recorded.copies.push(name.clone());
        }
    }
    recorded.copies.sort();
    recorded.copies.dedup();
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

/// Marks a scratch name: `.<entry>.postretro-<pid>.tmp`.
const SCRATCH_TAG: &str = ".postretro-";

/// The scratch path an entry is built at before it is renamed into place:
/// hidden, beside the entry, and named for this process, so two runs never
/// share one.
fn scratch_path(path: &Path) -> PathBuf {
    path.with_file_name(format!(
        ".{}{SCRATCH_TAG}{}.tmp",
        file_name(path),
        std::process::id()
    ))
}

/// Whether `name` is a scratch name some run of the install left behind.
pub(super) fn is_scratch(name: &str) -> bool {
    name.starts_with('.')
        && name
            .strip_suffix(".tmp")
            .and_then(|rest| rest.rsplit_once(SCRATCH_TAG))
            .is_some_and(|(_, pid)| {
                !pid.is_empty() && pid.bytes().all(|byte| byte.is_ascii_digit())
            })
}

/// Write `bytes` at `path` whole: through a scratch file renamed into place,
/// after removing whatever link or folder stood there. A failed write leaves
/// no scratch file behind.
fn write_entry(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    if fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink() || meta.is_dir()) {
        remove_entry(path)?;
    }
    let scratch = scratch_path(path);
    let result = fs::write(&scratch, bytes).and_then(|()| fs::rename(&scratch, path));
    if result.is_err() {
        let _ = fs::remove_file(&scratch);
    }
    result
}

/// Copy `source` to `path` as a link's fallback: into a scratch path, then
/// renamed into place, so the copy never follows a link that appeared at
/// `path` meanwhile, as another run's might, into its target.
fn copy_into_place(source: &Path, path: &Path) -> io::Result<()> {
    let scratch = scratch_path(path);
    remove_entry(&scratch)?;
    let result = copy_tree(source, &scratch)
        .and_then(|()| remove_entry(path))
        .and_then(|()| fs::rename(&scratch, path));
    if result.is_err() {
        let _ = remove_entry(&scratch);
    }
    result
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scratch_names_are_known_as_scratch_and_entries_are_not() {
        let scratch = scratch_path(Path::new("/tb/games/Postretro/GameConfig.cfg"));
        assert!(is_scratch(&file_name(&scratch)), "{}", scratch.display());
        for entry in [
            "GameConfig.cfg",
            ".tmp",
            ".a.postretro-x.tmp",
            "a.postretro-12.tmp",
        ] {
            assert!(!is_scratch(entry), "{entry}");
        }
    }
}
