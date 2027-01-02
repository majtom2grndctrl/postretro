// What a player carries at spawn: its loadout, and the weapon quick melee swings.
// See: context/lib/entity_model.md §2

pub use postretro_foundation::QuickMeleeChoice;
use postretro_foundation::{FISTS_NAME, NumberOrIr};
use serde::de::Error;
use serde::{Deserialize, Deserializer, Serialize};

use crate::components::inventory::{DEFAULT_WIELDABLE_SLOTS, WIELDABLE_SLOT_CAPACITY};

/// What `use` does with a `press` weapon when every slot is full.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WhenFull {
    /// Leaves it.
    #[default]
    Leave,
    /// Takes it for the weapon in hand.
    Trade,
}

impl WhenFull {
    fn is_leave(&self) -> bool {
        *self == WhenFull::Leave
    }
}

fn deserialize_when_full<'de, D: Deserializer<'de>>(deserializer: D) -> Result<WhenFull, D::Error> {
    let authored = Option::<WhenFull>::deserialize(deserializer).map_err(|error| {
        D::Error::custom(format!(
            "`components.inventory.whenFull` must be \"leave\" or \"trade\": {error}"
        ))
    })?;
    Ok(authored.unwrap_or_default())
}

/// Author-side player inventory composition. SDK builders validate typed
/// descriptor references, then lower them to canonical archetype names for
/// this runtime descriptor.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InventoryDescriptor {
    #[serde(default)]
    pub loadout: Vec<String>,
    #[serde(default, skip_serializing_if = "QuickMeleeChoice::is_omitted")]
    pub quick_melee: QuickMeleeChoice,
    /// Weapon slot limit (`1..=64`), as a whole literal or a Number expression.
    /// Defaults to [`DEFAULT_WIELDABLE_SLOTS`] (`10`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slots: Option<NumberOrIr>,
    #[serde(
        default,
        deserialize_with = "deserialize_when_full",
        skip_serializing_if = "WhenFull::is_leave"
    )]
    pub when_full: WhenFull,
}

impl InventoryDescriptor {
    /// Canonical name of the player's own quick-melee weapon: `fists` when omitted,
    /// `None` when turned off.
    pub fn quick_melee_weapon(&self) -> Option<&str> {
        match &self.quick_melee {
            QuickMeleeChoice::Omitted => Some(FISTS_NAME),
            QuickMeleeChoice::Off => None,
            QuickMeleeChoice::Weapon(name) => Some(name),
        }
    }

    /// Validate a literal `slots` value; expressions validate at bind time.
    pub fn validate_slots_literal(&self) -> Result<(), String> {
        if let Some(NumberOrIr::Literal(value)) = &self.slots
            && (!value.is_finite()
                || value.fract() != 0.0
                || !(1.0..=WIELDABLE_SLOT_CAPACITY as f32).contains(value))
        {
            return Err(format!(
                "`components.inventory.slots` must be a whole number from 1 to {WIELDABLE_SLOT_CAPACITY} (got {value})"
            ));
        }
        Ok(())
    }

    /// Resolved literal slot limit when `slots` is omitted or a literal.
    pub fn literal_slots(&self) -> Option<u8> {
        match &self.slots {
            None => Some(DEFAULT_WIELDABLE_SLOTS),
            Some(NumberOrIr::Literal(value))
                if value.is_finite()
                    && value.fract() == 0.0
                    && (1.0..=WIELDABLE_SLOT_CAPACITY as f32).contains(value) =>
            {
                Some(*value as u8)
            }
            Some(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read(value: serde_json::Value) -> Result<InventoryDescriptor, serde_json::Error> {
        serde_json::from_value(value)
    }

    #[test]
    fn quick_melee_is_fists_when_omitted_none_when_false_and_else_the_named_weapon() {
        for (authored, weapon) in [
            (json!({}), Some("fists")),
            (json!({ "quickMelee": null }), Some("fists")),
            (json!({ "quickMelee": false }), None),
            (json!({ "quickMelee": "knife" }), Some("knife")),
        ] {
            let inventory = read(authored.clone()).unwrap();
            assert_eq!(inventory.quick_melee_weapon(), weapon, "{authored}");
            let written = serde_json::to_value(&inventory).unwrap();
            assert_eq!(read(written).unwrap(), inventory, "{authored}");
        }
    }

    #[test]
    fn a_quick_melee_that_names_no_weapon_is_refused_by_its_key() {
        for authored in [json!(true), json!(""), json!(3), json!(["knife"])] {
            let error = read(json!({ "quickMelee": authored })).unwrap_err();
            assert!(
                error.to_string().contains("quickMelee"),
                "{authored}: {error}"
            );
        }
    }
}
