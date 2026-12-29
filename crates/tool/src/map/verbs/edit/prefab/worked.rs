//! What each edit of a run named and altered in the groups of the map, so
//! that a warning over a link gives a value to the copy the author worked in.
//! A line that moves another copy, or sets another key there, says nothing of
//! it.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::collections::{HashMap, HashSet};

use super::super::Session;
use crate::map::document::{Entity, NodeId};
use crate::map::edit::Post;
use crate::map::edit::ops::TRANSFORMATION_KEY;
use crate::map::prefab::holds_instance;
use crate::map::view::{ObjectId, View};

/// One edit's part.
#[derive(Default)]
pub(in crate::map::verbs::edit) struct Edit {
    /// By entity, each key it set or took away. A linked copy that held the
    /// value already has none.
    keys: HashMap<NodeId, Vec<SetKey>>,
    /// The entities and groups its own words named.
    chosen: HashSet<NodeId>,
    /// The groups it altered something in that its words named, but those it
    /// moved whole.
    groups: HashSet<NodeId>,
}

struct SetKey {
    key: String,
    /// Whether the value is another than before the edit.
    changed: bool,
}

/// Every edit's, first to last.
#[derive(Default)]
pub(in crate::map::verbs::edit) struct Worked(Vec<Edit>);

/// A copy on a link: its group, and its entity at the place asked of.
pub(super) struct Of {
    pub(super) group: NodeId,
    pub(super) entity: NodeId,
}

impl Edit {
    /// What `session` did, before it closes.
    pub(in crate::map::verbs::edit) fn of(session: &Session<'_>) -> Self {
        let view = &session.index.view;
        let chosen = session.chosen();
        if chosen.is_empty() || !holds_instance(view) {
            return Self::default();
        }
        let run = &session.run;
        let was = view.document.entities_by_id();
        let mut keys: HashMap<NodeId, Vec<SetKey>> = HashMap::new();
        let mut touched = HashSet::new();
        for post in run.posts() {
            touched.extend(post.nodes());
            if let Post::Key { entity, key, value } = post {
                let old = was.get(*entity).and_then(|entity| entity.property(key));
                keys.entry(*entity).or_default().push(SetKey {
                    key: key.clone(),
                    changed: old != value.as_deref(),
                });
            }
        }
        let first_new = run.before.next_id();
        let mut altered = around(view, &touched);
        if touched.iter().any(|node| *node >= first_new) {
            altered.extend(around(&View::of(&run.doc), &touched));
        }
        let named = around(view, &chosen);
        let placed = |entity: Option<&Entity>| {
            let place = entity.and_then(|entity| entity.property(TRANSFORMATION_KEY));
            place.map(str::to_string)
        };
        let stays = |group: &NodeId| placed(was.get(*group)) == placed(run.entity(*group));
        let worked = |group: &NodeId| {
            altered.contains(group) && (named.contains(group) || chosen.contains(group))
        };
        let groups = view.groups.iter();
        let groups = groups.map(|group| view.document.entities[group.source].id);
        Self {
            keys,
            groups: groups.filter(worked).filter(stays).collect(),
            chosen: chosen.clone(),
        }
    }

    /// What it left at `key`, which it may have set more than once.
    fn set(&self, entity: NodeId, key: &str) -> Option<&SetKey> {
        let sets = self.keys.get(&entity)?;
        sets.iter().rev().find(|set| set.key == key)
    }

    /// Which of `groups` it altered by name, by place.
    fn within(&self, groups: impl Iterator<Item = NodeId>) -> Vec<usize> {
        let held = groups.enumerate();
        held.filter(|(_, group)| self.groups.contains(group))
            .map(|(at, _)| at)
            .collect()
    }
}

impl Worked {
    pub(in crate::map::verbs::edit) fn take(&mut self, edit: Edit) {
        self.0.push(edit);
    }

    /// Whose the value of `key` is, by place in `copies`: those the last edit
    /// that changed it named, and any a later one gave the same again.
    pub(super) fn owners(&self, copies: &[Of], key: &str) -> Vec<usize> {
        let mut owners: Vec<usize> = Vec::new();
        for edit in &self.0 {
            let set = |copy: &Of| edit.set(copy.entity, key);
            if copies.iter().all(|copy| set(copy).is_none()) {
                continue;
            }
            let named = |&at: &usize| edit.chosen.contains(&copies[at].entity);
            let mut named: Vec<usize> = (0..copies.len()).filter(named).collect();
            if copies.iter().filter_map(set).any(|set| set.changed) {
                if named.is_empty() {
                    named = edit.within(copies.iter().map(|copy| copy.group));
                }
                owners = named;
            } else {
                named.retain(|at| !owners.contains(at));
                owners.extend(named);
            }
        }
        owners.sort_unstable();
        owners
    }

    /// The groups, by place in `copies`, that the last edit to alter what one
    /// holds named.
    pub(super) fn last_within(&self, copies: &[NodeId]) -> Vec<usize> {
        let within = |edit: &Edit| edit.within(copies.iter().copied());
        let mut edits = self.0.iter().rev().map(within);
        edits.find(|held| !held.is_empty()).unwrap_or_default()
    }
}

/// The groups of `view` around any of `nodes`.
fn around(view: &View<'_>, nodes: &HashSet<NodeId>) -> HashSet<NodeId> {
    let objects = view.whole_objects().filter(|&object| {
        let node = view.node_of(object);
        node.is_some_and(|node| nodes.contains(&node))
    });
    let groups: HashSet<usize> = objects
        .flat_map(|object| view.enclosing_groups(object))
        .collect();
    let groups = groups.into_iter().map(ObjectId::Group);
    groups.filter_map(|group| view.node_of(group)).collect()
}
