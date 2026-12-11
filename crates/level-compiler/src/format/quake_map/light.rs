// Quake-family point, spot and sun light translation: a light entity's keys into a canonical `MapLight`.
// See: context/lib/build_pipeline.md §Custom FGD, §Edit verbs

use std::collections::HashMap;

use glam::DVec3;
use thiserror::Error;

use crate::bake_math;
use crate::map_data::{
    DEFAULT_ANGULAR_DIAMETER_DEG, DEFAULT_LIGHT_SIZE, FalloffModel, LightType, MapLight, ShadowType,
};
use crate::map_format::MapFormat;

// Keyframe curves and Quake style presets; `light_area` reads curves too.
mod animation;
pub(crate) use animation::parse_keyframe_animation;
use animation::quake_style_animation;

#[cfg(test)]
mod tests;

/// Every classname the FGD defines as a light entity. Baked-tier
/// (`light`/`light_spot`/`light_sun`) and dynamic-tier
/// (`light_dynamic`/`light_dynamic_spot`) both flow through
/// [`translate_light`]; the tier is decided by classname, not by any KVP.
pub const LIGHT_CLASSNAMES: &[&str] = &[
    "light",
    "light_spot",
    "light_sun",
    "light_dynamic",
    "light_dynamic_spot",
];

/// Dynamic-tier light classnames — unbaked, runtime-only lights. The parser
/// sets `is_dynamic = true` from membership here; bake participation is the
/// primary lighting split (see `context/lib/rendering_pipeline.md` §4).
const DYNAMIC_LIGHT_CLASSNAMES: &[&str] = &["light_dynamic", "light_dynamic_spot"];

/// Quake authoring reference for the `light` property. A mapper-authored
/// `light 300` (the Quake default and the "fully lit room" baseline)
/// translates to `MapLight.intensity = 1.0` after division by this
/// constant. Tunable if the retro aesthetic wants a different center, but
/// 300 matches the documented Quake `light.c` default and keeps existing
/// map values behaving as mappers expect.
pub(crate) const QUAKE_INTENSITY_REFERENCE: f32 = 300.0;

pub fn is_light_classname(classname: &str) -> bool {
    LIGHT_CLASSNAMES.contains(&classname)
}

#[derive(Debug, Error)]
pub enum TranslateError {
    #[error("unknown light classname: {0}")]
    UnknownClassname(String),

    #[error("light entity missing required property '{0}'")]
    MissingProperty(&'static str),

    #[error("light entity property '{key}' has invalid value '{value}': {reason}")]
    InvalidProperty {
        key: &'static str,
        value: String,
        reason: &'static str,
    },

    #[error(
        "light_spot has 'target' set but named-entity targeting is not yet implemented; use 'angles' for spotlight direction"
    )]
    TargetNotSupported,

    #[error("light {light_ref}: '{key}' — {reason}")]
    InvalidKeyframeCurve {
        key: &'static str,
        light_ref: String,
        reason: String,
    },

    /// Color animation on a static-baked light is rejected because the SH
    /// irradiance volume is baked at a static color; runtime color drift
    /// would visibly diverge from the baked indirect contribution. `_dynamic`
    /// was retired as an authoring key (Task 1b). Task 2c admits the
    /// `_animated` (script-driven intensity) class — its color comes from
    /// the runtime compose path, not the SH bake, so color drift is fine.
    /// Surviving admit conditions: `_bake_only` OR `_animated`.
    #[error(
        "light {light_ref}: 'color_curve' — color animation is only valid on `_bake_only` or `_animated` lights. Either set `_bake_only 1` / `_animated 1`, or remove `color_curve`."
    )]
    ColorCurveOnBakedLight { light_ref: String },

    /// A `light_area` key that asks for behaviour an area light cannot give,
    /// or holds a value it cannot read.
    #[error("light {light_ref}: '{key}' — {reason}")]
    AreaLightKey {
        light_ref: String,
        key: &'static str,
        reason: String,
    },
}

pub fn translate_light(
    props: &HashMap<String, String>,
    origin: DVec3,
    classname: &str,
) -> Result<MapLight, TranslateError> {
    let light_type = match classname {
        "light" | "light_dynamic" => LightType::Point,
        "light_spot" | "light_dynamic_spot" => LightType::Spot,
        "light_sun" => LightType::Directional,
        other => return Err(TranslateError::UnknownClassname(other.to_string())),
    };

    // Accept both "light" and "_light"; divide by QUAKE_INTENSITY_REFERENCE so
    // mappers' 0–300 radiosity scalar lands at 0–1+ linear intensity.
    let raw_intensity = parse_optional_int(props, "light")?
        .or(parse_optional_int(props, "_light")?)
        .map(|v| v as f32)
        .unwrap_or(QUAKE_INTENSITY_REFERENCE);

    if raw_intensity == 0.0 {
        log::warn!("light entity has intensity 0; it will contribute nothing");
    }

    let intensity = raw_intensity / QUAKE_INTENSITY_REFERENCE;

    let color = if let Some(color_str) = props.get("_color").filter(|s| !s.trim().is_empty()) {
        parse_color255(color_str).ok_or_else(|| TranslateError::InvalidProperty {
            key: "_color",
            value: color_str.clone(),
            reason: "expected three integers 0-255",
        })?
    } else {
        log::warn!("light entity missing '_color'; defaulting to white");
        [1.0, 1.0, 1.0]
    };

    let falloff_model = match parse_optional_int(props, "delay")? {
        Some(0) | None => FalloffModel::Linear,
        Some(1) => FalloffModel::InverseDistance,
        Some(2) => FalloffModel::InverseSquared,
        Some(other) => {
            return Err(TranslateError::InvalidProperty {
                key: "delay",
                value: other.to_string(),
                reason: "expected 0 (Linear), 1 (InverseDistance), or 2 (InverseSquared)",
            });
        }
    };

    // `_falloff_range` is authored in Quake units (inches); convert to engine meters at the translation boundary.
    let map_scale = MapFormat::IdTech2.units_to_meters() as f32;
    let falloff_range = match light_type {
        LightType::Point | LightType::Spot => {
            let fade_units = parse_optional_int(props, "_falloff_range")?
                .ok_or(TranslateError::MissingProperty("_falloff_range"))?;
            if fade_units <= 0 {
                return Err(TranslateError::InvalidProperty {
                    key: "_falloff_range",
                    value: fade_units.to_string(),
                    reason: "must be > 0",
                });
            }
            fade_units as f32 * map_scale
        }
        LightType::Directional => 0.0,
        LightType::Area => unreachable!("light_area translates through translate_area_light"),
    };

    // Bake-only area-light size inputs (soft shadows). `_light_size` is a
    // DISTANCE — the emitter radius for Point/Spot — so it is authored in map
    // units (inches) like `_falloff_range` and every other distance KVP, and
    // multiplied by the same `map_scale` to resolve to meters. `_angular_diameter`
    // is an ANGLE (degrees) for Directional, NOT a distance, so it is left
    // unscaled. Both are clamped non-negative. `MapLight::light_size` /
    // `angular_diameter` carry the resolved final values (meters / degrees).
    //
    // Default handling: `DEFAULT_LIGHT_SIZE` is a resolved meter value, so an
    // absent KVP takes it directly (NOT through `map_scale`); an authored value is
    // `authored × map_scale`. The "absent → nonzero default, authored 0 → keep 0"
    // distinction is preserved — an authored `0 × map_scale` is still `0`, so the
    // zero-size (point) emitter path still fires: it traces one target per
    // footprint point, even with the penumbra floor on.
    let (light_size, angular_diameter) = match light_type {
        LightType::Point | LightType::Spot => (
            parse_optional_distance(props, "_light_size", DEFAULT_LIGHT_SIZE, map_scale)?,
            0.0,
        ),
        LightType::Directional => (
            0.0,
            parse_optional_angle(props, "_angular_diameter", DEFAULT_ANGULAR_DIAMETER_DEG)?,
        ),
        LightType::Area => unreachable!("light_area translates through translate_area_light"),
    };

    let mut cone_angle_inner = None;
    let mut cone_angle_outer = None;
    let mut cone_direction = None;

    match light_type {
        LightType::Spot => {
            if props.contains_key("target") {
                return Err(TranslateError::TargetNotSupported);
            }

            let inner_deg = match parse_optional_int(props, "_cone")? {
                Some(v) => v as f32,
                None => {
                    log::warn!("light_spot missing '_cone'; defaulting to 30 degrees inner");
                    30.0
                }
            };
            let outer_deg = match parse_optional_int(props, "_cone2")? {
                Some(v) => v as f32,
                None => {
                    log::warn!("light_spot missing '_cone2'; defaulting to 45 degrees outer");
                    45.0
                }
            };
            if inner_deg > outer_deg {
                log::warn!(
                    "light_spot _cone ({inner_deg}) > _cone2 ({outer_deg}); outer smaller than inner"
                );
            }
            cone_angle_inner = Some(inner_deg.to_radians());
            cone_angle_outer = Some(outer_deg.to_radians());

            let mangle_str = props
                .get("angles")
                .filter(|s| !s.trim().is_empty())
                .map(String::as_str)
                .unwrap_or("0 0 0");
            let dir = parse_mangle_direction(mangle_str).ok_or_else(|| {
                TranslateError::InvalidProperty {
                    key: "angles",
                    value: mangle_str.to_string(),
                    reason: "expected three finite numeric values: pitch yaw roll (degrees)",
                }
            })?;
            cone_direction = Some(dir);
        }
        LightType::Directional => {
            let dir = if let Some(mangle_str) = props.get("angles").filter(|s| !s.trim().is_empty())
            {
                parse_mangle_direction(mangle_str).ok_or_else(|| {
                    TranslateError::InvalidProperty {
                        key: "angles",
                        value: mangle_str.clone(),
                        reason: "expected three finite numeric values: pitch yaw roll (degrees)",
                    }
                })?
            } else {
                log::warn!("light_sun missing 'angles'; defaulting to straight down (-90 0 0)");
                // "-90 0 0" → engine (0, -1, 0).
                parse_mangle_direction("-90 0 0").expect("built-in default angles must parse")
            };
            cone_direction = Some(dir);
        }
        LightType::Point => {}
        LightType::Area => unreachable!("light_area translates through translate_area_light"),
    }

    let authored_style = parse_optional_int(props, "style")?.unwrap_or_else(|| {
        log::info!("light entity missing 'style'; defaulting to 0 (no animation)");
        0
    });
    let directional_animation_authored = light_type == LightType::Directional
        && (authored_style != 0
            || props.contains_key("brightness_curve")
            || props.contains_key("color_curve")
            || props.contains_key("direction_curve")
            || props
                .get("_animated")
                .is_some_and(|value| value.trim() != "0"));
    if directional_animation_authored {
        log::warn!(
            "[SH-DENSITY-DIRECTIONAL-STATIC] light {} authored animation, but directional lights are normalized to static so base-node coarsening remains time-invariant",
            format_light_ref(classname, origin),
        );
    }
    let style = if light_type == LightType::Directional {
        0
    } else {
        authored_style
    };

    let phase_raw = match props
        .get("_phase")
        .filter(|_| light_type != LightType::Directional)
    {
        Some(s) => parse_f32(s).ok_or_else(|| TranslateError::InvalidProperty {
            key: "_phase",
            value: s.clone(),
            reason: "expected a float in 0.0-1.0",
        })?,
        None => 0.0,
    };
    let phase = if !(0.0..=1.0).contains(&phase_raw) {
        log::warn!("light _phase {phase_raw} outside 0.0-1.0; clamping");
        phase_raw.clamp(0.0, 1.0)
    } else {
        phase_raw
    };

    // Parse the fallback before script-derived membership is known. A style-0
    // light may legitimately gain its animated-bake reservation from the map
    // data script, so this boundary must not warn merely from `style`.
    let start_inactive = !authored_light_start_active(props)?;

    let bake_only = match parse_optional_int(props, "_bake_only")? {
        None | Some(0) => false,
        Some(1) => true,
        Some(other) => {
            return Err(TranslateError::InvalidProperty {
                key: "_bake_only",
                value: other.to_string(),
                reason: "expected 0 (false) or 1 (true)",
            });
        }
    };

    // `_shadow_type` is a baked-tier sub-choice deciding only how this
    // (fixed-position, baking) light's DIRECT shadow resolves — `static_light_map`
    // (lightmap, default) or `sdf` (runtime-traced). The two sets are disjoint
    // across the direct techniques, so no contribution is double-counted; an
    // unknown value is a hard authoring error. `dynamic` is NOT a shadow-type
    // value — the dynamic tier is selected by classname (below), not by a KVP.
    // The parsed value carries through the two-value `ShadowType` enum onto the
    // compiler-side `MapLight`, the PRL wire record, and the runtime `MapLight`
    // (sdf-per-light-shadows Task 3).
    let shadow_type = match props.get("_shadow_type").map(|s| s.trim()) {
        None | Some("") | Some("static_light_map") => ShadowType::StaticLightMap,
        Some("sdf") => ShadowType::Sdf,
        Some(other) => {
            return Err(TranslateError::InvalidProperty {
                key: "_shadow_type",
                value: other.to_string(),
                reason: "expected one of: static_light_map, sdf",
            });
        }
    };

    // Bake participation is the primary lighting split, and it is set by the
    // CLASSNAME, not by a shadow-type value. Dynamic-tier entities
    // (`light_dynamic` / `light_dynamic_spot`) are unbaked, runtime-only lights
    // routed onto the shadow-map path; every baked-tier classname stays static.
    let is_dynamic = DYNAMIC_LIGHT_CLASSNAMES.contains(&classname);

    // `_animated` declares "static geometry, intensity arrives at runtime;
    // reserve a baked weight map." The compiler bakes an animated-lightmap
    // weight map and an `AnimationDescriptor` slot for the light; the runtime
    // bridge writes the actual brightness/color curve into the section slot
    // on `setLightAnimation`. Task 2c of `sdf-static-occluder-shadows`.
    let authored_is_animated = match parse_optional_int(props, "_animated")? {
        None | Some(0) => false,
        Some(1) => true,
        Some(other) => {
            return Err(TranslateError::InvalidProperty {
                key: "_animated",
                value: other.to_string(),
                reason: "expected 0 (off) or 1 (on)",
            });
        }
    };
    let is_animated = authored_is_animated && light_type != LightType::Directional;

    // `_cast_entity_shadows` controls whether this light casts shadows from
    // dynamic ENTITIES (enemies / moving meshes). It is valid ONLY on
    // dynamic-tier lights, where it defaults ON. Authoring it on a baked-tier
    // light is a soft error: warn and CLEAR it because the per-light KVP does
    // not apply there. Baked-tier static lights may still be compiler-selected
    // for runtime moving-entity shadows. The light's own WORLD-shadow pool
    // eligibility rides `is_dynamic` alone (see
    // `postretro_lighting::shadow_ranking::rank_spot_lights`).
    let authored_entity_shadows = match parse_optional_int(props, "_cast_entity_shadows")? {
        Some(0) => Some(false),
        Some(1) => Some(true),
        None => None,
        Some(other) => {
            return Err(TranslateError::InvalidProperty {
                key: "_cast_entity_shadows",
                value: other.to_string(),
                reason: "expected 0 (off) or 1 (on)",
            });
        }
    };
    let casts_entity_shadows = if is_dynamic {
        // Dynamic tier: default ON, honour an explicit author toggle.
        authored_entity_shadows.unwrap_or(true)
    } else {
        if authored_entity_shadows == Some(true) {
            log::warn!(
                "light {}: '_cast_entity_shadows' is only valid on dynamic-tier lights \
                 (light_dynamic / light_dynamic_spot); baked-tier lights use compiler-selected \
                 entity-shadow promotion instead. Clearing the flag.",
                format_light_ref(classname, origin),
            );
        }
        false
    };

    // Curves resample to uniform samples at compile time. When both `style` and
    // `brightness_curve` are present, the curve wins and `style` is ignored.
    let has_any_curve = light_type != LightType::Directional
        && (props.contains_key("brightness_curve")
            || props.contains_key("color_curve")
            || props.contains_key("direction_curve"));

    let animation = if has_any_curve {
        Some(parse_keyframe_animation(
            props,
            &format_light_ref(classname, origin),
            style,
            bake_only,
            is_animated,
            !start_inactive,
        )?)
    } else if style == 0 {
        if props.contains_key("_phase") && phase_raw != 0.0 {
            log::warn!("light _phase set but style=0 (no animation); phase has no effect");
        }
        None
    } else {
        match quake_style_animation(style, phase) {
            Some(mut anim) => {
                anim.start_active = !start_inactive;
                Some(anim)
            }
            None => {
                log::warn!("light style {style} has no preset defined; treating as constant");
                None
            }
        }
    };

    if bake_only && animation.is_some() {
        log::warn!(
            "light has _bake_only=1 and an animation set; animated indirect contribution will bake but the light has no runtime presence"
        );
    }

    // `_animated` lights without an authored curve still need to enter the
    // animated-baked namespace (weight-map bake + SH section slot). Synthesize
    // a placeholder `LightAnimation` so downstream stages — which key on
    // `animation.is_some()` — treat the light as animated-baked. The runtime
    // bridge overwrites the GPU descriptor with the real curve on the first
    // `setLightAnimation` call. Empty sample vectors mean the GPU evaluator
    // falls back to `base_color` (= `color * intensity`) until then.
    let animation = if is_animated && animation.is_none() {
        Some(crate::map_data::animated_light_placeholder(!start_inactive))
    } else {
        animation
    };

    let tags: Vec<String> = props
        .get("_tags")
        .map(|s| s.split_whitespace().map(|t| t.to_string()).collect())
        .unwrap_or_default();
    // Read for every light classname. The FGD exposes this only on the dynamic
    // base, but parsing baked lights too lets the later carrier-resolution
    // boundary apply one consistent validation policy.
    let carrier = authored_string(props, "carrier");

    Ok(MapLight {
        origin,
        light_type,
        carrier,
        intensity,
        color,
        falloff_model,
        falloff_range,
        light_size,
        angular_diameter,
        cone_angle_inner,
        cone_angle_outer,
        cone_direction,
        animation,
        bake_only,
        is_dynamic,
        casts_entity_shadows,
        is_animated,
        tags,
        shadow_type,
        area: None,
    })
}

/// FGD text fields arrive as an empty string when an author clears them.
/// Preserve the canonical empty-default form instead of making call sites
/// distinguish absent and blank values.
fn authored_string(props: &HashMap<String, String>, key: &str) -> String {
    props
        .get(key)
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
        .unwrap_or_default()
        .to_string()
}

pub(crate) fn parse_optional_int(
    props: &HashMap<String, String>,
    key: &'static str,
) -> Result<Option<i32>, TranslateError> {
    match props.get(key) {
        Some(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                // FGD editors occasionally emit integer values with trailing decimals ("30.0").
                match trimmed.parse::<i32>() {
                    Ok(v) => Ok(Some(v)),
                    Err(_) => match trimmed.parse::<f32>() {
                        Ok(f) if f.fract() == 0.0 && f.is_finite() => Ok(Some(f as i32)),
                        _ => Err(TranslateError::InvalidProperty {
                            key,
                            value: s.clone(),
                            reason: "expected an integer",
                        }),
                    },
                }
            }
        }
        None => Ok(None),
    }
}

/// Authored initial state retained independently from animation membership.
/// A script may derive membership later, after translation has intentionally
/// left an unflagged static light's `animation` empty.
pub(crate) fn authored_light_start_active(
    props: &HashMap<String, String>,
) -> Result<bool, TranslateError> {
    match parse_optional_int(props, "_start_inactive")? {
        None | Some(0) => Ok(true),
        Some(1) => Ok(false),
        Some(other) => Err(TranslateError::InvalidProperty {
            key: "_start_inactive",
            value: other.to_string(),
            reason: "expected 0 (active at load) or 1 (inactive at load)",
        }),
    }
}

fn parse_f32(s: &str) -> Option<f32> {
    s.trim().parse::<f32>().ok()
}

/// Parse a bake-only area-light DISTANCE KVP authored in map units (`_light_size`).
/// An absent or blank value yields `default` verbatim (a resolved meter value — it
/// is NOT scaled). An authored value — including an explicit `0` — is multiplied by
/// `map_scale` (units→meters) so the field reads in map units like `_falloff_range`,
/// then clamped non-negative. An authored `0` scales to `0`, preserving the
/// zero-size (point) emitter; a negative authored value clamps to `0`.
fn parse_optional_distance(
    props: &HashMap<String, String>,
    key: &'static str,
    default: f32,
    map_scale: f32,
) -> Result<f32, TranslateError> {
    match props.get(key).map(|s| s.trim()).filter(|s| !s.is_empty()) {
        None => Ok(default),
        Some(s) => {
            let v = s
                .parse::<f32>()
                .map_err(|_| TranslateError::InvalidProperty {
                    key,
                    value: s.to_string(),
                    reason: "expected a number",
                })?;
            if !v.is_finite() {
                return Err(TranslateError::InvalidProperty {
                    key,
                    value: s.to_string(),
                    reason: "expected a finite number",
                });
            }
            Ok((v * map_scale).max(0.0))
        }
    }
}

/// Parse a bake-only area-light ANGLE KVP (`_angular_diameter`, degrees) — NOT a
/// distance, so it is never scaled by `map_scale`. An absent or blank value yields
/// `default`; an authored value — including an explicit `0` — is taken verbatim and
/// clamped non-negative. Negative authored values clamp to `0`.
fn parse_optional_angle(
    props: &HashMap<String, String>,
    key: &'static str,
    default: f32,
) -> Result<f32, TranslateError> {
    match props.get(key).map(|s| s.trim()).filter(|s| !s.is_empty()) {
        None => Ok(default),
        Some(s) => {
            let v = s
                .parse::<f32>()
                .map_err(|_| TranslateError::InvalidProperty {
                    key,
                    value: s.to_string(),
                    reason: "expected a number",
                })?;
            if !v.is_finite() {
                return Err(TranslateError::InvalidProperty {
                    key,
                    value: s.to_string(),
                    reason: "expected a finite number",
                });
            }
            Ok(v.max(0.0))
        }
    }
}

/// Parse a "R G B" triple (each 0-255) into linear RGB 0-1.
/// Division by 255 only — no gamma correction. The FGD colour picker produces
/// sRGB but the pipeline treats authored colours as linear.
pub(crate) fn parse_color255(s: &str) -> Option<[f32; 3]> {
    let parts: Vec<&str> = s.split_whitespace().collect();
    if parts.len() != 3 {
        return None;
    }
    let mut out = [0.0f32; 3];
    for (i, p) in parts.iter().enumerate() {
        let v: i32 = p.parse().ok()?;
        if !(0..=255).contains(&v) {
            return None;
        }
        out[i] = v as f32 / 255.0;
    }
    Some(out)
}

/// Parse three finite `angles` components into a normalized engine-space direction.
/// Roll is ignored. Quake forward from (pitch, yaw):
///   qf = (cos(p)*cos(y), cos(p)*sin(y), sin(p))
/// Swizzle to Y-up engine space: engine = (-qf_y, qf_z, -qf_x).
/// So "-90 0 0" → engine (0, -1, 0) (straight down).
fn parse_mangle_direction(s: &str) -> Option<[f32; 3]> {
    let parts: Vec<&str> = s.split_whitespace().collect();
    if parts.len() != 3 {
        return None;
    }
    let pitch_deg: f32 = parts[0].parse().ok()?;
    let yaw_deg: f32 = parts[1].parse().ok()?;
    let _roll_deg: f32 = parts[2].parse().ok()?; // validated but unused
    if !pitch_deg.is_finite() || !yaw_deg.is_finite() || !_roll_deg.is_finite() {
        return None;
    }

    let pitch = pitch_deg.to_radians();
    let yaw = yaw_deg.to_radians();

    let qf_x = bake_math::cos(pitch) * bake_math::cos(yaw);
    let qf_y = bake_math::cos(pitch) * bake_math::sin(yaw);
    let qf_z = bake_math::sin(pitch);

    let ex = -qf_y;
    let ey = qf_z;
    let ez = -qf_x;

    let len = (ex * ex + ey * ey + ez * ez).sqrt();
    if len < 1e-6 {
        return None;
    }
    Some([ex / len, ey / len, ez / len])
}

fn format_light_ref(classname: &str, origin: DVec3) -> String {
    format!(
        "{classname} @ ({:.3}, {:.3}, {:.3})",
        origin.x, origin.y, origin.z
    )
}
