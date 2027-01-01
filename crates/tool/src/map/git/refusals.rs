//! Why a map cannot be merged out of git, and what to do instead.
//!
//! See: context/lib/build_pipeline.md §Existing maps and merging

use std::collections::BTreeMap;
use std::path::Path;

use super::runner::{NoRepository, Repository, Step};
use super::sides::{holds, names, under_way};
use super::stages::{self, Stages};
use crate::map::index::descriptor::shell_word;

/// The form that needs no git.
const BY_NAME: &str = "`postretro map merge <base> <ours> <theirs> -o <out>`";

/// No repository answers for the map.
pub(super) fn outside(none: &NoRepository) -> String {
    let said = match none {
        NoRepository::NoWorkTree(said) if !said.is_empty() => format!(" (git says: {said})"),
        _ => String::new(),
    };
    format!("{none}{said}. Without git, name the three versions: {BY_NAME}")
}

/// The map a refusal speaks of.
pub(super) struct File<'a> {
    pub(super) repo: &'a Repository,
    /// As git spells it.
    pub(super) path: &'a str,
    /// As typed.
    pub(super) map: &'a Path,
}

impl File<'_> {
    /// `step` on the map.
    pub(super) fn command(&self, step: Step) -> String {
        self.repo.command(step, &[self.path])
    }

    fn merge(&self) -> String {
        let map = self.map.display().to_string();
        format!("postretro map merge {}", shell_word(&map))
    }

    /// Git holds no open stop over the map, given those it does.
    pub(super) fn not_stopped(&self, open: &BTreeMap<String, Stages>) -> String {
        if let Some(staged) = self.staged() {
            return staged;
        }
        let maps = open.keys().filter(|path| path.ends_with(".map"));
        let maps: Vec<&str> = maps.map(String::as_str).collect();
        let others = if maps.is_empty() {
            String::new()
        } else {
            format!("; it is stopped over {}", maps.join(", "))
        };
        format!(
            "git is not stopped over this map, so it holds nothing to merge here{others}. For a \
             merge that is committed already, name the three versions: {BY_NAME}"
        )
    }

    /// The map was staged during a stop that no commit followed: `HEAD` still
    /// holds its `ours`.
    fn staged(&self) -> Option<String> {
        let settled = stages::read(&self.repo.read(&stages::SETTLED).ok()?);
        let stages = settled.get(self.path)?;
        if !holds(self.repo, "HEAD", self.path, stages.ours.as_deref()) {
            return None;
        }
        // A merge that kept `ours` as it was leaves the same `HEAD`.
        let (since, committed) = if under_way(self.repo, self.path, stages) {
            ("", String::new())
        } else {
            let committed =
                format!(". For a merge that is committed, name the three versions: {BY_NAME}");
            (" and nothing was committed since", committed)
        };
        // An older git brings back the stop of a merge alone, and does
        // nothing over another, with exit status 0.
        let needs = match self.repo.note("MERGE_HEAD") {
            Some(_) => "",
            None => " (this needs git 2.43 or newer, as it is no merge that stopped)",
        };
        Some(format!(
            "git holds this map as settled, since it was staged. If that was before `{merge}` \
             ran{since}, `{}` brings the stop back and keeps the file as it is{needs}; then run \
             `{merge}` again{committed}",
            self.command(Step::Reopen),
            merge = self.merge(),
        ))
    }

    /// One side alone has the map.
    pub(super) fn deleted(&self, stages: &Stages) -> String {
        let names = names(self.repo, self.path, stages);
        let (has, lacks) = if stages.ours.is_some() {
            (names.ours, names.theirs)
        } else {
            (names.theirs, names.ours)
        };
        format!(
            "one side deleted this map and the other changed it, so there are no two versions to \
             merge. Git left in the file what {has} has; {lacks} lacks it. `{}` keeps the map, \
             and `{}` deletes it",
            self.command(Step::Add),
            self.command(Step::Remove)
        )
    }

    /// Git holds one version alone under this name, each side having given
    /// the map another.
    pub(super) fn renamed(&self, open: &BTreeMap<String, Stages>) -> String {
        let old = lone(open, |held| held.base.is_some());
        let ours = lone(open, |held| held.ours.is_some());
        let theirs = lone(open, |held| held.theirs.is_some());
        let then =
            format!("merge them with {BY_NAME}, then stage the name to keep and `git rm` the rest");
        let (Some(old), Some(ours), Some(theirs)) = (old, ours, theirs) else {
            return format!(
                "git holds one version alone under this name, as where each side renamed the map \
                 otherwise. `git status` lists the names; {then}"
            );
        };
        format!(
            "each side renamed {old} otherwise: to {ours} and to {theirs}. `{}` writes the base, \
             `ours` and `theirs` to files in the top folder of the repository, {}, and prints the \
             name each has there; {then}",
            self.repo.command(Step::WriteOut, &[old, ours, theirs]),
            self.repo.shown_root(),
        )
    }

    /// The file is not on disk.
    pub(super) fn gone(&self) -> String {
        format!(
            "git is stopped over this map, and its file is gone. `{}` puts back the version git \
             stopped with; then run `{}` again",
            self.command(Step::TakeOurs),
            self.merge()
        )
    }

    /// Git merged the map as text.
    pub(super) fn marked(&self) -> String {
        format!(
            "git merged this map as text, and the file holds its conflict marks. `{}` puts one \
             side's map back whole; then run `{}` again. The line `*.map -merge` in \
             .gitattributes, committed on each branch, keeps git from this",
            self.command(Step::TakeOurs),
            self.merge()
        )
    }

    /// The file holds what `held` has in place of the version git left in it.
    pub(super) fn replaced(&self, held: &str, ours: &str) -> String {
        format!(
            "the file was changed since git stopped, and now holds what {held} has, byte for \
             byte. A merge would drop what {ours} changed and not say so. `{}` puts back the \
             version git stopped with; then run `{}` again. To take the file as it stands, `{}`",
            self.command(Step::TakeOurs),
            self.merge(),
            self.command(Step::Add)
        )
    }
}

/// The path git holds one version alone of, the one `has` tells, where there
/// is one such path.
fn lone(open: &BTreeMap<String, Stages>, has: fn(&Stages) -> bool) -> Option<&str> {
    let mut found = open.iter().filter(|(_, held)| {
        let versions = [&held.base, &held.ours, &held.theirs];
        has(held) && versions.iter().filter(|version| version.is_some()).count() == 1
    });
    let (path, _) = found.next()?;
    found.next().is_none().then_some(path.as_str())
}
