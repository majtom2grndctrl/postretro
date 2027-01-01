// Authored touchable item descriptor and closed `gives` vocabulary.
// See: context/lib/items.md §2 · context/lib/entity_model.md §2

use serde::{Deserialize, Serialize};

use crate::data_descriptors::{AuthoredHandle, DescriptorError, NumberOrIr, validate_sound_key};

/// Default touch interaction radius in metres when `components.touchable.radius`
/// is omitted.
pub const DEFAULT_TOUCH_RADIUS: f32 = 1.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TouchMode {
    #[default]
    Auto,
    Press,
}

const fn default_touch_mode() -> TouchMode {
    TouchMode::Auto
}

const fn default_touch_radius() -> f32 {
    DEFAULT_TOUCH_RADIUS
}

/// Closed engine grant entry in `components.touchable.gives`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum GiveDescriptor {
    Health {
        amount: NumberOrIr,
    },
    Resource {
        resource: AuthoredHandle,
        amount: NumberOrIr,
    },
}

impl GiveDescriptor {
    pub fn validate(&self, path: &str) -> Result<(), DescriptorError> {
        match self {
            GiveDescriptor::Health { amount } => {
                validate_give_amount(&format!("{path}.amount"), amount)
            }
            GiveDescriptor::Resource { resource, amount } => {
                let handle = resource
                    .handle(&format!("{path}.resource"))
                    .map_err(|reason| DescriptorError::InvalidShape { reason })?;
                handle
                    .expect_resource()
                    .map_err(|error| DescriptorError::InvalidShape {
                        reason: format!("`{path}.resource`: {error}"),
                    })?;
                validate_give_amount(&format!("{path}.amount"), amount)
            }
        }
    }
}

fn validate_give_amount(path: &str, amount: &NumberOrIr) -> Result<(), DescriptorError> {
    match amount {
        NumberOrIr::Literal(literal) => {
            if !literal.is_finite() || *literal < 0.0 {
                return Err(DescriptorError::InvalidShape {
                    reason: format!("`{path}` must be a finite value >= 0.0, got {literal}"),
                });
            }
            Ok(())
        }
        NumberOrIr::Ir(node) => {
            crate::weapon_activation::check_activation_ir_caps(node).map_err(|error| {
                DescriptorError::InvalidShape {
                    reason: format!("`{path}` expression {error}"),
                }
            })
        }
    }
}

/// Authored touch interaction preset for a world-placeable descriptor.
/// Maps say where and how often; descriptors say what.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TouchableDescriptor {
    #[serde(default = "default_touch_mode")]
    pub mode: TouchMode,
    #[serde(default = "default_touch_radius")]
    pub radius: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gives: Vec<GiveDescriptor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<String>,
}

impl Default for TouchableDescriptor {
    fn default() -> Self {
        Self {
            mode: default_touch_mode(),
            radius: default_touch_radius(),
            label: None,
            gives: Vec::new(),
            sound: None,
        }
    }
}

impl TouchableDescriptor {
    pub fn validate(self) -> Result<Self, DescriptorError> {
        if !self.radius.is_finite() || self.radius <= 0.0 {
            return Err(DescriptorError::InvalidShape {
                reason: format!(
                    "`components.touchable.radius` must be a finite value > 0.0, got {}",
                    self.radius
                ),
            });
        }
        if let Some(sound) = self.sound.as_deref() {
            validate_sound_key("components.touchable.sound", sound)?;
        }
        for (index, entry) in self.gives.iter().enumerate() {
            entry.validate(&format!("components.touchable.gives[{index}]"))?;
        }
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn touchable_descriptor_defaults_to_one_metre_and_rejects_invalid_radius_or_amount() {
        let defaults: TouchableDescriptor = serde_json::from_value(json!({})).unwrap();
        assert_eq!(defaults.mode, TouchMode::Auto);
        assert!((defaults.radius - 1.0).abs() <= f32::EPSILON);
        assert!(defaults.gives.is_empty());

        let press_only: TouchableDescriptor =
            serde_json::from_value(json!({ "mode": "press" })).unwrap();
        assert_eq!(press_only.mode, TouchMode::Press);
        assert!((press_only.radius - 1.0).abs() <= f32::EPSILON);

        for radius in [0.0, -1.0, f32::INFINITY, f32::NAN] {
            let error = TouchableDescriptor {
                radius,
                ..TouchableDescriptor::default()
            }
            .validate()
            .expect_err("non-positive and non-finite touch radii must reject");
            assert!(error.to_string().contains("components.touchable.radius"));
        }

        let bad_give: TouchableDescriptor = serde_json::from_value(json!({
            "gives": [{ "kind": "health", "amount": -5.0 }]
        }))
        .unwrap();
        let err = bad_give.validate().unwrap_err().to_string();
        assert!(
            err.contains("components.touchable.gives[0].amount"),
            "{err}"
        );
    }
}
