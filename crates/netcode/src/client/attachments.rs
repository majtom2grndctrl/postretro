// Presentation identity caching and attachment materialization retries.
// See: context/lib/networking.md

use super::*;

impl ClientReplication {
    pub(super) fn maybe_surface_remote_entity_materialize(
        &self,
        entity_id: EntityId,
        local_player: bool,
        entity_class: Option<&str>,
        components: &[ComponentPayload],
        outcome: &mut ApplyOutcome,
    ) {
        if local_player {
            return;
        }
        let Some(class) = entity_class else {
            return;
        };
        // Callers only reach this after a record has applied, which means the
        // bidirectional mapping is live. Reading the NetworkId back from that
        // invariant avoids passing a duplicated identity through this helper.
        let Some(&network_id) = self.reverse_map.get(&entity_id) else {
            return;
        };
        if self.remote_presentation_complete.contains(&network_id) {
            return;
        }
        let cached_weapon = self.active_weapon_archetypes.get(&network_id).cloned();
        outcome.remote_entities.push(RemoteEntityMaterialize {
            network_id,
            entity_id,
            entity_class: class.to_string(),
            initial_animation_state: first_mesh_animation_state(components),
            active_weapon_archetype: cached_weapon.clone().flatten(),
            // A recovered mesh has no attachment regardless of whether identity
            // changed. Reapply even cached `None` so binding resolution observes the
            // newly materialized (initially unarmed) presentation surface.
            weapon_attachment_changed: cached_weapon.is_some(),
        });
    }

    /// Compare shared-visible active-weapon identity after a record has applied.
    /// The wire validator already guarantees a non-`None` value only rides a
    /// movement record; the component check below also makes the unarmed `None`
    /// initial population unambiguous without tracking transform-only entities.
    pub(super) fn maybe_surface_active_weapon_attachment(
        &mut self,
        network_id: NetworkId,
        local_player: bool,
        entity_class: Option<&str>,
        active_weapon_archetype: Option<String>,
        components: &[ComponentPayload],
        outcome: &mut ApplyOutcome,
    ) {
        if !components
            .iter()
            .any(|payload| matches!(payload, ComponentPayload::PlayerMovementState(_)))
        {
            return;
        }

        let changed = match self.active_weapon_archetypes.entry(network_id) {
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(active_weapon_archetype.clone());
                true
            }
            std::collections::hash_map::Entry::Occupied(mut entry) => {
                if entry.get() == &active_weapon_archetype {
                    false
                } else {
                    entry.insert(active_weapon_archetype.clone());
                    true
                }
            }
        };
        if !changed {
            return;
        }

        let Some(&entity_id) = self.map.get(&network_id) else {
            return;
        };
        if local_player {
            outcome
                .local_weapon_attachments
                .push(LocalWeaponAttachmentUpdate {
                    entity_id,
                    active_weapon_archetype,
                });
            return;
        }

        let Some(entity_class) = entity_class else {
            return;
        };
        if let Some(remote) = outcome
            .remote_entities
            .iter_mut()
            .find(|remote| remote.entity_id == entity_id)
        {
            remote.active_weapon_archetype = active_weapon_archetype;
            remote.weapon_attachment_changed = true;
            return;
        }
        outcome.remote_entities.push(RemoteEntityMaterialize {
            network_id,
            entity_id,
            entity_class: entity_class.to_string(),
            initial_animation_state: None,
            active_weapon_archetype,
            weapon_attachment_changed: true,
        });
    }
}
