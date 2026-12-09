//! The one writer of new or changed map text, in TrenchBroom 2026.2's
//! conventions, so the next editor save shows no change the author did not
//! make.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use super::document::{Face, SurfaceField};

/// A key line: no indentation, quoted key and value.
pub(crate) fn property_line(key: &str, value: &str, newline: &str) -> String {
    format!("\"{key}\" \"{value}\"{newline}")
}

/// A face line: three points, the texture name, then its surface fields.
pub(crate) fn face_line(face: &Face, newline: &str) -> String {
    let mut line = String::new();
    for point in face.points {
        line.push_str(&format!(
            "( {} {} {} ) ",
            number(point.x),
            number(point.y),
            number(point.z)
        ));
    }
    line.push_str(&texture_name(&face.surface.texture));
    for field in &face.surface.fields {
        line.push(' ');
        match field {
            SurfaceField::Number(value) => line.push_str(&number(*value)),
            SurfaceField::Word(word) => line.push_str(word),
        }
    }
    line.push_str(newline);
    line
}

/// A number as TrenchBroom prints it: the shortest text that reads back to
/// the same value (`1`, not `1.0`).
pub(crate) fn number(value: f64) -> String {
    format!("{value}")
}

/// TrenchBroom quotes a name only when it is empty or holds a quote, a
/// backslash, a space or a tab.
fn texture_name(name: &str) -> String {
    if name.is_empty() || name.contains(['"', '\\', ' ', '\t']) {
        format!("\"{name}\"")
    } else {
        name.to_string()
    }
}
