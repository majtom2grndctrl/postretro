// Weapon-mount diagnostics: the level-install table check and the warn-once
// messages it shares with the third-person mount writer.
// See: context/lib/entity_model.md §2 (Weapon vocabulary)

use postretro_entities::EntityTypeDescriptor;

use super::hit_zones::HitZoneStore;

/// Warn once per level load that `character` declares a weapon-mount table
/// without an entry for `weapon`. The install-time loadout check, the NPC
/// attack-weapon check and the writer's first wield share this key, so a
/// weapon warns at load and not again when wielded or spawned.
pub fn warn_missing_weapon_mount_entry(store: &HitZoneStore, character: &str, weapon: &str) {
    if store.mark_attachment_resolution_warning(format!("weapon-mount-entry:{character}:{weapon}"))
    {
        log::warn!(
            "[Weapon mounts] entity `{character}` has no mounts entry for weapon `{weapon}`; it mounts nothing"
        );
    }
}

pub fn warn_missing_gear_mount_entry(store: &HitZoneStore, character: &str, gear: &str) {
    if store.mark_attachment_resolution_warning(format!("weapon-mount-entry:{character}:{gear}")) {
        log::warn!(
            "[Weapon mounts] entity `{character}` has no mounts entry for gear `{gear}`; it mounts nothing"
        );
    }
}

/// Warn once per level load that an entry names a socket the holder's rig
/// lacks. The writer mounts nothing there, so the generic holder-socket
/// warning never sees the mount.
pub fn warn_weapon_mount_socket_missing(
    store: &HitZoneStore,
    character: &str,
    weapon: &str,
    socket: &str,
    holder_model: &str,
) {
    warn_mount_socket_missing(store, character, "weapon", weapon, socket, holder_model);
}

/// [`warn_weapon_mount_socket_missing`] for an NPC's worn gear item.
pub fn warn_gear_mount_socket_missing(
    store: &HitZoneStore,
    character: &str,
    gear: &str,
    socket: &str,
    holder_model: &str,
) {
    warn_mount_socket_missing(store, character, "gear", gear, socket, holder_model);
}

/// One key per character, item and socket, whichever of the item's maps names
/// the socket.
fn warn_mount_socket_missing(
    store: &HitZoneStore,
    character: &str,
    kind: &str,
    item: &str,
    socket: &str,
    holder_model: &str,
) {
    if store.mark_attachment_resolution_warning(format!(
        "weapon-mount-socket:{character}:{item}:{socket}"
    )) {
        log::warn!(
            "[Weapon mounts] entity `{character}` mounts {kind} `{item}` on socket `{socket}`, which its model `{holder_model}` lacks; nothing mounts there"
        );
    }
}

/// Warn once per level load that the wielder's own model is not in the level's
/// loaded model set, so no entry socket can be checked and the entry mounts
/// nothing. Distinct from a missing socket, which needs a loaded rig to judge.
pub fn warn_weapon_mount_holder_missing(
    store: &HitZoneStore,
    character: &str,
    weapon: &str,
    holder_model: &str,
) {
    if store.mark_attachment_resolution_warning(format!(
        "weapon-mount-holder:{character}:{weapon}:{holder_model}"
    )) {
        log::warn!(
            "[Weapon mounts] entity `{character}` cannot mount weapon `{weapon}`: its model `{holder_model}` is not loaded; nothing mounts"
        );
    }
}

/// Warn once per level load that an entry's prop model is not in the level's
/// loaded model set (it failed to load or was never preloaded).
pub fn warn_weapon_mount_model_missing(
    store: &HitZoneStore,
    character: &str,
    weapon: &str,
    socket: &str,
    model: &str,
) {
    warn_mount_model_missing(store, character, "weapon", weapon, socket, model);
}

/// [`warn_weapon_mount_model_missing`] for an NPC's worn gear item.
pub fn warn_gear_mount_model_missing(
    store: &HitZoneStore,
    character: &str,
    gear: &str,
    socket: &str,
    model: &str,
) {
    warn_mount_model_missing(store, character, "gear", gear, socket, model);
}

fn warn_mount_model_missing(
    store: &HitZoneStore,
    character: &str,
    kind: &str,
    item: &str,
    socket: &str,
    model: &str,
) {
    if store.mark_attachment_resolution_warning(format!(
        "weapon-mount-model:{character}:{item}:{socket}:{model}"
    )) {
        log::warn!(
            "[Weapon mounts] entity `{character}` mounts model `{model}` on socket `{socket}` for {kind} `{item}`, but the model is not loaded; nothing mounts there"
        );
    }
}

/// Level-install check of every declared mount table against the descriptor
/// set: a weapon or gear item a declared set lists but the table lacks warns
/// now (without sets, each weapon an NPC's attacks name, whether or not it
/// spawns), as does a loadout weapon the table lacks, and an entry naming
/// neither a weapon descriptor nor a set's gear warns that it never mounts.
/// Runs after the per-level warn-once set clears, so each warning repeats at
/// most once per level load. A character without `mesh.mounts` logs nothing.
pub fn check_weapon_mount_tables(descriptors: &[EntityTypeDescriptor], store: &HitZoneStore) {
    let gear: std::collections::BTreeSet<&str> = descriptors
        .iter()
        .filter(|descriptor| descriptor.behavior.is_some())
        .flat_map(|descriptor| descriptor.equipment.iter().flatten())
        .flat_map(|entry| entry.set.gear.iter().map(String::as_str))
        .collect();
    let is_weapon = |name: &str| {
        descriptors
            .iter()
            .find(|descriptor| descriptor.canonical_name.as_deref() == Some(name))
            .is_some_and(|descriptor| descriptor.weapon.is_some())
    };
    for descriptor in descriptors {
        let Some(character) = descriptor.canonical_name.as_deref() else {
            continue;
        };
        let Some(mesh) = descriptor.mesh.as_ref() else {
            continue;
        };
        let Some(table) = mesh.mounts.as_deref() else {
            continue;
        };
        for entry in table {
            if !is_weapon(&entry.item)
                && !gear.contains(entry.item.as_str())
                && store.mark_attachment_resolution_warning(format!(
                    "weapon-mount-unknown:{character}:{}",
                    entry.item
                ))
            {
                log::warn!(
                    "[Weapon mounts] entity `{character}` has a mounts entry for `{}`, which names no weapon or gear; the entry never mounts",
                    entry.item
                );
            }
        }
        // Declared sets list every possible carried/worn item, independent of
        // the spawn draw. No-set characters retain their attack-weapon rule.
        if let Some(entries) = descriptor.equipment.as_deref() {
            let weapons: std::collections::BTreeSet<&str> = entries
                .iter()
                .flat_map(|entry| entry.set.weapons.iter().map(String::as_str))
                .filter(|name| is_weapon(name))
                .collect();
            let worn: std::collections::BTreeSet<&str> = entries
                .iter()
                .flat_map(|entry| entry.set.gear.iter().map(String::as_str))
                .collect();
            for weapon in weapons {
                if mesh.mount(weapon).is_none() {
                    warn_missing_weapon_mount_entry(store, character, weapon);
                }
            }
            for item in worn {
                if mesh.mount(item).is_none() {
                    warn_missing_gear_mount_entry(store, character, item);
                }
            }
        } else if let Some(behavior) = descriptor.behavior.as_ref() {
            for weapon in behavior.attack_weapons() {
                if mesh.mount(weapon).is_none() {
                    warn_missing_weapon_mount_entry(store, character, weapon);
                }
            }
        }
        // A loadout name that resolves to no weapon is never wielded; the
        // spawn-time loadout check already reports it.
        let loadout = descriptor
            .inventory
            .as_ref()
            .map(|inventory| inventory.loadout.as_slice())
            .unwrap_or_default();
        for weapon in loadout {
            if is_weapon(weapon) && mesh.mount(weapon).is_none() {
                warn_missing_weapon_mount_entry(store, character, weapon);
            }
        }
    }
}

#[cfg(test)]
#[path = "weapon_mounts_tests.rs"]
mod tests;
