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
        let [was, is] = [
            Kinds::of(a, &ours.inside[x]),
            Kinds::of(b, &theirs.inside[y]),
        ];
        let alike = |was: &[String], is: &[String]| {
            let mut left: HashMap<&str, usize> = HashMap::new();
            for kind in is {
                *left.entry(kind).or_default() += 1;
            }
            let found = was.iter().filter(|kind| {
                let left = left.get_mut(kind.as_str()).filter(|left| **left > 0);
                left.map(|left| *left -= 1).is_some()
            });
            2 * found.count() > was.len().min(is.len())
        };
        // Any room has a lamp, and two may share a wall. All brushes may have
        // been turned, or all repainted.
        match was.sizes.is_empty() || is.sizes.is_empty() {
            true => !alike(&was.classes, &is.classes),
            false => !alike(&was.sizes, &is.sizes) && !alike(&was.textures, &is.textures),
        }
    }
}

/// What a group holds, by what a move does not change.
struct Kinds {
    /// The class of each entity.
    classes: Vec<String>,
    /// How far each brush goes along each axis, the shortest first.
    sizes: Vec<String>,
    /// The textures of each brush.
    textures: Vec<String>,
}

impl Kinds {
    fn of(view: &View<'_>, held: &[ObjectId]) -> Self {
        let mut kinds = Self {
            classes: Vec::new(),
            sizes: Vec::new(),
            textures: Vec::new(),
        };
        for &object in held {
            match object {
                ObjectId::Entity(entity) => {
                    let class = view.entity(entity).classname();
                    kinds.classes.push(class.to_string());
                }
                ObjectId::Brush(brush) => {
                    let held = &view.brushes[brush];
                    let mut size = (held.bounds.max - held.bounds.min).to_array();
                    size.sort_unstable_by(f64::total_cmp);
                    kinds
                        .sizes
                        .push(size.map(|side| format!("{side:.1}")).join(" "));
                    let (entity, at) = held.source;
                    let faces = &view.document.entities[entity].brushes[at].faces;
                    kinds.textures.push(sorted_textures(faces).join(" "));
                }
                _ => {}
            }
        }
        kinds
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
