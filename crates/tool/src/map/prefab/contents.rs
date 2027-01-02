//! All that one group of a map holds, or a prefab's file, as a verb moves it
//! and [`super::Pairs`] pairs it.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use crate::map::document::NodeId;
use crate::map::view::{Container, ObjectId, Owner, View};

/// All that lies in one group, or in a prefab file, the worldspawn and the
/// layers aside.
#[derive(Clone, Copy)]
pub(crate) struct Contents<'s, 'd> {
    pub(crate) view: &'s View<'d>,
    /// `None` for all a prefab file holds.
    pub(crate) group: Option<usize>,
}

impl Contents<'_, '_> {
    pub(crate) fn holds(&self, object: ObjectId) -> bool {
        let mut around = self.view.enclosing_groups(object);
        self.group
            .is_none_or(|group| around.any(|held| held == group))
    }

    /// The group inside that `container` is; `None` for what lies directly in
    /// the contents.
    pub(crate) fn inner(&self, container: Container) -> Option<usize> {
        match container {
            Container::Group(group) if Some(group) != self.group => Some(group),
            _ => None,
        }
    }

    pub(crate) fn groups(&self) -> impl Iterator<Item = usize> + '_ {
        let groups = 0..self.view.groups.len();
        groups.filter(|&group| self.holds(ObjectId::Group(group)))
    }

    pub(crate) fn entities(&self) -> impl Iterator<Item = usize> + '_ {
        let entities = 0..self.view.entities.len();
        entities.filter(|&entity| self.holds(ObjectId::Entity(entity)))
    }

    /// The brushes of no entity but the group, a layer or worldspawn.
    pub(crate) fn loose(&self) -> impl Iterator<Item = usize> + '_ {
        let brushes = 0..self.view.brushes.len();
        brushes.filter(|&brush| {
            let held = &self.view.brushes[brush];
            held.owner == Owner::World
                && self.inner(held.container).is_none()
                && self.holds(ObjectId::Brush(brush))
        })
    }

    /// The nodes to take out to leave the group, or the file, empty.
    pub(crate) fn nodes(&self) -> (Vec<NodeId>, Vec<NodeId>) {
        let document = self.view.document;
        let entities = self.entities().map(|at| self.view.entities[at].source);
        let groups = self.groups().map(|at| self.view.groups[at].source);
        let entities = entities.chain(groups).map(|at| document.entities[at].id);
        let brushes = self.loose().map(|at| {
            let (entity, held) = self.view.brushes[at].source;
            document.entities[entity].brushes[held].id
        });
        (entities.collect(), brushes.collect())
    }
}
