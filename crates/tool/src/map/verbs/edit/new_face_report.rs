//! How an edit report names the alignment its new faces took: per texture,
//! each field's value and where it came from (`edit::new_face`).
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::fmt::Write as _;

use crate::map::edit::new_face::{NewFaces, Source};
use crate::map::edit::uv::from_f32;
use crate::map::style;
use crate::map::verbs::json::{Fields, Json};

/// Each texture the run's new faces took, by name as the run spelled it,
/// with its alignment and sources, as `--json` reports them.
pub(super) fn json(new_faces: &NewFaces) -> Json {
    Json::Array(
        new_faces
            .used()
            .iter()
            .map(|(texture, resolved)| {
                let attributes = &resolved.attributes;
                Fields::new()
                    .with("texture", texture.as_str())
                    .with(
                        "scale",
                        source_json(numbers(&attributes.scale), &resolved.scale),
                    )
                    .with(
                        "offset",
                        source_json(numbers(&attributes.offset), &resolved.offset),
                    )
                    .with(
                        "rotation",
                        source_json(
                            Json::Number(number_text(attributes.rotation)),
                            &resolved.rotation,
                        ),
                    )
                    .build()
            })
            .collect(),
    )
}

/// The same as text, one line per texture; empty when the run made no new
/// face.
pub(super) fn text(new_faces: &NewFaces) -> String {
    let used = new_faces.used();
    let mut out = String::new();
    if used.is_empty() {
        return out;
    }
    out.push_str("new faces:\n");
    for (texture, resolved) in used.iter() {
        let attributes = &resolved.attributes;
        let pair =
            |values: &[f32; 2]| format!("{} {}", number_text(values[0]), number_text(values[1]));
        let _ = writeln!(
            out,
            "  {texture}: scale {} {}; offset {} {}; rotation {} {}",
            pair(&attributes.scale),
            source_text(&resolved.scale),
            pair(&attributes.offset),
            source_text(&resolved.offset),
            number_text(attributes.rotation),
            source_text(&resolved.rotation),
        );
    }
    out
}

/// An `f32` field as TrenchBroom prints it.
fn number_text(value: f32) -> String {
    style::number(from_f32(value))
}

fn numbers(values: &[f32; 2]) -> Json {
    Json::Array(
        values
            .iter()
            .map(|&value| Json::Number(number_text(value)))
            .collect(),
    )
}

fn source_json(value: Json, source: &Source) -> Json {
    let fields = Fields::new().with("value", value);
    match source {
        Source::Map { faces, of } => fields
            .with("source", "map")
            .with("faces", *faces)
            .with("of", *of),
        Source::Project(manifest) => fields
            .with("source", "project")
            .with("file", manifest.display().to_string()),
        Source::BuiltIn => fields.with("source", "built-in"),
    }
    .build()
}

fn source_text(source: &Source) -> String {
    match source {
        Source::Map { faces, of } => format!("from the map ({faces} of {of} faces)"),
        Source::Project(manifest) => format!("from {}", manifest.display()),
        Source::BuiltIn => "built in".to_string(),
    }
}
