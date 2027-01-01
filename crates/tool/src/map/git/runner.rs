//! Running git: on the repository that holds a file, wherever the tool runs
//! from, and the commands a message names for the user to run.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::map::index::descriptor::shell_word;

/// Variables `git rev-parse --local-env-vars` lists: each one redirects which
/// repository, object store, index or config git reads. A hook or wrapper can
/// set them, so `git` clears all of them and finds the repository from the
/// map's own folder.
const GIT_LOCAL_ENV_VARS: [&str; 15] = [
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_CONFIG",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
    "GIT_OBJECT_DIRECTORY",
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_GRAFT_FILE",
    "GIT_INDEX_FILE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_REPLACE_REF_BASE",
    "GIT_PREFIX",
    "GIT_SHALLOW_FILE",
    "GIT_COMMON_DIR",
];

/// `git` run against the repository holding `directory`, with the caller's
/// repository variables cleared so they cannot point it elsewhere.
pub(super) fn git(directory: &Path) -> Command {
    let mut command = Command::new("git");
    command.arg("-C").arg(directory);
    for name in GIT_LOCAL_ENV_VARS {
        command.env_remove(name);
    }
    command
}

/// The top of the work tree a folder stands in, found without running git:
/// the nearest folder that holds a `.git`, which a linked work tree has as a
/// file.
pub(super) fn top_above(folder: &Path) -> Option<&Path> {
    folder
        .ancestors()
        .find(|folder| folder.join(".git").exists())
}

/// Why no repository answers for a file.
pub(crate) enum NoRepository {
    /// The command did not start.
    NoGit(std::io::Error),
    /// Git found no work tree, or would not read the one it found; its words.
    NoWorkTree(String),
    /// The file's real path lies outside the work tree git named.
    Elsewhere,
}

impl fmt::Display for NoRepository {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoGit(error) => write!(formatter, "could not run git: {error}"),
            Self::NoWorkTree(_) => formatter.write_str("the map is not inside a git work tree"),
            Self::Elsewhere => formatter.write_str("the map is not inside its git work tree"),
        }
    }
}

/// The repository whose work tree holds a file.
pub(crate) struct Repository {
    /// The top of the work tree, its real path.
    pub(crate) root: PathBuf,
    /// Where git keeps this work tree's `MERGE_HEAD` and its like.
    folder: PathBuf,
}

impl Repository {
    /// The repository that holds `real`, a canonical path, and the file's
    /// path in it as git spells one: from the top, parted by `/` on every
    /// platform.
    pub(crate) fn holding(real: &Path) -> Result<(Self, String), NoRepository> {
        let folder = real.parent().unwrap_or(Path::new("/"));
        let output = git(folder)
            .args(["rev-parse", "--show-toplevel", "--absolute-git-dir"])
            .output()
            .map_err(NoRepository::NoGit)?;
        if !output.status.success() {
            return Err(NoRepository::NoWorkTree(words(&output.stderr)));
        }
        let printed = String::from_utf8_lossy(&output.stdout);
        let printed = printed.trim_end_matches(['\n', '\r']);
        let (top, folder) = printed
            .rsplit_once('\n')
            .ok_or_else(|| NoRepository::NoWorkTree(words(&output.stderr)))?;
        let top = PathBuf::from(top.trim_end_matches('\r'));
        let root = std::fs::canonicalize(&top).unwrap_or(top);
        let path = path_from(&root, real).ok_or(NoRepository::Elsewhere)?;
        let folder = PathBuf::from(folder);
        Ok((Self { root, folder }, path))
    }

    /// The top of the work tree for a reader.
    pub(super) fn shown_root(&self) -> String {
        shell_word(&shown(&self.root)).into_owned()
    }

    /// `git` at the top of the work tree.
    pub(crate) fn git(&self) -> Command {
        git(&self.root)
    }

    /// What git prints for `args`; where it fails, its own words.
    pub(super) fn read(&self, args: &[&str]) -> Result<Vec<u8>, String> {
        let output = self
            .git()
            .args(args)
            .output()
            .map_err(|error| format!("could not run git: {error}"))?;
        if output.status.success() {
            return Ok(output.stdout);
        }
        let verb = args.first().copied().unwrap_or_default();
        Err(format!("git {verb} failed: {}", words(&output.stderr)))
    }

    /// What git prints for `args`, one item a line; nothing where it fails.
    pub(super) fn lines(&self, args: &[&str]) -> Vec<String> {
        let printed = self.read(args).unwrap_or_default();
        let printed = String::from_utf8_lossy(&printed);
        printed.lines().map(str::to_string).collect()
    }

    /// Every commit that `HEAD` and `theirs` both came from last: several
    /// where the two merged each other, none where they share no history.
    pub(super) fn common(&self, theirs: &str) -> Result<Vec<String>, String> {
        let output = self
            .git()
            .args(["merge-base", "--all", "HEAD", theirs])
            .output()
            .map_err(|error| format!("could not run git: {error}"))?;
        // Status 1 says that there is none.
        if !matches!(output.status.code(), Some(0 | 1)) {
            return Err(format!("git merge-base failed: {}", words(&output.stderr)));
        }
        let printed = String::from_utf8_lossy(&output.stdout);
        Ok(printed.lines().map(str::to_string).collect())
    }

    /// The text of a file in git's own folder, such as `MERGE_HEAD`.
    pub(super) fn note(&self, name: &str) -> Option<String> {
        std::fs::read_to_string(self.folder.join(name)).ok()
    }

    /// The text of the blob `id`. It holds the line ends git stored.
    pub(super) fn text(&self, id: &str) -> Result<String, String> {
        String::from_utf8(self.read(&["cat-file", "blob", id])?)
            .map_err(|_| format!("git's version {id} of the map is not UTF-8 text"))
    }

    /// Each file of `commit`'s tree, by its path, with its blob. Empty where
    /// it names no commit.
    pub(super) fn files(&self, commit: &str) -> BTreeMap<String, String> {
        let listed = self
            .read(&["ls-tree", "-r", "-z", "--full-tree", commit])
            .unwrap_or_default();
        String::from_utf8_lossy(&listed)
            .split('\0')
            .filter_map(|entry| {
                let (about, path) = entry.split_once('\t')?;
                Some((path.to_string(), about.split(' ').nth(2)?.to_string()))
            })
            .collect()
    }

    /// `step` on `paths` as one runs it from the current folder, each path
    /// given from the top of the work tree.
    pub(super) fn command(&self, step: Step, paths: &[&str]) -> String {
        command(&self.root, step, paths)
    }
}

/// A git command a message names for the user to run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    Add,
    Remove,
    /// The `ours` git stopped with, back in the file.
    TakeOurs,
    /// Each version of a stop, written to a file of its own.
    WriteOut,
    /// A stop that a `git add` ended, back again.
    Reopen,
}

impl Step {
    fn words(self) -> &'static str {
        match self {
            Self::Add => "add --",
            Self::Remove => "rm --",
            Self::TakeOurs => "checkout --ours --",
            Self::WriteOut => "checkout-index --temp --stage=all --",
            // Before 2.43 git reads a `--` here as a path, and then writes
            // no index.
            Self::Reopen => "update-index --unresolve",
        }
    }

    /// Whether git reads `path` as a pattern here, which may match other
    /// files too.
    fn is_pattern(self, path: &str) -> bool {
        let takes_patterns = matches!(self, Self::Add | Self::Remove | Self::TakeOurs);
        takes_patterns && (path.starts_with(':') || path.contains(['*', '?', '[', '\\']))
    }
}

/// [`Repository::command`] for the work tree whose top is `root`.
pub(super) fn command(root: &Path, step: Step, paths: &[&str]) -> String {
    let current = std::env::current_dir().and_then(std::fs::canonicalize);
    command_from(current.ok().as_deref(), root, step, paths)
}

/// From a folder of the same work tree a path reads from that folder, as git
/// takes it; from any other place git must be told where to look.
pub(super) fn command_from(
    current: Option<&Path>,
    root: &Path,
    step: Step,
    paths: &[&str],
) -> String {
    let inside = current
        .filter(|current| top_above(current) == Some(root))
        .and_then(|current| path_from(root, current));
    let mut out = match inside {
        Some(_) => "git ".to_string(),
        None => format!("git -C {} ", shell_word(&shown(root))),
    };
    let inside = inside.unwrap_or_default();
    let folders: Vec<&str> = inside.split('/').filter(|part| !part.is_empty()).collect();
    let from_here = |path: &&str| {
        let parts: Vec<&str> = path.split('/').collect();
        let shared = folders
            .iter()
            .zip(&parts[..parts.len() - 1])
            .take_while(|(folder, part)| folder == part)
            .count();
        let mut from = vec![".."; folders.len() - shared];
        from.extend(&parts[shared..]);
        from.join("/")
    };
    let paths: Vec<String> = paths.iter().map(from_here).collect();
    if paths.iter().any(|path| step.is_pattern(path)) {
        out.push_str("--literal-pathspecs ");
    }
    out.push_str(step.words());
    for path in paths {
        // Without a `--` before it, git would read such a name as a flag.
        let flag = path.starts_with('-') && !step.words().ends_with("--");
        let path = if flag { format!("./{path}") } else { path };
        out.push(' ');
        out.push_str(&shell_word(&path));
    }
    out
}

/// `path` from `root`, parted by `/`.
pub(super) fn path_from(root: &Path, path: &Path) -> Option<String> {
    let parts: Vec<String> = path
        .strip_prefix(root)
        .ok()?
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    Some(parts.join("/"))
}

/// A canonical path as a shell takes it: Windows marks one with `\\?\`,
/// which git's `-C` does not read.
fn shown(path: &Path) -> String {
    let text = path.display().to_string();
    match text.strip_prefix(r"\\?\") {
        Some(plain) => plain.to_string(),
        None => text,
    }
}

/// What git said on stderr, trimmed.
fn words(stderr: &[u8]) -> String {
    String::from_utf8_lossy(stderr).trim().to_string()
}
