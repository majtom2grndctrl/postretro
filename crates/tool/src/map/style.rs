//! The one writer of new or changed map text, in TrenchBroom 2026.2's
//! conventions, so the next editor save shows no change the author did not
//! make.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use super::document::{Face, SurfaceField};

/// `vm::correct`'s default epsilon: how near a value must lie to its
/// snapped form to snap.
pub(crate) const CORRECT_EPSILON: f64 = 0.001;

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

/// A number as fmt's `{}` prints a double, as TrenchBroom writes face
/// numbers and `_tb_transformation`: the shortest digits that read back to
/// the same value, no `.0` on a whole number, and exponent form (sign and at
/// least two digits) when the leading digit sits below `1e-4` or from
/// `1e16` up: `0.8660254037844384`, `-2.842170943040401e-14`, `1e-05`.
pub(crate) fn number(value: f64) -> String {
    if !value.is_finite() {
        return non_finite(value);
    }
    if value == 0.0 {
        return if value.is_sign_negative() { "-0" } else { "0" }.to_string();
    }
    // Rust's `{:e}` gives the shortest round-trip digits: `1.6e3`.
    let scientific = format!("{value:e}");
    let Some((mantissa, exponent)) = scientific.split_once('e') else {
        return scientific;
    };
    let Ok(exponent) = exponent.parse::<i32>() else {
        return scientific;
    };
    let (sign, mantissa) = match mantissa.strip_prefix('-') {
        Some(magnitude) => ("-", magnitude),
        None => ("", mantissa),
    };
    if !(-4..16).contains(&exponent) {
        let exponent_sign = if exponent < 0 { '-' } else { '+' };
        return format!(
            "{sign}{mantissa}e{exponent_sign}{:02}",
            exponent.unsigned_abs()
        );
    }
    let digits: String = mantissa.chars().filter(|&c| c != '.').collect();
    match usize::try_from(exponent) {
        Ok(leading) => {
            let whole = leading + 1;
            if digits.len() <= whole {
                format!("{sign}{digits}{}", "0".repeat(whole - digits.len()))
            } else {
                format!("{sign}{}.{}", &digits[..whole], &digits[whole..])
            }
        }
        Err(_) => {
            let zeros = "0".repeat(exponent.unsigned_abs() as usize - 1);
            format!("{sign}0.{zeros}{digits}")
        }
    }
}

/// `nan`, `inf` and `-inf`, as a C++ stream and fmt print them. No edit
/// writes one: vector input refuses them, and so does a move whose result
/// overflows (`edit::ops`). This keeps the printers total.
fn non_finite(value: f64) -> String {
    if value.is_nan() {
        "nan".to_string()
    } else if value < 0.0 {
        "-inf".to_string()
    } else {
        "inf".to_string()
    }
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

/// TrenchBroom's `vm::correct`: `value` rounded to the nearest multiple of
/// `2^-decimals`, kept when it lies within [`CORRECT_EPSILON`] of `value`.
pub(crate) fn correct(value: f64, decimals: u32) -> f64 {
    let scale = f64::from(1u32 << decimals);
    let rounded = (value * scale).round() / scale;
    if (value - rounded).abs() < CORRECT_EPSILON {
        rounded
    } else {
        value
    }
}

/// A number as a default C++ output stream prints it, as TrenchBroom writes
/// an `origin`: six significant digits, trailing zeros dropped, scientific
/// below `1e-4` and from `1e6` up.
pub(crate) fn stream_number(value: f64) -> String {
    if !value.is_finite() {
        return non_finite(value);
    }
    if value == 0.0 {
        return if value.is_sign_negative() { "-0" } else { "0" }.to_string();
    }
    // Round to six significant digits first; the exponent is the rounded
    // value's.
    let scientific = format!("{value:.5e}");
    let Some((mantissa, exponent)) = scientific.split_once('e') else {
        return scientific;
    };
    let Ok(exponent) = exponent.parse::<i32>() else {
        return scientific;
    };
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_print_as_trenchbroom_writes_faces_and_transformations() {
        for (value, text) in [
            // From `_tb_transformation` values TrenchBroom saved in
            // `content/dev/maps/movement-feel.map` and
            // `kinematic-platform.map`.
            (0.866_025_403_784_438_4, "0.8660254037844384"),
            (0.500_000_000_000_000_4, "0.5000000000000004"),
            (-8.153_903_091_734_776, "-8.153903091734776"),
            (241.989_690_447_714_25, "241.98969044771425"),
            (-2.842_170_943_040_401e-14, "-2.842170943040401e-14"),
            // Face numbers from the same files.
            (1_941.019_335_983_761_3, "1941.0193359837613"),
            (0.571_960_45, "0.57196045"),
            // Whole numbers carry no `.0`; zero keeps its sign.
            (1.0, "1"),
            (-2000.0, "-2000"),
            (0.0, "0"),
            (-0.0, "-0"),
            // fmt's thresholds: fixed from 1e-4 up to below 1e16.
            (0.0001, "0.0001"),
            (0.000_012_5, "1.25e-05"),
            (0.00001, "1e-05"),
            (1e-100, "1e-100"),
            (1_234_567_890_123_456.0, "1234567890123456"),
            (1e16, "1e+16"),
            (-1.5e20, "-1.5e+20"),
        ] {
            assert_eq!(number(value), text, "{value:e}");
        }
    }

    #[test]
    fn printers_take_any_number_without_panicking() {
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(!number(value).is_empty());
            assert!(!stream_number(value).is_empty());
        }
        assert_eq!(stream_number(f64::NAN), "nan");
        assert_eq!(stream_number(f64::NEG_INFINITY), "-inf");
    }

    #[test]
    fn correct_snaps_by_the_distance_to_the_snapped_value() {
        // 1.0004 lies within 0.001 of 1 on a 1/16 grid; comparing it with
        // the unscaled 16 would keep it.
        assert_eq!(correct(1.0004, 4), 1.0);
        assert_eq!(correct(16.0002, 4), 16.0);
        assert_eq!(correct(1.03, 4), 1.03);
        assert_eq!(correct(63.9995, 0), 64.0);
        assert_eq!(correct(0.5, 0), 0.5);
    }
}
