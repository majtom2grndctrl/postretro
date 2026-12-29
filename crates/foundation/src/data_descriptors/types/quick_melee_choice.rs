// Which weapon quick melee swings, as a player or a weapon names it.
// See: context/lib/entity_model.md §Components (Weapon activations)

use serde::de::{Error, Unexpected, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A `quickMelee` as authored: a player's own, on its `inventory`, or a weapon's, in
/// force while that is in hand. Omission is kept apart from a named weapon: a player's
/// is the engine's `fists` with no word about an unbound command, and a weapon's is the
/// player's own.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum QuickMeleeChoice {
    #[default]
    Omitted,
    /// `false`: no quick melee.
    Off,
    /// Canonical name of a melee weapon.
    Weapon(String),
}

impl QuickMeleeChoice {
    /// What a weapon in hand that chose this leaves its player, whose own quick melee
    /// swings `own`.
    pub fn over<'a>(&'a self, own: Option<&'a str>) -> Option<&'a str> {
        match self {
            Self::Omitted => own,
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
