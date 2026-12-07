//! Canonical number text: one spelling per value, so a descriptor matches by
//! text whatever spelling was typed.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::fmt::Write;

use glam::DVec3;

use crate::map::view::Bounds;

/// Coordinates print to the nearest thousandth of a unit.
const COORDINATE_SCALE: u64 = 1000;
/// Normal components print to four decimals.
const NORMAL_SCALE: u64 = 10_000;

/// `value` rounded to `1/scale`, trailing zeros trimmed, `-0` as `0`.
fn rounded(value: f64, scale: u64) -> String {
    let scaled = (value * scale as f64).round();
    // Past 2^53 the scaled value has no fraction left to print.
    if !scaled.is_finite() || scaled.abs() >= 9.0e15 {
        return format!("{value}");
    }
    if scaled == 0.0 {
        return "0".to_string();
    }
    let magnitude = scaled.abs() as u64;
    let mut text = String::new();
    if scaled < 0.0 {
        text.push('-');
    }
    let _ = write!(text, "{}", magnitude / scale);
    let fraction = magnitude % scale;
    if fraction != 0 {
        let digits = scale.ilog10() as usize;
        let padded = format!("{fraction:0digits$}");
        text.push('.');
        text.push_str(padded.trim_end_matches('0'));
    }
    text
}

pub(crate) fn coordinate(value: f64) -> String {
    rounded(value, COORDINATE_SCALE)
}

/// `x,y,z`.
pub(crate) fn point(at: DVec3) -> String {
    format!(
        "{},{},{}",
        coordinate(at.x),
        coordinate(at.y),
        coordinate(at.z)
    )
}

/// `x,y,z..x,y,z`.
pub(crate) fn bounds(of: &Bounds) -> String {
    format!("{}..{}", point(of.min), point(of.max))
}

/// An outward unit normal: `+x` … `-z` when it rounds to an axis,
/// otherwise `(x,y,z)` to four decimals. Typed normals take the same
/// rounding and nothing else: renormalizing a printed, rounded vector would
/// move its last digit.
pub(crate) fn normal(of: DVec3) -> String {
    let parts = [of.x, of.y, of.z].map(|value| rounded(value, NORMAL_SCALE));
    for (axis, name) in ["x", "y", "z"].iter().enumerate() {
        let others_zero = (0..3).all(|other| other == axis || parts[other] == "0");
        if others_zero {
            match parts[axis].as_str() {
                "1" => return format!("+{name}"),
                "-1" => return format!("-{name}"),
                _ => {}
            }
        }
    }
    format!("({},{},{})", parts[0], parts[1], parts[2])
}

fn parse_number(text: &str) -> Option<f64> {
    text.trim()
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
}

/// `x,y,z` as typed.
pub(crate) fn parse_point(text: &str) -> Option<DVec3> {
    let parts: Vec<f64> = text.split(',').map(parse_number).collect::<Option<_>>()?;
    let [x, y, z] = parts[..] else { return None };
    Some(DVec3::new(x, y, z))
}

/// `x,y,z..x,y,z` as typed, corners in either order.
pub(crate) fn parse_bounds(text: &str) -> Option<Bounds> {
    let (low, high) = text.split_once("..")?;
    let (a, b) = (parse_point(low)?, parse_point(high)?);
    Some(Bounds {
        min: a.min(b),
        max: a.max(b),
    })
}

/// An axis name or `(x,y,z)` as typed, in canonical text.
pub(crate) fn parse_normal(text: &str) -> Option<String> {
    let axis = match text {
        "+x" => Some(DVec3::X),
        "-x" => Some(DVec3::NEG_X),
        "+y" => Some(DVec3::Y),
        "-y" => Some(DVec3::NEG_Y),
        "+z" => Some(DVec3::Z),
        "-z" => Some(DVec3::NEG_Z),
        _ => None,
    };
    if let Some(axis) = axis {
        return Some(normal(axis));
    }
    let inner = text.strip_prefix('(')?.strip_suffix(')')?;
    Some(normal(parse_point(inner)?))
}
