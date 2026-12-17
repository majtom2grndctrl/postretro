// Mod-wide equipment identity and rig checks over one deduplicated snapshot.
// See: context/lib/entity_model.md §2 (Equipment sets), §7c.

use postretro_entities::EntityTypeDescriptor;
use postretro_entities::data_descriptors::validate_equipment_set_bodies;
use postretro_foundation::WeaponDescriptor;
use std::collections::{BTreeMap, BTreeSet};

mod mounts;

pub(super) type DescriptorTable<'a> = BTreeMap<&'a str, &'a EntityTypeDescriptor>;

pub(super) fn descriptor_table(entities: &[EntityTypeDescriptor]) -> DescriptorTable<'_> {
    let mut table = BTreeMap::new();
    for descriptor in entities {
        if let Some(name) = descriptor.canonical_name.as_deref() {
            // Callers pass a deduplicated snapshot, as the registry holds.
            // Non-weapons stay, so a name one holds resolves to no weapon.
            table.entry(name).or_insert(descriptor);
        }
    }
    table
}
pub(super) fn weapon<'a>(table: &DescriptorTable<'a>, name: &str) -> Option<&'a WeaponDescriptor> {
    table
        .get(name)
        .and_then(|descriptor| descriptor.weapon.as_ref())
}
fn owner(descriptor: &EntityTypeDescriptor) -> &str {
    descriptor.canonical_name.as_deref().unwrap_or("<unnamed>")
}

/// The load rules that read declarations and rigs, not graphs. Rejects
/// differing same-name set bodies, a gear name equal to a weapon's, the gear
/// and holstered mount roles, and two gear models on one socket of a set.
/// Warns on unused and overlapping mount entries, set weapons that resolve to
/// no weapon descriptor, and attacks AI cannot fire in their mode.
pub(super) fn check_equipment_declarations(
    entities: &[EntityTypeDescriptor],
    table: &DescriptorTable<'_>,
) -> Result<(), String> {
    // The readers drop `equipment` beside no `behavior`, so a natively built
    // block there is skipped the same way.
    validate_equipment_set_bodies(
        entities
            .iter()
            .filter(|descriptor| descriptor.behavior.is_some())
            .flat_map(|descriptor| {
                descriptor
                    .equipment
                    .iter()
                    .flatten()
                    .map(move |entry| (owner(descriptor), &entry.set))
            }),
    )
    .map_err(|error| error.to_string())?;
    let mut gear = BTreeMap::new();
    for descriptor in entities
        .iter()
        .filter(|descriptor| descriptor.behavior.is_some())
    {
        for entry in descriptor.equipment.iter().flatten() {
            for item in &entry.set.gear {
                gear.entry(item.as_str())
                    .or_insert((owner(descriptor), entry.set.name.as_str()));
            }
        }
    }
    let weapons: BTreeSet<&str> = entities
        .iter()
        .filter(|descriptor| descriptor.weapon.is_some())
        .filter_map(|descriptor| descriptor.canonical_name.as_deref())
        .collect();
    for (item, (character, set)) in &gear {
        if weapons.contains(item) {
            return Err(format!(
                "gear `{item}` on archetype `{character}` equipment set `{set}` conflicts with weapon archetype `{item}`"
            ));
        }
    }
    mounts::check(entities, table, &gear.keys().copied().collect())?;
    for descriptor in entities {
        let character = owner(descriptor);
        let Some(graph) = descriptor.behavior.as_ref() else {
            continue;
        };
        for entry in descriptor.equipment.iter().flatten() {
            let set = &entry.set;
            for name in &set.weapons {
                if weapon(table, name).is_none() {
                    log::warn!(
                        "[Equipment] archetype `{character}` set `{}` weapon `{name}` resolves to no weapon descriptor; omitted from effective carried equipment",
                        set.name
                    );
                }
            }
            for (name, attack) in &graph.attacks {
                if let Some(weapon_name) = attack
                    .weapon
                    .as_deref()
                    .filter(|name| set.weapons.iter().any(|listed| listed == name))
                    && let Some(weapon_descriptor) = weapon(table, weapon_name)
                    && weapon_descriptor
                        .resolve_projectile_attack_mode(attack.mode.as_deref())
                        .is_none()
                {
                    log::warn!(
                        "[Equipment] archetype `{character}` set `{}` attack `{name}` on weapon `{weapon_name}` is unfireable by AI in its selected mode; unavailable",
                        set.name
                    );
                }
            }
            let mut sockets: BTreeMap<&str, (&str, &str)> = BTreeMap::new();
            for item in &set.gear {
                // Sort so the first conflicting socket reported is stable.
                let gear_sockets: BTreeMap<_, _> = descriptor
                    .mesh
                    .as_ref()
                    .and_then(|mesh| mesh.mount(item))
                    .and_then(|entry| entry.attachments.as_ref())
                    .into_iter()
                    .flatten()
                    .collect();
                for (socket, model) in gear_sockets {
                    if let Some((previous_model, previous_item)) =
                        sockets.insert(socket, (model, item))
                        && previous_model != model
                    {
                        return Err(format!(
                            "archetype `{character}` equipment set `{}` gear `{previous_item}` and `{item}` put different models on socket `{socket}`",
                            set.name
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
