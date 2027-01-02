//! The lost-write record a write leaves: each object it changed, as written.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::path::Path;

use crate::map::document::Document;
use crate::map::edit::report;
use crate::map::index::Index;
use crate::map::lost_write::{self, Change, ObjectText, WrittenObject};
use crate::map::query::diff;
use crate::map::query::diff::report::{Entry, Sizes};
use crate::map::query::diff::textures::TextureSizes;
use crate::map::view::ObjectId;

/// Replace `map`'s lost-write record after a write that turned `before`
/// into `after`, a run outside the edit session (`merge-brushes`)
/// included: the record then holds each object that write changed.
pub(crate) fn record_write(root: &Path, map: &Path, before: &Document, after: &Document) {
    let old = Index::build(before);
    let new = Index::build(after);
    let sizes = TextureSizes::for_map(map);
    let entries = report::entries(
        &old,
        &new,
        &Sizes {
            old: &sizes,
            new: &sizes,
        },
    );
    lost_write::store(root, map, after, written_objects(&old, &new, &entries));
}

/// [`record_write`] for a write that is no edit of `before`, whose objects
/// `after` does not hold as such: they pair as `diff` pairs them.
pub(crate) fn record_rewrite(root: &Path, map: &Path, before: &Document, after: &Document) {
    let (old, new) = (Index::build(before), Index::build(after));
    let sizes = TextureSizes::for_map(map);
    let sizes = Sizes {
        old: &sizes,
        new: &sizes,
    };
    let entries = diff::diff(&old, &new, &sizes);
    lost_write::store(root, map, after, written_objects(&old, &new, &entries));
}

/// What the lost-write record keeps of a write: each changed, added or
/// removed object's content. Objects only readdressed changed nothing. A
/// changed entity is recorded by its keys alone, its brushes standing as
/// their own entries; one whose keys did not change is left out, or a save
/// that dropped the whole write would still find it and not read as a
/// revert. A group whose link alone changed is recorded by that link.
pub(super) fn written_objects(
    before: &Index<'_>,
    after: &Index<'_>,
    entries: &[Entry],
) -> Vec<WrittenObject> {
    use crate::map::query::diff::report::Report;
    entries
        .iter()
        .filter(|entry| !matches!(entry.reports.as_slice(), [Report::Readdressed]))
        .filter_map(|entry| {
            let (change, index, object) = match (entry.old, entry.new) {
                (Some(old), Some(new)) if same_keys(before, old, after, new) => return None,
                (Some(_), Some(new)) => (Change::Changed, after, new),
                (None, Some(new)) => (Change::Added, after, new),
                (Some(old), None) => (Change::Removed, before, old),
                (None, None) => return None,
            };
            let keys_only = matches!(change, Change::Changed);
            let text = match (entry.reports.as_slice(), object) {
                ([Report::Link { from, .. }], ObjectId::Group(group)) => ObjectText::Link {
                    group: index.view.groups[group].id,
                    was: from.clone(),
                },
                _ => object_text(index, object, keys_only)?,
            };
            Some(WrittenObject {
                change,
                descriptor: index.descriptor(object).to_string(),
                object: text,
            })
        })
        .collect()
}

/// Whether `old` and `new` are entities holding the same keys, in any
/// order: the lost-write comparison reads keys as a set.
fn same_keys(before: &Index<'_>, old: ObjectId, after: &Index<'_>, new: ObjectId) -> bool {
    matches!((sorted_keys(before, old), sorted_keys(after, new)), (Some(a), Some(b)) if a == b)
}

/// The keys of the entity `object` stands for, sorted; `None` for a brush,
/// a face, a region or the default layer.
fn sorted_keys(index: &Index<'_>, object: ObjectId) -> Option<Vec<(String, String)>> {
    let view = &index.view;
    let position = match object {
        ObjectId::Worldspawn => view.worldspawn?,
        ObjectId::Entity(entity) => view.entities[entity].source,
        ObjectId::Group(group) => view.groups[group].source,
        ObjectId::Layer(layer) => view.layers[layer].source?,
        ObjectId::Brush(_) | ObjectId::Face(_) | ObjectId::Region(_) => return None,
    };
    let mut keys = view.document.entities[position].properties.clone();
    keys.sort_unstable();
    Some(keys)
}

fn object_text(index: &Index<'_>, object: ObjectId, keys_only: bool) -> Option<ObjectText> {
    let view = &index.view;
    let document = view.document;
    let entity_text = |position: usize, brushes: std::ops::Range<usize>| {
        let entity = &document.entities[position];
        ObjectText::Entity {
            keys: entity.properties.clone(),
            brushes: if keys_only {
                Vec::new()
            } else {
                brushes
                    .map(|brush| {
                        let (owner, held) = view.brushes[brush].source;
                        document.brush_text(&document.entities[owner].brushes[held])
                    })
                    .collect()
            },
        }
    };
    match object {
        ObjectId::Worldspawn => Some(entity_text(view.worldspawn?, 0..0)),
        ObjectId::Entity(entity) => {
            let held = &view.entities[entity];
            Some(entity_text(held.source, held.brushes.clone()))
        }
        ObjectId::Group(group) => Some(entity_text(view.groups[group].source, 0..0)),
        ObjectId::Layer(layer) => Some(entity_text(view.layers[layer].source?, 0..0)),
        ObjectId::Brush(brush) => {
            let (owner, held) = view.brushes[brush].source;
            let entity = &document.entities[owner];
            Some(ObjectText::Brush {
                owner_classname: entity.classname().to_string(),
                text: document.brush_text(&entity.brushes[held]),
            })
        }
        ObjectId::Face(_) | ObjectId::Region(_) => None,
    }
}
