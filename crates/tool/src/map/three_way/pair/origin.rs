//! Which groups of the base were taken apart where they stood.
//!
//! See: context/lib/build_pipeline.md §Merge

use std::collections::{BTreeSet, HashMap, HashSet};

use super::Pairing;
use crate::map::view::{Container, Owner, View};

impl Pairing<'_, '_> {
    /// Of the groups `x`, those most of whose things stand as they stood, and
    /// in no group of that name: ungrouped, or put into another. Not so where
    /// one in `y` has the name and the id too.
    pub(super) fn left_standing(&self, [x, y]: &[Vec<usize>; 2]) -> BTreeSet<usize> {
        let (a, b) = (self.a, self.b);
        let (ours, theirs) = self.held;
        let names: HashSet<(u64, &str)> = y
            .iter()
            .map(|&at| (b.groups[at].id, b.groups[at].name.as_str()))
            .collect();
        let asked = x.iter().copied().filter(|&at| {
            let group = &a.groups[at];
            !ours.members[at].is_empty() && !names.contains(&(group.id, group.name.as_str()))
        });
        let asked: Vec<usize> = asked.collect();
        if asked.is_empty() {
            return BTreeSet::new();
        }
        let mut there: HashMap<u64, Vec<Container>> = HashMap::new();
        for (at, entity) in b.entities.iter().enumerate() {
            let held = there.entry(theirs.entities[at]).or_default();
            held.push(entity.container);
        }
        for (at, brush) in b.brushes.iter().enumerate() {
            if matches!(brush.owner, Owner::World) {
                let held = there.entry(theirs.brushes[at]).or_default();
                held.push(brush.container);
            }
        }
        let stands = |&at: &usize| {
            let name = a.groups[at].name.as_str();
            let is_out = |member: &&u64| {
                let mut held = there.get(*member).into_iter().flatten();
                held.any(|&container| !is_within(b, container, name))
            };
            let members = &ours.members[at];
            2 * members.iter().filter(is_out).count() > members.len()
        };
        asked.into_iter().filter(stands).collect()
    }
}

/// Whether `container` is, or is in, a group of that name.
fn is_within(view: &View<'_>, container: Container, name: &str) -> bool {
    let mut at = container;
    while let Container::Group(group) = at {
        if view.groups[group].name == name {
            return true;
        }
        at = view.groups[group].parent;
    }
    false
}
