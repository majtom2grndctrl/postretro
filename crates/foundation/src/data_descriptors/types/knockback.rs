//! Authored hit impulses and character response, shared by combat and movement.
//! See: context/lib/movement.md §6 · context/lib/entity_model.md §Components (Knockback).

use crate::data_descriptors::DescriptorError;
use crate::foundation_pods::knockback_impulse;
use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Direct-hit velocity change, independent of damage.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "AuthoredKnockback", into = "AuthoredKnockback")]
pub struct KnockbackDescriptor {
    /// Velocity change in metres per second, in 0..=1000.
    pub speed: f32,
    /// Blend from hit direction toward world up before normalization, in 0..=1.
    pub upward_bias: f32,
    /// Where it pushes, in place of the hit's own direction and `upward_bias`.
    pub direction: Option<KnockbackDirection>,
}

/// A push in the attacker's yaw frame. Only its direction counts, not its length.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct KnockbackDirection {
    pub right: f32,
    /// World up.
    pub up: f32,
    /// Level, whatever the attacker's pitch.
    pub forward: f32,
}

/// The authored block, which tells an omitted `upwardBias` from a zero one.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AuthoredKnockback {
    speed: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    upward_bias: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    direction: Option<KnockbackDirection>,
}

const DIRECTION_AND_BIAS: &str =
    "`direction` and `upwardBias` both aim the push: author one of them";

impl TryFrom<AuthoredKnockback> for KnockbackDescriptor {
    type Error = &'static str;

    fn try_from(authored: AuthoredKnockback) -> Result<Self, Self::Error> {
        if authored.direction.is_some() && authored.upward_bias.is_some() {
            return Err(DIRECTION_AND_BIAS);
        }
        Ok(Self {
            speed: authored.speed,
            upward_bias: authored.upward_bias.unwrap_or(0.0),
            direction: authored.direction,
        })
    }
}

impl From<KnockbackDescriptor> for AuthoredKnockback {
    fn from(knockback: KnockbackDescriptor) -> Self {
        Self {
            speed: knockback.speed,
            upward_bias: knockback
                .direction
                .is_none()
                .then_some(knockback.upward_bias),
            direction: knockback.direction,
        }
    }
}

/// Radial velocity change using the blast's radius and occlusion.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SplashKnockbackDescriptor {
    pub speed: f32,
    #[serde(default)]
    pub upward_bias: f32,
    /// Fraction of speed at the blast edge, independently of damage falloff.
    #[serde(default)]
    pub min_fraction: f32,
    /// Owner-only impulse multiplier; zero disables self push.
    #[serde(default = "one")]
    pub self_scale: f32,
}

/// Character response to authored impulses. Omission retains these defaults.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct KnockbackResponse {
    pub scale: f32,
    /// Fraction of protected impulse removed per second while grounded.
    pub ground_drag: f32,
    /// Fraction of protected impulse removed per second while airborne.
    pub air_drag: f32,
    /// Fraction of normal steering while knockback remains.
    pub control: f32,
}

const fn one() -> f32 {
    1.0
}

impl Default for KnockbackResponse {
    fn default() -> Self {
        Self {
            scale: 1.0,
            ground_drag: 8.0,
            air_drag: 0.0,
            control: 1.0,
        }
    }
}

impl KnockbackDescriptor {
    pub fn validate(&self, path: &str) -> Result<(), DescriptorError> {
        bounded(path, "speed", self.speed, 1000.0)?;
        bounded(path, "upwardBias", self.upward_bias, 1.0)?;
        let Some(direction) = &self.direction else {
            return Ok(());
        };
        if self.upward_bias != 0.0 {
            return Err(DescriptorError::InvalidShape {
                reason: format!("`{path}`: {DIRECTION_AND_BIAS}"),
            });
        }
        direction.validate(path)
    }

    /// The push of a hit by an attacker facing `yaw`. `travel` is the hit's own
    /// direction, which an authored one replaces.
    pub fn impulse(&self, yaw: f32, travel: Vec3) -> Vec3 {
        match &self.direction {
            Some(direction) => knockback_impulse(self.speed, 0.0, direction.facing(yaw)),
            None => knockback_impulse(self.speed, self.upward_bias, travel),
        }
    }
}

/// The yaw that faces along `direction`, 0 when it has no level part.
pub fn yaw_facing(direction: Vec3) -> f32 {
    if direction.x == 0.0 && direction.z == 0.0 {
        return 0.0;
    }
    (-direction.x).atan2(-direction.z)
}

impl KnockbackDirection {
    fn validate(&self, path: &str) -> Result<(), DescriptorError> {
        let axes = Vec3::new(self.right, self.up, self.forward);
        if axes.is_finite() && axes != Vec3::ZERO {
            return Ok(());
        }
        Err(DescriptorError::InvalidShape {
            reason: format!(
                "`{path}.direction` must be finite and not all 0, got right {}, up {}, forward {}",
                self.right, self.up, self.forward
            ),
        })
    }

    /// In the world, for an attacker facing `yaw`, where 0 faces -Z.
    fn facing(&self, yaw: f32) -> Vec3 {
        // Scaled first, so any finite length normalizes.
        let axes = Vec3::new(self.right, self.up, self.forward);
        let axes = axes / axes.abs().max_element();
        let (sin, cos) = yaw.sin_cos();
        Vec3::new(
            axes.x * cos - axes.z * sin,
            axes.y,
            -axes.x * sin - axes.z * cos,
        )
    }
}

impl SplashKnockbackDescriptor {
    pub fn validate(&self, path: &str) -> Result<(), DescriptorError> {
        KnockbackDescriptor {
            speed: self.speed,
            upward_bias: self.upward_bias,
            direction: None,
        }
        .validate(path)?;
        bounded(path, "minFraction", self.min_fraction, 1.0)?;
        bounded(path, "selfScale", self.self_scale, 10.0)
    }
}

impl KnockbackResponse {
    pub fn validate(&self, path: &str) -> Result<(), DescriptorError> {
        for (field, value, max) in [
            ("scale", self.scale, 10.0),
            ("groundDrag", self.ground_drag, 1000.0),
            ("airDrag", self.air_drag, 1000.0),
            ("control", self.control, 1.0),
        ] {
            bounded(path, field, value, max)?;
        }
        Ok(())
    }
}

fn bounded(path: &str, field: &str, value: f32, max: f32) -> Result<(), DescriptorError> {
    if !value.is_finite() || !(0.0..=max).contains(&value) {
        return Err(DescriptorError::InvalidShape {
            reason: format!("`{path}.{field}` must be finite and in 0..={max}, got {value}"),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::f32::consts::FRAC_PI_2;

    fn parse(block: serde_json::Value) -> Result<KnockbackDescriptor, String> {
        let parsed: KnockbackDescriptor =
            serde_json::from_value(block).map_err(|error| error.to_string())?;
        parsed
            .validate("knockback")
            .map_err(|error| error.to_string())?;
        Ok(parsed)
    }

    fn near(actual: Vec3, expected: Vec3) {
        assert!(
            actual.distance(expected) < 1.0e-5,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn a_direction_beside_an_upward_bias_even_of_zero_fails() {
        for bias in [0.0, 0.5] {
            let error = parse(json!({
                "speed": 9, "upwardBias": bias, "direction": { "forward": 1 }
            }))
            .unwrap_err();
            assert!(error.contains("upwardBias"), "{error}");
        }
        let built = KnockbackDescriptor {
            speed: 9.0,
            upward_bias: 0.5,
            direction: Some(KnockbackDirection {
                forward: 1.0,
                ..Default::default()
            }),
        };
        assert!(built.validate("knockback").is_err());
    }

    #[test]
    fn a_direction_must_point_somewhere_finite() {
        for direction in [json!({}), json!({ "right": 0, "up": 0, "forward": 0 })] {
            assert!(parse(json!({ "speed": 9, "direction": direction })).is_err());
        }
        assert!(parse(json!({ "speed": 9, "direction": { "left": 1 } })).is_err());
        let infinite = KnockbackDirection {
            up: f32::INFINITY,
            ..Default::default()
        };
        assert!(infinite.validate("knockback").is_err());
    }

    // The host sends installed knockback to clients in this form.
    #[test]
    fn a_block_reads_back_what_it_wrote() {
        for block in [
            json!({ "speed": 9 }),
            json!({ "speed": 9, "upwardBias": 0.25 }),
            json!({ "speed": 9, "direction": { "right": -1, "up": 0.5 } }),
        ] {
            let knockback = parse(block).unwrap();
            assert_eq!(
                parse(serde_json::to_value(knockback).unwrap()),
                Ok(knockback)
            );
        }
    }

    #[test]
    fn a_direction_turns_with_the_attackers_yaw_and_ignores_the_hits_own() {
        let push = |direction, yaw| {
            KnockbackDescriptor {
                speed: 10.0,
                upward_bias: 0.0,
                direction: Some(direction),
            }
            .impulse(yaw, Vec3::new(3.0, -8.0, 1.0))
        };
        let right = KnockbackDirection {
            right: 2.0,
            ..Default::default()
        };
        near(push(right, 0.0), Vec3::X * 10.0);
        // A quarter turn left faces -X, whose right is -Z.
        near(push(right, FRAC_PI_2), Vec3::NEG_Z * 10.0);
        let launch = KnockbackDirection {
            up: 1.0,
            forward: 1.0,
            ..Default::default()
        };
        near(
            push(launch, FRAC_PI_2),
            Vec3::new(-1.0, 1.0, 0.0).normalize() * 10.0,
        );
        // Past what a plain length could square.
        let long = KnockbackDirection {
            forward: 1.0e30,
            ..Default::default()
        };
        near(push(long, 0.0), Vec3::NEG_Z * 10.0);
    }
}
