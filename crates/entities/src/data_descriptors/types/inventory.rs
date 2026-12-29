// What a player carries at spawn: its loadout, and the weapon quick melee swings.
// See: context/lib/entity_model.md §2

use postretro_foundation::FISTS_NAME;
pub use postretro_foundation::QuickMeleeChoice;
use serde::{Deserialize, Serialize};

/// Author-side player inventory composition. SDK builders validate typed
/// descriptor references, then lower them to canonical archetype names for
/// this runtime descriptor.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InventoryDescriptor {
    #[serde(default)]
    pub loadout: Vec<String>,
    #[serde(default, skip_serializing_if = "QuickMeleeChoice::is_omitted")]
    pub quick_melee: QuickMeleeChoice,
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
