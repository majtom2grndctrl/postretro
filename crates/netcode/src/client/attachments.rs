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
        // The weapon drawn, not a newer one still waiting for its tick.
        let drawn_weapon = self.remote_pawn_weapons.drawn(network_id);
        let cached_equipment = self.npc_equipment.get(&network_id).cloned();
        outcome.remote_entities.push(RemoteEntityMaterialize {
            network_id,
            entity_id,
            entity_class: class.to_string(),
            initial_animation_state: first_mesh_animation_state(components),
            active_weapon_archetype: drawn_weapon.clone().flatten(),
            // A recovered mesh has no attachment regardless of whether identity
            // changed. Reapply even cached `None` so binding resolution observes the
            // newly materialized (initially unarmed) presentation surface.
            weapon_attachment_changed: drawn_weapon.is_some(),
            npc_equipment: cached_equipment.clone().flatten(),
            npc_equipment_changed: cached_equipment.is_some(),
        });
    }

    /// Compare shared-visible active-weapon identity after a record has applied. The
    /// local pawn takes every change at once. A remote one takes only its first
    /// here, with its presentation; a later one draws on its tick
    /// ([`Self::present_pawn_weapons`]).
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
                    local_player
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
    /// Cache an applied descriptor record's carried identities, keeping absent
    /// (`None`) distinct from present and empty. A new or recovered
    /// presentation in this outcome takes the current identities even when
    /// unchanged. A complete NPC's change queues with `server_tick`, the tick
    /// its snapshot is stamped with, and redraws when the render tick reaches
    /// it; any other change asks for a materialize, the retry path.
    pub(super) fn maybe_surface_npc_equipment(
        &mut self,
        network_id: NetworkId,
        server_tick: u32,
        class: Option<&str>,
        equipment: Option<&postretro_net::wire::WireNpcEquipment>,
        outcome: &mut ApplyOutcome,
    ) {
        let Some(class) = class.filter(|class| class.starts_with("descriptor:")) else {
            return;
        };
        let changed = self.npc_equipment.get(&network_id).map(Option::as_ref) != Some(equipment);
        if changed {
            self.npc_equipment.insert(network_id, equipment.cloned());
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
            remote.npc_equipment = equipment.cloned();
            remote.npc_equipment_changed = true;
        } else if changed
            && self.is_ai_enemy(network_id)
            && self.remote_presentation_complete.contains(&network_id)
        {
            if let Some(current) = self.npc_equipment.get(&network_id) {
                self.enemy_presentation
                    .queue_equipment(network_id, server_tick, current);
            }
        } else if changed {
            outcome.remote_entities.push(RemoteEntityMaterialize {
                network_id,
                entity_id,
                entity_class: class.to_owned(),
                initial_animation_state: None,
                active_weapon_archetype: None,
                weapon_attachment_changed: false,
                npc_equipment: equipment.cloned(),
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

    // The receive pass rebases the predicted-tick clock before records apply, so
    // the class gate must reject there; the apply's own gate comes too late.
    #[test]
    fn client_receive_rejects_wrong_class_npc_equipment_before_the_predicted_clock_rebases() {
        use crate::predict_reconcile_harness_test_fixtures::{CLIENT_ID, entity_descriptors};
        use crate::predict_reconcile_relay_link_test_fixtures::relay_pair;
        use postretro_entities::{FactionRegistry, FactionSentimentState, SlotTable};
        use std::cell::RefCell;
        use std::time::Duration;

        const FRAME: Duration = Duration::from_micros(16_667);
        let (mut server, mut net) = relay_pair();
        server.add_relay_connection(CLIENT_ID, None);
        net.set_connected();
        for _ in 0..16 {
            net.update_connections(FRAME);
            for packet in net.packets_to_send() {
                server.process_packet_from(&packet, CLIENT_ID);
            }
            server.update_connections(FRAME);
            let _ = server.poll_handshakes();
            for packet in server.packets_to_send(CLIENT_ID) {
                net.process_packet(&packet);
            }
            net.drain_control();
            if server.is_participating(CLIENT_ID) && net.is_participating() {
                break;
            }
        }
        assert!(server.is_participating(CLIENT_ID) && net.is_participating());

        // Classed records need a descriptor table, or the pass defers them before
        // the gate.
        let descriptors = entity_descriptors();
        let mut registry = EntityRegistry::new();
        let mut table = SlotTable::new();
        let mut replication = ClientReplication::new();
        let mut slots = crate::state_slots::ClientStateApply::new();
        let mut prediction = crate::ClientPrediction::new();
        // The two snapshots differ only in the equipment record's class.
        for (sequence, class) in [(1, "pawn:grunt"), (2, "descriptor:grunt")] {
            let mut producer = ServerReplication::new();
            producer.register_client(1);
            producer.ingest_tick(vec![
                entity(7, Some("descriptor:grunt"), None),
                entity(8, Some(class), Some(WireNpcEquipment::default())),
            ]);
            let mut raw = producer.encode_for_client(1, sequence * 10).unwrap();
            raw.sequence = sequence;
            assert!(server.send_snapshot(CLIENT_ID, postretro_net::wire::encode(&raw)));
            server.update_connections(FRAME);
            for packet in server.packets_to_send(CLIENT_ID) {
                net.process_packet(&packet);
            }
            net.update_connections(FRAME);
            net.drain_control();
            let capture = postretro_test_log_capture::LogCapture::start();
            let frame = crate::client_receive_and_apply(
                &mut registry,
                &mut table,
                &FactionRegistry::default(),
                &RefCell::new(FactionSentimentState::default()),
                &Default::default(),
                &Default::default(),
                &crate::state_slots::ReplicatedSlotIdentity::default(),
                &mut net,
                &mut replication,
                &mut slots,
                &mut prediction,
                &descriptors,
                &crate::scripting_systems::hit_zones::HitZoneStore::default(),
                &Default::default(),
                None,
                &crate::collision::CollisionWorld::new(),
                &postretro_collision::EnvironmentVolumes::default(),
                1.0 / 60.0,
                Duration::ZERO,
                None,
                None,
                false,
                &mut NoPresentationBindings,
                0.0,
                None,
                &Default::default(),
            );
            if sequence == 1 {
                assert_eq!(prediction.predicted_server_tick(), None);
                assert!(prediction.clock().base().is_none());
                assert!(!prediction.clock().in_entry_frame());
                assert!(frame.applied_snapshots.is_empty());
                assert_eq!(replication.latest_sequence(), None);
                assert!(replication.map.is_empty());
                capture.assert_logged_once(
                    log::Level::Warn,
                    "NPC equipment requires descriptor: class",
                );
            } else {
                // The same harness rebases on the valid snapshot, so the clock was
                // reachable above.
                assert_eq!(prediction.predicted_server_tick(), Some(20));
                assert!(prediction.clock().in_entry_frame());
                assert_eq!(frame.applied_snapshots.len(), 1);
                assert_eq!(replication.latest_sequence(), Some(2));
                assert_eq!(replication.map.len(), 2);
            }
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
