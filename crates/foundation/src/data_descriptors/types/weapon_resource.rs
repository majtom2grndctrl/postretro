// Heat tuning on `components.weapon.heat`: authored tuning and validation.
// See: context/lib/entity_model.md §Components (Weapon resources) · context/lib/items.md §1

use serde::{Deserialize, Serialize};

use crate::data_descriptors::DescriptorError;

/// What a heat weapon does once it crosses `overheatAt`. Closed so an unknown
/// value is rejected; a second behavior lands as a new variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OverheatBehavior {
    /// Refuse fire until heat cools to zero.
    #[default]
    Lockout,
}

/// Heat accumulates per shot and dissipates over time; crossing `overheatAt`
/// latches the weapon until it cools fully. Units are author-scale heat,
/// rates per second, delays in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HeatResource {
    pub per_shot: f32,
    pub overheat_at: f32,
    pub cool_per_second: f32,
    #[serde(default)]
    pub cool_delay_ms: f32,
    #[serde(default)]
    pub overheat_behavior: OverheatBehavior,
}

impl HeatResource {
    pub fn validate(&self) -> Result<(), DescriptorError> {
        require("overheatAt", self.overheat_at, Bound::Positive)?;
        require("perShot", self.per_shot, Bound::Positive)?;
        // Zero cooling would hold an overheat latch forever.
        require("coolPerSecond", self.cool_per_second, Bound::Positive)?;
        require("coolDelayMs", self.cool_delay_ms, Bound::NonNegative)?;
        // One shot may reach the threshold but never skip past a whole lockout.
        if self.per_shot > self.overheat_at {
            return Err(invalid(format!(
                "`components.weapon.heat.perShot` must be <= `overheatAt` ({}), got {}",
                self.overheat_at, self.per_shot
            )));
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Bound {
    Positive,
    NonNegative,
}

fn require(field: &str, value: f32, bound: Bound) -> Result<(), DescriptorError> {
    let (ok, rule) = match bound {
        Bound::Positive => (value > 0.0, "> 0.0"),
        Bound::NonNegative => (value >= 0.0, ">= 0.0"),
    };
    if value.is_finite() && ok {
        return Ok(());
    }
    Err(invalid(format!(
        "`components.weapon.heat.{field}` must be a finite value {rule}, got {value}"
    )))
}

fn invalid(reason: String) -> DescriptorError {
    DescriptorError::InvalidShape { reason }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_descriptors::WeaponDescriptor;

    fn weapon_with_heat(heat: serde_json::Value) -> Result<WeaponDescriptor, DescriptorError> {
        let descriptor: WeaponDescriptor = serde_json::from_value(serde_json::json!({
            "damage": 10.0,
            "range": 64.0,
            "primary": { "trigger": "hold", "recoveryMs": 100.0, "steps": [{ "kind": "shot" }] },
            "resolution": "hitscan",
            "heat": heat,
        }))
        .map_err(|error| DescriptorError::InvalidShape {
            reason: error.to_string(),
        })?;
        descriptor.validate()
    }

    fn heat() -> serde_json::Value {
        serde_json::json!({
            "perShot": 10.0,
            "overheatAt": 100.0,
            "coolPerSecond": 50.0,
            "coolDelayMs": 250.0,
        })
    }

    #[test]
    fn weapon_heat_resource_parses_with_serde_defaults() {
        let descriptor = weapon_with_heat(serde_json::json!({
            "perShot": 12.5,
            "overheatAt": 100.0,
            "coolPerSecond": 40.0,
        }))
        .unwrap();
        assert_eq!(
            descriptor.heat,
            Some(HeatResource {
                per_shot: 12.5,
                overheat_at: 100.0,
                cool_per_second: 40.0,
                cool_delay_ms: 0.0,
                overheat_behavior: OverheatBehavior::Lockout,
            })
        );
    }

    #[test]
    fn weapon_heat_resource_accepts_boundary_values() {
        let mut resource = heat();
        resource["perShot"] = serde_json::json!(100.0);
        resource["coolDelayMs"] = serde_json::json!(0.0);
        resource["overheatBehavior"] = serde_json::json!("lockout");
        assert!(weapon_with_heat(resource).is_ok());
    }

    #[test]
    fn weapon_heat_resource_rejects_each_invalid_row_naming_its_field() {
        let rows: &[(&str, serde_json::Value)] = &[
            ("perShot", serde_json::json!(0.0)),
            ("perShot", serde_json::json!(-1.0)),
            ("perShot", serde_json::json!(100.5)),
            ("overheatAt", serde_json::json!(0.0)),
            ("overheatAt", serde_json::json!(-5.0)),
            ("coolPerSecond", serde_json::json!(0.0)),
            ("coolPerSecond", serde_json::json!(-1.0)),
            ("coolDelayMs", serde_json::json!(-1.0)),
        ];
        for (field, value) in rows {
            let mut resource = heat();
            resource[*field] = value.clone();
            let error = weapon_with_heat(resource).unwrap_err().to_string();
            assert!(
                error.contains(&format!("components.weapon.heat.{field}")),
                "{field} = {value}: {error}"
            );
        }
    }

    #[test]
    fn weapon_heat_resource_rejects_non_finite_numbers() {
        let valid_heat = HeatResource {
            per_shot: 10.0,
            overheat_at: 100.0,
            cool_per_second: 50.0,
            cool_delay_ms: 0.0,
            overheat_behavior: OverheatBehavior::Lockout,
        };
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let heat_rows: [(&str, HeatResource); 4] = [
                (
                    "perShot",
                    HeatResource {
                        per_shot: bad,
                        ..valid_heat
                    },
                ),
                (
                    "overheatAt",
                    HeatResource {
                        overheat_at: bad,
                        ..valid_heat
                    },
                ),
                (
                    "coolPerSecond",
                    HeatResource {
                        cool_per_second: bad,
                        ..valid_heat
                    },
                ),
                (
                    "coolDelayMs",
                    HeatResource {
                        cool_delay_ms: bad,
                        ..valid_heat
                    },
                ),
            ];
            for (field, resource) in heat_rows {
                let error = resource.validate().unwrap_err().to_string();
                assert!(error.contains(field), "{field} = {bad}: {error}");
            }
        }
    }

    #[test]
    fn weapon_heat_resource_rejects_unknown_behavior_and_missing_fields() {
        let mut vent = heat();
        vent["overheatBehavior"] = serde_json::json!("vent");
        assert!(serde_json::from_value::<HeatResource>(vent).is_err());

        for required in ["perShot", "overheatAt", "coolPerSecond"] {
            let mut resource = heat();
            resource.as_object_mut().unwrap().remove(required);
            assert!(
                serde_json::from_value::<HeatResource>(resource).is_err(),
                "{required} is required"
            );
        }
    }

    #[test]
    fn weapon_sounds_accept_the_overheat_key() {
        let sounds: crate::data_descriptors::WeaponSounds =
            serde_json::from_value(serde_json::json!({ "overheat": "sfx/vent" })).unwrap();
        assert_eq!(sounds.overheat.as_deref(), Some("sfx/vent"));
        assert_eq!(
            sounds.keys().collect::<Vec<_>>(),
            vec![("overheat", "sfx/vent")]
        );
    }
}
