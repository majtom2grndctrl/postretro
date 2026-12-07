//! `notes`: each note's text, the regions it sits in, and the objects
//! nearest it.
//!
//! See: context/lib/build_pipeline.md §Map editing

use glam::DVec3;

use super::regions_json;
use crate::map::index::Index;
use crate::map::meta::{NOTE_CLASS, REGION_CLASS};
use crate::map::verbs::json::{Fields, Json};
use crate::map::view::{Bounds, ObjectId, Owner};

/// How many nearby objects a note lists.
const NEAREST: usize = 3;

fn distance_to(point: DVec3, bounds: &Bounds) -> f64 {
    let nearest = point.clamp(bounds.min, bounds.max);
    point.distance(nearest)
}

/// Entities and world brushes a note can be near: never a region, a note,
/// worldspawn, a container, a brush entity's brush, or a face.
fn candidates(index: &Index<'_>) -> Vec<(ObjectId, Bounds)> {
    let view = &index.view;
    let mut objects: Vec<(ObjectId, Bounds)> = (0..view.entities.len())
        .filter(|&entity| ![NOTE_CLASS, REGION_CLASS].contains(&view.entity(entity).classname()))
        .map(|entity| (ObjectId::Entity(entity), view.entities[entity].bounds))
        .chain(
            (0..view.brushes.len())
                .filter(|&brush| view.brushes[brush].owner == Owner::World)
                .map(|brush| (ObjectId::Brush(brush), view.brushes[brush].bounds)),
        )
        .collect();
    objects.sort_by_key(|(object, _)| index.file_order(*object));
    objects
}

/// Where a note sits: its origin, else the centre of its solid brushes. `None`
/// when it has neither, so it lists no nearest objects rather than measuring
/// from 0,0,0 (a brush-carrying note has no origin).
fn note_position(index: &Index<'_>, note: usize) -> Option<DVec3> {
    let view = &index.view;
    let entity = &view.entities[note];
    entity.origin.or_else(|| {
        view.brushes[entity.brushes.clone()]
            .iter()
            .filter(|brush| brush.hull.is_some())
            .map(|brush| brush.bounds)
            .reduce(Bounds::union)
            .map(|bounds| bounds.center())
    })
}

pub(crate) fn notes(index: &Index<'_>, file: &str) -> Vec<Json> {
    let view = &index.view;
    let nearby = candidates(index);
    index
        .meta
        .notes
        .iter()
        .map(|&note| {
            let object = ObjectId::Entity(note);
            let mut ranked: Vec<(f64, usize)> = match note_position(index, note) {
                Some(origin) => nearby
                    .iter()
                    .enumerate()
                    .map(|(order, (_, bounds))| (distance_to(origin, bounds), order))
                    .collect(),
                None => Vec::new(),
            };
            // Ties keep file order: the sort is stable and `order` breaks
            // exact equality the same way.
            ranked.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            let nearest: Vec<Json> = ranked
                .into_iter()
                .take(NEAREST)
                .map(|(distance, order)| {
                    Fields::new()
                        .with(
                            "descriptor",
                            Json::descriptor(index.descriptor(nearby[order].0)),
                        )
                        .with("distance", Json::measure(distance))
                        .build()
                })
                .collect();
            Fields::new()
                .with("file", file)
                .with("descriptor", Json::descriptor(index.descriptor(object)))
                .with(
                    "text",
                    view.entity(note).property("text").unwrap_or_default(),
                )
                .with("regions", regions_json(index, object))
                .with("nearest", Json::Array(nearest))
                .build()
        })
        .collect()
}
