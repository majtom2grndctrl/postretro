// Light animation keys: keyframe curves resampled to uniform samples, and Quake `style` presets.
// See: context/lib/build_pipeline.md §Custom FGD

use std::collections::HashMap;

use crate::map_data::{KEYFRAME_RESAMPLE_RATE_HZ, LightAnimation, resample_keyframes};

use super::{TranslateError, parse_f32};

/// The `period_ms`, `_curve_phase`, `brightness_curve`, `color_curve` and
/// `direction_curve` keys of a light that authors at least one curve,
/// resampled to uniform samples. `style` only feeds the warning that a curve
/// overrides it. Shared by point, spot and area lights.
pub(crate) fn parse_keyframe_animation(
    props: &HashMap<String, String>,
    light_ref: &str,
    style: i32,
    bake_only: bool,
    is_animated: bool,
    start_active: bool,
) -> Result<LightAnimation, TranslateError> {
    let light_ref = light_ref.to_owned();
    let period_ms_raw = props
        .get("period_ms")
        .ok_or(TranslateError::MissingProperty("period_ms"))?
        .trim();
    let period_ms: f32 = period_ms_raw
        .parse()
        .map_err(|_| TranslateError::InvalidProperty {
            key: "period_ms",
            value: period_ms_raw.to_string(),
            reason: "expected a positive number (milliseconds)",
        })?;
    if !(period_ms > 0.0 && period_ms.is_finite()) {
        return Err(TranslateError::InvalidProperty {
            key: "period_ms",
            value: period_ms_raw.to_string(),
            reason: "expected a positive number (milliseconds)",
        });
    }

    let curve_phase = match props.get("_curve_phase") {
        Some(s) => {
            let v = parse_f32(s).ok_or_else(|| TranslateError::InvalidProperty {
                key: "_curve_phase",
                value: s.clone(),
                reason: "expected a float in [0.0, 1.0)",
            })?;
            if !(0.0..1.0).contains(&v) {
                log::warn!("light {light_ref}: '_curve_phase' {v} outside [0.0, 1.0); clamping");
                v.clamp(0.0, 1.0 - f32::EPSILON)
            } else {
                v
            }
        }
        None => 0.0,
    };

    if props.contains_key("brightness_curve") && style != 0 {
        log::warn!(
            "light {light_ref}: both 'brightness_curve' and 'style' set; \
             'style' is ignored in favor of the authored curve"
        );
    }

    let brightness = if let Some(raw) = props.get("brightness_curve") {
        let keyframes = parse_scalar_curve(raw, "brightness_curve", &light_ref)?;
        Some(resample_keyframes(
            &keyframes,
            period_ms,
            KEYFRAME_RESAMPLE_RATE_HZ,
        ))
    } else {
        None
    };

    let color = if let Some(raw) = props.get("color_curve") {
        // Task 2c: admit `color_curve` on `_bake_only` OR `_animated`
        // lights. `_animated` lights route their color curve through the
        // runtime compose pass (Task 2b/2c), so per-frame color drift no
        // longer mismatches the SH bake — the bake never sees their color
        // as static.
        if !bake_only && !is_animated {
            return Err(TranslateError::ColorCurveOnBakedLight { light_ref });
        }
        let keyframes = parse_vec3_curve(raw, "color_curve", &light_ref)?;
        Some(resample_keyframes(
            &keyframes,
            period_ms,
            KEYFRAME_RESAMPLE_RATE_HZ,
        ))
    } else {
        None
    };

    let direction = if let Some(raw) = props.get("direction_curve") {
        let keyframes = parse_vec3_curve(raw, "direction_curve", &light_ref)?;
        let mut samples = resample_keyframes(&keyframes, period_ms, KEYFRAME_RESAMPLE_RATE_HZ);
        // Normalize here; the GPU evaluator does not re-normalize.
        for v in samples.iter_mut() {
            let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            if len > 1e-6 {
                v[0] /= len;
                v[1] /= len;
                v[2] /= len;
            }
        }
        Some(samples)
    } else {
        None
    };

    Ok(LightAnimation {
        period: period_ms / 1000.0,
        phase: curve_phase,
        brightness,
        color,
        direction,
        start_active,
    })
}

// Curve syntax: space-separated bracketed entries, comma-separated floats.
// `brightness_curve`: [t_ms, value]; `color_curve`/`direction_curve`: [t_ms, a, b, c].
// Timestamps must be strictly monotonically increasing.

fn split_bracketed_entries<'a>(
    raw: &'a str,
    key: &'static str,
    light_ref: &str,
) -> Result<Vec<&'a str>, TranslateError> {
    let mut entries = Vec::new();
    let mut rest = raw.trim();
    while !rest.is_empty() {
        let Some(open_rel) = rest.find('[') else {
            if !rest.is_empty() {
                return Err(TranslateError::InvalidKeyframeCurve {
                    key,
                    light_ref: light_ref.to_string(),
                    reason: format!("unexpected content outside brackets: '{rest}'"),
                });
            }
            break;
        };
        let before = &rest[..open_rel];
        if !before.trim().is_empty() {
            return Err(TranslateError::InvalidKeyframeCurve {
                key,
                light_ref: light_ref.to_string(),
                reason: format!("unexpected content outside brackets: '{}'", before.trim()),
            });
        }
        let after_open = &rest[open_rel + 1..];
        let Some(close_rel) = after_open.find(']') else {
            return Err(TranslateError::InvalidKeyframeCurve {
                key,
                light_ref: light_ref.to_string(),
                reason: "unclosed '[' in keyframe list".to_string(),
            });
        };
        let inner = &after_open[..close_rel];
        if inner.contains('[') {
            return Err(TranslateError::InvalidKeyframeCurve {
                key,
                light_ref: light_ref.to_string(),
                reason: "nested brackets are not allowed".to_string(),
            });
        }
        entries.push(inner);
        rest = after_open[close_rel + 1..].trim_start();
    }
    if entries.is_empty() {
        return Err(TranslateError::InvalidKeyframeCurve {
            key,
            light_ref: light_ref.to_string(),
            reason: "curve must contain at least one keyframe entry".to_string(),
        });
    }
    Ok(entries)
}

fn parse_entry_numbers(inner: &str) -> Option<Vec<f32>> {
    inner
        .split(',')
        .map(|p| p.trim().parse::<f32>().ok())
        .collect()
}

fn check_monotonic<T>(
    keyframes: &[(f32, T)],
    key: &'static str,
    light_ref: &str,
) -> Result<(), TranslateError> {
    for window in keyframes.windows(2) {
        if window[1].0 <= window[0].0 {
            return Err(TranslateError::InvalidKeyframeCurve {
                key,
                light_ref: light_ref.to_string(),
                reason: format!(
                    "keyframe timestamps must be strictly increasing: {} ms followed by {} ms",
                    window[0].0, window[1].0
                ),
            });
        }
    }
    Ok(())
}

fn parse_scalar_curve(
    raw: &str,
    key: &'static str,
    light_ref: &str,
) -> Result<Vec<(f32, f32)>, TranslateError> {
    let entries = split_bracketed_entries(raw, key, light_ref)?;
    let mut out = Vec::with_capacity(entries.len());
    for entry in entries {
        let nums =
            parse_entry_numbers(entry).ok_or_else(|| TranslateError::InvalidKeyframeCurve {
                key,
                light_ref: light_ref.to_string(),
                reason: format!("'[{entry}]' contains a non-numeric value"),
            })?;
        if nums.len() != 2 {
            return Err(TranslateError::InvalidKeyframeCurve {
                key,
                light_ref: light_ref.to_string(),
                reason: format!(
                    "'[{entry}]' has {} values; expected '[t_ms, value]' (2 values)",
                    nums.len()
                ),
            });
        }
        out.push((nums[0], nums[1]));
    }
    check_monotonic(&out, key, light_ref)?;
    Ok(out)
}

fn parse_vec3_curve(
    raw: &str,
    key: &'static str,
    light_ref: &str,
) -> Result<Vec<(f32, [f32; 3])>, TranslateError> {
    let entries = split_bracketed_entries(raw, key, light_ref)?;
    let mut out = Vec::with_capacity(entries.len());
    for entry in entries {
        let nums =
            parse_entry_numbers(entry).ok_or_else(|| TranslateError::InvalidKeyframeCurve {
                key,
                light_ref: light_ref.to_string(),
                reason: format!("'[{entry}]' contains a non-numeric value"),
            })?;
        if nums.len() != 4 {
            return Err(TranslateError::InvalidKeyframeCurve {
                key,
                light_ref: light_ref.to_string(),
                reason: format!(
                    "'[{entry}]' has {} values; expected '[t_ms, a, b, c]' (4 values)",
                    nums.len()
                ),
            });
        }
        out.push((nums[0], [nums[1], nums[2], nums[3]]));
    }
    check_monotonic(&out, key, light_ref)?;
    Ok(out)
}

/// Maps Quake `style` (1–11) to a `LightAnimation`. Style 0 is handled by the
/// caller. Each character 'a'–'z' maps to 0.0–~2.0 brightness, sampled at 10 Hz.
/// Strings are verbatim from Quake 1 `r_light.c` / `m_menu.c`.
pub(super) fn quake_style_animation(style: i32, phase: f32) -> Option<LightAnimation> {
    let pattern = match style {
        1 => "mmnmmommommnonmmonqnmmo", // flicker (first variety)
        2 => "abcdefghijklmnopqrstuvwxyzyxwvutsrqponmlkjihgfedcba", // slow strong pulse
        3 => "mmmmmaaaaammmmmaaaaaabcdefgabcdefg", // candle (first variety)
        4 => "mamamamamama",            // fast strobe
        5 => "jklmnopqrstuvwxyzyxwvutsrqponmlkj", // gentle pulse 1
        6 => "nmonqnmomnmomomno",       // flicker (second variety)
        7 => "mmmaaaabcdefgmmmmaaaammmaamm", // candle (second variety)
        8 => "mmmaaammmaaammmabcdefaaaammmmabcdefmmmaaaa", // candle (third variety)
        9 => "aaaaaaaazzzzzzzz",        // slow strobe (fourth variety)
        10 => "mmamammmmammamamaaamammma", // flourescent flicker
        11 => "abcdefghijklmnopqrrqponmlkjihgfedcba", // slow pulse, no black
        _ => return None,
    };

    // Classic mapping: (c - 'a') * 2/25, so 'a'=0.0, 'z'≈2.0, 'm'≈0.96 ("normal").
    let brightness: Vec<f32> = pattern
        .chars()
        .map(|c| (c as u8).saturating_sub(b'a') as f32 * (2.0 / 25.0))
        .collect();

    let period = brightness.len() as f32 * 0.1; // 10 Hz

    Some(LightAnimation {
        period,
        phase,
        brightness: Some(brightness),
        color: None,
        direction: None,
        start_active: true,
    })
}
