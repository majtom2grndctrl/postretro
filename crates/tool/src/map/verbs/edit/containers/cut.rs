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

/// Whether the inner group at `place` is linked, in any of `targets`, with a
/// group outside them all.
fn reaches_out(table: &Table, targets: &[Vec<usize>], place: usize) -> bool {
    let within = |holder: &usize| targets.iter().any(|target| target.contains(holder));
    targets.iter().any(|target| {
        let holders = table.holders(target[place]);
        holders.iter().any(|holder| !within(holder))
    })
}

/// Give each link inside `group` that reaches past it a new id, the same in
/// each of `targets`; with `own`, `group` itself too. Says whether it cut
/// any.
pub(super) fn part(
    session: &mut Session<'_>,
    table: &mut Table,
    ids: &mut GroupIds,
    group: usize,
    own: bool,
    targets: &[Vec<usize>],
) -> bool {
    // By the ids a place holds, copy by copy: the places on them.
    let mut cut: BTreeMap<Vec<Option<String>>, Vec<usize>> = BTreeMap::new();
    for place in 0..targets[0].len() {
        let parted = match place {
            0 => own,
            _ => reaches_out(table, targets, place),
        };
        if parted {
            let held = targets
                .iter()
                .map(|target| table.ids[target[place]].clone());
            cut.entry(held.collect()).or_default().push(place);
        }
    }
    if cut.is_empty() {
        return false;
    }
    for target in targets {
        session.lock(ObjectId::Group(target[0]));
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
    for (held, places) in cut {
        let inner: Vec<String> = places
            .iter()
            .filter(|&&place| place > 0)
            .map(|&place| session.describe(ObjectId::Group(targets[0][place])))
            .collect();
        if !inner.is_empty() {
            let mut old: Vec<String> = Vec::new();
            for id in held.into_iter().flatten() {
                let id = format!("`link:{id}`");
                if !old.contains(&id) {
                    old.push(id);
                }
            }
            session.notes.notes.push(format!(
                "{} was cut at {named}: {} inside it no longer follow{} the groups outside",
                old.join(" and "),
                inner.join(", "),
                if inner.len() == 1 { "s" } else { "" }
            ));
        }
        let new = ids.link();
        for target in targets {
            for &place in &places {
                table.ids[target[place]] = Some(new.clone());
            }
        }
    }
    true
}
