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
/// - `scale`: per axis as drawn, a held 0 read as 1;
/// - `texels_per_unit`: per axis, `null` unless found;
/// - `repeats`: per axis across the face, `null` unless found, or for a
///   face whose brush is not a closed solid.
///
/// `Null` for a face whose alignment fields are not all numbers.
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
    // One texel spans |scale| map units along its axis.
    let units_per_texel = scale.map(|scale| f64::from(scale).abs());
    let texels_per_unit = size.map(|_| units_per_texel.map(|units| 1.0 / units));
    let repeats = size.and_then(|size| {
        let extents = uv::extents(line, polygon?)?;
        Some([0, 1].map(|axis| extents[axis] / (units_per_texel[axis] * f64::from(size[axis]))))
    });
    let measures = |values: [f64; 2]| Json::Array(values.map(Json::measure).to_vec());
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
                    .map(|scale| Json::Number(style::number(from_f32(scale))))
                    .to_vec(),
            ),
        )
        .with("texels_per_unit", texels_per_unit.map(measures))
        .with("repeats", repeats.map(measures))
        .build()
}
