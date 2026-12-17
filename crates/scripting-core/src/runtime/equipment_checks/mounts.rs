// Role-aware equipment mount diagnostics over each rig's declared sets.
// See: context/lib/entity_model.md §2 (Equipment sets)

use super::{DescriptorTable, owner, weapon};
use postretro_entities::EntityTypeDescriptor;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn check(
    entities: &[EntityTypeDescriptor],
    table: &DescriptorTable<'_>,
    gear: &BTreeSet<&str>,
) -> Result<(), String> {
    let mut warned_gear = BTreeSet::new();
    let mut warned_unused = BTreeSet::new();
    let mut warned_overlap = BTreeSet::new();
    for descriptor in entities {
        let character = owner(descriptor);
        let Some(mesh) = &descriptor.mesh else {
            continue;
        };
        // The readers drop `equipment` beside no `behavior`; skip a natively
        // built block there too, as the parent's set checks do.
        let sets = descriptor
            .equipment
            .as_deref()
            .filter(|_| descriptor.behavior.is_some());
        for entry in mesh.mounts.iter().flatten() {
            let is_gear = gear.contains(entry.item.as_str());
            if is_gear {
                if entry.muzzle_socket.is_some() {
                    return Err(format!(
                        "archetype `{character}` gear `{}` cannot name muzzleSocket",
                        entry.item
                    ));
                }
                if entry.holstered.is_some() {
                    if entry.attachments.is_none() {
                        return Err(format!(
                            "archetype `{character}` gear `{}` cannot name holstered without attachments",
                            entry.item
                        ));
                    }
                    if warned_gear.insert((character, entry.item.as_str())) {
                        log::warn!(
                            "[Equipment] archetype `{character}` gear `{}` names holstered beside attachments; holstered ignored for gear",
                            entry.item
                        );
                    }
                }
            }
            if let Some(sets) = sets
                && (is_gear || weapon(table, &entry.item).is_some())
                && !sets.iter().any(|entry_set| {
                    entry_set.set.weapons.contains(&entry.item)
                        || entry_set.set.gear.contains(&entry.item)
                })
                && warned_unused.insert((character, entry.item.as_str()))
            {
                log::warn!(
                    "[Equipment] archetype `{character}` mount item `{}` is unused by every declared equipment set; it never mounts",
                    entry.item
                );
            }
        }
        for entry in sets.into_iter().flatten() {
            let set = &entry.set;
            let carried: Vec<_> = set
                .weapons
                .iter()
                .filter(|name| weapon(table, name).is_some())
                .collect();
            let mut holstered = BTreeMap::new();
            for item in &carried {
                let maps = mesh.mount(item).and_then(|mount| mount.holstered.as_ref());
                let sockets: BTreeMap<_, _> = maps.into_iter().flat_map(|map| map.iter()).collect();
                for (socket, model) in sockets {
                    if let Some((prior_model, prior_item)) = holstered.insert(socket, (model, item))
                        && prior_model != model
                    {
                        return Err(format!(
                            "archetype `{character}` equipment set `{}` weapons `{prior_item}` and `{item}` put different holstered models on socket `{socket}`",
                            set.name
                        ));
                    }
                }
            }
            for gear_item in &set.gear {
                let Some(gear_mount) = mesh
                    .mount(gear_item)
                    .and_then(|mount| mount.attachments.as_ref())
                else {
                    continue;
                };
                for weapon_item in &carried {
                    let Some(weapon_mount) = mesh.mount(weapon_item) else {
                        continue;
                    };
                    let sockets: BTreeSet<_> = weapon_mount
                        .attachments
                        .iter()
                        .chain(weapon_mount.holstered.iter())
                        .flat_map(|map| map.keys())
                        .collect();
                    for socket in sockets {
                        if gear_mount.contains_key(socket)
                            && warned_overlap.insert((
                                character,
                                set.name.as_str(),
                                gear_item.as_str(),
                                weapon_item.as_str(),
                                socket.as_str(),
                            ))
                        {
                            log::warn!(
                                "[Equipment] archetype `{character}` equipment set `{}` gear `{gear_item}` covers weapon `{weapon_item}` on socket `{socket}` in attachments or holstered mounts; gear wins",
                                set.name
                            );
                        }
                    }
                }
            }
        }
    }
    Ok(())
}
