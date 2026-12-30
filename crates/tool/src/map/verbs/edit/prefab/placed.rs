//! The instances a run placed, each as `place` left it. A later line of the
//! recipe that changes one edits it, as a run after it would, and the map as
//! read holds nothing to tell that by.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use crate::map::document::{Document, NodeId};
use crate::map::view::{ObjectId, View};

/// Each alone in a map of its own: two may stand under one `_tb_id`, where a
/// line between removed the first.
#[derive(Default)]
pub(in crate::map::verbs::edit) struct Placed(Vec<Document>);

impl Placed {
    /// Take the instance `node` of the map `placed` leaves.
    pub(in crate::map::verbs::edit) fn take(&mut self, placed: &Document, node: NodeId) {
        let view = View::of(placed);
        let Some(ObjectId::Group(instance)) = view.object_at(node) else {
            return;
        };
        let inside = |object| {
            let mut around = view.enclosing_groups(object);
            around.any(|group| group == instance)
        };
        let entities = (0..view.entities.len()).filter(|&at| inside(ObjectId::Entity(at)));
        let groups = (0..view.groups.len()).filter(|&at| inside(ObjectId::Group(at)));
        let mut held = vec![view.groups[instance].source];
        held.extend(entities.map(|at| view.entities[at].source));
        held.extend(groups.map(|at| view.groups[at].source));
        held.sort_unstable();
        let held = held.iter().map(|&at| placed.entities[at].clone());
        let mut alone = placed.clone();
        alone.entities = held.collect();
        self.0.push(alone);
    }

    pub(in crate::map::verbs::edit) fn views(&self) -> impl Iterator<Item = View<'_>> {
        self.0.iter().map(View::of)
    }
}
