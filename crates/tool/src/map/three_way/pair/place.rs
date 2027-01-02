//! Where a group stands, and what it holds wherever it stands.
//!
//! See: context/lib/build_pipeline.md §Merge

use crate::map::edit::ops::TRANSFORMATION_KEY;
use crate::map::index::{Index, number};
use crate::map::merge_brushes::linked::parse_placement;
use crate::map::query::diff::content::{bounds_text, keys_text};
use crate::map::three_way::contents::{Contents, hashed, sorted_textures};
use crate::map::view::{ObjectId, View};

/// Where a group stands: its placement, or, where it states none, the bounds
/// of what it holds.
pub(super) fn place(view: &View<'_>, group: usize) -> String {
    let held = &view.groups[group];
    let entity = &view.document.entities[held.source];
    let placement = entity
        .property(TRANSFORMATION_KEY)
        .and_then(parse_placement);
    match placement {
        Some(placement) => {
            let numbers = placement.to_cols_array();
            let numbers = numbers.map(|number| format!("{:.3}", number + 0.0));
            numbers.join(" ")
        }
        None => bounds_of(view, group),
    }
}

pub(super) fn bounds_of(view: &View<'_>, group: usize) -> String {
    let bounds = view.groups[group].bounds.as_ref();
    bounds.map(bounds_text).unwrap_or_default()
}

/// What a group holds wherever it stands: each thing in it by its class or
/// textures, and where it is from the group's low corner. With its keys too
/// where `keyed`. `None` for one that holds nothing.
pub(super) fn shape(index: &Index<'_>, held: &Contents, group: usize, keyed: bool) -> Option<u64> {
    let view = &index.view;
    let corner = view.groups[group].bounds?.min;
    let mut parts: Vec<String> = held.inside[group]
        .iter()
        .map(|&object| {
            let (what, bounds) = match object {
                ObjectId::Brush(brush) => {
                    let held = &view.brushes[brush];
                    let (entity, at) = held.source;
                    let faces = &view.document.entities[entity].brushes[at].faces;
                    (sorted_textures(faces).join(","), held.bounds)
                }
                ObjectId::Entity(entity) => {
                    let class = view.entity(entity).classname();
                    let what = match keyed {
                        true => keys_text(index, entity, &["origin"]),
                        false => class.to_string(),
                    };
                    (what, view.entities[entity].bounds)
                }
                _ => return String::new(),
            };
            let corners = [bounds.min, bounds.max].map(|point| number::point(point - corner));
            format!("{what} {} {}", corners[0], corners[1])
        })
        .collect();
    parts.sort_unstable();
    Some(hashed(parts))
}
