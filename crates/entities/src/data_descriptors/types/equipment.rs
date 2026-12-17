// Normalized NPC equipment declarations; VM bridges lower identity handles to
// these names. Resolution against the complete mod is a separate load pass.
// See: context/lib/entity_model.md §2 (Equipment sets), §7c.

use crate::data_descriptors::{DescriptorError, HealthDescriptor};
use postretro_foundation::NumberOrIr;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EquipmentLayerOverride {
    pub layer: String,
    pub capacity: f64,
}

/// The declaration stays intact when a weapon cannot resolve. The mod-wide
/// checker and materializer omit unresolved weapons from effective carry lists;
/// declared identity still supports same-body and listed-reference checks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EquipmentSetDescriptor {
    pub name: String,
    #[serde(default)]
    pub weapons: Vec<String>,
    #[serde(default)]
    pub wield: Option<String>,
    #[serde(default)]
    pub gear: Vec<String>,
    #[serde(default)]
    pub layers: Vec<EquipmentLayerOverride>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EquipmentEntryDescriptor {
    pub set: EquipmentSetDescriptor,
    /// Relative spawn-draw weight; 0 leaves the set reachable only by key or
    /// `equip`.
    #[serde(default = "default_weight")]
    pub weight: f64,
}
fn default_weight() -> f64 {
    1.0
}

fn invalid(reason: String) -> DescriptorError {
    DescriptorError::InvalidShape { reason }
}

/// Validate local shape and the owner's declared layer capacities. Rig/socket,
/// weapon-resolution, gear-name and cross-archetype checks need the mod pass.
pub fn validate_equipment_entries(
    owner: &str,
    entries: &[EquipmentEntryDescriptor],
    health: Option<&HealthDescriptor>,
) -> Result<(), DescriptorError> {
    if entries.is_empty() {
        return Err(invalid(format!(
            "archetype `{owner}` equipment list must not be empty"
        )));
    }
    let mut names = BTreeSet::new();
    for entry in entries {
        let set = &entry.set;
        let label = format!("archetype `{owner}` equipment set `{}`", set.name);
        if set.name.is_empty() {
            return Err(invalid(format!("{label}: name must not be empty")));
        }
        if !names.insert(&set.name) {
            return Err(invalid(format!("{label}: set is listed twice")));
        }
        if !entry.weight.is_finite() || entry.weight < 0.0 {
            return Err(invalid(format!(
                "{label}: weight must be a finite literal >= 0"
            )));
        }
        check_unique_items(&label, "weapon", &set.weapons)?;
        check_unique_items(&label, "gear item", &set.gear)?;
        if let Some(wield) = &set.wield
            && !set.weapons.contains(wield)
        {
            return Err(invalid(format!(
                "{label}: wield names unlisted weapon `{wield}`"
            )));
        }
        let mut layers = BTreeSet::new();
        for override_ in &set.layers {
            let name = &override_.layer;
            let path = format!("{label} layer `{name}`");
            if !layers.insert(name) {
                return Err(invalid(format!("{path}: layer is overridden twice")));
            }
            if !override_.capacity.is_finite() || override_.capacity < 0.0 {
                return Err(invalid(format!(
                    "{path}: capacity must be a finite literal >= 0"
                )));
            }
            let declared = health.and_then(|health| {
                health.layers.iter().find(|entry| {
                    entry
                        .layer
                        .handle("components.health.layers.layer")
                        .is_ok_and(|handle| handle.expect_layer().is_ok_and(|layer| layer == name))
                })
            });
            let Some(declared) = declared else {
                return Err(invalid(format!(
                    "{path}: archetype does not declare this layer"
                )));
            };
            if !matches!(declared.capacity, NumberOrIr::Literal(_)) {
                return Err(invalid(format!("{path}: base capacity is an expression")));
            }
        }
    }
    if entries.iter().all(|entry| entry.weight == 0.0) {
        return Err(invalid(format!(
            "archetype `{owner}` equipment weights must not all be zero"
        )));
    }
    Ok(())
}

/// Compare declared bodies before unresolved weapons are omitted. Entry
/// weights belong to an archetype's choice list and are not part of a set.
pub fn validate_equipment_set_bodies<'a>(
    declarations: impl IntoIterator<Item = (&'a str, &'a EquipmentSetDescriptor)>,
) -> Result<(), DescriptorError> {
    let mut bodies: BTreeMap<&str, (&str, &EquipmentSetDescriptor)> = BTreeMap::new();
    for (owner, set) in declarations {
        if let Some((first_owner, first)) = bodies.get(set.name.as_str()) {
            if *first != set {
                return Err(invalid(format!(
                    "equipment set `{}` has different bodies on archetypes `{first_owner}` and `{owner}`",
                    set.name
                )));
            }
        } else {
            bodies.insert(&set.name, (owner, set));
        }
    }
    Ok(())
}

fn check_unique_items(label: &str, kind: &str, items: &[String]) -> Result<(), DescriptorError> {
    let mut seen = BTreeSet::new();
    for item in items {
        if item.is_empty() {
            return Err(invalid(format!("{label}: {kind} name must not be empty")));
        }
        if !seen.insert(item) {
            return Err(invalid(format!("{label}: {kind} `{item}` is listed twice")));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn entry() -> EquipmentEntryDescriptor {
        serde_json::from_value(json!({"set": {"name": "rifleKit", "weapons": ["rifle"], "wield": "rifle", "gear": ["visor"]}})).unwrap()
    }
    fn health() -> HealthDescriptor {
        serde_json::from_value(json!({"max": 100, "layers": [{"layer": {"kind": "defenseLayer", "name": "armor"}, "capacity": 0}]})).unwrap()
    }
    fn error(entries: &[EquipmentEntryDescriptor], health: Option<&HealthDescriptor>) -> String {
        validate_equipment_entries("grunt", entries, health)
            .unwrap_err()
            .to_string()
    }
    #[test]
    fn npc_equipment_schema_accepts_default_weight_empty_sets_and_zero_weight_choices() {
        assert!((entry().weight - 1.0).abs() < f64::EPSILON);
        let mut disabled = entry();
        disabled.set.name = "disabled".into();
        disabled.weight = 0.0;
        let empty = serde_json::from_value(json!({"set": {"name": "empty"}})).unwrap();
        validate_equipment_entries("grunt", &[entry(), disabled, empty], None).unwrap();
    }
    #[test]
    fn npc_equipment_schema_rejects_empty_duplicate_and_invalid_weight_lists() {
        assert!(error(&[], None).contains("grunt"));
        assert!(error(&[entry(), entry()], None).contains("rifleKit"));
        for weight in [f64::NAN, f64::INFINITY, -1.0] {
            let mut bad = entry();
            bad.weight = weight;
            let reason = error(&[bad], None);
            for name in ["grunt", "rifleKit", "weight"] {
                assert!(reason.contains(name), "{reason}");
            }
        }
        let mut zero = entry();
        zero.weight = 0.0;
        assert!(error(&[zero], None).contains("all be zero"));
    }
    #[test]
    fn npc_equipment_schema_rejects_duplicate_items_and_unlisted_wield() {
        for gear in [false, true] {
            let mut bad = entry();
            let items = if gear {
                &mut bad.set.gear
            } else {
                &mut bad.set.weapons
            };
            items.push(items[0].clone());
            assert!(error(&[bad], None).contains("listed twice"));
        }
        let mut bad = entry();
        bad.set.wield = Some("pistol".into());
        assert!(error(&[bad], None).contains("pistol"));
    }
    #[test]
    fn npc_equipment_schema_layer_overrides_require_declared_literal_capacity() {
        let mut choice = entry();
        choice.set.layers.push(EquipmentLayerOverride {
            layer: "armor".into(),
            capacity: 40.0,
        });
        validate_equipment_entries("grunt", &[choice.clone()], Some(&health())).unwrap();
        assert!(error(&[choice.clone()], None).contains("armor"));
        let mut base = health();
        base.layers[0].capacity = NumberOrIr::Ir(postretro_foundation::IrNode::Const {
            value: postretro_foundation::IrValue::Number(0.0),
        });
        assert!(error(&[choice.clone()], Some(&base)).contains("expression"));
        choice.set.layers.push(choice.set.layers[0].clone());
        assert!(error(&[choice], Some(&health())).contains("overridden twice"));
    }
    #[test]
    fn npc_equipment_schema_capacities_are_finite_nonnegative_literals_without_a_new_ceiling() {
        let mut choice = entry();
        choice.set.layers.push(EquipmentLayerOverride {
            layer: "armor".into(),
            capacity: 0.0,
        });
        for capacity in [0.0, 40.0, 1.0e300] {
            choice.set.layers[0].capacity = capacity;
            validate_equipment_entries("grunt", &[choice.clone()], Some(&health())).unwrap();
        }
        for capacity in [-1.0, f64::NAN, f64::INFINITY] {
            choice.set.layers[0].capacity = capacity;
            let reason = error(&[choice.clone()], Some(&health()));
            for name in ["grunt", "rifleKit", "armor", "capacity"] {
                assert!(reason.contains(name), "{reason}");
            }
        }
    }
    #[test]
    fn npc_equipment_schema_is_closed_at_entry_set_and_layer_boundaries() {
        for value in [
            json!({"set": {"name": "kit"}, "weigth": 1}),
            json!({"set": {"name": "kit", "wepons": []}}),
            json!({"set": {"name": "kit", "layers": [{"layer": "armor", "capacity": 1, "recharge": 1}]}}),
            json!({"set": {"name": "kit", "layers": [{"layer": "armor", "capacity": {"op": "const", "value": 1}}]}}),
        ] {
            assert!(serde_json::from_value::<EquipmentEntryDescriptor>(value).is_err());
        }
    }
    #[test]
    fn npc_equipment_schema_shared_bodies_allow_different_choice_weights() {
        let first = entry();
        let mut second = entry();
        second.weight = 3.0;
        validate_equipment_set_bodies([("grunt", &first.set), ("ally", &second.set)]).unwrap();
    }

    #[test]
    fn npc_equipment_schema_shared_names_reject_each_different_body_and_name_both_owners() {
        let mut first = entry();
        first.set.weapons.push("pistol".into());
        for field in 0..4 {
            let mut second = first.clone();
            match field {
                0 => second.set.weapons.push("rocket".into()),
                1 => second.set.wield = Some("pistol".into()),
                2 => second.set.gear.push("armorProp".into()),
                _ => second.set.layers.push(EquipmentLayerOverride {
                    layer: "armor".into(),
                    capacity: 40.0,
                }),
            }
            let reason =
                validate_equipment_set_bodies([("grunt", &first.set), ("ally", &second.set)])
                    .unwrap_err()
                    .to_string();
            for name in ["rifleKit", "grunt", "ally"] {
                assert!(reason.contains(name), "{reason}");
            }
        }
    }
}
