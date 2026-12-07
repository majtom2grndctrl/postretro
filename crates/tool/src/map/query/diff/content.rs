//! What `diff` compares objects by. An entity's content is its classname,
//! its keys without `_tb_*`, and its brushes' content; a brush's content is
//! its planes with their texture and alignment. Neither includes owner,
//! group or layer, and none depends on how the file spells a number, orders
//! keys or face lines, or which three points name a plane.
//!
//! See: context/lib/build_pipeline.md §Map editing

use glam::DVec3;

use crate::map::document::{Surface, SurfaceField};
use crate::map::index::Index;
use crate::map::index::number;
use crate::map::view::Bounds;

/// `value` to a fixed number of decimals, `-0` as `0`.
fn fixed(value: f64, decimals: usize) -> String {
    let text = format!("{value:.decimals$}");
    if text
        .trim_start_matches('-')
        .chars()
        .all(|c| c == '0' || c == '.')
    {
        return format!("{:.decimals$}", 0.0);
    }
    text
}

/// A plane, independent of the points that name it.
fn plane_text(normal: DVec3, distance: f64) -> String {
    format!(
        "{},{},{}@{}",
        fixed(normal.x, 6),
        fixed(normal.y, 6),
        fixed(normal.z, 6),
        fixed(distance, 3)
    )
}

/// A face's texture alignment: every surface field, numbers by value.
pub(crate) fn alignment_text(surface: &Surface) -> String {
    surface
        .fields
        .iter()
        .map(|field| match field {
            SurfaceField::Number(value) => format!("{:?}", value + 0.0),
            SurfaceField::Word(word) => word.clone(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The face lines of a brush: plane, texture and surface.
pub(crate) fn brush_faces<'d>(index: &Index<'d>, brush: usize) -> Vec<(DVec3, f64, &'d Surface)> {
    let view = &index.view;
    let held = &view.brushes[brush];
    let (entity, number) = held.source;
    let lines = &view.document.entities[entity].brushes[number].faces;
    held.faces
        .clone()
        .map(|face| {
            let face = &view.faces[face];
            let (normal, distance) = face
                .plane
                .map_or((DVec3::ZERO, 0.0), |plane| (plane.normal, plane.distance));
            (normal, distance, &lines[face.line].surface)
        })
        .collect()
}

/// Equal for brushes that hold the same planes with the same texture and
/// alignment, in any face order.
pub(crate) fn brush_content(index: &Index<'_>, brush: usize) -> String {
    let mut faces: Vec<String> = brush_faces(index, brush)
        .into_iter()
        .map(|(normal, distance, surface)| {
            format!(
                "{} {:?} {}",
                plane_text(normal, distance),
                surface.texture,
                alignment_text(surface)
            )
        })
        .collect();
    faces.sort();
    faces.join("|")
}

/// A brush's planes relative to `reference`, with textures but not
/// alignment: equal for translated copies.
pub(crate) fn brush_shape(index: &Index<'_>, brush: usize, reference: DVec3) -> String {
    let mut faces: Vec<String> = brush_faces(index, brush)
        .into_iter()
        .map(|(normal, distance, surface)| {
            format!(
                "{} {:?}",
                plane_text(normal, distance - normal.dot(reference)),
                surface.texture
            )
        })
        .collect();
    faces.sort();
    faces.join("|")
}

/// An entity's keys as content compares them: sorted, `_tb_*` dropped, and
/// any of `skip` dropped too.
pub(crate) fn keys_text(index: &Index<'_>, entity: usize, skip: &[&str]) -> String {
    let mut keys: Vec<(&str, &str)> = index
        .view
        .entity(entity)
        .properties
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .filter(|(key, _)| !key.starts_with("_tb_") && !skip.contains(key))
        .collect();
    keys.sort_unstable();
    keys.iter()
        .map(|(key, value)| format!("{key:?}={value:?}"))
        .collect::<Vec<_>>()
        .join(",")
}

/// Whether the entity is a brush entity: they pair only among themselves.
fn kind(index: &Index<'_>, entity: usize) -> char {
    if index.view.entities[entity].is_brush_entity() {
        'b'
    } else {
        'p'
    }
}

/// The whole of an entity's content; `skip` drops keys such as `label` and
/// `name` for the step that compares content apart from them.
pub(crate) fn entity_content(index: &Index<'_>, entity: usize, skip: &[&str]) -> String {
    let mut brushes: Vec<String> = index.view.entities[entity]
        .brushes
        .clone()
        .map(|brush| brush_content(index, brush))
        .collect();
    brushes.sort();
    format!(
        "{} {:?} {} [{}]",
        kind(index, entity),
        index.view.entity(entity).classname(),
        keys_text(index, entity, skip),
        brushes.join("#")
    )
}

/// Where an entity is, for translated copies: its origin, or its bounds'
/// low corner.
pub(crate) fn entity_position(index: &Index<'_>, entity: usize) -> DVec3 {
    let held = &index.view.entities[entity];
    held.origin.unwrap_or(held.bounds.min)
}

/// An entity's content with its place removed, alignment aside.
pub(crate) fn entity_shape(index: &Index<'_>, entity: usize) -> String {
    let reference = entity_position(index, entity);
    let mut brushes: Vec<String> = index.view.entities[entity]
        .brushes
        .clone()
        .map(|brush| brush_shape(index, brush, reference))
        .collect();
    brushes.sort();
    format!(
        "{} {:?} {} [{}]",
        kind(index, entity),
        index.view.entity(entity).classname(),
        keys_text(index, entity, &["origin"]),
        brushes.join("#")
    )
}

/// The step that pairs by place: classname and origin, or classname and
/// bounds.
pub(crate) fn entity_place(index: &Index<'_>, entity: usize) -> String {
    let held = &index.view.entities[entity];
    let place = match held.origin {
        Some(origin) => number::point(origin),
        None => number::bounds(&held.bounds),
    };
    format!(
        "{} {:?} {place}",
        kind(index, entity),
        index.view.entity(entity).classname()
    )
}

/// Classname and keys alone, for brush entities whose bounds overlap.
pub(crate) fn entity_keys(index: &Index<'_>, entity: usize) -> String {
    format!(
        "{} {:?} {}",
        kind(index, entity),
        index.view.entity(entity).classname(),
        keys_text(index, entity, &[])
    )
}

pub(crate) fn bounds_text(bounds: &Bounds) -> String {
    number::bounds(bounds)
}

/// A brush's planes relative to `reference`, nothing else: equal when one
/// brush is the other moved.
pub(crate) fn brush_planes(index: &Index<'_>, brush: usize, reference: DVec3) -> String {
    let mut faces: Vec<String> = brush_faces(index, brush)
        .into_iter()
        .map(|(normal, distance, _)| plane_text(normal, distance - normal.dot(reference)))
        .collect();
    faces.sort();
    faces.join("|")
}

/// A brush entity's brushes' planes relative to its bounds' low corner,
/// nothing else: equal when every brush is the other's moved by one
/// translation.
pub(crate) fn entity_planes(index: &Index<'_>, entity: usize) -> Vec<String> {
    let held = &index.view.entities[entity];
    let mut brushes: Vec<String> = held
        .brushes
        .clone()
        .map(|brush| brush_planes(index, brush, held.bounds.min))
        .collect();
    brushes.sort();
    brushes
}

/// A face's plane relative to `reference`, for matching faces across a
/// move.
pub(crate) fn face_plane(normal: DVec3, distance: f64, reference: DVec3) -> String {
    plane_text(normal, distance - normal.dot(reference))
}
