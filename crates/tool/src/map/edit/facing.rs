//! How TrenchBroom 2026.2 turns an entity's facing key when it transforms
//! the entity: `EntityRotation.cpp` (`entityRotationInfo`,
//! `entityRotation`, `applyEntityRotation`) and `Entity::transform`. A
//! linked copy carried into a rotated or mirrored instance takes its facing
//! this way.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use glam::{DMat3, DVec3};

use super::translate::normalize_degrees;
use crate::map::fgd::{self, ClassKind};

const ANGLE: &str = "angle";
const ANGLES: &str = "angles";
const MANGLE: &str = "mangle";

/// The facing keys TrenchBroom may rewrite on a transform.
pub(crate) fn is_facing_key(key: &str) -> bool {
    matches!(key, ANGLE | ANGLES | MANGLE)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Angle,
    AngleUpDown,
    /// Pitch with an inverted sign: a Quake `.mdl` model only, which
    /// [`turned`] refuses before it gets here.
    #[allow(dead_code)]
    Euler,
    EulerPositivePitchDown,
    Mangle,
}

/// The key `turned` would write on an entity of `classname` holding
/// `properties`, and the value TrenchBroom writes there after `linear`;
/// `None` when the transform leaves every facing key alone. `Err` when the
/// rule cannot be pinned for the class: one the engine FGD does not
/// declare, or one whose model is a Quake `.mdl`.
pub(crate) fn turned(
    classname: &str,
    properties: &[(String, String)],
    linear: DMat3,
) -> Result<Option<(String, String)>, String> {
    if linear == DMat3::IDENTITY {
        return Ok(None);
    }
    let Some(class) = fgd::engine().class(classname) else {
        return Err(format!(
            "class `{classname}` is not in the engine FGD, so how TrenchBroom turns its facing is unknown"
        ));
    };
    if class
        .model
        .as_deref()
        .is_some_and(|model| model.to_ascii_lowercase().contains(".mdl"))
    {
        return Err(format!(
            "class `{classname}` uses a Quake .mdl model, whose pitch TrenchBroom inverts; its facing rule is not pinned"
        ));
    }
    let has = |key: &str| properties.iter().any(|(name, _)| name == key);
    let declares = |key: &str| class.key(key).is_some();
    let euler = Kind::EulerPositivePitchDown;
    let select = |fallback: Option<(&'static str, Kind)>| {
        let order = [(ANGLES, euler), (MANGLE, euler), (ANGLE, Kind::AngleUpDown)];
        order
            .into_iter()
            .find(|(key, _)| has(key))
            .or_else(|| order.into_iter().find(|(key, _)| declares(key)))
            .or(fallback)
    };
    let info = if classname.starts_with("light") {
        // PostRetro's FGD declares no link-source keys, so a light is never
        // a spotlight with a target.
        if has(MANGLE) {
            Some((MANGLE, Kind::Mangle))
        } else if has(ANGLES) {
            Some((ANGLES, euler))
        } else if has(ANGLE) {
            Some((ANGLE, Kind::Angle))
        } else {
            None
        }
    } else if class.kind == ClassKind::Solid {
        select(None)
    } else {
        // A definition box whose xy centre is off the origin blocks it.
        if let Some((min, max)) = class.size
            && (min[0] + max[0] != 0.0 || min[1] + max[1] != 0.0)
        {
            return Ok(None);
        }
        select(Some((ANGLE, Kind::AngleUpDown)))
    };
    let Some((key, kind)) = info else {
        return Ok(None);
    };
    let value = properties
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.as_str());
    let rotation = rotation(kind, value);
    let x = (linear * rotation * DVec3::X).normalize();
    let written = match kind {
        Kind::Angle => angle(x),
        Kind::AngleUpDown if x.z > 0.9 => "-1".to_string(),
        Kind::AngleUpDown if x.z < -0.9 => "-2".to_string(),
        Kind::AngleUpDown => angle(x),
        Kind::Euler | Kind::EulerPositivePitchDown | Kind::Mangle => {
            let [yaw, pitch, roll] = yaw_pitch_roll(linear * rotation);
            let triple = match kind {
                Kind::Euler => [-pitch, yaw, roll],
                Kind::EulerPositivePitchDown => [pitch, yaw, roll],
                _ => [yaw, -pitch, roll],
            };
            triple.map(|value| format!("{}", value.round())).join(" ")
        }
    };
    Ok(Some((key.to_string(), written)))
}

/// `entityRotation`: the rotation a facing value describes.
fn rotation(kind: Kind, value: Option<&str>) -> DMat3 {
    let number = |text: &str| text.trim().parse::<f64>().ok();
    let triple = || -> DVec3 {
        let numbers: Option<Vec<f64>> = value
            .unwrap_or_default()
            .split_whitespace()
            .map(|token| token.parse().ok())
            .collect();
        match numbers.as_deref() {
            Some(&[a, b, c]) => DVec3::new(a, b, c),
            _ => DVec3::ZERO,
        }
    };
    match kind {
        Kind::Angle | Kind::AngleUpDown => {
            let Some(text) = value.filter(|text| !text.is_empty()) else {
                return DMat3::IDENTITY;
            };
            let angle = number(text).unwrap_or(0.0);
            if kind == Kind::AngleUpDown && angle == -1.0 {
                // `rot_90_y_cw`: +x turns to +z.
                return DMat3::from_cols(DVec3::Z, DVec3::Y, -DVec3::X);
            }
            if kind == Kind::AngleUpDown && angle == -2.0 {
                return DMat3::from_cols(-DVec3::Z, DVec3::Y, DVec3::X);
            }
            DMat3::from_rotation_z(angle.to_radians())
        }
        Kind::Euler => {
            let angles = triple();
            roll_pitch_yaw(angles.z, -angles.x, angles.y)
        }
        Kind::EulerPositivePitchDown => {
            let angles = triple();
            roll_pitch_yaw(angles.z, angles.x, angles.y)
        }
        Kind::Mangle => {
            let angles = triple();
            roll_pitch_yaw(angles.z, -angles.y, angles.x)
        }
    }
}

/// `vm::rotation_matrix(roll, pitch, yaw)`, angles in degrees: `Y * P * R`.
fn roll_pitch_yaw(roll: f64, pitch: f64, yaw: f64) -> DMat3 {
    let (roll, pitch, yaw) = (roll.to_radians(), pitch.to_radians(), yaw.to_radians());
    let (sr, cr) = roll.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    let (sy, cy) = yaw.sin_cos();
    let r = DMat3::from_cols(
        DVec3::new(1.0, 0.0, 0.0),
        DVec3::new(0.0, cr, sr),
        DVec3::new(0.0, -sr, cr),
    );
    let p = DMat3::from_cols(
        DVec3::new(cp, 0.0, -sp),
        DVec3::new(0.0, 1.0, 0.0),
        DVec3::new(sp, 0.0, cp),
    );
    let y = DMat3::from_cols(
        DVec3::new(cy, sy, 0.0),
        DVec3::new(-sy, cy, 0.0),
        DVec3::new(0.0, 0.0, 1.0),
    );
    y * p * r
}

/// `entityYawPitchRoll` in degrees: rebuild a rotation from where `m` sends
/// +x and +z, then `vm::rotation_matrix_to_euler_angles`.
fn yaw_pitch_roll(m: DMat3) -> [f64; 3] {
    let x = (m * DVec3::X).normalize();
    let y = (m * DVec3::Z).cross(x).normalize();
    let z = x.cross(y).normalize();
    let (roll, pitch, yaw);
    if x.z.abs() != 1.0 {
        pitch = -x.z.asin();
        let cos = pitch.cos();
        roll = (y.z / cos).atan2(z.z / cos);
        yaw = (x.y / cos).atan2(x.x / cos);
    } else {
        yaw = 0.0;
        if x.z == -1.0 {
            pitch = std::f64::consts::FRAC_PI_2;
            roll = y.x.atan2(z.x);
        } else {
            pitch = -std::f64::consts::FRAC_PI_2;
            roll = (-y.x).atan2(-z.x);
        }
    }
    [yaw.to_degrees(), pitch.to_degrees(), roll.to_degrees()]
}

/// `getEntityRotationAngle`: the yaw of `direction` on the floor, a whole
/// degree in `[0, 360)`.
fn angle(direction: DVec3) -> String {
    let flat = DVec3::new(direction.x, direction.y, 0.0).normalize();
    let mut angle = flat.x.clamp(-1.0, 1.0).acos().to_degrees().round();
    if flat.y < 0.0 {
        angle = 360.0 - angle;
    }
    format!("{}", normalize_degrees(angle).round())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
    }

    const QUARTER: DMat3 = DMat3::from_cols(
        DVec3::new(0.0, 1.0, 0.0),
        DVec3::new(-1.0, 0.0, 0.0),
        DVec3::new(0.0, 0.0, 1.0),
    );
    /// Mirror across the yz plane: x → -x.
    const MIRROR_X: DMat3 = DMat3::from_cols(
        DVec3::new(-1.0, 0.0, 0.0),
        DVec3::new(0.0, 1.0, 0.0),
        DVec3::new(0.0, 0.0, 1.0),
    );

    #[test]
    fn identity_leaves_facing_alone() {
        let light = props(&[("angle", "30")]);
        assert_eq!(turned("light", &light, DMat3::IDENTITY), Ok(None));
    }

    #[test]
    fn light_angle_turns_by_yaw_and_mirrors() {
        let light = props(&[("angle", "30")]);
        assert_eq!(
            turned("light", &light, QUARTER),
            Ok(Some(("angle".into(), "120".into())))
        );
        assert_eq!(
            turned("light", &light, MIRROR_X),
            Ok(Some(("angle".into(), "150".into())))
        );
        // A light with no facing key keeps none.
        assert_eq!(turned("light", &props(&[]), QUARTER), Ok(None));
    }

    #[test]
    fn light_mangle_turns_yaw_and_keeps_pitch() {
        let spot = props(&[("mangle", "0 -45 0")]);
        assert_eq!(
            turned("light", &spot, QUARTER),
            Ok(Some(("mangle".into(), "90 -45 0".into())))
        );
    }

    #[test]
    fn unknown_class_refuses() {
        assert!(turned("not_a_class", &props(&[("angle", "0")]), QUARTER).is_err());
    }

    #[test]
    fn up_and_down_angles_stay() {
        assert_eq!(rotation(Kind::AngleUpDown, Some("-1")) * DVec3::X, DVec3::Z);
        assert_eq!(
            rotation(Kind::AngleUpDown, Some("-2")) * DVec3::X,
            -DVec3::Z
        );
    }

    #[test]
    fn euler_round_trips_through_yaw_pitch_roll() {
        let [yaw, pitch, roll] = yaw_pitch_roll(roll_pitch_yaw(10.0, 20.0, 30.0));
        assert!((yaw - 30.0).abs() < 1e-9, "{yaw}");
        assert!((pitch - 20.0).abs() < 1e-9, "{pitch}");
        assert!((roll - 10.0).abs() < 1e-9, "{roll}");
    }
}
