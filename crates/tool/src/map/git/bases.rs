//! The common versions a merge is judged against.
//!
//! See: context/lib/build_pipeline.md §Existing maps and merging

use super::runner::Repository;
use super::sides::{Sides, titled};
use super::stages::Stages;

/// A version both sides started from.
pub(crate) struct Base {
    /// Its commit, for a reader.
    pub(crate) name: String,
    /// The map there, with the line ends git stored. `None` where that commit
    /// has no such map, or both sides added the file.
    pub(crate) text: Option<String>,
    pub(super) blob: Option<String>,
}

/// Every version the merge of `path` must be judged against, never none. It
/// is the one git stored, save where git joined two branches with more than
/// one common version. There git stores an older one yet, against which an
/// undo of what both had reads as no change.
pub(super) fn bases(
    repo: &Repository,
    path: &str,
    stages: &Stages,
    sides: &Sides,
) -> Result<Vec<Base>, String> {
    let mut stored = Base::read(repo, sides.base.clone(), stages.base.clone())?;
    let Some(theirs) = &sides.joined else {
        return Ok(vec![stored]);
    };
    match &repo.common(theirs)?[..] {
        [] => {
            stored.name = "no common version".to_string();
            Ok(vec![stored])
        }
        [commit] => {
            stored.name = titled(repo, commit);
            Ok(vec![stored])
        }
        several => {
            let mut bases: Vec<Base> = Vec::new();
            for commit in several {
                let blob = blob_at(repo, commit, path, theirs);
                // One version is judged against once.
                if bases.iter().all(|base| base.blob != blob) {
                    bases.push(Base::read(repo, titled(repo, commit), blob)?);
                }
            }
            Ok(bases)
        }
    }
}

impl Base {
    fn read(repo: &Repository, name: String, blob: Option<String>) -> Result<Self, String> {
        let text = blob.as_deref().map(|blob| repo.text(blob)).transpose()?;
        Ok(Self { name, text, blob })
    }
}

/// The map's version at a common commit. `path` is its name after the merge:
/// where the commit has no such file, git's own comparison with each side
/// tells which one was renamed to it since. Two sides that say different
/// files leave it untold.
fn blob_at(repo: &Repository, commit: &str, path: &str, theirs: &str) -> Option<String> {
    let files = repo.files(commit);
    if let Some(blob) = files.get(path) {
        return Some(blob.clone());
    }
    let mut named = ["HEAD", theirs]
        .into_iter()
        .filter_map(|side| renamed_to(repo, commit, side, path));
    let first = named.next()?;
    if named.any(|other| other != first) {
        return None;
    }
    files.get(&first).cloned()
}

/// The file of `commit` that `side` has under the name `path`.
fn renamed_to(repo: &Repository, commit: &str, side: &str, path: &str) -> Option<String> {
    let found = repo
        .read(&[
            "diff-tree",
            "-r",
            "-z",
            "-M",
            "-l0",
            "--diff-filter=R",
            "--name-status",
            commit,
            side,
        ])
        .ok()?;
    let found = String::from_utf8_lossy(&found);
    // A similarity, the old name, the new name.
    let fields: Vec<&str> = found.split('\0').collect();
    let (renames, _) = fields.as_chunks();
    renames
        .iter()
        .find(|[_, _, new]| *new == path)
        .map(|[_, old, _]| old.to_string())
}
