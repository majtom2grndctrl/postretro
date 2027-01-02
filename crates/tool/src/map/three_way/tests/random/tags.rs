//! Names that stay on objects through any edit: a key on an entity, a
//! texture on a brush.
//!
//! See: context/lib/testing_guide.md

use std::collections::{BTreeMap, BTreeSet};

use crate::map::document::Document;
use crate::map::index::Index;
use crate::map::protected::{self, PROTECTED};
use crate::map::view::{Container, ObjectId, Owner};

/// The key that tags an entity.
pub(super) const TAG: &str = "tag";
/// How many textures there are to tag brushes by.
pub(super) const BRUSHES: usize = 48;

pub(super) fn texture(brush: usize) -> String {
    assert!(brush < BRUSHES, "a run makes fewer brushes");
    format!("tags/b{brush}")
}

/// The texture a tag stands for, of its size.
fn plain(texture: &str) -> Option<&'static str> {
    let brush: usize = texture.strip_prefix("tags/b")?.parse().ok()?;
    Some(if is_wide(brush) {
        "test/wide128x32"
    } else {
        "test/grid64"
    })
}

pub(super) fn is_wide(brush: usize) -> bool {
    brush.is_multiple_of(3)
}

/// One object of any version of the map. A group is the one that holds an
/// entity, its mark, which no step takes out of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Name {
    Entity(String),
    /// A brush in no linked group.
    Brush(String),
    /// The brush in the copy of a linked group that this mark is in.
    BrushBeside(String, String),
    Group(String),
}

impl Name {
    /// The one object this names; `None` where it is gone or in pieces.
    pub(super) fn find(&self, index: &Index<'_>) -> Option<ObjectId> {
        match self.pieces(index).as_slice() {
            [object] => Some(*object),
            _ => None,
        }
    }

    /// What this names: a brush that was cut up is its pieces, and not those
    /// of a copy made since.
    pub(super) fn pieces(&self, index: &Index<'_>) -> Vec<ObjectId> {
        let held = self.held(index).unwrap_or_default();
        let home = |object: &ObjectId| index.view.enclosing_groups(*object).next();
        let first = held.first().and_then(home);
        held.into_iter()
            .filter(|object| home(object) == first)
            .collect()
    }

    fn held(&self, index: &Index<'_>) -> Option<Vec<ObjectId>> {
        let view = &index.view;
        let entity = |tag: &str| {
            let mut held = (0..view.entities.len())
                .filter(|&entity| view.entity(entity).property(TAG) == Some(tag));
            let found = held.next()?;
            held.next().is_none().then_some(found)
        };
        let group = |mark: &str| match view.entities[entity(mark)?].container {
            Container::Group(group) => Some(group),
            Container::Layer(_) => None,
        };
        match self {
            Self::Entity(tag) => Some(vec![ObjectId::Entity(entity(tag)?)]),
            Self::Group(mark) => Some(vec![ObjectId::Group(group(mark)?)]),
            Self::Brush(tag) | Self::BrushBeside(tag, _) => {
                let beside = match self {
                    Self::BrushBeside(_, mark) => Some(group(mark)?),
                    _ => None,
                };
                let held = (0..view.brushes.len()).filter(|&brush| {
                    let at = ObjectId::Brush(brush);
                    brush_tag(index, brush) == Some(tag)
                        && beside
                            .is_none_or(|group| view.enclosing_groups(at).any(|held| held == group))
                });
                Some(held.map(ObjectId::Brush).collect())
            }
        }
    }
}

pub(super) fn brush_tag<'d>(index: &Index<'d>, brush: usize) -> Option<&'d str> {
    let held = &index.view.brushes[brush];
    let document = index.view.document;
    let faces = &document.entities[held.source.0].brushes[held.source.1].faces;
    faces.first().map(|face| face.surface.texture.as_str())
}

/// Whether the brush bounds a region.
pub(super) fn is_of_region(index: &Index<'_>, brush: usize) -> bool {
    match index.view.brushes[brush].owner {
        Owner::Entity(entity) => is_region(index.view.entity(entity).property(TAG)),
        Owner::World => false,
    }
}

/// Whether a region holds this tag, which no step but a lock takes.
pub(super) fn is_region(tag: Option<&str>) -> bool {
    tag.is_some_and(|tag| tag.starts_with('r'))
}

/// `text` with a tag of its own on each entity that holds another's, as a
/// copy does, by `step`, which makes the same of it on any map. Linked
/// copies keep them through an edit, each its own.
pub(super) fn apart(text: &str, step: &str) -> String {
    let mut document = Document::parse(text.to_string()).expect("a map");
    let mut count: BTreeMap<String, usize> = BTreeMap::new();
    for entity in &document.entities {
        if let Some(tag) = entity.property(TAG) {
            *count.entry(tag.to_string()).or_default() += 1;
        }
    }
    if count.values().all(|&holders| holders == 1) {
        return text.to_string();
    }
    let mut seen = BTreeSet::new();
    for entity in &mut document.entities {
        let Some(tag) = entity.property(TAG).map(str::to_string) else {
            continue;
        };
        if count[&tag] == 1 {
            continue;
        }
        let mut protected = protected::keys(entity);
        if !protected.iter().any(|key| key == TAG) {
            protected.push(TAG.to_string());
        }
        let mut own = tag;
        while !seen.insert(own.clone()) {
            own = format!("{own}.{step}");
        }
        let entity = entity.edit();
        entity.set_property(TAG, &own);
        entity.set_property(PROTECTED, &protected::written(&protected));
    }
    document.print()
}

/// `text` without its tags.
pub(super) fn without(text: &str) -> String {
    let mut document = Document::parse(text.to_string()).expect("a map");
    for entity in &mut document.entities {
        let protected = protected::keys(entity);
        let others: Vec<String> = protected
            .iter()
            .filter(|key| *key != TAG)
            .cloned()
            .collect();
        if others.len() < protected.len() {
            match others.is_empty() {
                true => entity.edit().remove_property(PROTECTED),
                false => entity
                    .edit()
                    .set_property(PROTECTED, &protected::written(&others)),
            };
        }
        if entity.property(TAG).is_some() {
            entity.edit().remove_property(TAG);
        }
        for brush in &mut entity.edit().brushes {
            for face in &mut brush.edit().faces {
                if let Some(plain) = plain(&face.surface.texture) {
                    face.surface.texture = plain.to_string();
                    face.source.text = None;
                }
            }
        }
    }
    document.print()
}
