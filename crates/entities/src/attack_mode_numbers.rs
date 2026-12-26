//! Load/reload-time interning of attack-mode names into the registry's
//! game-wide, append-only numbers. No per-tick work.
//! See: context/lib/scripting.md §11 (IR substrate), §12 (Player events)

use postretro_foundation::AttackModeNumbers;

use crate::DataRegistry;
use crate::EntityTypeDescriptor;

/// Intern every mode each descriptor's weapon lists, stamping its number.
pub(crate) fn stamp_descriptors(
    numbers: &mut AttackModeNumbers,
    descriptors: &mut [EntityTypeDescriptor],
) {
    for weapon in descriptors
        .iter_mut()
        .filter_map(|descriptor| descriptor.weapon.as_mut())
    {
        numbers.stamp(weapon);
    }
}

impl DataRegistry {
    /// Intern and stamp a staged snapshot before anything diffs or installs it,
    /// so a live refresh and the committed registry see the same numbers. A
    /// staged name that never commits keeps an unused number: numbers only
    /// append.
    pub fn stamp_attack_mode_numbers(&mut self, descriptors: &mut [EntityTypeDescriptor]) {
        stamp_descriptors(&mut self.attack_mode_numbers, descriptors);
    }

    /// The game-wide numbers every installed mode name holds.
    pub fn attack_mode_numbers(&self) -> &AttackModeNumbers {
        &self.attack_mode_numbers
    }

    /// The number of `name` when an installed weapon lists it; `None` for a
    /// name no weapon lists now, a mode a reload removed included.
    pub fn listed_attack_mode_number(&self, name: &str) -> Option<u32> {
        self.entities
            .iter()
            .filter_map(|descriptor| descriptor.weapon.as_ref())
            .flat_map(|weapon| &weapon.modes)
            .find(|mode| mode.name == name)
            .and_then(|_| self.attack_mode_numbers.number(name))
    }
}

#[cfg(test)]
mod tests {
    use crate::{DataRegistry, EntityTypeDescriptor};
    use postretro_foundation::WeaponDescriptor;
    use serde_json::json;

    fn weapon(name: &str, modes: &[&str]) -> EntityTypeDescriptor {
        let modes: Vec<_> = modes.iter().map(|mode| json!({ "name": mode })).collect();
        let weapon: WeaponDescriptor = serde_json::from_value(json!({
            "damage": 10.0,
            "range": 20.0,
            "resolution": "hitscan",
            "primary": { "trigger": "press", "recoveryMs": 100.0, "steps": [{ "kind": "shot" }] },
            "modes": modes,
        }))
        .unwrap();
        EntityTypeDescriptor {
            canonical_name: Some(name.to_owned()),
            ghost: false,
            faction: None,
            tolerance: None,
            inventory: None,
            light: None,
            emitter: None,
            npc_movement: None,
            movement: None,
            weapon: Some(weapon),
            weapon_speed: None,
            touchable: None,
            mesh: None,
            health: None,
            behavior: None,
            life_states: None,
            equipment: None,
            arms: None,
        }
    }

    fn stamped(registry: &DataRegistry, weapon: &str) -> Vec<(String, u32)> {
        registry
            .entities
            .iter()
            .find(|descriptor| descriptor.canonical_name.as_deref() == Some(weapon))
            .and_then(|descriptor| descriptor.weapon.as_ref())
            .unwrap()
            .modes
            .iter()
            .map(|mode| (mode.name.clone(), mode.number))
            .collect()
    }

    // V3 (research O19): a hot reload that removes one mode and adds another
    // leaves every remaining mode's number unchanged, and the removed mode's
    // number names no other mode and no longer resolves as listed.
    #[test]
    fn interned_mode_numbers_survive_hot_reload() {
        let mut registry = DataRegistry::new();
        registry.upsert_entity_type(weapon("rifle", &["semi", "burst"]));
        registry.upsert_entity_type(weapon("cannon", &["shot", "burst"]));
        assert_eq!(
            stamped(&registry, "rifle"),
            [("semi".to_owned(), 1), ("burst".to_owned(), 2)]
        );
        // One name at a different position on another weapon is one number.
        assert_eq!(
            stamped(&registry, "cannon"),
            [("shot".to_owned(), 3), ("burst".to_owned(), 2)]
        );

        registry.replace_entity_types(vec![
            weapon("rifle", &["auto", "burst"]),
            weapon("cannon", &["shot", "burst"]),
        ]);
        assert_eq!(
            stamped(&registry, "rifle"),
            [("auto".to_owned(), 4), ("burst".to_owned(), 2)]
        );
        assert_eq!(registry.listed_attack_mode_number("burst"), Some(2));
        assert_eq!(registry.listed_attack_mode_number("auto"), Some(4));
        assert_eq!(registry.listed_attack_mode_number("semi"), None);
        assert_eq!(registry.attack_mode_numbers().name(1), Some("semi"));

        // Level teardown keeps the numbers; a later reload re-adding the
        // removed mode restores its own number.
        registry.clear();
        registry.replace_entity_types(vec![weapon("rifle", &["semi", "auto"])]);
        assert_eq!(
            stamped(&registry, "rifle"),
            [("semi".to_owned(), 1), ("auto".to_owned(), 4)]
        );
    }

    // A staged snapshot stamped before commit installs equal to the commit, so
    // a re-upsert of an unchanged descriptor is a no-op.
    #[test]
    fn stamped_snapshot_matches_the_commit() {
        let mut registry = DataRegistry::new();
        registry.upsert_entity_type(weapon("rifle", &["semi", "burst"]));
        let generation = registry.entity_types_generation();
        registry.upsert_entity_type(weapon("rifle", &["semi", "burst"]));
        assert_eq!(registry.entity_types_generation(), generation);

        let mut staged = vec![weapon("rifle", &["burst", "semi"])];
        registry.stamp_attack_mode_numbers(&mut staged);
        let staged_numbers: Vec<u32> = staged[0]
            .weapon
            .as_ref()
            .unwrap()
            .modes
            .iter()
            .map(|mode| mode.number)
            .collect();
        assert_eq!(staged_numbers, [2, 1]);
        registry.replace_entity_types(staged.clone());
        assert_eq!(registry.entities, staged);
    }
}
