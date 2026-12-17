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
        let cached_equipment = self.npc_equipment.get(&network_id).cloned();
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
            npc_equipment: cached_equipment.clone().flatten(),
            npc_equipment_changed: cached_equipment.is_some(),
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
            npc_equipment: None,
            npc_equipment_changed: false,
        });
    }
}

/// Registry-blind wire validation cannot classify descriptor records. Validate the
/// whole snapshot here, before clocks, identities, slots or movers can change.
pub(crate) fn snapshot_has_valid_npc_equipment_classes(snapshot: &SnapshotMessage) -> bool {
    let valid = snapshot.records.iter().all(|record| match record {
        EntityRecord::FullBaseline {
            entity_class,
            npc_equipment,
            ..
        }
        | EntityRecord::Delta {
            entity_class,
            npc_equipment,
            ..
        } => {
            npc_equipment.is_none()
                || entity_class
                    .as_deref()
                    .is_some_and(|class| class.starts_with("descriptor:"))
        }
        EntityRecord::Despawn { .. } => true,
    });
    if !valid {
        log::warn!("[Net] rejecting whole snapshot: NPC equipment requires descriptor: class");
    }
    valid
}

impl ClientReplication {
    pub(super) fn maybe_surface_npc_equipment(
        &mut self,
        network_id: NetworkId,
        class: Option<&str>,
        equipment: Option<postretro_net::wire::WireNpcEquipment>,
        outcome: &mut ApplyOutcome,
    ) {
        let Some(class) = class.filter(|class| class.starts_with("descriptor:")) else {
            return;
        };
        let changed = self.npc_equipment.get(&network_id) != Some(&equipment);
        if changed {
            self.npc_equipment.insert(network_id, equipment.clone());
        }
        let Some(&entity_id) = self.map.get(&network_id) else {
            return;
        };
        if let Some(remote) = outcome
            .remote_entities
            .iter_mut()
            .find(|remote| remote.entity_id == entity_id)
        {
            // New/recovered presentation needs the current identities even when unchanged.
            remote.npc_equipment = equipment;
            remote.npc_equipment_changed = true;
        } else if changed {
            outcome.remote_entities.push(RemoteEntityMaterialize {
                network_id,
                entity_id,
                entity_class: class.to_owned(),
                initial_animation_state: None,
                active_weapon_archetype: None,
                weapon_attachment_changed: false,
                npc_equipment: equipment,
                npc_equipment_changed: true,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_net::replication::{EntitySnapshot, ServerReplication};
    use postretro_net::wire::{WireNpcEquipment, WireTransform};

    fn entity(id: u32, class: Option<&str>, equipment: Option<WireNpcEquipment>) -> EntitySnapshot {
        let mut entity = EntitySnapshot::unowned(
            id,
            vec![ComponentPayload::Transform(WireTransform {
                position: [0.0; 3],
                rotation: [0.0, 0.0, 0.0, 1.0],
                scale: [1.0; 3],
            })],
        );
        entity.entity_class = class.map(str::to_owned);
        entity.npc_equipment = equipment;
        entity
    }
    fn snapshot(entities: Vec<EntitySnapshot>) -> SnapshotMessage {
        let mut server = ServerReplication::new();
        server.register_client(1);
        server.ingest_tick(entities);
        server.encode_for_client(1, 1).unwrap().validate().unwrap()
    }

    #[test]
    fn npc_equipment_wrong_class_rejects_whole_snapshot_before_identity_clock_or_emergence_changes()
    {
        for class in [
            Some("pawn:grunt"),
            Some("projectile:rifle"),
            Some("grunt"),
            None,
        ] {
            let mut client = ClientReplication::new();
            let mut registry = EntityRegistry::new();
            let sentinel = registry.spawn(Transform::default());
            registry
                .set_emergence_offset(sentinel, None, glam::Vec3::X)
                .unwrap();
            client.ended_emergence.push(sentinel);
            // The host encoder never stamps equipment without a class, so the class-less
            // case is built after encoding to model a malformed or older peer.
            let equipment = class.map(|_| WireNpcEquipment::default());
            let mut snapshot = snapshot(vec![
                entity(7, Some("descriptor:grunt"), None),
                entity(8, class, equipment),
            ]);
            if class.is_none() {
                for record in &mut snapshot.records {
                    if let EntityRecord::FullBaseline {
                        network_id: 8,
                        npc_equipment,
                        ..
                    } = record
                    {
                        *npc_equipment = Some(WireNpcEquipment::default());
                    }
                }
            }
            let capture = postretro_test_log_capture::LogCapture::start();
            let outcome = client.apply_snapshot(&mut registry, &snapshot);
            assert!(outcome.ack.is_none());
            assert!(!outcome.accepted_newest_snapshot);
            assert!(client.map.is_empty());
            assert!(client.baselines.is_empty());
            assert!(client.npc_equipment.is_empty());
            assert_eq!(client.latest_sequence, None);
            assert_eq!(client.acked_server_tick, 0);
            assert_eq!(client.ended_emergence, vec![sentinel]);
            assert_eq!(registry.iter_with_kind(ComponentKind::Transform).count(), 1);
            capture
                .assert_logged_once(log::Level::Warn, "NPC equipment requires descriptor: class");
        }
    }

    #[test]
    fn npc_equipment_cache_suppresses_unchanged_updates_and_clears_on_identity_retirement() {
        let mut client = ClientReplication::new();
        let mut registry = EntityRegistry::new();
        let equipment = WireNpcEquipment {
            wielded_weapon: "rifle".into(),
            carried_weapons: vec!["rifle".into()],
            worn_gear: vec!["visor".into()],
        };
        let mut snapshot = snapshot(vec![entity(
            7,
            Some("descriptor:grunt"),
            Some(equipment.clone()),
        )]);
        let first = client.apply_snapshot(&mut registry, &snapshot);
        assert!(first.remote_entities[0].npc_equipment_changed);
        assert_eq!(first.remote_entities[0].npc_equipment, Some(equipment));
        client.remote_presentation_complete.insert(NetworkId(7));
        snapshot.sequence += 1;
        let same = client.apply_snapshot(&mut registry, &snapshot);
        assert!(same.remote_entities.is_empty());
        // A late materialization retry must replay the retained identity even when unchanged.
        client.remote_presentation_complete.remove(&NetworkId(7));
        snapshot.sequence += 1;
        let recovered = client.apply_snapshot(&mut registry, &snapshot);
        assert!(recovered.remote_entities[0].npc_equipment_changed);
        assert_eq!(
            recovered.remote_entities[0].npc_equipment,
            first.remote_entities[0].npc_equipment
        );
        client.clear_identity_state(NetworkId(7));
        assert!(client.npc_equipment.is_empty());
        snapshot.sequence += 1;
        client.apply_snapshot(&mut registry, &snapshot);
        assert!(client.npc_equipment.contains_key(&NetworkId(7)));
        let _ = client.reset_for_level_unload();
        assert!(client.npc_equipment.is_empty());
    }
}
