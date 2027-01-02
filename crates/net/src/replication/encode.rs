// Per-client snapshot encoding and recipient-specific authority metadata.
// See: context/lib/networking.md §Join baseline budget.

use std::collections::{HashMap, HashSet};

use crate::wire::{
    ComponentPayload, RECORD_KIND_DELTA, RECORD_KIND_DESPAWN, RECORD_KIND_FULL_BASELINE,
    RawEntityRecord, RawSnapshotMessage, SNAPSHOT_VERSION, WireActionPrompt, WireAssistFacts,
};

use super::action_prompts::{own_action_prompt_changed, stamp_action_prompt};
use super::assist_facts::{own_assist_facts_changed, stamp_assist_facts};
use super::cursor_delivery::own_cursor_unconfirmed;
use super::owner_delivery::OwnerDelivery;
use super::recipient_hiding::RecipientHiding;
use super::{EntityState, JOIN_BASELINE_BUDGET_BYTES, ServerReplication, raw_from_payload};

/// Per-client replication state the server tracks: how far this client has acked,
/// which baseline it holds per entity, which despawn tombstones it has applied, and
/// any pending baseline-refresh requests to process during its next encoding pass.
#[derive(Debug, Default)]
pub(super) struct ClientReplicationState {
    /// Highest snapshot sequence this client has acked (diagnostic; the per-entity
    /// baseline map is the authoritative progress record).
    pub(super) last_acked_sequence: u32,
    /// `network_id -> acked baseline_id`. The baseline the client is known to
    /// hold for each entity. Advanced monotonically by acks.
    pub(super) acked_baselines: HashMap<u32, u32>,
    /// `network_id -> acked tombstone_id`. A despawn is resent until its tombstone
    /// appears here.
    pub(super) acked_tombstones: HashMap<u32, u32>,
    /// Pending baseline-refresh requests, keyed by `(network_id,
    /// missing_baseline_ref)` so duplicates collapse to one forced `FullBaseline`.
    /// Consumed when encoding starts; only entities with an acknowledged baseline
    /// emit that refresh immediately. Initial-baseline flights use ack/repair flow.
    pub(super) pending_refreshes: HashSet<(u32, u32)>,
    /// Entity ids this recipient must never receive. This is host-local
    /// presentation routing, not snapshot metadata: the omitted record has no
    /// owner field on the wire. Excluded ids are removed once their tombstone
    /// drains, so the session-monotonic network-id namespace cannot accumulate
    /// per-shot entries forever.
    pub(super) excluded_entities: HashSet<u32>,
    /// First baselines already sent, held until an ack covers one of their sends
    /// or a snapshot ack reaches their latest send uncovered.
    pub(super) in_flight_baselines: HashMap<u32, BaselineFlight>,
    /// Baselines left pending by the most recent encoding budget.
    pub(super) deferred_baselines: usize,
    /// `network_id -> delivery` of the resolved cursor on this client's own
    /// pawn records. An own pawn whose cursor differs from the newest acked one
    /// is sent in every snapshot, at its held baseline or as an in-flight
    /// resend, so a snapshot without it means the cursor has not moved.
    pub(super) cursors: HashMap<u32, OwnerDelivery<u32>>,
    /// Delivery of this client's own assist facts, confirmed by snapshot ack.
    pub(super) assist: OwnerDelivery<WireAssistFacts>,
    /// Delivery of what this client's presses would do.
    pub(super) action_prompt: OwnerDelivery<WireActionPrompt>,
    /// Live entities this client may not see now, and those given back.
    pub(super) hiding: RecipientHiding,
}

/// One entity's first `FullBaseline` awaiting acknowledgement, and the resends
/// it has taken since.
///
/// An entity whose baseline id moves while in flight is resent as a
/// `FullBaseline` carrying its current state, once per move, so a moving new
/// entity never freezes awaiting the ack and a lost first record heals. An
/// unchanged one is never resent, so a static backlog window is not re-sent,
/// except the owner's own pawn while its cursor is unconfirmed.
/// Any acked send of the entity closes the flight; closing waits on no
/// sequence, else an entity that changes every snapshot would stay in flight
/// on `FullBaseline`s for its whole life.
/// See: context/lib/networking.md §Join baseline budget.
#[derive(Debug, Clone, Copy)]
pub(super) struct BaselineFlight {
    /// Baseline id of the first send. Baseline ids are allocated monotonically,
    /// so an acked id at or past it acks this send or a later resend.
    pub(super) sent_baseline_id: u32,
    /// Baseline id of the latest send, first or resend.
    pub(super) last_sent_baseline_id: u32,
    /// Snapshot sequence of the latest send. An ack at or past it that covers no
    /// send proves every send was lost, so the entity re-pends.
    pub(super) last_sent_sequence: u32,
}

impl ServerReplication {
    pub(super) fn encode_for_client_with_sequence(
        &mut self,
        client_id: u64,
        server_tick: u32,
        sequence: u32,
    ) -> Option<RawSnapshotMessage> {
        let client = self.clients.get_mut(&client_id)?;
        let refreshes: HashSet<u32> = client
            .pending_refreshes
            .drain()
            .map(|(network_id, _)| network_id)
            .collect();
        let mut records = Vec::new();

        // The world's removals, and the ones only this client is owed.
        let mut removals: Vec<(u32, u32, u8)> = self
            .tombstones
            .iter()
            .filter(|(network_id, tombstone)| {
                !client.excluded_entities.contains(network_id)
                    && client
                        .acked_tombstones
                        .get(network_id)
                        .copied()
                        .unwrap_or(0)
                        < tombstone.tombstone_id
            })
            .map(|(&network_id, tombstone)| (network_id, tombstone.tombstone_id, tombstone.reason))
            .chain(
                client
                    .hiding
                    .owed(&client.acked_tombstones)
                    .map(|(network_id, tombstone_id)| (network_id, tombstone_id, 0)),
            )
            .collect();
        removals.sort_unstable();
        records.extend(
            removals
                .into_iter()
                .map(|(network_id, tombstone_id, reason)| {
                    removal_record(network_id, tombstone_id, reason)
                }),
        );

        // Sort references before constructing records: deferred entities retain only
        // their latest tracker state, rather than allocating unsent wire payloads.
        let mut held = Vec::new();
        let mut pending = Vec::new();
        let mut resends = Vec::new();
        for (&network_id, entity) in &self.entities {
            if client.excluded_entities.contains(&network_id) || client.hiding.hides(network_id) {
                continue;
            }
            if let Some(flight) = client.in_flight_baselines.get(&network_id) {
                if flight.last_sent_baseline_id != entity.baseline_id
                    || own_cursor_unconfirmed(client, network_id, entity, client_id)
                {
                    resends.push((network_id, entity));
                }
                continue;
            }
            match client
                .acked_baselines
                .get(&network_id)
                .copied()
                .filter(|id| *id != 0)
            {
                Some(acked) => {
                    let force_full = refreshes.contains(&network_id);
                    if acked != entity.baseline_id
                        || force_full
                        || own_cursor_unconfirmed(client, network_id, entity, client_id)
                        || own_assist_facts_changed(
                            self.assist_facts.get(&client_id),
                            client,
                            entity,
                            client_id,
                        )
                        || own_action_prompt_changed(
                            self.action_prompts.get(&client_id),
                            client,
                            entity,
                            client_id,
                        )
                    {
                        held.push((network_id, entity, acked, force_full));
                    }
                }
                None => pending.push((network_id, entity)),
            }
        }
        // Resends never wait on the join budget: they cost what the entity's
        // delta costs once acked, through the same record path.
        resends.sort_unstable_by_key(|(network_id, _)| *network_id);
        for (network_id, entity) in resends {
            if let Some(flight) = client.in_flight_baselines.get_mut(&network_id) {
                flight.last_sent_baseline_id = entity.baseline_id;
                flight.last_sent_sequence = sequence;
            }
            records.push(entity_record(network_id, entity, client_id, None));
        }
        held.sort_unstable_by_key(|(network_id, ..)| *network_id);
        for (network_id, entity, acked, force_full) in held {
            records.push(entity_record(
                network_id,
                entity,
                client_id,
                (!force_full).then_some(acked),
            ));
        }
        // The joiner's own pawn, then movers, then every other unbound entity,
        // then bound presentation records, each in network-id order. Movers
        // come before enemies and props so they bind in the entry snapshot
        // unless the movers alone exceed the budget: a mover first bound by a
        // later pre-ack snapshot can carry a tick past the client's predicted
        // tick, and then stands still until that tick reaches it.
        pending.sort_unstable_by_key(|(network_id, entity)| {
            let own_pawn = entity.owner_client_id == Some(client_id)
                && entity
                    .components
                    .iter()
                    .any(|c| matches!(c, ComponentPayload::PlayerMovementState(_)));
            let mover = entity
                .components
                .iter()
                .any(|c| matches!(c, ComponentPayload::KinematicMoverState(_)));
            let group = if own_pawn {
                0
            } else if mover {
                1
            } else if entity.presentation_binding.is_none() {
                2
            } else {
                3
            };
            (group, *network_id)
        });
        let pending_count = pending.len();
        let mut admitted = 0;
        let mut budget_bytes = 0;
        for (network_id, entity) in pending {
            let record = entity_record(network_id, entity, client_id, None);
            // The first pending baseline in this order is exempt, even if it
            // is oversized.
            // Measure RawEntityRecord with the production wire codec, not an
            // estimate from component sizes. Other traffic never draws this budget.
            if admitted != 0 {
                let bytes = crate::wire::encode(&record).len();
                if bytes > JOIN_BASELINE_BUDGET_BYTES - budget_bytes {
                    break;
                }
                budget_bytes += bytes;
            }
            client.in_flight_baselines.insert(
                network_id,
                BaselineFlight {
                    sent_baseline_id: entity.baseline_id,
                    last_sent_baseline_id: entity.baseline_id,
                    last_sent_sequence: sequence,
                },
            );
            records.push(record);
            admitted += 1;
        }
        client.deferred_baselines = pending_count - admitted;
        stamp_assist_facts(
            self.assist_facts.get(&client_id),
            client,
            &mut records,
            sequence,
        );
        stamp_action_prompt(
            self.action_prompts.get(&client_id),
            client,
            &mut records,
            sequence,
        );
        for record in &records {
            if record.local_player && record.has_last_processed_client_tick {
                client
                    .cursors
                    .entry(record.network_id)
                    .or_default()
                    .record_sent(sequence, Some(&record.last_processed_client_tick));
            }
        }

        Some(RawSnapshotMessage {
            quick_melee: None,
            server_script_time: 0.0,
            level_tick: 0,
            version: SNAPSHOT_VERSION,
            sequence,
            server_tick,
            records,
            // Entity replication owns the entity-record half of the snapshot only.
            // The replicated state-slot half (fingerprint + records, M15 Phase 3.5)
            // is produced by the sibling state tracker and merged into this envelope
            // by the engine send path; the entity producer leaves it empty so a
            // state-less snapshot is still a valid carrier.
            state_schema_fingerprint: [0u8; 32],
            state_records: Vec::new(),
            faction_sentiment_record: None,
            friendly_fire_record: None,
            ghost_audio: None,
            sky_controls: None,
            // Per recipient: the host sets it after this encode.
            input_playout: None,
        })
    }
}

/// A `Despawn` record: an identity and its tombstone, and nothing else.
fn removal_record(network_id: u32, tombstone_id: u32, reason: u8) -> RawEntityRecord {
    RawEntityRecord {
        record_kind: RECORD_KIND_DESPAWN,
        network_id,
        baseline_id_or_ref: 0,
        new_baseline_id_or_tombstone_id: tombstone_id,
        reason,
        has_last_processed_client_tick: false,
        last_processed_client_tick: 0,
        local_player: false,
        has_assist_facts: false,
        action_prompt: None,
        assist_pairs: Vec::new(),
        received_required_ticks: 0,
        has_entity_class: false,
        entity_class: String::new(),
        has_active_weapon_archetype: false,
        active_weapon_archetype: String::new(),
        has_npc_equipment: false,
        npc_equipment: crate::wire::WireNpcEquipment::default(),
        projectile_presentation: None,
        presentation_binding: None,
        rays_pass: false,
        takes_up_space: None,
        weapon_action: None,
        weapon_mode: 0,
        components: Vec::new(),
    }
}

/// Construct both live record shapes through the same metadata and payload path.
fn entity_record(
    network_id: u32,
    entity: &EntityState,
    client_id: u64,
    baseline_ref: Option<u32>,
) -> RawEntityRecord {
    let authority = MovementAuthority::for_recipient(entity, client_id);
    let has_active_weapon_archetype = authority.has_active_weapon_archetype;
    RawEntityRecord {
        record_kind: if baseline_ref.is_some() {
            RECORD_KIND_DELTA
        } else {
            RECORD_KIND_FULL_BASELINE
        },
        network_id,
        baseline_id_or_ref: baseline_ref.unwrap_or(entity.baseline_id),
        new_baseline_id_or_tombstone_id: if baseline_ref.is_some() {
            entity.baseline_id
        } else {
            0
        },
        reason: 0,
        has_last_processed_client_tick: authority.has_tick,
        last_processed_client_tick: authority.tick,
        local_player: authority.local_player,
        has_assist_facts: false,
        action_prompt: None,
        assist_pairs: Vec::new(),
        received_required_ticks: 0,
        has_entity_class: authority.has_entity_class,
        entity_class: authority.entity_class,
        has_active_weapon_archetype,
        active_weapon_archetype: authority.active_weapon_archetype,
        // Rides only a record that carries its class: equipment identity is
        // meaningless without the descriptor class that resolves it.
        has_npc_equipment: authority.has_entity_class && entity.npc_equipment.is_some(),
        npc_equipment: if authority.has_entity_class {
            entity.npc_equipment.clone().unwrap_or_default()
        } else {
            crate::wire::WireNpcEquipment::default()
        },
        projectile_presentation: entity.projectile_presentation,
        presentation_binding: entity.presentation_binding,
        components: entity.components.iter().map(raw_from_payload).collect(),
        rays_pass: entity.rays_pass,
        takes_up_space: entity.takes_up_space,
        // Both belong to the weapon the record names, but for a quick strike,
        // which is another weapon's.
        weapon_action: entity.weapon_action.filter(|action| {
            has_active_weapon_archetype || (authority.carries_movement && action.kind.is_quick())
        }),
        weapon_mode: if has_active_weapon_archetype {
            entity.weapon_mode
        } else {
            0
        },
    }
}

/// The per-recipient movement-authority metadata for one entity record, resolved
/// from id comparison only. Registry-blind: it compares the entity's tracked
/// `owner_client_id` against the recipient client id and never sees an `EntityId`,
/// the registry, or a movement descriptor.
struct MovementAuthority {
    /// Whether the entity is a pawn at all.
    carries_movement: bool,
    /// Whether `tick` carries a real resolved cursor (mirrors the typed `Option`).
    has_tick: bool,
    /// The resolved cursor value; meaningful only when `has_tick` is `true`.
    tick: u32,
    /// `true` only in the snapshot sent to this pawn's owning client.
    local_player: bool,
    /// Whether `entity_class` carries a real value (mirrors the typed `Option`).
    has_entity_class: bool,
    /// The descriptor-class identifier; meaningful only when `has_entity_class` is
    /// `true`. Cloned into the record (the only allocation on the encode path here).
    entity_class: String,
    /// Whether the active-weapon metadata carries a canonical name. Unlike
    /// `entity_class`, it is valid only on a movement record.
    has_active_weapon_archetype: bool,
    /// Active weapon canonical name, empty when the flag is false.
    active_weapon_archetype: String,
}

impl MovementAuthority {
    /// Resolve the authority metadata for `recipient`. Two metadata classes ride a
    /// record under DIFFERENT rules, mirroring the two `validate` gates (E10 Task 3/4):
    ///
    /// - **Movement authority** (`has_tick`/`last_processed_client_tick`, `local_player`)
    ///   rides ONLY a movement record: an entity with no `PlayerMovementState` payload
    ///   emits all-absent movement metadata regardless of its `owner_client_id`, because
    ///   `validate` rejects ack/local-player metadata on a non-movement record.
    ///   `local_player` is `true` only when the recipient is the tracked owner.
    /// - **`entity_class`** rides any NON-DESPAWN record carrying a finite `Transform`
    ///   (it no longer needs a `PlayerMovementState`): a host-authoritative map enemy
    ///   replicates Transform-only, so its descriptor class must travel on that record.
    ///   It is echoed to EVERY recipient (it is entity state, not owner-private — a
    ///   remote viewer materializes the same descriptor for its presentation). Gated on
    ///   the finite-`Transform` check `validate` enforces on receipt so production never
    ///   stamps a class the validator would reject. (A despawn record never reaches
    ///   here — this resolves only entity records the encode loop emits as
    ///   baseline/delta.)
    fn for_recipient(entity: &EntityState, recipient: u64) -> Self {
        let carries_movement = entity
            .components
            .iter()
            .any(|c| matches!(c, ComponentPayload::PlayerMovementState(_)));
        let carries_finite_transform = entity.components.iter().any(|c| match c {
            ComponentPayload::Transform(t) => t.all_finite(),
            ComponentPayload::PlayerMovementState(_)
            | ComponentPayload::TeleporterState(_)
            | ComponentPayload::GhostLinkState(_)
            | ComponentPayload::StatusPresence(_) => false,
            ComponentPayload::MeshAnimationState(_) => false,
            ComponentPayload::KinematicMoverState(_)
            | ComponentPayload::LightState(_)
            | ComponentPayload::EmitterState(_)
            | ComponentPayload::FogState(_)
            | ComponentPayload::EmissiveState(_) => false,
        });

        // `entity_class` is valid on any finite-Transform record; movement metadata is
        // movement-only. Empty class ids are equivalent to absent metadata on the
        // producer side so the raw envelope stays valid.
        let entity_class = if carries_finite_transform {
            entity
                .entity_class
                .as_deref()
                .filter(|class| !class.is_empty())
        } else {
            None
        };
        let active_weapon_archetype = if carries_movement {
            entity
                .active_weapon_archetype
                .as_deref()
                .filter(|archetype| !archetype.is_empty())
        } else {
            None
        };
        Self {
            carries_movement,
            has_tick: carries_movement && entity.last_processed_client_tick.is_some(),
            tick: if carries_movement {
                entity.last_processed_client_tick.unwrap_or(0)
            } else {
                0
            },
            local_player: carries_movement && entity.owner_client_id == Some(recipient),
            has_entity_class: entity_class.is_some(),
            entity_class: entity_class.unwrap_or_default().to_string(),
            has_active_weapon_archetype: active_weapon_archetype.is_some(),
            active_weapon_archetype: active_weapon_archetype.unwrap_or_default().to_string(),
        }
    }
}
