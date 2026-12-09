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

/// TrenchBroom's `vm::correct`: `value` snapped to the nearest multiple of
/// `2^-decimals` when it lies within 0.001 of it, else unchanged.
pub(crate) fn correct(value: f64, decimals: u32) -> f64 {
    let scale = f64::from(1u32 << decimals);
    let rounded = (value * scale).round();
    if (value - rounded).abs() < 0.001 {
        rounded / scale
    } else {
        value
    }
}

/// A number as a default C++ output stream prints it, as TrenchBroom writes
/// key values: six significant digits, trailing zeros dropped, scientific
/// below `1e-4` and from `1e6` up.
pub(crate) fn stream_number(value: f64) -> String {
    if value == 0.0 {
        return if value.is_sign_negative() { "-0" } else { "0" }.to_string();
    }
    // Round to six significant digits first; the exponent is the rounded
    // value's.
    let scientific = format!("{value:.5e}");
    let (mantissa, exponent) = scientific.split_once('e').expect("`e` formatting");
    let exponent: i32 = exponent.parse().expect("an exponent");
    let trim = |digits: &str| -> String {
        if digits.contains('.') {
            digits
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_string()
        } else {
            digits.to_string()
        }
    };
    if !(-4..6).contains(&exponent) {
        let sign = if exponent < 0 { '-' } else { '+' };
        return format!("{}e{sign}{:02}", trim(mantissa), exponent.abs());
    }
    let decimals = usize::try_from(5 - exponent).unwrap_or(0);
    trim(&format!("{value:.decimals$}"))
}

/// An `origin` value as TrenchBroom writes it: each coordinate corrected,
/// then streamed.
pub(crate) fn origin_value(origin: glam::DVec3) -> String {
    [origin.x, origin.y, origin.z]
        .map(|coordinate| stream_number(correct(coordinate, 0)))
        .join(" ")
}
