//! `show` on a face: its alignment as numbers, since an agent cannot see a
//! texture. Per texture axis, the scale as TrenchBroom draws it, texels per
//! map unit, and repeats across the face, sized by `diff`'s texture rule.
//! The extent comes from the same texture axes `face align fit` scales by,
//! so `show` after `fit u,v` reads `u,v` repeats.
//!
//! See: context/lib/build_pipeline.md §Read surface

use crate::map::edit::uv::{self, Alignment, from_f32};
use crate::map::index::Index;
use crate::map::query::diff::textures::{Lookup, TextureSizes};
use crate::map::style;
use crate::map::verbs::json::{Fields, Json};

/// The `alignment` object `show` prints for view face `face`:
///
/// - `texture`: `found`, `missing` (no PNG, or one the game config
///   excludes), or `unreadable` (a PNG whose size cannot be read);
/// - `png`: the file found, `null` when missing;
/// - `size`: width and height in texels, `null` unless found;
/// - `scale`: per axis as drawn, one held within 0.001 of 0 read as 1;
/// - `texels_per_unit`: per axis, along the texture axis as TrenchBroom
///   projects it (a Valve 220 axis of length 2 draws twice the texels),
///   `null` unless found;
/// - `repeats`: per axis across the face, `null` unless found, or for a
///   face with no area or whose brush is not a closed solid.
///
/// A number that is not finite prints `null`, so the JSON stays JSON: a
/// held scale past the largest `f32`, or what follows from it. `Null` for
/// a face whose alignment fields are not all numbers.
pub(crate) fn alignment(index: &Index<'_>, face: usize, sizes: &TextureSizes) -> Json {
    let view = &index.view;
    let held = &view.faces[face];
    let brush = &view.brushes[held.brush];
    let (entity, number) = brush.source;
    let line = &view.document.entities[entity].brushes[number].faces[held.line];
    let Some(alignment) = Alignment::read(&line.surface) else {
        return Json::Null;
    };
    let scale = alignment.attributes.scale.map(uv::drawn_scale);
    let lookup = sizes.lookup(&line.surface.texture);
    let (status, size) = match lookup {
        Lookup::Found(size) => ("found", Some(size)),
        Lookup::Missing => ("missing", None),
        Lookup::Unreadable(_) => ("unreadable", None),
    };
    let png = sizes.file(&line.surface.texture);
    let polygon = brush
        .hull
        .as_ref()
        .and_then(|hull| hull.faces.iter().find(|face| face.line == held.line))
        .map(|face| face.polygon.as_slice());
    // A texture coordinate is the point along the axis over the scale, so
    // one map unit along the axis's direction spans |axis| / |scale|
    // texels.
    let lengths = uv::texture_axes(line).map(|axes| axes.map(|axis| axis.length()));
    let texels_per_unit = size
        .and(lengths)
        .map(|lengths| [0, 1].map(|axis| lengths[axis] / f64::from(scale[axis]).abs()));
    let repeats = size.and_then(|size| {
        let extents = uv::extents(line, polygon?)?;
        Some(
            [0, 1]
                .map(|axis| extents[axis] / (f64::from(scale[axis]).abs() * f64::from(size[axis]))),
        )
    });
    let finite = |value: f64, json: fn(f64) -> Json| {
        if value.is_finite() {
            json(value)
        } else {
            Json::Null
        }
    };
    let measures =
        |values: [f64; 2]| Json::Array(values.map(|value| finite(value, Json::measure)).to_vec());
    Fields::new()
        .with("texture", status)
        .with("png", png.map(|png| png.display().to_string()))
        .with(
            "size",
            size.map(|size| {
                Json::Array(size.map(|texels| Json::Number(texels.to_string())).to_vec())
            }),
        )
        .with(
            "scale",
            Json::Array(
                scale
                    .map(|scale| {
                        finite(from_f32(scale), |value| Json::Number(style::number(value)))
                    })
                    .to_vec(),
            ),
        )
        .with("texels_per_unit", texels_per_unit.map(measures))
        .with("repeats", repeats.map(measures))
        .build()
}
