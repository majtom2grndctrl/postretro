// Latest owned state ingestion and replication dirty detection.
// See: context/lib/networking.md

use super::*;

impl ServerReplication {
    /// Ingest the engine-produced owned snapshots for this server tick. Compares
    /// each entity's wire mirrors against the tracked state: an unchanged entity
    /// keeps its baseline id; a changed (or newly seen) entity is assigned a fresh
    /// baseline id. Entities present last tick but absent now are despawned (a fresh
    /// tombstone id is allocated) so the despawn replicates and resends until acked.
    ///
    /// Dirty detection is by **wire-mirror value equality**, not byte diffing.
    pub fn ingest_tick(&mut self, snapshots: Vec<EntitySnapshot>) {
        let mut seen: HashSet<u32> = HashSet::with_capacity(snapshots.len());
        for snap in snapshots {
            seen.insert(snap.network_id);
            // A re-appearing entity clears any pending tombstone for its id.
            self.tombstones.remove(&snap.network_id);
            self.pending_despawn_reasons.remove(&snap.network_id);
            match self.entities.get_mut(&snap.network_id) {
                Some(existing)
                    if existing.components == snap.components
                        && existing.active_weapon_archetype == snap.active_weapon_archetype
                        && existing.npc_equipment == snap.npc_equipment
                        && existing.projectile_presentation == snap.projectile_presentation
                        && existing.presentation_binding == snap.presentation_binding
                        && existing.rays_pass == snap.rays_pass
                        && existing.takes_up_space == snap.takes_up_space
                        && existing.weapon_action == snap.weapon_action
                        && existing.weapon_mode == snap.weapon_mode =>
                {
                    // Unchanged pose/movement mirrors: keep the baseline id so acked
                    // clients are omitted (the owner's pawn is still sent until its
                    // owner acks its current cursor,
                    // `cursor_delivery::own_cursor_unconfirmed`). The authority
                    // metadata still refreshes —
                    // the resolved cursor advances every tick a command resolves even
                    // when the pawn did not visibly move, and the metadata rides the
                    // record without bumping the baseline. Active-weapon and NPC
                    // equipment identity are deliberately part of the condition
                    // above: equip changes must reach remote presentation even when
                    // pose is unchanged.
                    existing.owner_client_id = snap.owner_client_id;
                    existing.last_processed_client_tick = snap.last_processed_client_tick;
                    existing.entity_class = snap.entity_class;
                    existing.active_weapon_archetype = snap.active_weapon_archetype;
                    existing.npc_equipment = snap.npc_equipment;
                    existing.projectile_presentation = snap.projectile_presentation;
                    existing.presentation_binding = snap.presentation_binding;
                }
                Some(existing) => {
                    existing.baseline_id = self.next_baseline_id;
                    existing.components = snap.components;
                    existing.owner_client_id = snap.owner_client_id;
                    existing.last_processed_client_tick = snap.last_processed_client_tick;
                    existing.entity_class = snap.entity_class;
                    existing.active_weapon_archetype = snap.active_weapon_archetype;
                    existing.npc_equipment = snap.npc_equipment;
                    existing.projectile_presentation = snap.projectile_presentation;
                    existing.presentation_binding = snap.presentation_binding;
                    existing.rays_pass = snap.rays_pass;
                    existing.takes_up_space = snap.takes_up_space;
                    existing.weapon_action = snap.weapon_action;
                    existing.weapon_mode = snap.weapon_mode;
                    self.next_baseline_id = self.next_baseline_id.wrapping_add(1);
                }
                None => {
                    let baseline_id = self.next_baseline_id;
                    self.next_baseline_id = self.next_baseline_id.wrapping_add(1);
                    self.entities.insert(
                        snap.network_id,
                        EntityState {
                            baseline_id,
                            components: snap.components,
                            owner_client_id: snap.owner_client_id,
                            last_processed_client_tick: snap.last_processed_client_tick,
                            entity_class: snap.entity_class,
                            active_weapon_archetype: snap.active_weapon_archetype,
                            npc_equipment: snap.npc_equipment,
                            projectile_presentation: snap.projectile_presentation,
                            presentation_binding: snap.presentation_binding,
                            rays_pass: snap.rays_pass,
                            takes_up_space: snap.takes_up_space,
                            weapon_action: snap.weapon_action,
                            weapon_mode: snap.weapon_mode,
                        },
                    );
                }
            }
        }

        // Entities that vanished this tick become despawns. Collect first to avoid
        // mutating `entities` while iterating it.
        let vanished: Vec<u32> = self
            .entities
            .keys()
            .copied()
            .filter(|id| !seen.contains(id))
            .collect();
        for id in vanished {
            self.entities.remove(&id);
            let tombstone_id = self.next_tombstone_id;
            self.next_tombstone_id = self.next_tombstone_id.wrapping_add(1);
            let reason = self.pending_despawn_reasons.remove(&id).unwrap_or(0);
            self.tombstones.insert(
                id,
                Tombstone {
                    tombstone_id,
                    reason,
                },
            );
            // A recipient excluded before the entity's first baseline has no
            // mapping to tear down. Mark this tombstone as already acknowledged
            // for that client instead of sending an unknown-id despawn forever.
            for client in self.clients.values_mut() {
                client.in_flight_baselines.remove(&id);
                client.settle_hidden_despawn(id, tombstone_id);
                if client.excluded_entities.contains(&id) {
                    client.acked_tombstones.insert(id, tombstone_id);
                }
            }
        }
        self.prune_acked_tombstones();
    }
}
