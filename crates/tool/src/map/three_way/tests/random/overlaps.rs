//! What stands in one place in a map, found by looking at every pair.
//!
//! See: context/lib/testing_guide.md

use std::collections::BTreeSet;

use super::tags::{TAG, brush_tag, is_of_region};
use crate::map::index::Index;
use crate::map::view::{Container, ObjectId, Owner};

/// Whether a group of the base has this tag: one a run adds around a thing
/// makes no other thing of it.
fn is_mark_of_room(tag: &str) -> bool {
    let after = tag.strip_prefix('m');
    after.is_some_and(|after| after.starts_with(|first: char| first.is_ascii_digit()))
}

/// What tells an object from others in every version of a map, as far as its
/// tag and its group's do.
pub(super) fn told(index: &Index<'_>, object: ObjectId) -> String {
    let view = &index.view;
    let tag = |entity: usize| view.entity(entity).property(TAG).unwrap_or("?").to_string();
    match object {
        ObjectId::Entity(entity) => tag(entity),
        ObjectId::Brush(brush) => {
            let beside = match view.brushes[brush].owner {
                Owner::Entity(entity) => tag(entity),
                Owner::World => match view.brushes[brush].container {
                    Container::Group(group) => (0..view.entities.len())
                        .filter(|&held| view.entities[held].container == Container::Group(group))
                        .map(tag)
                        .find(|tag| is_mark_of_room(tag))
                        .unwrap_or_default(),
                    Container::Layer(_) => String::new(),
                },
            };
            format!("{} {beside}", brush_tag(index, brush).unwrap_or("?"))
        }
        _ => String::new(),
    }
}

/// Each pair of solids that share volume, lights on one spot, and lights
/// inside a solid.
pub(super) fn pairs(index: &Index<'_>) -> BTreeSet<[String; 2]> {
    let view = &index.view;
    let objects: Vec<ObjectId> = view
        .whole_objects()
        .filter(|object| matches!(object, ObjectId::Entity(_) | ObjectId::Brush(_)))
        .collect();
    let origin = |object: ObjectId| match object {
        ObjectId::Entity(entity) => view.entities[entity].origin,
        _ => None,
    };
    let hull = |object: ObjectId| match object {
        // A region bounds a space, and nothing is in its way.
        ObjectId::Brush(brush) if !is_of_region(index, brush) => view.brushes[brush].hull,
        _ => None,
    };
    let inside = |object: ObjectId, other: ObjectId| {
        let (Some(at), Some(hull)) = (origin(object), hull(other)) else {
            return false;
        };
        hull.faces.iter().all(|face| face.plane.offset(at) < -0.05)
    };
    let mut found = BTreeSet::new();
    for (at, &a) in objects.iter().enumerate() {
        for &b in &objects[at + 1..] {
            let solids = matches!((hull(a), hull(b)), (Some(a), Some(b)) if a.overlaps(b));
            let spot = matches!((origin(a), origin(b)), (Some(a), Some(b)) if a.distance(b) < 0.01);
            if solids || spot || inside(a, b) || inside(b, a) {
                let mut pair = [told(index, a), told(index, b)];
                pair.sort();
                found.insert(pair);
            }
        }
    }
    found
}
