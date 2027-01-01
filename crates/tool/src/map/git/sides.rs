//! Which commit each side of a stop comes from. Git leaves a mark that names
//! the commit for some stops and none for others, and a mark can outlive its
//! stop; so each is believed only where its commit holds the very version the
//! index does.
//!
//! See: context/lib/build_pipeline.md §Existing maps and merging

use super::runner::{Repository, Step};
use super::stages::Stages;

/// The three versions of a stop, each by what a reader knows it by. `ours`
/// and `theirs` are as git's index has them, which a rebase swaps.
pub(super) struct Sides {
    pub(super) ours: String,
    pub(super) theirs: String,
    /// The base git stored.
    pub(super) base: String,
    /// The commit `theirs` stands at, where git joined two whole branches and
    /// so each of their common versions counts. Any other stop replays one
    /// change, and the base git stored is the only one.
    pub(super) joined: Option<String>,
}

/// How `theirs` came to the stop.
enum Source {
    /// A merge, or a squash of one branch: the other branch's commit.
    Joined(String),
    /// A rebase or a cherry-pick: the commit replayed, and the branch a
    /// rebase replays.
    Picked(String, Option<String>),
    /// A revert: the commit undone.
    Undone(String),
    /// A stash, its place in the list, its commit and its message.
    Stashed(usize, String, String),
    /// Git records nothing, as for `cherry-pick --no-commit` or a patch.
    Unrecorded,
}

/// The sides of the stop at `path`. Refuses one that joins more than two
/// branches, and a squash whose commit git's message does not name.
pub(super) fn sides(repo: &Repository, path: &str, stages: &Stages) -> Result<Sides, String> {
    let at = At { repo, path, stages };
    let source = at.source()?;
    Ok(at.named(source))
}

/// The sides where nothing but their names is asked: a stop [`sides`] refuses
/// has them unrecorded.
pub(super) fn names(repo: &Repository, path: &str, stages: &Stages) -> Sides {
    let at = At { repo, path, stages };
    at.named(at.source().unwrap_or(Source::Unrecorded))
}

/// Whether the merge that left these versions is the one git is still in the
/// middle of.
pub(super) fn under_way(repo: &Repository, path: &str, stages: &Stages) -> bool {
    let at = At { repo, path, stages };
    at.holds("HEAD", stages.ours.as_deref())
        && !matches!(at.source(), Ok(Source::Unrecorded | Source::Stashed(..)))
}

/// Whether `commit` holds the version `blob` under any name; for no version,
/// whether it lacks `path`.
pub(super) fn holds(repo: &Repository, commit: &str, path: &str, blob: Option<&str>) -> bool {
    let files = repo.files(commit);
    match blob {
        Some(blob) => files.values().any(|held| held == blob),
        None => !files.contains_key(path),
    }
}

struct At<'a> {
    repo: &'a Repository,
    path: &'a str,
    stages: &'a Stages,
}

impl At<'_> {
    fn holds(&self, commit: &str, blob: Option<&str>) -> bool {
        holds(self.repo, commit, self.path, blob)
    }

    fn holds_theirs(&self, commit: &str) -> bool {
        self.holds(commit, self.stages.theirs.as_deref())
    }

    fn source(&self) -> Result<Source, String> {
        let merged = self.repo.note("MERGE_HEAD").unwrap_or_default();
        let merged: Vec<&str> = merged.split_whitespace().collect();
        if merged.len() > 1 {
            return Err(several_at_once());
        }
        if let [commit] = merged[..]
            && self.holds_theirs(commit)
        {
            return Ok(Source::Joined(commit.to_string()));
        }
        let mut picked = self.picked().into_iter();
        if let Some((commit, branch)) = picked.find(|(commit, _)| self.holds_theirs(commit)) {
            return Ok(Source::Picked(commit, branch));
        }
        if let Some(commit) = self.commit("REVERT_HEAD")
            && self
                .parent(&commit, self.stages.theirs.as_deref())
                .is_some()
        {
            return Ok(Source::Undone(commit));
        }
        let squash = self.repo.note("SQUASH_MSG");
        let on_head = self.holds("HEAD", self.stages.ours.as_deref());
        if let Some(commit) = squash.as_deref().and_then(squashed)
            && on_head
            && self.holds_theirs(commit)
        {
            return Ok(Source::Joined(commit.to_string()));
        }
        if let Some(stash) = self.stashed() {
            return Ok(stash);
        }
        // `theirs` is in no commit's tree where git first merged two files
        // of it into one name. Each common version then still counts.
        if let [commit] = merged[..] {
            return Ok(Source::Joined(commit.to_string()));
        }
        match squash {
            // Git squashes several branches in turn, each over the result of
            // those before it.
            Some(_) if !on_head => Err(several_at_once()),
            Some(_) => Err(self.unnamed_squash()),
            None => Ok(Source::Unrecorded),
        }
    }

    fn unnamed_squash(&self) -> String {
        format!(
            "git's squash message, `SQUASH_MSG` in its folder, names no commit that holds the \
             other side's version of this map, so the versions the two branches have in common are \
             not known. Merge by name into this file: `postretro map merge <base> <ours> <theirs> \
             -o <out>`, where <ours> and <out> are this file, <theirs> is the map of the branch \
             squashed, and <base> is the map at the commit `git merge-base HEAD <branch>` prints. \
             Then run `{}`",
            self.repo.command(Step::Add, &[self.path])
        )
    }

    /// The commits a rebase and a cherry-pick stopped at, and the branch the
    /// rebase replays. `REBASE_HEAD` stays behind a finished rebase, so it
    /// counts only while one runs.
    fn picked(&self) -> Vec<(String, Option<String>)> {
        let mut picked = Vec::new();
        let replayed = ["rebase-merge/head-name", "rebase-apply/head-name"]
            .iter()
            .find_map(|name| self.repo.note(name));
        if let Some(replayed) = replayed
            && let Some(commit) = self.commit("REBASE_HEAD")
        {
            let branch = replayed.trim().strip_prefix("refs/heads/");
            picked.push((commit, branch.map(str::to_string)));
        }
        picked.extend(self.commit("CHERRY_PICK_HEAD").map(|commit| (commit, None)));
        picked
    }

    /// The stash that holds `theirs`, made where the base stood.
    fn stashed(&self) -> Option<Source> {
        let listed = self.repo.lines(&["stash", "list", "--format=%H %gs"]);
        listed.iter().enumerate().find_map(|(at, line)| {
            let (commit, message) = line.split_once(' ')?;
            let found = self.holds_theirs(commit)
                && self.holds(&format!("{commit}^1"), self.stages.base.as_deref());
            found.then(|| Source::Stashed(at, commit.to_string(), message.to_string()))
        })
    }

    fn commit(&self, name: &str) -> Option<String> {
        let found = self.repo.lines(&[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{name}^{{commit}}"),
        ]);
        found.into_iter().next()
    }

    /// The parent of `commit` that holds `blob`: a merge commit picked or
    /// undone goes by the one its `-m` named.
    fn parent(&self, commit: &str, blob: Option<&str>) -> Option<String> {
        let parents = self.repo.lines(&["rev-parse", &format!("{commit}^@")]);
        parents.into_iter().find(|parent| self.holds(parent, blob))
    }

    fn named(&self, source: Source) -> Sides {
        let base = self.stages.base.as_deref();
        let stored = || "the common version git stored".to_string();
        let parent = |commit: &str| {
            let parent = self.parent(commit, base);
            parent.map_or_else(stored, |parent| self.titled(&parent))
        };
        let (theirs, base, joined) = match source {
            Source::Joined(commit) => {
                let name = self.branched(&commit, None);
                (name, stored(), Some(commit))
            }
            Source::Picked(commit, branch) => {
                let name = self.branched(&commit, branch);
                (name, parent(&commit), None)
            }
            Source::Undone(commit) => {
                let undone = self.titled(&commit);
                (format!("the revert of {undone}"), undone, None)
            }
            Source::Stashed(at, commit, message) => {
                let base = self.titled(&format!("{commit}^1"));
                (
                    format!("the stash stash@{{{at}}} \"{message}\""),
                    base,
                    None,
                )
            }
            Source::Unrecorded => {
                let name = "the version git brought in, whose commit it does not record";
                (name.to_string(), stored(), None)
            }
        };
        let ours = if self.holds("HEAD", self.stages.ours.as_deref()) {
            self.branched("HEAD", None)
        } else {
            "the version that was staged when git stopped".to_string()
        };
        Sides {
            ours,
            theirs,
            base,
            joined,
        }
    }

    fn titled(&self, commit: &str) -> String {
        titled(self.repo, commit)
    }

    /// A commit and its branch: the one given, or one that stands at it.
    fn branched(&self, commit: &str, branch: Option<String>) -> String {
        let title = self.titled(commit);
        match branch.or_else(|| self.branch_at(commit)) {
            Some(branch) => format!("{title} (branch {branch})"),
            None => title,
        }
    }

    /// A branch that stands at `commit`: the one checked out, else a local
    /// one, else a remote's.
    fn branch_at(&self, commit: &str) -> Option<String> {
        let found = self.repo.lines(&[
            "for-each-ref",
            &format!("--points-at={commit}"),
            // A remote's own `HEAD` is a symref, and no branch.
            "--format=%(HEAD)%(if)%(symref)%(then)%(else)%(refname:short)%(end)",
            "refs/heads",
            "refs/remotes",
        ]);
        let current = found.iter().find(|line| line.starts_with('*'));
        let named = current.or_else(|| found.iter().find(|line| line.len() > 1))?;
        Some(named[1..].to_string())
    }
}

/// A commit for a reader: its short hash and its subject.
pub(super) fn titled(repo: &Repository, commit: &str) -> String {
    let found = repo.lines(&[
        "log",
        "-1",
        "--no-show-signature",
        "--encoding=UTF-8",
        "--format=%h %s",
        commit,
        "--",
    ]);
    match found.first().and_then(|line| line.split_once(' ')) {
        Some((hash, subject)) => format!("commit {hash} \"{subject}\""),
        None => format!("commit {commit}"),
    }
}

/// The branch's own commit in a squash message, which lists the newest first
/// and indents what each commit says.
fn squashed(message: &str) -> Option<&str> {
    let named = message
        .lines()
        .find_map(|line| line.strip_prefix("commit "))?
        .trim();
    (named.len() >= 40 && named.bytes().all(|byte| byte.is_ascii_hexdigit())).then_some(named)
}

fn several_at_once() -> String {
    "git was merging several branches at once. It does that as text, and the version it stopped \
     at is no branch's own. `git reset --merge` takes the merge back, with whatever was settled \
     in it; then merge one branch at a time"
        .to_string()
}
