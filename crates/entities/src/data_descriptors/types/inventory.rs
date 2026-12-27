// What a player carries at spawn: its loadout, and the weapon quick melee swings.
// See: context/lib/entity_model.md §2

use postretro_foundation::FISTS_NAME;
use serde::de::{Error, Unexpected, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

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

/// `inventory.quickMelee` as authored. Omission is kept apart from a named
/// `fists`: only a mod that chose a weapon hears that its command is unbound.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum QuickMeleeChoice {
    /// The engine's `fists`.
    #[default]
    Omitted,
    /// `false`: this player has no quick melee.
    Off,
    /// Canonical name of a melee weapon.
    Weapon(String),
}

impl QuickMeleeChoice {
    /// Canonical name of the weapon quick melee swings, if this player has one.
    pub fn weapon(&self) -> Option<&str> {
        match self {
            Self::Omitted => Some(FISTS_NAME),
            Self::Off => None,
            Self::Weapon(name) => Some(name),
        }
    }

    pub fn is_omitted(&self) -> bool {
        *self == Self::Omitted
    }
}

impl Serialize for QuickMeleeChoice {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Omitted => serializer.serialize_none(),
            Self::Off => serializer.serialize_bool(false),
            Self::Weapon(name) => serializer.serialize_str(name),
        }
    }
}

impl<'de> Deserialize<'de> for QuickMeleeChoice {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ChoiceVisitor;

        impl Visitor<'_> for ChoiceVisitor {
            type Value = QuickMeleeChoice;

            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str(
                    "`quickMelee` to be a melee weapon's defineEntity value, or `false` for none",
                )
            }

            fn visit_bool<E: Error>(self, value: bool) -> Result<Self::Value, E> {
                if value {
                    return Err(E::invalid_value(Unexpected::Bool(true), &self));
                }
                Ok(QuickMeleeChoice::Off)
            }

            fn visit_str<E: Error>(self, name: &str) -> Result<Self::Value, E> {
                if name.is_empty() {
                    return Err(E::invalid_value(Unexpected::Str(name), &self));
                }
                Ok(QuickMeleeChoice::Weapon(name.to_string()))
            }

            fn visit_unit<E: Error>(self) -> Result<Self::Value, E> {
                Ok(QuickMeleeChoice::Omitted)
            }
        }

        deserializer.deserialize_any(ChoiceVisitor)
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
            assert_eq!(inventory.quick_melee.weapon(), weapon, "{authored}");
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
