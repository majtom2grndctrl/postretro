//! `ls`: one map at a glance — what it holds, its containers, regions,
//! notes, and what TrenchBroom or the compiler will read differently.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::collections::BTreeMap;

use super::{direct_members, warnings_json};
use crate::map::index::Index;
use crate::map::verbs::json::{Fields, Json};
use crate::map::view::{Container, ObjectId};

/// Count per classname, sorted by classname; worldspawn included.
pub(crate) fn class_counts(index: &Index<'_>) -> Json {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    let view = &index.view;
    for entity in (0..view.entities.len())
        .map(|entity| view.entity(entity))
        .chain(view.worldspawn_entity())
    {
        *counts.entry(entity.classname()).or_default() += 1;
    }
    Json::Object(
        counts
            .into_iter()
            .map(|(class, count)| (class.to_string(), Json::from(count)))
            .collect(),
    )
}

fn member_count(index: &Index<'_>, container: Container) -> usize {
    let (entities, brushes, groups) = direct_members(index, container);
    entities + brushes + groups
}

/// The fields `ls` prints for one map, after `file`.
pub(crate) fn ls(index: &Index<'_>) -> Fields {
    let view = &index.view;
    let descriptor = |object: ObjectId| Json::descriptor(index.descriptor(object));
    let layers: Vec<Json> = (0..view.layers.len())
        .map(|layer| {
            Fields::new()
                .with("descriptor", descriptor(ObjectId::Layer(layer)))
                .with("name", view.layers[layer].name.as_str())
                .with("members", member_count(index, Container::Layer(layer)))
                .build()
        })
        .collect();
    let groups: Vec<Json> = (0..view.groups.len())
        .map(|group| {
            let held = &view.groups[group];
            Fields::new()
                .with("descriptor", descriptor(ObjectId::Group(group)))
                .with("name", held.name.as_str())
                .with("link_id", held.link_id.clone())
                .with("linked", held.linked)
                .with("members", member_count(index, Container::Group(group)))
                .build()
        })
        .collect();
    let regions: Vec<Json> = index
        .meta
        .regions
        .iter()
        .map(|region| {
            let brushes: usize = region
                .entities
                .iter()
                .map(|&entity| view.entities[entity].brushes.len())
                .sum();
            Fields::new()
                .with("descriptor", descriptor(region.object))
                .with("name", region.name.clone())
                .with("locked", region.locked)
                .with("brushes", brushes)
                .with("unnamed", region.name.is_none())
                .build()
        })
        .collect();
    Fields::new()
        .with("entities", class_counts(index))
        .with("brushes", view.brushes.len())
        .with("faces", view.faces.len())
        .with("layers", Json::Array(layers))
        .with("groups", Json::Array(groups))
        .with("regions", Json::Array(regions))
        .with("notes", index.meta.notes.len())
        .with("warnings", warnings_json(index))
}
