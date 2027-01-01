//! The merged map beside the two it came from: which object of it is which
//! of theirs.
//!
//! See: context/lib/build_pipeline.md §Merge

use std::borrow::Cow;
use std::collections::HashMap;

use super::keys;
use super::plan::Plan;
use super::subject::{Subjects, Who};
use crate::map::document::NodeId;
use crate::map::index::{Index, number};
use crate::map::query::diff::content::brush_content;
use crate::map::view::ObjectId;

pub(super) struct After<'a, 'i> {
    pub(super) subjects: &'a Subjects<'i>,
    pub(super) index: &'a Index<'a>,
    /// Per subject, the object it is in the result.
    objects: Vec<Option<ObjectId>>,
    /// Per subject, what holds it there.
    pub(super) homes: Vec<Option<usize>>,
    /// Per subject, the side on whose link it is there.
    linked_as: Vec<Who>,
    /// By the nodes of `ours`, of `theirs` and of the result.
    of: [HashMap<NodeId, usize>; 3],
}

impl<'a, 'i> After<'a, 'i> {
    pub(super) fn of(
        subjects: &'a Subjects<'i>,
        index: &'a Index<'a>,
        nodes: &[Option<NodeId>],
        plan: &Plan,
    ) -> Self {
        let in_file = |who: Who| {
            let view = &subjects.side(who).file.view;
            let held = subjects.all.iter().enumerate();
            held.filter_map(|(at, held)| Some((view.node_of(held.of(who)?)?, at)))
                .collect::<HashMap<NodeId, usize>>()
        };
        let here: HashMap<NodeId, usize> = nodes
            .iter()
            .enumerate()
            .filter_map(|(at, node)| node.map(|node| (node, at)))
            .collect();
        let mut objects = vec![None; nodes.len()];
        for object in index.view.whole_objects() {
            let node = index.view.node_of(object);
            if let Some(&at) = node.and_then(|node| here.get(&node)) {
                objects[at] = Some(object);
            }
        }
        Self {
            subjects,
            index,
            objects,
            homes: (0..nodes.len()).map(|at| plan.home(subjects, at)).collect(),
            linked_as: (0..nodes.len())
                .map(|at| plan.linked_as(subjects, at))
                .collect(),
            of: [in_file(Who::Ours), in_file(Who::Theirs), here],
        }
    }

    pub(super) fn object(&self, subject: usize) -> Option<ObjectId> {
        self.objects[subject]
    }

    /// The object `node` is, in `who`'s file or in the result.
    pub(super) fn subject(&self, who: Option<Who>, node: NodeId) -> Option<usize> {
        let of = match who {
            Some(Who::Ours) => &self.of[0],
            Some(Who::Theirs) => &self.of[1],
            None => &self.of[2],
        };
        of.get(&node).copied()
    }

    /// Whether the result holds `subject` as `who`'s file does, in the same
    /// place.
    pub(super) fn is_as(&self, who: Who, subject: usize) -> bool {
        let there = self.subjects.all[subject].of(who);
        let (Some(there), Some(here)) = (there, self.objects[subject]) else {
            return there.is_none() && self.objects[subject].is_none();
        };
        let file = self.subjects.side(who).file;
        self.subjects.home(who, subject) == self.homes[subject]
            && match (there, here) {
                (ObjectId::Entity(a), ObjectId::Entity(b)) => {
                    keys::differing(file.view.entity(a), self.index.view.entity(b)).is_empty()
                }
                (ObjectId::Brush(a), ObjectId::Brush(b)) => {
                    brush_content(file, a) == brush_content(self.index, b)
                }
                (ObjectId::Group(a), ObjectId::Group(b)) => {
                    file.view.groups[a].name == self.index.view.groups[b].name
                        && self.is_linked_as(who, subject)
                }
                _ => true,
            }
    }

    /// Whether the result has a group on the link `who`'s file has it on.
    fn is_linked_as(&self, who: Who, subject: usize) -> bool {
        let subjects = self.subjects;
        let from = self.linked_as[subject];
        let is_relinked = Who::BOTH.map(|who| subjects.relinked(who, subject));
        is_relinked == [false; 2]
            || subjects.link(Some(from), subject) == subjects.link(Some(who), subject)
    }

    /// Where `subject` stands, in `who`'s file or in the result. A brush
    /// entity stands where its brushes do.
    pub(super) fn place(&self, who: Option<Who>, subject: usize) -> Option<Cow<'_, str>> {
        let (index, object) = match who {
            Some(who) => (
                self.subjects.side(who).file,
                self.subjects.all[subject].of(who)?,
            ),
            None => (self.index, self.objects[subject]?),
        };
        let view = &index.view;
        match object {
            ObjectId::Entity(entity) => {
                let origin = view.entities[entity].origin?;
                Some(Cow::Owned(number::point(origin)))
            }
            ObjectId::Brush(brush) => {
                let (entity, at) = view.brushes[brush].source;
                let brush = &view.document.entities[entity].brushes[at];
                Some(Cow::Borrowed(brush.reading().text.as_str()))
            }
            _ => None,
        }
    }
}
