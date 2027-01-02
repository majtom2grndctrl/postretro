//! Which groups of the base were taken apart where they stood.
//!
//! See: context/lib/build_pipeline.md §Merge

use std::collections::{BTreeSet, HashMap};

use super::Pairing;
use crate::map::three_way::contents::sorted_textures;
use crate::map::view::{Container, ObjectId, Owner, View};

impl Pairing<'_, '_> {
    /// Of the groups `x`, those most of whose things stand as they stood, and
    /// in no group of that name: ungrouped, or put into another. Not so where
    /// one in `y` has the name and the id too, and may be that group.
    pub(super) fn left_standing(&self, [x, y]: &[Vec<usize>; 2]) -> BTreeSet<usize> {
        let (a, b) = (self.a, self.b);
        let (ours, theirs) = self.held;
        let mut named: HashMap<(u64, &str), Vec<usize>> = HashMap::new();
        for &at in y {
            let group = &b.groups[at];
            named.entry((group.id, &group.name)).or_default().push(at);
        }
        let asked = x.iter().copied().filter(|&at| {
            let group = &a.groups[at];
            let named = named.get(&(group.id, group.name.as_str()));
            let mut named = named.into_iter().flatten();
            !ours.members[at].is_empty() && !named.any(|&other| !self.is_another(at, other))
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

    /// Whether the group `y` of the side holds other things than `x` of the
    /// base did, and elsewhere. The id of one that is gone may be given anew.
    pub(super) fn is_another(&self, x: usize, y: usize) -> bool {
        let (a, b) = (self.a, self.b);
        let (ours, theirs) = self.held;
        let (stood, stands) = (a.groups[x].bounds, b.groups[y].bounds);
        let is_apart = stood.zip(stands).is_some_and(|(stood, stands)| {
            stood.min.cmpgt(stands.max).any() || stands.min.cmpgt(stood.max).any()
        });
        if !is_apart {
            return false;
        }
        let held = (&ours.inside[x], &theirs.inside[y]);
        // Any room has a lamp, so those tell only where there is nothing else.
        let (mut was, mut is) = (brushes(a, held.0), brushes(b, held.1));
        if was.is_empty() || is.is_empty() {
            (was, is) = (classes(a, held.0), classes(b, held.1));
        }
        2 * alike(&was, &is) <= was.len().min(is.len())
    }
}

/// What of a thing a move does not change: of a brush its size and its
/// textures, of an entity its class.
type Kind = [String; 2];

fn brushes(view: &View<'_>, held: &[ObjectId]) -> Vec<Kind> {
    let brushes = held.iter().filter_map(|object| match *object {
        ObjectId::Brush(brush) => Some(&view.brushes[brush]),
        _ => None,
    });
    let kinds = brushes.map(|brush| {
        // A quarter turn swaps the axes.
        let mut size = (brush.bounds.max - brush.bounds.min).to_array();
        size.sort_unstable_by(f64::total_cmp);
        let (entity, at) = brush.source;
        let faces = &view.document.entities[entity].brushes[at].faces;
        [
            size.map(|side| format!("{side:.1}")).join(" "),
            sorted_textures(faces).join(" "),
        ]
    });
    kinds.collect()
}

fn classes(view: &View<'_>, held: &[ObjectId]) -> Vec<Kind> {
    let classes = held.iter().filter_map(|object| match *object {
        ObjectId::Entity(entity) => Some(view.entity(entity).classname()),
        _ => None,
    });
    classes
        .map(|class| [class.to_string(), class.to_string()])
        .collect()
}

/// How many of `was` have one each in `is` that is as large, or has the same
/// textures: a brush that moved may also be reshaped or repainted.
fn alike(was: &[Kind], is: &[Kind]) -> usize {
    let mut was: Vec<&Kind> = was.iter().collect();
    let mut is: Vec<&Kind> = is.iter().collect();
    let all = was.len();
    for parts in [0..2, 0..1, 1..2] {
        let mut there: HashMap<&[String], usize> = HashMap::new();
        for kind in &is {
            *there.entry(&kind[parts.clone()]).or_default() += 1;
        }
        let mut found: HashMap<&[String], usize> = HashMap::new();
        was.retain(|kind| {
            let key = &kind[parts.clone()];
            let left = there.get_mut(key).filter(|left| **left > 0);
            let is_found = left.map(|left| *left -= 1).is_some();
            if is_found {
                *found.entry(key).or_default() += 1;
            }
            !is_found
        });
        is.retain(|kind| {
            let taken = found.get_mut(&kind[parts.clone()]);
            let taken = taken.filter(|taken| **taken > 0);
            taken.map(|taken| *taken -= 1).is_none()
        });
    }
    all - was.len()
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
