// NPC weapon mounts: composition of an NPC's attachments from `mesh.mounts`,
// the muzzle a fired weapon resolves to, and the load-time diagnostics for
// both: hand, holstered and gear sockets and models, and muzzles.
// See: context/lib/entity_model.md §2 (Weapon mounts) · context/lib/resource_management.md §7

use std::collections::BTreeMap;

use postretro_entities::data_descriptors::MeshDescriptor;
use postretro_entities::{EntityTypeDescriptor, NpcEquipmentItems};
use postretro_model::gltf_loader::SocketBinding;

use crate::scripting_systems::hit_zones::{HitZoneStore, ModelHitZones};
use crate::scripting_systems::muzzle_pose::{BAKE_MUZZLE_SOCKET, MuzzleMount};
use crate::scripting_systems::weapon_mounts::{
    warn_gear_mount_model_missing, warn_gear_mount_socket_missing, warn_weapon_mount_model_missing,
    warn_weapon_mount_socket_missing,
};

/// The canonical weapon names an NPC descriptor's attacks name, sorted. Empty
/// for a descriptor without a brain.
fn attack_weapons(descriptor: &EntityTypeDescriptor) -> Vec<&str> {
    descriptor
        .behavior
        .as_ref()
        .map(|behavior| behavior.attack_weapons())
        .unwrap_or_default()
}

/// An entry's (socket, bake) pairs in socket-name order. Empty for a
/// `muzzleSocket` entry or a weapon with no entry.
fn sorted_attachments<'a>(mesh: &'a MeshDescriptor, weapon: &str) -> Vec<(&'a str, &'a str)> {
    let mut pairs: Vec<(&str, &str)> = mesh
        .mount(weapon)
        .and_then(|entry| entry.attachments.as_ref())
        .map(|attachments| {
            attachments
                .iter()
                .map(|(socket, model)| (socket.as_str(), model.as_str()))
                .collect()
        })
        .unwrap_or_default();
    pairs.sort_unstable();
    pairs
}

/// Test and content-check helper: compose from the descriptor alone. An
/// equipment-declaring rig mounts only its base here, since a set is never
/// inferred. Production materialize passes absent instance metadata to
/// [`compose_carried_attachments`] instead, which mounts the legacy
/// attack-weapon list until the carried items arrive.
pub fn compose_attachments(
    descriptor: &EntityTypeDescriptor,
    mesh: &MeshDescriptor,
) -> Vec<(String, String)> {
    let empty = NpcEquipmentItems::default();
    compose_carried_attachments(
        descriptor,
        mesh,
        descriptor.equipment.as_ref().map(|_| &empty),
    )
}

/// Compose base, holstered weapons, wielded weapon, then worn gear. Every
/// consumer uses the same deterministic socket order. Muzzles read the table
/// independently; hiding a held model never changes where that weapon aims.
/// Explicit absent instance metadata (`None`) means legacy attack-weapon mounts,
/// even if a client still has an equipment-declaring descriptor after host reload.
pub fn compose_carried_attachments(
    descriptor: &EntityTypeDescriptor,
    mesh: &MeshDescriptor,
    equipment: Option<&NpcEquipmentItems>,
) -> Vec<(String, String)> {
    let legacy;
    let equipment = if let Some(equipment) = equipment {
        Some(equipment)
    } else if descriptor.behavior.is_some() {
        let carried_weapons: Vec<String> = attack_weapons(descriptor)
            .into_iter()
            .map(str::to_owned)
            .collect();
        let wielded_weapon = carried_weapons
            .iter()
            .find(|name| !mesh.is_builtin_weapon(name))
            .cloned();
        legacy = NpcEquipmentItems {
            carried_weapons,
            wielded_weapon,
            ..Default::default()
        };
        Some(&legacy)
    } else {
        None
    };
    let mut mounted: BTreeMap<&str, &str> = mesh
        .attachments
        .iter()
        .map(|(socket, model)| (socket.as_str(), model.as_str()))
        .collect();
    if let Some(equipment) = equipment {
        for weapon in &equipment.carried_weapons {
            if equipment.wielded_weapon.as_deref() == Some(weapon.as_str())
                || mesh.is_builtin_weapon(weapon)
            {
                continue;
            }
            if let Some(attachments) = mesh
                .mount(weapon)
                .and_then(|entry| entry.holstered.as_ref())
            {
                mounted.extend(
                    attachments
                        .iter()
                        .map(|(socket, model)| (socket.as_str(), model.as_str())),
                );
            }
        }
        if let Some(weapon) = equipment.wielded_weapon.as_deref().filter(|weapon| {
            equipment
                .carried_weapons
                .iter()
                .any(|carried| carried == weapon)
        }) && let Some(attachments) = mesh
            .mount(weapon)
            .and_then(|entry| entry.attachments.as_ref())
        {
            mounted.extend(
                attachments
                    .iter()
                    .map(|(socket, model)| (socket.as_str(), model.as_str())),
            );
        }
        for gear in &equipment.worn_gear {
            if let Some(attachments) = mesh
                .mount(gear)
                .and_then(|entry| entry.attachments.as_ref())
            {
                mounted.extend(
                    attachments
                        .iter()
                        .map(|(socket, model)| (socket.as_str(), model.as_str())),
                );
            }
        }
    }
    mounted
        .into_iter()
        .map(|(socket, model)| (socket.to_owned(), model.to_owned()))
        .collect()
}

/// Rebind the mounts of NPCs marked changed, change-only, on the host. Called
/// after each fixed tick beside spawned/dropped mesh binding, and at a staged
/// reload commit so a frame with no tick still presents the change. The
/// drained list is handed back empty so the registry keeps its allocation.
pub fn drain_equipment_changes(
    registry: &mut postretro_entities::EntityRegistry,
    descriptors: &[EntityTypeDescriptor],
    tables: &crate::scripting_systems::mesh_anim::MeshClipTables,
    store: &HitZoneStore,
) {
    let mut changes = registry.take_npc_equipment_mount_changes();
    for id in changes.drain(..) {
        let descriptor = registry
            .get_component::<postretro_entities::provenance::DescriptorProvenance>(id)
            .ok()
            .and_then(|source| {
                super::data_archetype::find_descriptor(descriptors, &source.canonical_name)
            });
        if let Some(descriptor) = descriptor {
            recompose_attachments(registry, id, descriptor, tables, store);
        }
    }
    registry.restore_npc_equipment_mount_changes(changes);
}

/// Recompose from canonical host state only when equipment changes. Unchanged
/// socket/model pairs carry their bindings into the rebind, which resolves the
/// entity again; no resources upload here.
pub fn recompose_attachments(
    registry: &mut postretro_entities::EntityRegistry,
    id: postretro_entities::EntityId,
    descriptor: &EntityTypeDescriptor,
    tables: &crate::scripting_systems::mesh_anim::MeshClipTables,
    store: &HitZoneStore,
) -> bool {
    if registry
        .get_component::<postretro_entities::components::mesh::MeshComponent>(id)
        .is_err()
    {
        return false;
    }
    let Some(mesh) = descriptor.mesh.as_ref() else {
        return false;
    };
    let items = registry
        .npc_equipment(id)
        .map(|equipment| equipment.items());
    warn_missing_entries(descriptor, mesh, items, store);
    let desired = compose_carried_attachments(descriptor, mesh, items);
    apply_attachments(registry, id, descriptor, desired, tables, store)
}

/// Client metadata uses this same composer and bind path with its received
/// identities. Missing locally loaded models are skipped with one warning.
pub fn recompose_attachments_from_items(
    registry: &mut postretro_entities::EntityRegistry,
    id: postretro_entities::EntityId,
    descriptor: &EntityTypeDescriptor,
    items: Option<&NpcEquipmentItems>,
    tables: &crate::scripting_systems::mesh_anim::MeshClipTables,
    store: &HitZoneStore,
) -> bool {
    if registry
        .get_component::<postretro_entities::components::mesh::MeshComponent>(id)
        .is_err()
    {
        return false;
    }
    let Some(mesh) = descriptor.mesh.as_ref() else {
        return false;
    };
    warn_missing_entries(descriptor, mesh, items, store);
    let desired = compose_carried_attachments(descriptor, mesh, items);
    apply_attachments(registry, id, descriptor, desired, tables, store)
}

fn warn_missing_entries(
    descriptor: &EntityTypeDescriptor,
    mesh: &MeshDescriptor,
    items: Option<&NpcEquipmentItems>,
    store: &HitZoneStore,
) {
    if mesh.mounts.is_none() {
        return;
    }
    let owner = descriptor.canonical_name.as_deref().unwrap_or("<unnamed>");
    if let Some(items) = items {
        for weapon in &items.carried_weapons {
            if mesh.mount(weapon).is_none() {
                crate::scripting_systems::weapon_mounts::warn_missing_weapon_mount_entry(
                    store, owner, weapon,
                );
            }
        }
        for gear in &items.worn_gear {
            if mesh.mount(gear).is_none() {
                crate::scripting_systems::weapon_mounts::warn_missing_gear_mount_entry(
                    store, owner, gear,
                );
            }
        }
    } else {
        for weapon in attack_weapons(descriptor) {
            if mesh.mount(weapon).is_none() {
                crate::scripting_systems::weapon_mounts::warn_missing_weapon_mount_entry(
                    store, owner, weapon,
                );
            }
        }
    }
}

fn apply_attachments(
    registry: &mut postretro_entities::EntityRegistry,
    id: postretro_entities::EntityId,
    descriptor: &EntityTypeDescriptor,
    mut desired: Vec<(String, String)>,
    tables: &crate::scripting_systems::mesh_anim::MeshClipTables,
    store: &HitZoneStore,
) -> bool {
    use postretro_entities::components::mesh::{MeshAttachment, MeshComponent};
    let owner = descriptor.canonical_name.as_deref().unwrap_or("<unnamed>");
    // The install check marks this key for every model it already named, so
    // only a model it never saw warns here.
    desired.retain(|(_, model)| {
        if store.get_by_name(model).is_some() {
            return true;
        }
        if store.mark_attachment_resolution_warning(unloaded_model_key(owner, model)) {
            log::warn!(
                "[Weapon mounts] entity `{owner}` mount model `{model}` is not loaded; skipping attachment"
            );
        }
        false
    });
    let Ok(mesh) = registry.get_component::<MeshComponent>(id) else {
        return false;
    };
    if mesh
        .attachments
        .iter()
        .map(|attachment| (&attachment.socket, &attachment.model))
        .eq(desired.iter().map(|(socket, model)| (socket, model)))
    {
        return false;
    }
    let attachments = desired
        .into_iter()
        .map(|(socket, model)| {
            mesh.attachments
                .iter()
                .find(|attachment| attachment.socket == socket && attachment.model == model)
                .cloned()
                .unwrap_or_else(|| MeshAttachment::unresolved(socket, model))
        })
        .collect();
    let mut updated = mesh.clone();
    updated.attachments = attachments;
    let _ = registry.set_component(id, updated);
    crate::sim::resolve_mesh_entity_bindings_for_entities(registry, tables, store, [id]);
    true
}

/// The rebind's warn-once key for an unloaded mount model.
fn unloaded_model_key(character: &str, model: &str) -> String {
    format!("npc-mount-model:{character}:{model}")
}

/// Whether `model` is loaded and carries a rigid `muzzle` node socket.
fn has_rigid_muzzle(model: Option<&ModelHitZones>) -> bool {
    model.is_some_and(|model| {
        matches!(
            model.sockets.get(BAKE_MUZZLE_SOCKET),
            Some(SocketBinding::RigidRest(_))
        )
    })
}

/// Where `weapon`'s shots leave the NPC `descriptor`, from its mount entry and
/// the loaded models:
/// - a `muzzleSocket` entry resolves to that socket when the body model has it;
/// - an attachments entry resolves to the first of its (socket, bake) pairs, in
///   socket-name order, whose holder socket the body has and whose bake is
///   loaded with a rigid `muzzle` socket.
///
/// `None` for no table, no entry, an unloaded body, or no usable mount; the
/// caller treats that as a missing muzzle.
pub fn npc_muzzle_mount<'a>(
    descriptor: &'a EntityTypeDescriptor,
    weapon: &str,
    store: &HitZoneStore,
) -> Option<MuzzleMount<'a>> {
    let mesh = descriptor.mesh.as_ref()?;
    let entry = mesh.mount(weapon)?;
    let body = store.get_by_name(&mesh.model)?;
    if let Some(socket) = entry.muzzle_socket.as_deref() {
        return body
            .has_socket(socket)
            .then_some(MuzzleMount::BodySocket(socket));
    }
    sorted_attachments(mesh, weapon)
        .into_iter()
        .find(|(socket, bake)| body.has_socket(socket) && has_rigid_muzzle(store.get_by_name(bake)))
        .map(|(holder_socket, bake)| MuzzleMount::Mounted {
            holder_socket,
            bake,
        })
}

/// Level-install check of NPC mount entries against the loaded models, run
/// right after the model sweep: each carried weapon's hand attachments or
/// muzzle socket and its `holstered` map, and each worn gear item's
/// attachments. With sets, every item a set lists; without, each weapon the
/// attacks name. Each warning fires once per level load and judges only
/// loaded models: a body that never loaded logs no body-socket warning (its
/// own load failure is reported where it fails).
pub fn check_npc_mount_models(descriptors: &[EntityTypeDescriptor], store: &HitZoneStore) {
    for descriptor in descriptors {
        let (Some(character), Some(mesh)) = (
            descriptor.canonical_name.as_deref(),
            descriptor.mesh.as_ref(),
        ) else {
            continue;
        };
        if mesh.mounts.is_none() {
            continue;
        }
        let body = store.get_by_name(&mesh.model);
        let weapons = descriptor
            .equipment
            .as_deref()
            .map(|entries| {
                entries
                    .iter()
                    .flat_map(|entry| entry.set.weapons.iter().map(String::as_str))
                    .filter(|name| {
                        super::data_archetype::find_descriptor(descriptors, name)
                            .is_some_and(|descriptor| descriptor.weapon.is_some())
                    })
                    .collect::<std::collections::BTreeSet<_>>()
                    .into_iter()
                    .collect::<Vec<_>>()
            })
            .unwrap_or_else(|| attack_weapons(descriptor));
        for weapon in weapons {
            let Some(entry) = mesh.mount(weapon) else {
                continue;
            };
            if let Some(socket) = entry.muzzle_socket.as_deref() {
                if body.is_some_and(|body| !body.has_socket(socket))
                    && store.mark_attachment_resolution_warning(format!(
                        "npc-muzzle-socket:{character}:{weapon}:{socket}"
                    ))
                {
                    log::warn!(
                        "[Model] archetype `{character}` weapon `{weapon}`: its body model `{}` lacks muzzle socket `{socket}` — its shots launch from the eye",
                        mesh.model
                    );
                }
                continue;
            }
            check_attachment_entry(store, character, weapon, mesh, body);
            if let Some(holstered) = entry.holstered.as_ref() {
                check_item_models(store, character, weapon, false, holstered, mesh, body);
            }
        }
        let gear: std::collections::BTreeSet<&str> = descriptor
            .equipment
            .iter()
            .flatten()
            .flat_map(|entry| entry.set.gear.iter().map(String::as_str))
            .collect();
        for item in gear {
            if let Some(attachments) = mesh
                .mount(item)
                .and_then(|entry| entry.attachments.as_ref())
            {
                check_item_models(store, character, item, true, attachments, mesh, body);
            }
        }
    }
}

/// A holstered map or a gear item's attachments: each socket against the body
/// and each model against the loaded set. A socket the body lacks also marks
/// the binding resolver's key, and an unloaded model the rebind's, so each
/// fact warns once.
fn check_item_models(
    store: &HitZoneStore,
    character: &str,
    item: &str,
    gear: bool,
    pairs: &std::collections::HashMap<String, String>,
    mesh: &MeshDescriptor,
    body: Option<&ModelHitZones>,
) {
    let mut pairs: Vec<(&str, &str)> = pairs
        .iter()
        .map(|(socket, model)| (socket.as_str(), model.as_str()))
        .collect();
    pairs.sort_unstable();
    for (socket, model) in pairs {
        if body.is_some_and(|body| !body.has_socket(socket)) {
            if gear {
                warn_gear_mount_socket_missing(store, character, item, socket, &mesh.model);
            } else {
                warn_weapon_mount_socket_missing(store, character, item, socket, &mesh.model);
            }
            store.mark_attachment_resolution_warning(format!(
                "attachment-socket:{}:{socket}:{model}",
                mesh.model
            ));
        } else if store.get_by_name(model).is_none() {
            if gear {
                warn_gear_mount_model_missing(store, character, item, socket, model);
            } else {
                warn_weapon_mount_model_missing(store, character, item, socket, model);
            }
            store.mark_attachment_resolution_warning(unloaded_model_key(character, model));
        }
    }
}

/// One attachments entry: its sockets against the body, its bakes against the
/// loaded set, and the `muzzle` sockets its loaded bakes carry.
fn check_attachment_entry(
    store: &HitZoneStore,
    character: &str,
    weapon: &str,
    mesh: &MeshDescriptor,
    body: Option<&ModelHitZones>,
) {
    let mut loaded_bakes = 0;
    let mut muzzle_bakes: Vec<&str> = Vec::new();
    for (socket, bake) in sorted_attachments(mesh, weapon) {
        let bake_model = store.get_by_name(bake);
        // Only a bake on a socket the body has can fire: the one the warning
        // names below must be the one `npc_muzzle_mount` picks, and a bake on
        // a missing socket is the socket warning's alone, never a muzzle one.
        let mountable = body.is_none_or(|body| body.has_socket(socket));
        if mountable && bake_model.is_some() {
            loaded_bakes += 1;
            if has_rigid_muzzle(bake_model) && !muzzle_bakes.contains(&bake) {
                muzzle_bakes.push(bake);
            }
        }
        if body.is_some_and(|body| !body.has_socket(socket)) {
            warn_weapon_mount_socket_missing(store, character, weapon, socket, &mesh.model);
            // The binding resolver would warn about the same socket on the
            // spawned mesh; the warning above already named it.
            store.mark_attachment_resolution_warning(format!(
                "attachment-socket:{}:{socket}:{bake}",
                mesh.model
            ));
        } else if bake_model.is_none() {
            warn_weapon_mount_model_missing(store, character, weapon, socket, bake);
            store.mark_attachment_resolution_warning(unloaded_model_key(character, bake));
        }
    }
    if loaded_bakes > 0 && muzzle_bakes.is_empty() {
        if store.mark_attachment_resolution_warning(format!("npc-muzzle-none:{character}:{weapon}"))
        {
            log::warn!(
                "[Model] archetype `{character}` weapon `{weapon}`: no mounted bake carries a `{BAKE_MUZZLE_SOCKET}` socket — its shots launch from the eye"
            );
        }
    } else if muzzle_bakes.len() > 1
        && store.mark_attachment_resolution_warning(format!("npc-muzzle-many:{character}:{weapon}"))
    {
        log::warn!(
            "[Model] archetype `{character}` weapon `{weapon}`: {} mounted bakes carry a `{BAKE_MUZZLE_SOCKET}` socket; its shots launch from `{}`, the first in socket-name order",
            muzzle_bakes.len(),
            muzzle_bakes[0]
        );
    }
}

#[cfg(test)]
#[path = "npc_mounts_tests.rs"]
mod tests;
