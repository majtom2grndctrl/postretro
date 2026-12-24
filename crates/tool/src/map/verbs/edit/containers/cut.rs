//! Cutting a link at a group's edge, which `unlink` and `ungroup` share:
//! the ids the run has given so far, and the note that names each cut.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::{BTreeMap, HashSet};

use super::super::Session;
use super::super::group_ids::GroupIds;
use super::carry::entity_node_of_group;
use crate::map::nesting::{self, Held};
use crate::map::view::containers::LINK_KEY;
use crate::map::view::{Container, ObjectId, View};

/// Every group's link id as the run has it so far, by view index.
pub(super) struct Table {
    pub(super) ids: Vec<Option<String>>,
    parents: Vec<Option<usize>>,
}

impl Table {
    pub(super) fn of(view: &View<'_>) -> Self {
        Self {
            ids: view
                .groups
                .iter()
                .map(|group| group.link_id.clone())
                .collect(),
            parents: view
                .groups
                .iter()
                .map(|group| match group.parent {
                    Container::Group(parent) => Some(parent),
                    Container::Layer(_) => None,
                })
                .collect(),
        }
    }

    pub(super) fn id(&self, group: usize) -> Option<&str> {
        self.ids[group].as_deref()
    }

    /// The groups on `group`'s link, itself included; none without an id.
    pub(super) fn holders(&self, group: usize) -> Vec<usize> {
        match self.id(group) {
            Some(id) => (0..self.ids.len())
                .filter(|&other| self.id(other) == Some(id))
                .collect(),
            None => Vec::new(),
        }
    }

    /// The ids that link groups on their own.
    pub(super) fn links(&self) -> HashSet<String> {
        let held: Vec<Held> = self
            .ids
            .iter()
            .zip(&self.parents)
            .map(|(id, &parent)| Held {
                link: id.as_deref(),
                parent,
            })
            .collect();
        nesting::links(&held)
            .into_iter()
            .map(str::to_string)
            .collect()
    }

    /// The innermost group around `group` that is a copy on a link of its
    /// own.
    pub(super) fn copy_around(&self, view: &View<'_>, group: usize) -> Option<usize> {
        let links = self.links();
        view.enclosing_groups(ObjectId::Group(group))
            .find(|&around| self.id(around).is_some_and(|id| links.contains(id)))
    }

    /// Give each group whose id differs from `read`'s the one held here.
    pub(super) fn write(&self, session: &mut Session<'_>, read: &Self) {
        for (group, id) in self.ids.iter().enumerate() {
            let Some(id) = id.as_ref().filter(|_| *id != read.ids[group]) else {
                continue;
            };
            let node = entity_node_of_group(session, group);
            if let Err(reason) = session.run.set_key(node, LINK_KEY, id) {
                session.problems.push(reason);
            }
        }
    }
}

/// `group` and the groups inside it, in file order after itself.
pub(super) fn with_inner(session: &Session<'_>, group: usize) -> Vec<usize> {
    let inside = (0..session.index.view.groups.len())
        .filter(|&other| session.index.contains(group, ObjectId::Group(other)));
    std::iter::once(group).chain(inside).collect()
}

/// Give `group` one new link id in each of `targets`, and so for each link
/// inside it that reaches past it.
pub(super) fn part(
    session: &mut Session<'_>,
    table: &mut Table,
    ids: &mut GroupIds,
    group: usize,
    targets: &[Vec<usize>],
) {
    for target in targets {
        session.lock(ObjectId::Group(target[0]));
    }
    // By old id: the new one, and the places on it among the groups held.
    let mut cut: BTreeMap<String, (String, Vec<usize>)> = BTreeMap::new();
    for (place, &inner) in targets[0].iter().enumerate() {
        let Some(id) = table.id(inner) else {
            continue;
        };
        let reaches_out = place == 0
            || table
                .holders(inner)
                .iter()
                .any(|holder| !targets[0].contains(holder));
        if reaches_out {
            cut.entry(id.to_string())
                .or_insert_with(|| (ids.link(), Vec::new()))
                .1
                .push(place);
        }
    }
    let named = session.describe(ObjectId::Group(group));
    if targets.len() > 1
        && let Some(around) = table.copy_around(&session.index.view, group)
    {
        session.notes.notes.push(format!(
            "{named} sits in linked group {}, so the same group in each of its {} copies was \
             unlinked with it; they still follow each other",
            session.describe(ObjectId::Group(around)),
            targets.len()
        ));
    }
    for (old, (new, places)) in cut {
        let mut named_places = places.iter().filter(|&&place| place > 0).peekable();
        if named_places.peek().is_some() {
            let inner: Vec<String> = named_places
                .map(|&place| session.describe(ObjectId::Group(targets[0][place])))
                .collect();
            session.notes.notes.push(format!(
                "`link:{old}` was cut at {named}: {} inside it no longer follow{} the groups \
                 outside",
                inner.join(", "),
                if inner.len() == 1 { "s" } else { "" }
            ));
        }
        for target in targets {
            for &place in &places {
                table.ids[target[place]] = Some(new.clone());
            }
        }
    }
}
