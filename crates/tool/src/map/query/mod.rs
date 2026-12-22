//! What the read verbs report about a map: each module turns an index into
//! one verb's result, as a [`Json`] value the front end prints.
//!
//! See: context/lib/build_pipeline.md §Map editing

pub(crate) mod alignment;
pub(crate) mod changes;
pub(crate) mod diff;
pub(crate) mod ls;
pub(crate) mod measure;
pub(crate) mod notes;
pub(crate) mod refs;
pub(crate) mod show;
pub(crate) mod stats;

use crate::map::index::Index;
use crate::map::verbs::json::Json;
use crate::map::view::{Bounds, Container, ObjectId, Owner};

/// The bounds an object covers: a point entity's origin, a brush's solid
/// (its face points without one), a face's polygon, a container's or a
/// region's members. `None` for an empty container.
pub(crate) fn bounds_of(index: &Index<'_>, object: ObjectId) -> Option<Bounds> {
    let view = &index.view;
    match object {
        ObjectId::Entity(entity) => Some(view.entities[entity].bounds),
        ObjectId::Brush(brush) => Some(view.brushes[brush].bounds),
        ObjectId::Group(group) => view.groups[group].bounds,
        ObjectId::Face(face) => {
            let face = &view.faces[face];
            let brush = &view.brushes[face.brush];
            let polygon = brush.hull.as_ref().and_then(|hull| {
                hull.faces
                    .iter()
                    .find(|hull_face| hull_face.line == face.line)
            });
            match polygon {
                Some(polygon) => Bounds::of_points(polygon.polygon.iter().copied()),
                None => {
                    let (entity, number) = brush.source;
                    let line = &view.document.entities[entity].brushes[number].faces[face.line];
                    Bounds::of_points(line.points.iter().copied())
                }
            }
        }
        ObjectId::Worldspawn => view
            .brushes
            .iter()
            .filter(|brush| brush.owner == Owner::World)
            .map(|brush| brush.bounds)
            .reduce(Bounds::union),
        ObjectId::Layer(layer) => {
            let entities = (0..view.entities.len())
                .filter(|&entity| index.layer_of(ObjectId::Entity(entity)) == Some(layer))
                .map(|entity| view.entities[entity].bounds);
            let brushes = (0..view.brushes.len())
                .filter(|&brush| {
                    view.brushes[brush].owner == Owner::World
                        && index.layer_of(ObjectId::Brush(brush)) == Some(layer)
                })
                .map(|brush| view.brushes[brush].bounds);
            entities.chain(brushes).reduce(Bounds::union)
        }
        ObjectId::Region(region) => Some(index.meta.regions[region].bounds),
    }
}

/// The brushes an object holds, at any depth.
pub(crate) fn brushes_of(index: &Index<'_>, object: ObjectId) -> Vec<usize> {
    let view = &index.view;
    match object {
        ObjectId::Brush(brush) => vec![brush],
        ObjectId::Entity(entity) => view.entities[entity].brushes.clone().collect(),
        ObjectId::Region(region) => index.meta.regions[region]
            .entities
            .iter()
            .flat_map(|&entity| view.entities[entity].brushes.clone())
            .collect(),
        ObjectId::Group(group) => (0..view.brushes.len())
            .filter(|&brush| index.contains(group, ObjectId::Brush(brush)))
            .collect(),
        ObjectId::Layer(layer) => (0..view.brushes.len())
            .filter(|&brush| index.layer_of(ObjectId::Brush(brush)) == Some(layer))
            .collect(),
        ObjectId::Worldspawn => (0..view.brushes.len())
            .filter(|&brush| view.brushes[brush].owner == Owner::World)
            .collect(),
        ObjectId::Face(_) => Vec::new(),
    }
}

/// The faces an object holds: a face itself, or every face of the brushes
/// it holds at any depth. A point entity holds none.
pub(crate) fn faces_of(index: &Index<'_>, object: ObjectId) -> Vec<usize> {
    match object {
        ObjectId::Face(face) => vec![face],
        other => brushes_of(index, other)
            .into_iter()
            .flat_map(|brush| index.view.brushes[brush].faces.clone())
            .collect(),
    }
}

/// The summed volume of the solids an object's brushes bound; a brush with
/// no solid adds nothing.
pub(crate) fn volume_of(index: &Index<'_>, object: ObjectId) -> f64 {
    brushes_of(index, object)
        .into_iter()
        .filter_map(|brush| index.view.brushes[brush].hull.as_ref())
        .map(|hull| hull.volume)
        .sum()
}

/// The innermost linked instance enclosing an object: its link id and the
/// group.
pub(crate) fn link_of(index: &Index<'_>, object: ObjectId) -> Option<(String, usize)> {
    let view = &index.view;
    view.enclosing_groups(object)
        .find(|&group| view.groups[group].linked)
        .and_then(|group| view.groups[group].link_id.clone().map(|link| (link, group)))
}

/// What sits directly in a container, by kind.
pub(crate) fn direct_members(index: &Index<'_>, container: Container) -> (usize, usize, usize) {
    let view = &index.view;
    let entities = view
        .entities
        .iter()
        .filter(|entity| entity.container == container)
        .count();
    let brushes = view
        .brushes
        .iter()
        .filter(|brush| brush.owner == Owner::World && brush.container == container)
        .count();
    let groups = view
        .groups
        .iter()
        .filter(|group| group.parent == container)
        .count();
    (entities, brushes, groups)
}

/// The descriptor of the group or layer an object sits in directly.
pub(crate) fn container_descriptor(index: &Index<'_>, container: Container) -> Json {
    Json::descriptor(index.descriptor(match container {
        Container::Group(group) => ObjectId::Group(group),
        Container::Layer(layer) => ObjectId::Layer(layer),
    }))
}

/// The descriptors of the regions an object is in.
pub(crate) fn regions_json(index: &Index<'_>, object: ObjectId) -> Json {
    Json::Array(
        index
            .meta
            .regions_of(&index.view, object)
            .into_iter()
            .map(|region| Json::descriptor(index.descriptor(index.meta.regions[region].object)))
            .collect(),
    )
}

/// The file's container warnings, as text.
pub(crate) fn warnings_json(index: &Index<'_>) -> Json {
    Json::Array(
        index
            .view
            .warnings
            .iter()
            .map(|warning| Json::Str(warning.to_string()))
            .collect(),
    )
}

/// What kind of object a selection term would call it.
pub(crate) fn kind_name(object: ObjectId) -> &'static str {
    match object {
        ObjectId::Worldspawn => "worldspawn",
        ObjectId::Entity(_) => "entity",
        ObjectId::Group(_) => "group",
        ObjectId::Layer(_) => "layer",
        ObjectId::Brush(_) => "brush",
        ObjectId::Face(_) => "face",
        ObjectId::Region(_) => "region",
    }
}
