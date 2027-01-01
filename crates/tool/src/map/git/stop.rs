//! One map git stopped over, read whole: the versions to merge, what each is
//! called, and the command that stages the result.
//!
//! See: context/lib/build_pipeline.md §Existing maps and merging

use std::path::{Path, PathBuf};

use super::bases::{Base, bases};
use super::refusals::{File, outside};
use super::runner::{Repository, Step};
use super::sides::sides;
use super::stages;
use crate::map::save;

/// A merge git left open over one map. Each text from git holds the line
/// ends git stored, which the file's may differ from.
pub(crate) struct Stop {
    /// Each common version the merge must be judged against, at least one.
    pub(crate) bases: Vec<Base>,
    /// What the file on disk holds now, which is the merge's `ours`. Its name
    /// is that of the version git stopped with.
    pub(crate) ours: Version,
    /// The `ours` git stopped with, where the file was changed since. Line
    /// ends alone are no change.
    pub(crate) stopped_with: Option<String>,
    pub(crate) theirs: Version,
    /// The command that stages the map, as one runs it from the current
    /// folder.
    pub(crate) add: String,
    /// The command that writes each version git holds to a file.
    pub(crate) write_out: String,
}

/// One side's map.
pub(crate) struct Version {
    /// Its commit where git records one, never `ours` or `theirs`: a rebase
    /// swaps them.
    pub(crate) name: String,
    pub(crate) text: String,
}

/// Read the stop over `map`, a path as typed. An error is the whole of a
/// refusal, without the map's name; git's index, work tree and repository
/// stay as they were.
pub(crate) fn stop(map: &Path) -> Result<Stop, String> {
    let real = real(map)?;
    let (repo, path) = Repository::holding(&real).map_err(|none| outside(&none))?;
    let file = File {
        repo: &repo,
        path: &path,
        map,
    };
    let open = stages::read(&repo.read(&stages::UNMERGED)?);
    let Some(stages) = open.get(&path) else {
        return Err(file.not_stopped(&open));
    };
    let (ours, theirs) = match (&stages.base, &stages.ours, &stages.theirs) {
        (_, Some(ours), Some(theirs)) => (ours, theirs),
        (Some(_), None, None) | (None, _, _) => return Err(file.renamed(&open)),
        (Some(_), _, _) => return Err(file.deleted(stages)),
    };
    if !real.exists() {
        return Err(file.gone());
    }
    // First: a merge that cannot be taken up leaves marks in the file too.
    let sides = sides(&repo, &path, stages)?;
    let held = save::open(&real)?.text;
    if is_marked(&held) {
        return Err(file.marked());
    }

    let bases = bases(&repo, &path, stages, &sides)?;
    let stored = repo.text(ours)?;
    let theirs_text = repo.text(theirs)?;
    let disk = Disk {
        text: &held,
        blob: blob(&repo, &path, &real),
    };
    let stopped_with = if disk.holds(ours, &stored) {
        None
    } else {
        // The file took another version of the stop whole, as `git checkout
        // --theirs` leaves it: `ours` would go and nothing would say so.
        let versions = bases.iter().filter_map(|base| {
            let (blob, text) = (base.blob.as_ref()?, base.text.as_ref()?);
            Some((&base.name, blob, text))
        });
        let mut versions = [(&sides.theirs, theirs, &theirs_text)]
            .into_iter()
            .chain(versions);
        if let Some((name, ..)) = versions.find(|(_, blob, text)| disk.holds(blob, text)) {
            return Err(file.replaced(name, &sides.ours));
        }
        Some(stored)
    };
    Ok(Stop {
        bases,
        ours: Version {
            name: sides.ours,
            text: held,
        },
        stopped_with,
        theirs: Version {
            name: sides.theirs,
            text: theirs_text,
        },
        add: file.command(Step::Add),
        write_out: file.command(Step::WriteOut),
    })
}

/// The file's real path. One that is gone has its folder's: git may hold
/// versions of it still.
fn real(map: &Path) -> Result<PathBuf, String> {
    std::fs::canonicalize(map).or_else(|error| {
        let folder = match map.parent() {
            Some(folder) if folder != Path::new("") => folder,
            _ => Path::new("."),
        };
        let folder = std::fs::canonicalize(folder).ok();
        folder
            .zip(map.file_name())
            .map(|(folder, name)| folder.join(name))
            .ok_or_else(|| error.to_string())
    })
}

/// The file as it stands, to compare with git's versions.
struct Disk<'a> {
    text: &'a str,
    /// The blob `git add` would make of it, by the conversions the
    /// repository sets.
    blob: Option<String>,
}

impl Disk<'_> {
    /// Whether the file is the version `blob`, of `text`. The blob alone does
    /// not tell: `git hash-object` turns CRLF to LF also where git stored the
    /// map with CRLF, which `git add` leaves as it is.
    fn holds(&self, blob: &str, text: &str) -> bool {
        self.blob.as_deref() == Some(blob)
            || self.text.replace("\r\n", "\n") == text.replace("\r\n", "\n")
    }
}

fn blob(repo: &Repository, path: &str, real: &Path) -> Option<String> {
    let filtered = format!("--path={path}");
    let found = repo.lines(&["hash-object", &filtered, "--", &real.to_string_lossy()]);
    found.into_iter().next()
}

/// Whether git wrote conflict marks into the file. No line of a map starts
/// like one.
fn is_marked(text: &str) -> bool {
    let has = |mark: &str| text.lines().any(|line| line.starts_with(mark));
    has("<<<<<<<") && has(">>>>>>>")
}
