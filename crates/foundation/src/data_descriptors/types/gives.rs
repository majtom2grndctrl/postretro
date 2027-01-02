// The closed vocabulary of engine grants that `gives`, `ifOwned` and `cost`
// lists are written in.
// See: context/lib/items.md §2

use std::fmt;

use serde::de::{Error, IgnoredAny, MapAccess, SeqAccess, Unexpected, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

use crate::data_descriptors::{AuthoredHandle, DescriptorError, NumberOrIr};
use crate::ir::IrNode;

/// Who a `gives` list goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Credits {
    /// Only the player who took or paid.
    #[default]
    Taker,
    /// Every player in the game, dead ones included.
    Everyone,
}

impl Credits {
    pub fn is_taker(&self) -> bool {
        *self == Credits::Taker
    }
}

/// One engine grant. An amount is a literal or a Number expression over the
/// player it is read for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum GiveDescriptor {
    Health {
        amount: NumberOrIr,
    },
    Resource {
        resource: AuthoredHandle,
        amount: NumberOrIr,
    },
    Layer {
        layer: AuthoredHandle,
        amount: NumberOrIr,
    },
    /// A fresh instance of the weapon with this canonical name.
    Weapon {
        weapon: String,
    },
    /// A number slot, by its dotted name.
    Slot {
        slot: String,
        amount: NumberOrIr,
    },
}

impl GiveDescriptor {
    /// How much, for every kind but a weapon.
    pub fn amount(&self) -> Option<&NumberOrIr> {
        match self {
            GiveDescriptor::Health { amount }
            | GiveDescriptor::Resource { amount, .. }
            | GiveDescriptor::Layer { amount, .. }
            | GiveDescriptor::Slot { amount, .. } => Some(amount),
            GiveDescriptor::Weapon { .. } => None,
        }
    }

    /// Check what the entry says by itself; `path` is its authored key path.
    /// Whether the names it uses are registered is a load-time check.
    pub fn validate(&self, path: &str) -> Result<(), DescriptorError> {
        let invalid = |reason: String| DescriptorError::InvalidShape { reason };
        match self {
            GiveDescriptor::Health { .. } => {}
            GiveDescriptor::Resource { resource, .. } => {
                let path = format!("{path}.resource");
                let handle = resource.handle(&path).map_err(invalid)?;
                handle
                    .expect_resource()
                    .map_err(|error| invalid(format!("`{path}`: {error}")))?;
            }
            GiveDescriptor::Layer { layer, .. } => {
                let path = format!("{path}.layer");
                let handle = layer.handle(&path).map_err(invalid)?;
                handle
                    .expect_layer()
                    .map_err(|error| invalid(format!("`{path}`: {error}")))?;
            }
            GiveDescriptor::Weapon { weapon } => {
                if weapon.is_empty() {
                    return Err(invalid(format!("`{path}.weapon` must name a weapon")));
                }
            }
            GiveDescriptor::Slot { slot, .. } => {
                if slot.is_empty() {
                    return Err(invalid(format!("`{path}.slot` must name a slot")));
                }
            }
        }
        self.amount().map_or(Ok(()), |amount| {
            validate_give_amount(&format!("{path}.amount"), amount)
        })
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
        NumberOrIr::Ir(node) => validate_player_expression_size(path, node),
    }
}

/// Hold an expression read for a player to the caps activation expressions have.
pub(super) fn validate_player_expression_size(
    path: &str,
    node: &IrNode,
) -> Result<(), DescriptorError> {
    crate::weapon_activation::check_activation_ir_caps(node).map_err(|error| {
        DescriptorError::InvalidShape {
            reason: format!("`{path}` expression {error}"),
        }
    })
}

/// Read `gives` so that an entry of an unknown shape names its place.
pub(super) fn deserialize_gives<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<GiveDescriptor>, D::Error> {
    deserializer.deserialize_any(GiveList("gives"))
}

/// Read `ifOwned` as `gives` is read.
pub(super) fn deserialize_if_owned<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Vec<GiveDescriptor>>, D::Error> {
    struct IfOwned(Vec<GiveDescriptor>);
    impl<'de> Deserialize<'de> for IfOwned {
        fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            deserializer.deserialize_any(GiveList("ifOwned")).map(Self)
        }
    }
    Ok(Option::<IfOwned>::deserialize(deserializer)?.map(|list| list.0))
}

/// A list of entries under this key. It reads each in place, as a detour
/// through JSON would lose a non-finite amount before it can be named.
struct GiveList(&'static str);

impl<'de> Visitor<'de> for GiveList {
    type Value = Vec<GiveDescriptor>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "`{}` to be a list", self.0)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut entries: A) -> Result<Self::Value, A::Error> {
        let mut list = Vec::new();
        while let Some(entry) = entries
            .next_element()
            .map_err(|error| A::Error::custom(format!("`{}[{}]`: {error}", self.0, list.len())))?
        {
            list.push(entry);
        }
        Ok(list)
    }

    /// An empty Luau table has no sequence/map distinction.
    fn visit_map<A: MapAccess<'de>>(self, mut entries: A) -> Result<Self::Value, A::Error> {
        if entries.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {
            return Err(A::Error::invalid_type(Unexpected::Map, &self));
        }
        Ok(Vec::new())
    }
}

/// Read an optional `takeWhen` so that a wrong value names the key.
pub(super) fn deserialize_take_when<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<IrNode>, D::Error> {
    let raw = Option::<serde_json::Value>::deserialize(deserializer)?;
    raw.map(|value| {
        serde_json::from_value(value).map_err(|error| {
            D::Error::custom(format!("`takeWhen` must be a Bool expression: {error}"))
        })
    })
    .transpose()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn rejected(entry: serde_json::Value) -> String {
        serde_json::from_value::<GiveDescriptor>(entry)
            .expect("the entry has a known shape")
            .validate("gives[2]")
            .expect_err("the entry must reject")
            .to_string()
    }

    #[test]
    fn a_handle_of_another_kind_or_a_bad_literal_amount_rejects_naming_its_key() {
        let layer = json!({ "kind": "defenseLayer", "name": "armor" });
        let resource = json!({ "kind": "resource", "name": "shells" });
        for (entry, key) in [
            (
                json!({ "kind": "resource", "resource": layer, "amount": 1 }),
                "gives[2].resource",
            ),
            (
                json!({ "kind": "layer", "layer": resource, "amount": 1 }),
                "gives[2].layer",
            ),
            (
                json!({ "kind": "layer", "layer": layer, "amount": -1 }),
                "gives[2].amount",
            ),
            (
                json!({ "kind": "slot", "slot": "skills.xp", "amount": -1 }),
                "gives[2].amount",
            ),
            (json!({ "kind": "weapon", "weapon": "" }), "gives[2].weapon"),
        ] {
            let error = rejected(entry);
            assert!(error.contains(key), "{key}: {error}");
        }
    }

    #[test]
    fn a_non_finite_literal_amount_rejects() {
        for amount in [f32::NAN, f32::INFINITY] {
            let error = GiveDescriptor::Health {
                amount: NumberOrIr::Literal(amount),
            }
            .validate("gives[0]")
            .expect_err("a non-finite amount must reject")
            .to_string();
            assert!(error.contains("gives[0].amount"), "{error}");
        }
    }
}
