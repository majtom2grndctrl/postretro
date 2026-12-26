//! Which paired groups follow other groups than before. A link id is only a
//! name for the set of groups that hold it: TrenchBroom gives a fresh one to
//! a group without, so an id that changed alone reports nothing.
//!
//! See: context/lib/build_pipeline.md §Read surface

use std::collections::{BTreeSet, HashMap, HashSet};

use super::pair::Matches;
use super::report::Report;
use crate::map::nesting::{self, Held};
use crate::map::view::{Container, ObjectId, View};

/// A report for each paired group whose link id and the groups sharing it
/// both changed, by its place in `a`.
pub(super) fn changed(a: &View<'_>, b: &View<'_>, groups: &Matches) -> HashMap<usize, Report> {
    let renamed: Vec<(usize, usize)> = groups
        .forward
        .iter()
        .enumerate()
        .filter_map(|(x, y)| y.map(|y| (x, y)))
        .filter(|&(x, y)| a.groups[x].link_id != b.groups[y].link_id)
        .collect();
    if renamed.is_empty() {
        return HashMap::new();
    }
    let (old, new) = (Side::of(a), Side::of(b));
    let same_followed = |x: usize, y: usize| {
        let carried: Option<HashSet<usize>> =
            old.followed(x).map(|other| groups.forward[other]).collect();
        let follows: HashSet<usize> = new.followed(y).collect();
        carried.is_some_and(|carried| carried == follows)
    };
    // TrenchBroom gives the groups inside linked copies one id where they
    // held none or their own. They followed the copy around them already.
    let same_copy = |x: usize, y: usize| match (old.copy_followed(x), new.copy_followed(y)) {
        (Some(x), Some(y)) => groups.forward[x] == Some(y) && same_followed(x, y),
        _ => false,
    };
    renamed
        .into_iter()
        .filter(|&(x, y)| !same_followed(x, y) && !same_copy(x, y))
        .map(|(x, y)| {
            let report = Report::Link {
                from: a.groups[x].link_id.clone(),
                to: b.groups[y].link_id.clone(),
                followed: old.followed(x).count(),
                follows: new.followed(y).count(),
            };
            (x, report)
        })
        .collect()
}

/// One map's groups by link id.
struct Side<'v> {
    view: &'v View<'v>,
    holders: HashMap<&'v str, Vec<usize>>,
    /// The ids that link groups on their own, not through a copy around them.
    links: BTreeSet<&'v str>,
}

impl<'v> Side<'v> {
    fn of(view: &'v View<'v>) -> Self {
        let mut holders: HashMap<&str, Vec<usize>> = HashMap::new();
        let mut held = Vec::with_capacity(view.groups.len());
        for (at, group) in view.groups.iter().enumerate() {
            let link = group.link_id.as_deref();
            if let Some(id) = link {
                holders.entry(id).or_default().push(at);
            }
            let parent = match group.parent {
                Container::Group(parent) => Some(parent),
                Container::Layer(_) => None,
            };
            held.push(Held { link, parent });
        }
        Self {
            view,
            holders,
            links: nesting::links(&held),
        }
    }

    /// The other groups that hold `group`'s link id.
    fn followed(&self, group: usize) -> impl Iterator<Item = usize> + '_ {
        let id = self.view.groups[group].link_id.as_deref();
        id.and_then(|id| self.holders.get(id))
            .into_iter()
            .flatten()
            .copied()
            .filter(move |&other| other != group)
    }

    fn is_link(&self, group: usize) -> bool {
        let id = self.view.groups[group].link_id.as_deref();
        id.is_some_and(|id| self.links.contains(id))
    }

    /// The linked copy around `group`, when `group` has no link of its own
    /// and only follows that one.
    fn copy_followed(&self, group: usize) -> Option<usize> {
        if self.is_link(group) {
            return None;
        }
        self.view
            .enclosing_groups(ObjectId::Group(group))
            .find(|&around| self.is_link(around))
    }
}
