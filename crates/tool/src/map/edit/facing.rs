//! How TrenchBroom 2026.2 turns an entity's facing key when it transforms
//! the entity: `EntityRotation.cpp` (`entityRotationInfo`,
//! `entityRotation`, `applyEntityRotation`) and `Entity::transform`; and
//! where that puts its `origin`. An entity a motion turns, and a linked copy
//! carried into a rotated or mirrored instance, take both this way.
//!
//! Two departures. TrenchBroom rounds each facing it turns to whole degrees,
//! which loses an author's 87.3; where the motion takes each axis onto an
//! axis, a facing keeps its fraction here. And it gives an `angle` to a point
//! entity whose class declares no facing key, which nothing reads; one is
//! turned here where it stands, never added.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use glam::{DMat3, DVec3};

use crate::map::edit::decimal::Decimal;
use crate::map::fgd::{Class, ClassKind, ClassUse, KeyType};
use crate::map::merge_brushes::linked::{Motion, is_square};
use crate::map::vm;

pub(crate) const ANGLE: &str = "angle";
pub(crate) const ANGLES: &str = "angles";
pub(crate) const MANGLE: &str = "mangle";

/// Where `motion` puts a point entity of `class` at `origin`: as its
/// definition box's centre, as `Entity::transform` does. `None` when the
/// motion turns it and the class's box is unknown.
pub(crate) fn carried_origin(
    motion: &Motion,
    class: &ClassUse<'_>,
    origin: DVec3,
) -> Option<DVec3> {
    if motion.is_shift() {
        return Some(origin + motion.translation);
    }
    let centre = class.found?.size.map_or(DVec3::ZERO, |(min, max)| {
        (DVec3::from_array(min) + DVec3::from_array(max)) / 2.0
    });
    Some(motion.point(origin + centre) - centre)
}

/// The facing keys TrenchBroom may rewrite on a transform.
pub(crate) const FACING_KEYS: [&str; 3] = [ANGLE, ANGLES, MANGLE];

pub(crate) fn is_facing_key(key: &str) -> bool {
    FACING_KEYS.contains(&key)
}

/// The value an absent facing key `key` reads as: no turn.
pub(crate) fn unturned(key: &str) -> &'static str {
    if key == ANGLE { "0" } else { "0 0 0" }
}

/// Whether class `classname` reads an `angle` of -1 or -2 as straight up
/// or down. A light's `angle` holds a yaw only, so its -1 is 359.
pub(crate) fn angle_reads_up_or_down(classname: &str) -> bool {
    !is_light(classname)
}

/// TrenchBroom's light rule: by classname prefix.
fn is_light(classname: &str) -> bool {
    classname.starts_with("light")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Angle,
    AngleUpDown,
    /// `angles` and a non-light's `mangle`. TrenchBroom inverts the pitch
    /// for a Quake `.mdl` model only, which [`turned`] refuses.
    EulerPositivePitchDown,
    Mangle,
}

/// A facing as TrenchBroom reads it.
pub(crate) struct Facing {
    pub(crate) key: &'static str,
    kind: Kind,
    /// The rotation its value describes; none for an absent key.
    pub(crate) rotation: DMat3,
    /// Whether its value reads as a facing, as an absent key does. One that
    /// does not turns as no turn.
    pub(crate) reads: bool,
}

impl Facing {
    /// The same key where its value describes `rotation`.
    pub(crate) fn describing(&self, rotation: DMat3) -> Self {
        Self { rotation, ..*self }
    }

    /// The yaw, pitch and roll, in degrees and not yet rounded, that
    /// [`turned`] writes after `linear`. `None` for a light's `angle` turned
    /// straight up or down, which it refuses.
    pub(crate) fn angles_after(&self, linear: DMat3) -> Option<[f64; 3]> {
        let turned = linear * self.rotation;
        let x = (turned * DVec3::X).normalize();
        match self.kind {
            Kind::EulerPositivePitchDown | Kind::Mangle => Some(yaw_pitch_roll(turned)),
            Kind::AngleUpDown if x.z.abs() > UP_OR_DOWN => Some([0.0, -90.0 * x.z.signum(), 0.0]),
            Kind::Angle if x.truncate().length() < FLAT => None,
            Kind::Angle | Kind::AngleUpDown => Some([x.y.atan2(x.x).to_degrees(), 0.0, 0.0]),
        }
    }

    /// Whether its key holds a yaw alone, or straight up or down.
    pub(crate) fn is_flat(&self) -> bool {
        matches!(self.kind, Kind::Angle | Kind::AngleUpDown)
    }
}

/// The rotation [`Facing::angles_after`] gives the angles of.
pub(crate) fn of_angles([yaw, pitch, roll]: [f64; 3]) -> DMat3 {
    roll_pitch_yaw(roll, pitch, yaw)
}

/// How far up or down an `angle` points before it reads as straight up or
/// down.
const UP_OR_DOWN: f64 = 0.9;

/// The least of a direction that must lie on the floor for it to have a yaw.
const FLAT: f64 = 1e-9;

/// The facing a turn of an entity of `class` holding `properties` rewrites,
/// whether it holds the key yet or not; `None` when a turn leaves every
/// facing key alone. `Err` as [`turned`] says.
pub(crate) fn facing(
    class: &ClassUse<'_>,
    properties: &[(String, String)],
) -> Result<Option<Facing>, String> {
    let classname = class.name;
    let Some(class) = class.found else {
        return Err(format!(
            "{}, so how TrenchBroom turns its facing is unknown",
            class.undeclared_since()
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
    let info = if is_light(classname) {
        // One that names a target points at it, whatever its other keys say.
        let aimed = class
            .keys
            .iter()
            .any(|key| key.ty == KeyType::TargetDestination && has(&key.name));
        if has(MANGLE) {
            Some((MANGLE, Kind::Mangle))
        } else if aimed {
            None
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
    let read = rotation(kind, value);
    let rotation = read.unwrap_or(DMat3::IDENTITY);
    if !rotation.is_finite() {
        return Err(format!(
            "its `{key}` holds `{}`, which is not finite, so no turn can carry it; set it first",
            value.unwrap_or_default()
        ));
    }
    Ok(Some(Facing {
        key,
        kind,
        rotation,
        reads: read.is_some(),
    }))
}

/// Whether `key` is the `angle` TrenchBroom adds on a turn to a point entity
/// of `class`, which declares no facing key: it says nothing, there or not.
pub(crate) fn means_nothing(class: &ClassUse<'_>, key: &str) -> bool {
    let faces = |class: &Class| FACING_KEYS.iter().any(|key| class.key(key).is_some());
    let added = |found: &Class| found.kind != ClassKind::Solid && !is_light(class.name);
    key == ANGLE
        && class
            .found
            .is_some_and(|found| added(found) && !faces(found))
}

/// Whether `held` is `exact` or what TrenchBroom rounds it to. An `angle` it
/// writes is never below 0: one that is points up or down.
pub(crate) fn rounds_to(exact: &str, held: &str) -> bool {
    let numbers = |text: &str| -> Option<Vec<f64>> {
        text.split_whitespace().map(|t| t.parse().ok()).collect()
    };
    let (Some(exact), Some(held)) = (numbers(exact), numbers(held)) else {
        return exact == held;
    };
    let up_or_down = matches!(held[..], [yaw] if yaw < 0.0);
    exact.len() == held.len()
        && (!up_or_down || exact == held)
        && exact.iter().zip(&held).all(|(&exact, &held)| {
            let apart = (exact - held).rem_euclid(360.0);
            let whole = held.fract() == 0.0 && apart.min(360.0 - apart) <= 0.5 + NOISE;
            exact == held || whole && exact.fract() != 0.0
        })
}

/// `linear` with each axis exactly on the axis it goes to; `None` where one
/// goes to none.
pub(crate) fn squared(linear: &DMat3) -> Option<DMat3> {
    is_square(linear).then(|| {
        let [x, y, z] = [linear.x_axis, linear.y_axis, linear.z_axis].map(DVec3::round);
        DMat3::from_cols(x, y, z)
    })
}

/// The key `turned` would write on an entity of `class` holding
/// `properties`, and the value it writes there after `linear`: TrenchBroom's
/// but for the fraction a [`squared`] one keeps. `None` when the transform
/// leaves every facing key alone. `Err` when the rule cannot be pinned for
/// the class: one no FGD declares, or one whose model is a Quake `.mdl`; or
/// when a light's `angle`, which holds a yaw only, would point straight up or
/// down; or when the value it would turn is not finite.
pub(crate) fn turned(
    class: &ClassUse<'_>,
    properties: &[(String, String)],
    linear: DMat3,
) -> Result<Option<(String, String)>, String> {
    if linear == DMat3::IDENTITY {
        return Ok(None);
    }
    let classname = class.name;
    let Some(facing) = facing(class, properties)? else {
        return Ok(None);
    };
    let Facing { key, kind, .. } = facing;
    if means_nothing(class, key) && !properties.iter().any(|(held, _)| held == key) {
        return Ok(None);
    }
    let square = squared(&linear);
    let linear = square.unwrap_or(linear);
    let x = (linear * facing.rotation * DVec3::X).normalize();
    let written = match kind {
        Kind::AngleUpDown if x.z > UP_OR_DOWN => "-1".to_string(),
        Kind::AngleUpDown if x.z < -UP_OR_DOWN => "-2".to_string(),
        Kind::Angle | Kind::AngleUpDown => {
            let yaw = match square {
                Some(_) => facing.angles_after(linear).map(|angles| {
                    let held = held_angles(&facing, properties);
                    kept(held, linear, angles)[0].clone()
                }),
                None => angle(x),
            };
            yaw.ok_or_else(|| {
                format!(
                    "`{key}` holds a yaw only, and in this instance's frame class `{classname}` \
                     would face straight up or down"
                )
            })?
        }
        Kind::EulerPositivePitchDown | Kind::Mangle => {
            let angles = yaw_pitch_roll(linear * facing.rotation);
            let [yaw, pitch, roll] = match square {
                Some(_) => kept(held_angles(&facing, properties), linear, angles),
                None => {
                    let [yaw, pitch, roll] = angles;
                    [whole_yaw(yaw), whole(pitch), whole(roll)]
                }
            };
            match kind {
                Kind::EulerPositivePitchDown => [pitch, yaw, roll].join(" "),
                _ => [yaw, negated(&pitch), roll].join(" "),
            }
        }
    };
    Ok(Some((key.to_string(), written)))
}

/// The yaw, pitch and roll `facing` holds, as the decimals written. `None`
/// where one is no plain decimal.
fn held_angles(facing: &Facing, properties: &[(String, String)]) -> Option<[Decimal; 3]> {
    const NONE: Decimal = Decimal::whole(0);
    let held = properties.iter().find(|(name, _)| name == facing.key);
    let Some((_, value)) = held.filter(|_| facing.reads) else {
        return Some([NONE; 3]);
    };
    let numbers: Vec<Decimal> = value
        .split_whitespace()
        .map(Decimal::parse)
        .collect::<Option<_>>()?;
    match (facing.kind, numbers.as_slice()) {
        (Kind::Angle | Kind::AngleUpDown, &[yaw]) => Some([yaw, NONE, NONE]),
        (Kind::EulerPositivePitchDown, &[pitch, yaw, roll]) => Some([yaw, pitch, roll]),
        (Kind::Mangle, &[yaw, pitch, roll]) => Some([yaw, pitch.negated()?, roll]),
        _ => None,
    }
}

/// The yaw, pitch and roll that `held` turned by `linear`, a [`squared`]
/// motion, is written as: `angles`, which TrenchBroom would round, by the
/// decimals of `held` where they say the same.
fn kept(held: Option<[Decimal; 3]>, linear: DMat3, angles: [f64; 3]) -> [String; 3] {
    let exact = held.and_then(|held| turned_upright(held, linear));
    let text = |at: usize| {
        let angle = angles[at];
        let least = |angle: f64| match at {
            0 => vm::normalize_degrees(angle),
            _ => angle,
        };
        let same = exact.and_then(|exact| {
            let turns = ((least(angle) - exact[at].to_f64()) / 360.0).round();
            let near = exact[at].add(Decimal::whole(360 * turns as i128))?;
            ((near.to_f64() - least(angle)).abs() < NOISE).then_some(near)
        });
        let text = same.map_or_else(|| tidied(least(angle)), |exact| exact.to_string());
        // Noise may put a yaw of none a hair under a whole turn.
        match text.as_str() {
            "360" if at == 0 => "0".to_string(),
            _ => text,
        }
    };
    [text(0), text(1), text(2)]
}

/// `held`, a yaw, pitch and roll, turned by `linear` where that keeps the
/// vertical upright: a quarter turn about it adds to the yaw, and a mirror
/// turns angles about. `None` for any other.
fn turned_upright(held: [Decimal; 3], linear: DMat3) -> Option<[Decimal; 3]> {
    let [mut yaw, mut pitch, mut roll] = held;
    if linear.z_axis.z.abs() != 1.0 {
        return None;
    }
    let mut mirrored = linear.determinant() < 0.0;
    if linear.z_axis.z < 0.0 {
        pitch = pitch.negated()?;
        roll = roll.negated()?.add(Decimal::whole(180))?;
        mirrored = !mirrored;
    }
    if mirrored {
        yaw = yaw.negated()?;
        roll = roll.negated()?;
    }
    let quarter = match linear.x_axis.to_array() {
        [1.0, ..] => 0,
        [_, 1.0, _] => 90,
        [-1.0, ..] => 180,
        _ => 270,
    };
    Some([yaw.add(Decimal::whole(quarter))?, pitch, roll])
}

/// What float noise may put between two values of one angle, in degrees.
const NOISE: f64 = 1e-6;

/// `angle` without the noise of a turn.
fn tidied(angle: f64) -> String {
    const STEPS: f64 = 1e5;
    let steps = (angle * STEPS).round();
    format!("{}", steps / STEPS + 0.0)
}

/// A pitch or roll rounded to a whole degree, as TrenchBroom does, but never
/// `-0`.
fn whole(angle: f64) -> String {
    format!("{}", angle.round() + 0.0)
}

/// The number `text` holds, its sign turned about.
fn negated(text: &str) -> String {
    match text.strip_prefix('-') {
        Some(rest) => rest.to_string(),
        None if text == "0" => text.to_string(),
        None => format!("-{text}"),
    }
}

/// `entityRotation`: the rotation a facing value describes. `None` for one
/// that does not read, which TrenchBroom takes for no turn.
fn rotation(kind: Kind, value: Option<&str>) -> Option<DMat3> {
    let Some(value) = value else {
        return Some(DMat3::IDENTITY);
    };
    let numbers: Vec<f64> = value
        .split_whitespace()
        .map(|token| token.parse().ok())
        .collect::<Option<_>>()?;
    match (kind, numbers.as_slice()) {
        // `rot_90_y_cw`: +x turns to +z.
        (Kind::AngleUpDown, [-1.0]) => Some(DMat3::from_cols(DVec3::Z, DVec3::Y, -DVec3::X)),
        (Kind::AngleUpDown, [-2.0]) => Some(DMat3::from_cols(-DVec3::Z, DVec3::Y, DVec3::X)),
        (Kind::Angle | Kind::AngleUpDown, &[angle]) => {
            Some(DMat3::from_rotation_z(angle.to_radians()))
        }
        (Kind::EulerPositivePitchDown, &[pitch, yaw, roll]) => {
            Some(roll_pitch_yaw(roll, pitch, yaw))
        }
        (Kind::Mangle, &[yaw, pitch, roll]) => Some(roll_pitch_yaw(roll, -pitch, yaw)),
        _ => None,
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
/// degree in `[0, 360)`. `None` for a direction straight up or down, which
/// has no yaw.
fn angle(direction: DVec3) -> Option<String> {
    let flat = DVec3::new(direction.x, direction.y, 0.0);
    if flat.length() < FLAT {
        return None;
    }
    let flat = flat.normalize();
    let mut angle = flat.x.clamp(-1.0, 1.0).acos().to_degrees().round();
    if flat.y < 0.0 {
        angle = 360.0 - angle;
    }
    Some(whole_yaw(angle))
}

/// A yaw rounded to a whole degree, then normalised to `[0, 360)`.
fn whole_yaw(yaw: f64) -> String {
    format!("{}", vm::normalize_degrees(yaw.round()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::fgd::Definitions;

    /// [`super::turned`] on an engine class.
    fn turned(
        class: &str,
        properties: &[(String, String)],
        linear: DMat3,
    ) -> Result<Option<(String, String)>, String> {
        let engine = Definitions::of(None);
        super::turned(&engine.class(class, ClassKind::Point), properties, linear)
    }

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
    /// A quarter turn about z the other way: x → -y.
    const BACK_QUARTER: DMat3 = DMat3::from_cols(
        DVec3::new(0.0, -1.0, 0.0),
        DVec3::new(1.0, 0.0, 0.0),
        DVec3::new(0.0, 0.0, 1.0),
    );
    /// A quarter turn about y: x → -z.
    const QUARTER_Y: DMat3 = DMat3::from_cols(
        DVec3::new(0.0, 0.0, -1.0),
        DVec3::new(0.0, 1.0, 0.0),
        DVec3::new(1.0, 0.0, 0.0),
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
    fn light_angle_turned_straight_down_refuses_and_up_down_class_writes_minus_two() {
        let light = props(&[("angle", "0")]);
        let refused = turned("light", &light, QUARTER_Y).expect_err("a light's angle has no down");
        assert!(refused.contains("`angle`"), "{refused}");
        assert_eq!(
            turned("projectile_trap", &props(&[("angle", "0")]), QUARTER_Y),
            Ok(Some(("angle".into(), "-2".into())))
        );
    }

    #[test]
    fn euler_yaw_rounds_then_normalises_into_0_360() {
        assert_eq!(whole_yaw(-180.0), "180");
        assert_eq!(whole_yaw(-90.4), "270");
        assert_eq!(whole_yaw(359.6), "0");
        assert_eq!(whole_yaw(90.0), "90");

        // The turn the other way gives atan2 a yaw of -90.
        let (key, value) = turned("light", &props(&[("mangle", "0 -45 0")]), BACK_QUARTER)
            .expect("pinned")
            .expect("turned");
        assert_eq!(key, "mangle");
        let parts: Vec<&str> = value.split(' ').collect();
        assert_eq!(parts[0], "270", "{value}");
        assert_eq!(parts[1].parse::<f64>(), Ok(-45.0), "{value}");
        assert_eq!(parts[2].parse::<f64>().map(f64::abs), Ok(0.0), "{value}");

        let (_, value) = turned(
            "projectile_trap",
            &props(&[("angles", "0 0 0")]),
            BACK_QUARTER,
        )
        .expect("pinned")
        .expect("turned");
        assert_eq!(value.split(' ').nth(1), Some("270"), "{value}");
    }

    // Regression: `inf` parsed as a number and was written back as `NaN`.
    #[test]
    fn a_facing_that_is_not_finite_refuses_a_turn_and_names_its_key() {
        for (class, key, value) in [
            ("light", "angle", "inf"),
            ("light", "mangle", "nan 0 0"),
            ("projectile_trap", "angles", "0 1e999 0"),
            ("player_spawn", "angle", "-inf"),
        ] {
            let held = props(&[(key, value)]);
            for linear in [QUARTER, MIRROR_X] {
                let refused = turned(class, &held, linear).expect_err(value);
                assert!(refused.contains(&format!("`{key}`")), "{refused}");
                assert!(refused.contains(&format!("`{value}`")), "{refused}");
            }
            assert_eq!(turned(class, &held, DMat3::IDENTITY), Ok(None));
        }
    }

    #[test]
    fn unknown_class_refuses() {
        assert!(turned("not_a_class", &props(&[("angle", "0")]), QUARTER).is_err());
    }

    #[test]
    fn up_and_down_angles_stay() {
        let faces = |value| rotation(Kind::AngleUpDown, Some(value)).expect("reads") * DVec3::X;
        assert_eq!(faces("-1"), DVec3::Z);
        assert_eq!(faces("-2"), -DVec3::Z);
    }

    #[test]
    fn euler_round_trips_through_yaw_pitch_roll() {
        let [yaw, pitch, roll] = yaw_pitch_roll(roll_pitch_yaw(10.0, 20.0, 30.0));
        assert!((yaw - 30.0).abs() < 1e-9, "{yaw}");
        assert!((pitch - 20.0).abs() < 1e-9, "{pitch}");
        assert!((roll - 10.0).abs() < 1e-9, "{roll}");
    }
}
