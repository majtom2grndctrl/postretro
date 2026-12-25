// Third-person weapon mounts: the one writer of a pawn's mounted attachments,
// composed from the wielder's own descriptor and the replicated active weapon.
// See: context/lib/networking.md §Weapon placement is content

use std::collections::BTreeMap;

use postretro_entities::components::mesh::{MeshAttachment, MeshComponent};
use postretro_entities::provenance::DescriptorProvenance;
use postretro_entities::{EntityId, EntityRegistry, EntityTypeDescriptor, MeshDescriptor};

use crate::client::ClientReplication;
use crate::command_queue::{WeaponOwners, active_wieldable_for_pawn};
use crate::descriptor_class::decode_replicated_descriptor_class;
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::scripting_systems::weapon_mounts::{
    warn_missing_weapon_mount_entry, warn_weapon_mount_holder_missing,
    warn_weapon_mount_model_missing, warn_weapon_mount_socket_missing,
};

/// The class a pawn's descriptor-less record resolves as, matching body
/// materialization's default.
pub(crate) const DEFAULT_WIELDER_CLASS: &str = "player";

/// Recompose `pawn`'s mounted attachments from the wielder descriptor named
/// `wielder_class`: its base `mesh.attachments`, then its `mesh.mounts`
/// entry for the active weapon, the entry winning per socket. Only the shared
/// active-weapon identity and the pawn's class feed it, so every peer resolves
/// the same mount from its own descriptors and nothing crosses the wire.
///
/// A character without a table mounts its base attachments for any weapon,
/// silently. With a table, a weapon lacking an entry, an entry socket the
/// holder's rig lacks, and an entry model the level did not load each warn once
/// per level load and mount nothing for that weapon or socket.
///
/// A pawn without a mesh, or a wielder class whose descriptor has no mesh, is a
/// silent no-op returning false: there is no body to mount on, and its spawn
/// already reported any missing presentation.
///
/// Replaces the attachments only when the set of sockets, models and the
/// weapons they came from changes, and returns whether it did; the caller then
/// runs the binding resolver.
pub(crate) fn update_weapon_mount_attachments(
    registry: &mut EntityRegistry,
    pawn: EntityId,
    wielder_class: &str,
    descriptors: &[EntityTypeDescriptor],
    active_weapon_archetype: Option<&str>,
    hit_zone_store: &HitZoneStore,
) -> bool {
    let Ok(mesh) = registry.get_component::<MeshComponent>(pawn) else {
        return false;
    };
    let Some(wielder_mesh) = descriptors
        .iter()
        .find(|descriptor| descriptor.canonical_name.as_deref() == Some(wielder_class))
        .and_then(|descriptor| descriptor.mesh.as_ref())
    else {
        return false;
    };

    let desired = compose_mounted_attachments(
        &mesh.model,
        wielder_class,
        wielder_mesh,
        active_weapon_archetype,
        hit_zone_store,
    );
    // Keeps the resolved binding of every socket and model that stays, so only
    // the changed sockets wait on the caller's binding pass.
    let Some(attachments) = MeshAttachment::recomposed(&mesh.attachments, &desired) else {
        return false;
    };
    let mut mesh = mesh.clone();
    mesh.attachments = attachments;
    let _ = registry.set_component(pawn, mesh);
    true
}

/// The mounted models in socket order, the order a descriptor spawn gives base
/// attachments, the active weapon's own naming it. Bindings are unresolved.
fn compose_mounted_attachments(
    holder_model: &str,
    wielder_class: &str,
    wielder_mesh: &MeshDescriptor,
    active_weapon_archetype: Option<&str>,
    hit_zone_store: &HitZoneStore,
) -> Vec<MeshAttachment> {
    mounted_models(
        holder_model,
        wielder_class,
        wielder_mesh,
        active_weapon_archetype,
        hit_zone_store,
    )
    .into_iter()
    .map(|(socket, (model, weapon))| MeshAttachment::mounted(socket, model, weapon))
    .collect()
}

/// Each socket's model, and the weapon whose mount entry supplied it.
fn mounted_models<'a>(
    holder_model: &str,
    wielder_class: &str,
    wielder_mesh: &'a MeshDescriptor,
    active_weapon_archetype: Option<&'a str>,
    hit_zone_store: &HitZoneStore,
) -> BTreeMap<&'a str, (&'a str, Option<&'a str>)> {
    let mut mounted: BTreeMap<&str, (&str, Option<&str>)> = wielder_mesh
        .attachments
        .iter()
        .map(|(socket, model)| (socket.as_str(), (model.as_str(), None)))
        .collect();
    // No active weapon, or no table: the base attachments alone, silently.
    let (Some(weapon), Some(_)) = (active_weapon_archetype, wielder_mesh.mounts.as_ref()) else {
        return mounted;
    };
    let Some(entry) = wielder_mesh.mount(weapon) else {
        warn_missing_weapon_mount_entry(hit_zone_store, wielder_class, weapon);
        return mounted;
    };

    // A `muzzleSocket` entry names a body socket for an NPC's shot origin and
    // mounts nothing; a pawn ignores it, and its fire origin is unchanged. A pawn
    // also ignores `holstered`: its record carries only the active weapon, so it
    // draws that weapon's `attachments` alone.
    let Some(entry_attachments) = entry.attachments.as_ref() else {
        return mounted;
    };

    // An unloaded holder has no sockets to check the entry against, so the
    // entry mounts nothing. The base attachments stay as authored; the binding
    // resolver leaves them unresolved, as for any unloaded holder.
    let Some(holder) = hit_zone_store.get_by_name(holder_model) else {
        warn_weapon_mount_holder_missing(hit_zone_store, wielder_class, weapon, holder_model);
        return mounted;
    };
    let mut sockets: Vec<(&String, &String)> = entry_attachments.iter().collect();
    sockets.sort_unstable();
    for (socket, model) in sockets {
        // A socket the rig lacks is reported ahead of its model: nothing could
        // mount there even once the model loads, so the socket is the fault to
        // fix first. The model warning covers only sockets the rig has.
        if !holder.has_socket(socket) {
            warn_weapon_mount_socket_missing(
                hit_zone_store,
                wielder_class,
                weapon,
                socket,
                holder_model,
            );
            mounted.remove(socket.as_str());
        } else if hit_zone_store.get_by_name(model).is_none() {
            warn_weapon_mount_model_missing(hit_zone_store, wielder_class, weapon, socket, model);
            mounted.remove(socket.as_str());
        } else {
            mounted.insert(socket.as_str(), (model.as_str(), Some(weapon)));
        }
    }
    mounted
}

/// The canonical class an authoritative pawn wields as: its descriptor
/// provenance, or the default player class for a pawn without one.
pub(crate) fn pawn_wielder_class(registry: &EntityRegistry, pawn: EntityId) -> &str {
    registry
        .get_component::<DescriptorProvenance>(pawn)
        .map_or(DEFAULT_WIELDER_CLASS, |provenance| {
            &provenance.canonical_name
        })
}

/// The canonical archetype of an inventory weapon instance.
pub(crate) fn weapon_archetype(
    registry: &EntityRegistry,
    weapon: Option<EntityId>,
) -> Option<&str> {
    let provenance = registry
        .get_component::<DescriptorProvenance>(weapon?)
        .ok()?;
    Some(&provenance.canonical_name)
}

/// Synchronize dirty pawn inventory changes into third-person presentation
/// attachments immediately before snapshot production. `WeaponOwners` is only the
/// dirty attachment queue; each drain resolves the active instance from live pawn
/// inventory, so two switches in one tick mount only the final weapon.
///
/// A client's pawn that `client_pawns` follows is left to
/// [`crate::host_present_pawn_weapons`], which mounts each change with the pose it
/// belongs to. One that has yet to run a tick mounts here, so it never draws unarmed.
pub fn synchronize_weapon_owner_attachments(
    registry: &mut EntityRegistry,
    weapon_owners: &mut WeaponOwners,
    client_pawns: &crate::HostPawnWeapons,
    descriptors: &[EntityTypeDescriptor],
    hit_zone_store: &HitZoneStore,
) -> Vec<EntityId> {
    weapon_owners
        .take_attachment_changes(registry)
        .into_iter()
        .filter(|(pawn, _)| !client_pawns.follows(*pawn))
        .filter_map(|(pawn, weapon)| {
            let active_weapon_archetype = weapon_archetype(registry, weapon).map(str::to_owned);
            let wielder_class = pawn_wielder_class(registry, pawn).to_owned();
            update_weapon_mount_attachments(
                registry,
                pawn,
                &wielder_class,
                descriptors,
                active_weapon_archetype.as_deref(),
                hit_zone_store,
            )
            .then_some(pawn)
        })
        .collect()
}

/// Synchronize one authoritative pawn's third-person attachments from its active
/// inventory weapon. Single player has no dirty attachment queue, and the listen
/// host installs its own pawn before the regular pre-snapshot synchronization can
/// run. A connected client's own pawn never takes this path: its mount follows the
/// replicated active weapon through [`crate::client_present_pawn_weapons`].
pub fn synchronize_weapon_attachment_for_pawn(
    registry: &mut EntityRegistry,
    pawn: EntityId,
    descriptors: &[EntityTypeDescriptor],
    hit_zone_store: &HitZoneStore,
) -> bool {
    let wielder_class = pawn_wielder_class(registry, pawn).to_owned();
    let active_weapon_archetype =
        weapon_archetype(registry, active_wieldable_for_pawn(registry, pawn)).map(str::to_owned);
    update_weapon_mount_attachments(
        registry,
        pawn,
        &wielder_class,
        descriptors,
        active_weapon_archetype.as_deref(),
        hit_zone_store,
    )
}

/// The canonical class the connected client's own pawn wields as: the arming
/// snapshot's `pawn:` class. A record without one, or a pawn that is not the
/// armed one, resolves as the default player, as body materialization does.
fn client_pawn_wielder_class(replication: &ClientReplication, pawn: EntityId) -> String {
    let armed = replication
        .armed_local_pawn()
        .filter(|armed| armed.entity_id == pawn);
    let replicated_class = armed
        .as_ref()
        .and_then(|armed| armed.entity_class.as_deref())
        .unwrap_or(DEFAULT_WIELDER_CLASS);
    decode_replicated_descriptor_class(replicated_class)
        .canonical_name()
        .to_string()
}

/// Mount the connected client's own pawn's weapon with a body that has just been
/// materialized: the host-confirmed one, never its predicted local inventory. Every
/// later change draws on its tick ([`crate::client_present_pawn_weapons`]). These run
/// after the snapshot armed the pawn, so the armed class is the arming snapshot's
/// `pawn:` class.
pub(crate) fn apply_local_weapon_attachments(
    updates: &[crate::client::LocalWeaponAttachmentUpdate],
    replication: &ClientReplication,
    registry: &mut EntityRegistry,
    descriptors: &[EntityTypeDescriptor],
    hit_zone_store: &HitZoneStore,
) -> bool {
    let mut changed = false;
    for update in updates {
        let wielder_class = client_pawn_wielder_class(replication, update.entity_id);
        changed |= update_weapon_mount_attachments(
            registry,
            update.entity_id,
            &wielder_class,
            descriptors,
            update.active_weapon_archetype.as_deref(),
            hit_zone_store,
        );
    }
    changed
}

#[cfg(test)]
#[path = "weapon_mounts_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "weapon_mounts_path_tests.rs"]
mod path_tests;

#[cfg(test)]
#[path = "weapon_mounts_reload_tests.rs"]
mod reload_tests;

#[cfg(test)]
#[path = "weapon_mounts_fire_tests.rs"]
mod fire_tests;

// NPC equipment client tests sit here to reuse this module's rigs, props and
// mount fixtures; the NPC writer is `npc_mounts`, not this pawn-only one.
#[cfg(test)]
#[path = "npc_equipment_tests.rs"]
mod npc_equipment_tests;

#[cfg(test)]
#[path = "weapon_mounts_identity_tests.rs"]
mod identity_tests;
