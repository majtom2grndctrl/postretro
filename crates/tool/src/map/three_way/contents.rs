//! What each object of a map holds, as a hash: two are alike where theirs
//! are. By `diff`'s content, so number spelling, key order and face order do
//! not count; nor do ids, nor an object's group or layer.
//!
//! See: context/lib/build_pipeline.md §Merge

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use crate::map::document::Face;
use crate::map::index::Index;
use crate::map::prefab::protected_keys;
use crate::map::query::diff::content;
use crate::map::view::{Container, ObjectId, Owner};

pub(super) struct Contents {
    pub(super) entities: Vec<u64>,
    pub(super) brushes: Vec<u64>,
    /// Per group, its name and all in it, where it stands.
    pub(super) groups: Vec<u64>,
    /// Per group, what stands in it, at any depth: entities, and brushes no
    /// entity owns. Sorted.
    pub(super) members: Vec<Vec<u64>>,
    /// Per group, those same things themselves: its own, then those of the
    /// groups in it.
    pub(super) inside: Vec<Vec<ObjectId>>,
    /// Per group, how many of them are its own.
    pub(super) own: Vec<usize>,
}

pub(super) fn hashed(value: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// The texture of each of `faces`, sorted.
pub(super) fn sorted_textures(faces: &[Face]) -> Vec<&str> {
    let textures = faces.iter().map(|face| face.surface.texture.as_str());
    let mut textures: Vec<&str> = textures.collect();
    textures.sort_unstable();
    textures
}

impl Contents {
    pub(super) fn of(index: &Index<'_>) -> Self {
        let view = &index.view;
        let entities: Vec<u64> = (0..view.entities.len())
            .map(|entity| {
                let protected = protected_keys(view.entity(entity));
                hashed((content::entity_content(index, entity, &[]), protected))
            })
            .collect();
        let brushes: Vec<u64> = (0..view.brushes.len())
            .map(|brush| hashed(content::brush_content(index, brush)))
            .collect();
        let mut own = vec![Vec::new(); view.groups.len()];
        let mut inside = vec![Vec::new(); view.groups.len()];
        for (at, held) in view.entities.iter().enumerate() {
            if let Container::Group(group) = held.container {
                own[group].push(entities[at]);
                inside[group].push(ObjectId::Entity(at));
            }
        }
        for (at, held) in view.brushes.iter().enumerate() {
            if let (Owner::World, Container::Group(group)) = (held.owner, held.container) {
                own[group].push(brushes[at]);
                inside[group].push(ObjectId::Brush(at));
            }
        }
        let mut contents = Self {
            own: inside.iter().map(Vec::len).collect(),
            entities,
            brushes,
            groups: vec![0; view.groups.len()],
            members: own,
            inside,
        };
        for (group, held) in view.groups.iter().enumerate() {
            if matches!(held.parent, Container::Layer(_)) {
                contents.sum(index, group);
            }
        }
        contents
    }

    /// Hash `group` after the groups in it, and gather what they hold.
    fn sum(&mut self, index: &Index<'_>, group: usize) {
        let held = &index.view.groups[group];
        for &inner in &held.children {
            self.sum(index, inner);
        }
        self.members[group].sort_unstable();
        let mut inside: Vec<u64> = held.children.iter().map(|&at| self.groups[at]).collect();
        inside.sort_unstable();
        self.groups[group] = hashed((&held.name, &self.members[group], &inside));
        for &inner in &held.children {
            let members = self.members[inner].clone();
            self.members[group].extend(members);
            let inside = self.inside[inner].clone();
            self.inside[group].extend(inside);
        }
        self.members[group].sort_unstable();
    }
}
