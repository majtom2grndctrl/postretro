//! An edit run's report: every object the operations changed, added or
//! removed, and every untouched object whose descriptor the write shifted,
//! in `diff --json`'s entry shape. Objects pair by the run's own node ids,
//! never by data, so the report follows the operations exactly.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::HashMap;

use crate::map::document::{Document, NodeId};
use crate::map::index::Index;
use crate::map::query::diff::pair::{Matches, Pairs};
use crate::map::query::diff::report::{self, Entry, Sizes};
use crate::map::view::{ObjectId, View};

/// Each entity's and brush's object in `view`, by node id.
fn objects(view: &View<'_>) -> HashMap<NodeId, ObjectId> {
    let document = view.document;
    let mut objects = HashMap::new();
    if let Some(position) = view.worldspawn {
        objects.insert(document.entities[position].id, ObjectId::Worldspawn);
    }
    for (index, entity) in view.entities.iter().enumerate() {
        objects.insert(document.entities[entity.source].id, ObjectId::Entity(index));
    }
    for (index, group) in view.groups.iter().enumerate() {
        objects.insert(document.entities[group.source].id, ObjectId::Group(index));
    }
    for (index, layer) in view.layers.iter().enumerate() {
        if let Some(source) = layer.source {
            objects.insert(document.entities[source].id, ObjectId::Layer(index));
        }
    }
    for (index, brush) in view.brushes.iter().enumerate() {
        let (entity, held) = brush.source;
        objects.insert(
            document.entities[entity].brushes[held].id,
            ObjectId::Brush(index),
        );
    }
    objects
}

/// Pair the objects of `before` and `after` that are the same node.
fn pairs(before: &Index<'_>, after: &Index<'_>) -> Pairs {
    let (a, b) = (&before.view, &after.view);
    let mut pairs = Pairs {
        entities: Matches::new(a.entities.len(), b.entities.len()),
        groups: Matches::new(a.groups.len(), b.groups.len()),
        layers: Matches::new(a.layers.len(), b.layers.len()),
        brushes: Matches::new(a.brushes.len(), b.brushes.len()),
        worldspawn: a.worldspawn.is_some() && b.worldspawn.is_some(),
    };
    // The default layer has no node; it is always itself.
    pairs.layers.join(0, 0);
    let after_objects = objects(b);
    for (id, old) in objects(a) {
        let Some(&new) = after_objects.get(&id) else {
            continue;
        };
        match (old, new) {
            (ObjectId::Entity(x), ObjectId::Entity(y)) => pairs.entities.join(x, y),
            (ObjectId::Group(x), ObjectId::Group(y)) => pairs.groups.join(x, y),
            (ObjectId::Layer(x), ObjectId::Layer(y)) => pairs.layers.join(x, y),
            (ObjectId::Brush(x), ObjectId::Brush(y)) => pairs.brushes.join(x, y),
            _ => {}
        }
    }
    pairs
}

/// The run's entries: changed, added and removed objects, and untouched
/// ones whose descriptor shifted, a `~N` alone included.
pub(crate) fn entries(before: &Index<'_>, after: &Index<'_>, sizes: &Sizes<'_>) -> Vec<Entry> {
    report::diff(before, after, &pairs(before, after), sizes, true)
}

/// The document an index reads, for callers holding only the index.
pub(crate) fn document<'d>(index: &Index<'d>) -> &'d Document {
    index.view.document
}
