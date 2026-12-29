//! Whether a reference of the last map is broken, by the first map and the
//! last alone: what it reached there, what it comes to here, and which of
//! them took or lost the name between. No line of a recipe has a say, so
//! lines that lead to one map in another order get one verdict.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};

use super::names::Names;
use super::settled::First;
use crate::map::document::{ById, Document, Entity, NodeId};
use crate::map::fgd::Definitions;
use crate::map::query::refs::name;
use crate::map::references::{Id, Reach, Reads, paths};
use crate::map::verbs::edit::chain::Lineage;

/// How a reference came to be broken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fault {
    /// What it reached lost the name or tag it states, or took a name it
    /// cannot be found by alone.
    Lost,
    /// This one took the name it states from what it reached.
    Took(NodeId),
}

/// The two maps a reference is judged by.
pub(super) struct Maps<'m> {
    first: &'m Document,
    definitions: &'m Definitions,
    copied: &'m Lineage,
    names: &'m Names<'m>,
    read: ById<'m>,
    last: ById<'m>,
    /// The waypoints on each mover's path in the first map.
    paths: OnceCell<HashMap<NodeId, HashSet<NodeId>>>,
}

impl<'m> Maps<'m> {
    pub(super) fn new(
        first: &'m Document,
        last: &'m Document,
        definitions: &'m Definitions,
        copied: &'m Lineage,
        names: &'m Names<'m>,
    ) -> Self {
        Self {
            first,
            definitions,
            copied,
            names,
            read: first.entities_by_id(),
            last: last.entities_by_id(),
            paths: OnceCell::new(),
        }
    }

    pub(super) fn last(&self, node: NodeId) -> Option<&'m Entity> {
        self.last.get(node)
    }

    /// `node` in the first map, or what it is a copy of there.
    pub(super) fn read(&self, node: NodeId) -> Option<&'m Entity> {
        self.read.get(self.root(node))
    }

    fn root(&self, node: NodeId) -> NodeId {
        self.copied.sources(node).last().unwrap_or(node)
    }

    /// What broke the reference `id`, which first was `first` and comes to
    /// `reach`, if anything did. One that reached nothing, or several by one
    /// name, was no reference to break. What only stands elsewhere, or in
    /// another group, is reported and not refused.
    pub(super) fn fault(&self, id: &Id, first: &First, reach: &Reach) -> Option<Fault> {
        if reach == first.reach() {
            return None;
        }
        match first.reach() {
            Reach::One(target) => self.of_name(id, first.reads, *target, reach),
            Reach::All(targets) if !targets.is_empty() => self.of_tag(id, first, targets, reach),
            _ => None,
        }
    }

    fn of_name(&self, id: &Id, reads: Reads, target: NodeId, reach: &Reach) -> Option<Fault> {
        let found = match reach {
            Reach::Several(found) => &found[..],
            reach => reach.targets(),
        };
        let mut others = found.iter().copied().filter(|&found| found != target);
        let named = |entity: Option<&Entity>| {
            let name = entity.and_then(name).map(str::trim);
            name == Some(id.token.as_str())
        };
        let had = |node: NodeId| named(self.read(node));
        if named(self.last(target)) {
            // It kept the name. What had it too all along only moved nearer,
            // unless the target is the one that took the name.
            return others.find_map(|found| match self.read(found) {
                None => None,
                Some(_) if !had(found) => Some(Fault::Took(found)),
                Some(_) => (!had(target)).then_some(Fault::Lost),
            });
        }
        if found.is_empty() {
            return Some(Fault::Lost);
        }
        // One that is new, or took the name, stands in for the target. So does
        // a copy of a target the run removed; of one renamed it hides the loss.
        let removed = self.last(target).is_none();
        let copy = |found| removed && self.root(found) == target;
        let fell_back =
            |found| had(found) && !copy(found) && self.stood_behind(id, reads, target, found);
        others.any(fell_back).then_some(Fault::Lost)
    }

    /// Whether the reference `id` comes to `found` only for want of `target`:
    /// the run neither brought the two together nor took the reference away
    /// from its target.
    fn stood_behind(&self, id: &Id, reads: Reads, target: NodeId, found: NodeId) -> bool {
        // A node is found by its mover's path, not by where it stands.
        if reads == Reads::Node {
            let paths = self
                .paths
                .get_or_init(|| paths(self.first, self.definitions));
            let path = id.mover.and_then(|mover| paths.get(&self.root(mover)));
            return path.is_some_and(|path| path.contains(&self.root(found)));
        }
        let was = |node| self.names.around_read(self.root(node));
        let now = |node| -> Vec<NodeId> {
            let around = self.names.around_now(node).into_iter();
            around.map(|group| self.root(group)).collect()
        };
        let shared = |mut one: Vec<NodeId>, other: Vec<NodeId>| {
            one.retain(|group| other.contains(group));
            one
        };
        let still = now(id.from);
        let own = shared(was(id.from), was(target));
        own.iter().all(|group| still.contains(group))
            && shared(was(id.from), was(found)) == shared(still, now(found))
    }

    /// A tag is lost with the last entity it reached that carries it. While
    /// one still does, or another answers, the rest is reported.
    fn of_tag(&self, id: &Id, first: &First, targets: &[NodeId], reach: &Reach) -> Option<Fault> {
        let gone = |target: &NodeId| {
            let last = self.last(*target);
            !last.is_some_and(|last| first.reads.answered(last, &id.token))
        };
        // Tags `--with-refs` made one can part again.
        let mut parts = first.parts().filter(|part| !part.is_empty());
        let lost = match reach.targets() {
            [] => targets.iter().all(gone),
            _ => parts.any(|part| part.iter().all(gone)),
        };
        lost.then_some(Fault::Lost)
    }
}
