// Authored touchable item descriptor: how it is reached and what it gives.
// See: context/lib/items.md §2 · context/lib/entity_model.md §2

use serde::{Deserialize, Serialize};

use super::dropped_wieldables::{DroppedOverrides, deserialize_overrides};
use super::gives::{
    Credits, GiveDescriptor, deserialize_gives, deserialize_if_owned, deserialize_take_when,
    validate_player_expression_size,
};
use crate::data_descriptors::{DescriptorError, validate_sound_key};
use crate::ir::IrNode;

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
    #[serde(
        default,
        deserialize_with = "deserialize_gives",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub gives: Vec<GiveDescriptor>,
    /// Replaces the rule that an item which would change nothing stays: a Bool
    /// over the player who would take it.
    #[serde(
        default,
        deserialize_with = "deserialize_take_when",
        skip_serializing_if = "Option::is_none"
    )]
    pub take_when: Option<IrNode>,
    /// What a weapon gives a player who already owns one. `None` leaves it.
    #[serde(
        default,
        deserialize_with = "deserialize_if_owned",
        skip_serializing_if = "Option::is_none"
    )]
    pub if_owned: Option<Vec<GiveDescriptor>>,
    #[serde(default, skip_serializing_if = "Credits::is_taker")]
    pub credits: Credits,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<String>,
    /// What becomes of this weapon once dropped, over the mod's rule.
    #[serde(
        default,
        deserialize_with = "deserialize_overrides",
        skip_serializing_if = "Option::is_none"
    )]
    pub dropped: Option<DroppedOverrides>,
}

impl Default for TouchableDescriptor {
    fn default() -> Self {
        Self {
            mode: default_touch_mode(),
            radius: default_touch_radius(),
            label: None,
            gives: Vec::new(),
            take_when: None,
            if_owned: None,
            credits: Credits::Taker,
            sound: None,
            dropped: None,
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
        for (index, entry) in self.if_owned.iter().flatten().enumerate() {
            let path = format!("components.touchable.ifOwned[{index}]");
            if matches!(entry, GiveDescriptor::Weapon { .. }) {
                return Err(DescriptorError::InvalidShape {
                    reason: format!("`{path}`: `ifOwned` cannot list a weapon"),
                });
            }
            entry.validate(&path)?;
        }
        if let Some(condition) = &self.take_when {
            validate_player_expression_size("components.touchable.takeWhen", condition)?;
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

        // Luau writes an empty list as an empty table.
        let nothing: TouchableDescriptor =
            serde_json::from_value(json!({ "gives": {}, "ifOwned": {} })).unwrap();
        assert!(nothing.gives.is_empty());
        assert_eq!(nothing.if_owned, Some(Vec::new()));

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

    #[test]
    fn if_owned_rejects_a_weapon_and_take_when_rejects_a_plain_value_naming_the_key() {
        let error = serde_json::from_value::<TouchableDescriptor>(json!({
            "ifOwned": [
                { "kind": "health", "amount": 5 },
                { "kind": "weapon", "weapon": "shotgun" }
            ]
        }))
        .unwrap()
        .validate()
        .expect_err("a weapon inside ifOwned must reject")
        .to_string();
        assert!(error.contains("components.touchable.ifOwned[1]"), "{error}");

        for value in [json!(true), json!("always"), json!(3)] {
            let error = serde_json::from_value::<TouchableDescriptor>(json!({ "takeWhen": value }))
                .expect_err("a plain value is no expression")
                .to_string();
            assert!(error.contains("takeWhen"), "{error}");
        }
    }
}
