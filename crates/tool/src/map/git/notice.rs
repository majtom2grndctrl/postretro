//! The notice that git is still stopped over a map: the file there reads as
//! a sound map, and a commit would drop what the other side changed.
//!
//! See: context/lib/build_pipeline.md §Existing maps and merging

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::runner::{Step, command, git, path_from, top_above};
use super::stages::{self, Stages};
use crate::map::index::descriptor::shell_word;

/// The files git is stopped over in each repository a run met. Git is asked
/// once a repository, and any failure of it reads as no stop: the notice
/// helps a run, and never stands in its way.
#[derive(Default)]
pub(crate) struct Stops {
    /// By the top of the work tree, each path as git spells it.
    found: RefCell<BTreeMap<PathBuf, BTreeMap<String, Stages>>>,
}

impl Stops {
    /// Ask git afresh: a new run begins.
    pub(crate) fn forget(&self) {
        self.found.borrow_mut().clear();
    }

    /// The notice as `--json` lists it, where git is stopped over `map`;
    /// `file` is the path as typed.
    pub(crate) fn messages(&self, map: &Path, file: &str) -> Vec<String> {
        let Some(Stopped {
            add,
            remove,
            merges,
        }) = self.stopped(map)
        else {
            return Vec::new();
        };
        if !merges {
            return vec![format!(
                "warning: git is stopped over this map, as one side deleted it or gave it \
                 another name. `postretro map merge {}` says what to do; `{add}` keeps the map \
                 as it is, and `{remove}` deletes it.",
                shell_word(file)
            )];
        }
        vec![format!(
            "warning: git is stopped over this map. Run `postretro map merge {}`, then `{add}`, or \
             that `git add` alone where the map is merged already; a commit before the merge \
             drops what the other side changed.",
            shell_word(file)
        )]
    }

    /// [`Stops::messages`] as stderr lines, each under the tool's prefix and
    /// the path as typed.
    pub(crate) fn warning(&self, map: &Path, file: &str) -> String {
        self.messages(map, file)
            .iter()
            .map(|message| format!("postretro map: {file}: {message}\n"))
            .collect()
    }

    /// How git is stopped over `map`, where it is.
    fn stopped(&self, map: &Path) -> Option<Stopped> {
        let real = std::fs::canonicalize(map).ok()?;
        let root = top_above(real.parent()?)?;
        let path = path_from(root, &real)?;
        let mut found = self.found.borrow_mut();
        let stopped = found
            .entry(root.to_path_buf())
            .or_insert_with(|| ask(root).unwrap_or_default());
        let stages = stopped.get(&path)?;
        Some(Stopped {
            add: command(root, Step::Add, &[&path]),
            remove: command(root, Step::Remove, &[&path]),
            merges: stages.ours.is_some() && stages.theirs.is_some(),
        })
    }
}

struct Stopped {
    /// The command that stages the map.
    add: String,
    /// The one that stages it as gone.
    remove: String,
    /// Whether each side has the map, under this name.
    merges: bool,
}

fn ask(root: &Path) -> Option<BTreeMap<String, Stages>> {
    let output = git(root).args(stages::UNMERGED).output().ok()?;
    let held = stages::read(&output.stdout);
    output.status.success().then_some(held)
}
