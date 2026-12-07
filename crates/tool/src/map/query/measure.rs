//! `measure`: one object's bounds and brush volume, and with a second, the
//! distance between their centres and the gap between their bounds.
//!
//! See: context/lib/build_pipeline.md §Map editing

use glam::DVec3;

use super::{bounds_of, volume_of};
use crate::map::index::Index;
use crate::map::verbs::json::{Fields, Json};
use crate::map::view::{Bounds, ObjectId};

fn operand(index: &Index<'_>, object: ObjectId) -> (Json, Option<Bounds>) {
    let bounds = bounds_of(index, object);
    let json = Fields::new()
        .with("descriptor", Json::descriptor(index.descriptor(object)))
        .with("bounds", bounds.as_ref().map(Json::bounds))
        .with("volume", Json::measure(volume_of(index, object)))
        .build();
    (json, bounds)
}

/// Per axis, the space between two boxes; negative where they overlap.
pub(crate) fn gap(a: &Bounds, b: &Bounds) -> DVec3 {
    (b.min - a.max).max(a.min - b.max)
}

pub(crate) fn measure(index: &Index<'_>, a: ObjectId, b: Option<ObjectId>) -> Fields {
    let (first, first_bounds) = operand(index, a);
    let mut fields = Fields::new().with("a", first);
    let Some(b) = b else {
        return fields;
    };
    let (second, second_bounds) = operand(index, b);
    fields.push("b", second);
    if let (Some(a), Some(b)) = (first_bounds, second_bounds) {
        fields.push("distance", Json::measure(a.center().distance(b.center())));
        fields.push("gap", Json::point(gap(&a, &b)));
    }
    fields
}
