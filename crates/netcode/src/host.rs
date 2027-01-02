// Host tick, replication, and participation lifecycle glue.
// See: context/lib/networking.md

use super::*;
use postretro_combat_model::CarriedState;
use postretro_entities::{FactionSentimentState, FriendlyFireState};

/// Microseconds per server sim tick (60 Hz), used to derive the telemetry-only
/// `server_echo_time_us` carried in a time-sync echo. Equal to the estimator's
/// [`timesync::DEFAULT_MICROS_PER_TICK`]; kept here so `main.rs` builds the
/// telemetry stamp without importing the net const directly.
pub const SERVER_TICK_MICROS: u64 = timesync::DEFAULT_MICROS_PER_TICK;

/// Snapshot send cadence: one snapshot per client every second 60 Hz sim tick
/// (30 Hz). The host ingests the registry every sim tick (so dirty detection sees
/// every change) but only encodes + sends on this cadence.
///
/// M15 Phase 3 calibration (playtest bug "Symptom 2", 2026-06-22): raised from every
/// third tick (20 Hz) to every second tick (30 Hz). The faster cadence shrinks the
/// snapshot-spacing contribution to remote-view latency (~50 ms half-period → ~33 ms,
/// so ~16 ms mean) and keeps two snapshots bracketing the now-tighter 50 ms
/// interpolation floor (`MIN_DELAY_MICROS`) so remote motion stays smooth. The +50%
/// snapshot bandwidth is acceptable for co-op's small player count.
pub(crate) const SNAPSHOT_TICK_INTERVAL: u32 = 2;

/// Advance the authoritative host tick and retain whether this redraw crossed a
/// snapshot-cadence edge. Catch-up frames call this once per completed fixed tick,
/// while the post-loop serializer consumes the accumulated `snapshot_due` bit once.
pub fn complete_host_fixed_tick(tick: &mut u32, snapshot_due: &mut bool) {
    *tick = tick.wrapping_add(1);
    *snapshot_due |= (*tick).is_multiple_of(SNAPSHOT_TICK_INTERVAL);
}

/// The tick an observer weapon cue carries for an event of the fixed tick that
/// runs while the host's counter reads `in_tick_counter`: the stamp a snapshot
/// serialized right after that tick would carry, so the event's state first
/// rides a snapshot at or after it ([`crate::stamp_of_running_tick`]). Every cue
/// producer stamps through here.
pub fn observer_cue_tick(in_tick_counter: u32) -> u32 {
    crate::stamp_of_running_tick(in_tick_counter)
}

/// Host-only Phase 2 net-demo fixture state. Activation is a startup decision read
/// once from the environment; the spawned `EntityId` is filled in lazily on the first
/// host tick that has a registry to spawn into.
///
/// Gated to the demo/harness path only — `enabled` is false on an ordinary host, so a
/// production listen server never spawns the demo mover. This is deliberately an env
/// gate rather than a CLI flag or FGD entity: the mover is a throwaway demo fixture,
/// not an authored gameplay object, so it must not grow a permanent CLI/script/FGD
/// surface (entity_model.md §4 — no authored archetype).
pub struct DemoMoverState {
    enabled: bool,
    entity: Option<EntityId>,
}

impl DemoMoverState {
    /// Read the demo-mover activation from the environment. `POSTRETRO_NET_DEMO_MOVER=1`
    /// turns it on; anything else (unset, empty, other value) leaves it off.
    pub fn from_env() -> Self {
        let enabled = std::env::var("POSTRETRO_NET_DEMO_MOVER")
            .map(|v| v == "1")
            .unwrap_or(false);
        Self {
            enabled,
            entity: None,
        }
    }
}

/// Drive the host-only demo mover (Task 6, demo path only). On the first call with the
/// demo path active, spawns one deterministic AI-less mover, registers it in the
/// replicable set, and stamps its `NetworkId`; every call thereafter writes its
/// deterministic pose for `server_tick`. A no-op when the demo path is off.
///
/// Game-logic-owned: the spawn and the pose write flow through `EntityRegistry::spawn`
/// / `set_component`. The mover is a `Transform`-only entity (no movement payload), so
/// on the client it replicates as the dumb mover whose interpolation-buffer starvation
/// path holds the last pose.
pub fn host_drive_demo_mover(
    registry: &mut EntityRegistry,
    demo_mover: &mut DemoMoverState,
    allocator: &mut NetworkIdAllocator,
    replicable: &mut ReplicableSet,
    server_tick: u32,
) {
    if !demo_mover.enabled {
        return;
    }
    let pose = DemoMover::pose_at(server_tick);
    match demo_mover.entity {
        Some(id) if registry.exists(id) => {
            // Steady state: write the deterministic pose for this tick.
            let _ = registry.set_component_value(id, ComponentValue::Transform(pose));
        }
        _ => {
            // First tick (or the entity vanished): spawn, register, stamp.
            let id = registry.spawn(pose);
            allocator.stamp(id);
            replicable.register(id);
            demo_mover.entity = Some(id);
            log::info!("[Net] demo mover spawned {id:?} (Phase 2 net-demo fixture)");
        }
    }
}

/// Drive one host sim tick of Phase 2 per-client delta replication. Game-logic
/// owned: borrows the registry immutably, copies the replicable set into owned
/// wire-mirror snapshots, releases the borrow, then feeds the net tracker and (on
/// the 30 Hz cadence) encodes + sends a per-client delta snapshot to every accepted
/// client.
///
/// `tick` is the monotonic fixed-simulation tick stamp. `level_tick` is the host
/// scheduler's fixed ticks this level, the host timeline a client's `levelLoad`
/// `wait` tails land on; it rides every snapshot beside `server_script_time`.
/// `snapshot_due` records that at least one completed tick reached the cadence
/// during this redraw. A snapshot is still encoded at most once for `tick`, even
/// if a caller reaches this path more than once before another fixed tick
/// completes. `assist` is the session's assist state, which the snapshot's
/// per-owner pair tables and received counts are built from; a caller with no
/// session passes a default, which yields empty tables and a count of 0. `items`
/// is what the prompts and the per-client removals come from; a caller without
/// items passes none.
#[allow(clippy::too_many_arguments)]
pub fn host_replicate(
    registry: &EntityRegistry,
    slot_table: &SlotTable,
    faction_sentiment: &FactionSentimentState,
    friendly_fire: &FriendlyFireState,
    defense: &postretro_foundation::defense::DefenseVocabulary,
    ghost_audio: &postretro_foundation::GhostAudioOverride,
    sky_controls: &[(String, postretro_foundation::SkyControlMove)],
    replication_identity: &state_slots::ReplicatedSlotIdentity<'_>,
    server: &mut NetServer,
    allocator: &mut NetworkIdAllocator,
    replication: &mut ServerReplication,
    state_slots: &mut state_slots::HostStateReplication,
    replicable: &ReplicableSet,
    owners: &MovementOwners,
    weapon_owners: &WeaponOwners,
    command_queues: &mut HostCommandQueues,
    host_aim: Option<(EntityId, f32)>,
    tick: u32,
    server_script_time: f64,
    level_tick: u32,
    snapshot_due: bool,
    last_emitted_snapshot_tick: &mut Option<u32>,
    presentation_overrides: &postretro_entities::presentation_overrides::PresentationOverrides,
    assist: &postretro_sim::sim::assist::AssistState,
    items: Option<crate::HostItems<'_>>,
) -> Vec<EntityId> {
    // Owned post-tick snapshot rule: copy replicable state into owned mirrors keyed
    // by NetworkId while borrowing the registry, then release before the net call.
    // Owned movement pawns also carry their owner id + resolved cursor (Phase 3).
    let owned = replication::produce_owned_snapshots_with_host_aim(
        registry,
        replicable,
        allocator,
        owners,
        command_queues,
        host_aim,
        presentation_overrides,
    );
    replication.ingest_tick(owned);

    // Catch-up may finish past a cadence edge (for example 1 -> 2 -> 3). The
    // completed-tick seam retains that edge for this post-loop send.
    if !snapshot_due {
        return Vec::new();
    }

    let participating = server.participating_clients();
    if participating.is_empty() {
        return Vec::new();
    }
    if *last_emitted_snapshot_tick == Some(tick) {
        return Vec::new();
    }
    *last_emitted_snapshot_tick = Some(tick);

    // The replicated-state schema fingerprint is stamped into every snapshot carrying
    // state records so the client gates on a match. Built once from the live slot table.
    let state_fingerprint = state_slots.fingerprint(slot_table, replication_identity);
    // Ingest this frame's authoritative source values ONCE before the per-client loop:
    // the scan is frame-wide (every replicated slot, every owned pawn), so running it
    // per client would repeat it O(clients) times. Each client's `produce_for_client`
    // below only reads the now-ingested per-client view.
    let sampled_weapons = state_slots.ingest_frame_and_collect_sampled_weapons(
        slot_table,
        replication_identity,
        registry,
        owners,
        weapon_owners,
    );
    // Faction sentiment is host-authoritative runtime state, not a static slot.
    // Sample its complete sparse set once before per-client baseline/delta production.
    state_slots.ingest_faction_sentiment(faction_sentiment);
    state_slots.ingest_friendly_fire(friendly_fire, defense);
    // The level-scoped Ghost bus fields ride every snapshot whole, so a late
    // joiner's first snapshot is its baseline and no ack path is needed.
    let ghost_audio = ghost_audio_to_wire(ghost_audio);
    // The sky controls ride beside them, on the same terms.
    let sky_controls = sky_controls_to_wire(sky_controls);
    // Each owner's assist facts, from the registry state the movement records
    // above read; authority metadata, so no baseline is minted.
    replication.ingest_assist_facts(crate::host_assist_facts::host_assist_facts(
        registry,
        slot_table,
        assist,
        owners,
        allocator,
        &participating,
    ));
    if let Some(items) = items {
        replication.ingest_action_prompts(items.action_prompts(
            registry,
            allocator,
            &participating,
        ));
        // A client joining with this snapshot needs its state before what is
        // hidden from it, or its first baseline would show it all.
        for client_id in &participating {
            replication.register_client(*client_id);
        }
        replication.ingest_hidden_entities(&items.hidden(registry, allocator, &participating));
    }
    // One sequence shared across all clients in this 30 Hz batch — and shared with the
    // state tracker's `produce_for_client` so one ack describes one server frame.
    let sequence = replication.begin_batch();
    for client_id in participating {
        // Registration also occurs on participation entry. Keep this idempotent
        // send-side guard so a participating client always has baseline state.
        replication.register_client(client_id);
        state_slots.register_client(client_id);
        if let Some(mut raw) = replication.encode_in_batch(client_id, tick, sequence) {
            raw.server_script_time = server_script_time;
            raw.level_tick = level_tick;
            // Splice this client's replicated-state records into the SAME snapshot
            // envelope the entity tracker produced (no new channel, no sibling message).
            // The entity tracker leaves `state_records` empty + an all-zero fingerprint;
            // overwrite both with the real fingerprint and the per-client records.
            raw.state_schema_fingerprint = state_fingerprint;
            if let Some(records) = state_slots.produce_for_client(client_id, sequence) {
                raw.state_records = records;
            }
            raw.faction_sentiment_record =
                state_slots.produce_faction_sentiment_for_client(client_id);
            raw.friendly_fire_record = state_slots.produce_friendly_fire_for_client(client_id);
            raw.ghost_audio = Some(ghost_audio);
            raw.sky_controls = Some(sky_controls.clone());
            // Taking the record restarts this recipient's depth mean, so each
            // record covers the host ticks since the previous one it was sent.
            // A recipient that owns no pawn has no input stream to report.
            let owns_pawn = owners.iter().any(|(_, owner)| owner == client_id);
            raw.input_playout = if owns_pawn {
                command_queues
                    .take_playout_record(client_id)
                    .map(|record| wire::WireInputPlayout::new(record.depth_ticks, record.target))
            } else {
                None
            };
            raw.quick_melee = owners
                .iter()
                .find(|(_, owner)| *owner == client_id)
                .and_then(|(pawn, _)| crate::quick_melee_record::of_pawn(registry, pawn));
            let bytes = wire::encode(&raw);
            let deferred = replication.deferred_baseline_count(client_id);
            if deferred > 0 {
                log::debug!(
                    "[Net] client {client_id} snapshot bytes={} deferred_baselines={deferred}",
                    bytes.len()
                );
            }
            let _ = server.send_snapshot(client_id, bytes);
        }
    }
    sampled_weapons
}

/// Spawn and register the slot-owned pawn on entry to participation. The engine
/// drives this from ordered `SlotEvent::Participating` edges, including
/// re-promotion. It uses the same allocator, replicable set, and slot map as exit
/// cleanup. Idempotent per slot (see [`on_slot_accepted`]).
///
/// This glue path has no player descriptor, so the pawn is the `Transform`-only inert
/// fixture (entity_model.md §7b — not a real movement pawn). Called BEFORE the frame's
/// `host_replicate` so the new pawn is in the first snapshot.
///
/// Game-logic-owned: the spawn flows through `EntityRegistry::spawn`; the caller
/// threads in the mutable registry borrow so this module never reaches into `App`.
pub fn host_handle_accept(
    registry: &mut EntityRegistry,
    allocator: &mut NetworkIdAllocator,
    replicable: &mut ReplicableSet,
    slot_pawns: &mut SlotPawns,
    client_id: u64,
) {
    let _ = on_slot_accepted(
        registry,
        slot_pawns,
        allocator,
        replicable,
        client_id,
        SlotPawnSource::TransformFixture,
    );
}

/// Descriptor-backed remote spawn at a placement selected by the durable-seat
/// layer. The carried-loadout parameter remains entirely Task 5-owned; this
/// helper receives only the already-chosen map placement index.
#[allow(clippy::too_many_arguments)]
pub fn host_handle_accept_descriptor_at_placement(
    registry: &mut EntityRegistry,
    allocator: &mut NetworkIdAllocator,
    replicable: &mut ReplicableSet,
    slot_pawns: &mut SlotPawns,
    command_queues: &mut HostCommandQueues,
    owners: &mut MovementOwners,
    weapon_owners: &mut WeaponOwners,
    open_shots: &mut OpenAuthorizedShots,
    pending_hit_declarations: &mut PendingHitDeclarations,
    weaponless_fire_logged: &mut std::collections::HashSet<EntityId>,
    client_id: u64,
    spawn_points: &[crate::scripting::map_entity::MapEntity],
    placement_index: usize,
    descriptors: &[EntityTypeDescriptor],
    agent_params: Option<NavAgentParams>,
    carried_loadout: Option<&CarriedState>,
) -> Option<EntityId> {
    cleanup_stale_slot_replacement(
        registry,
        allocator,
        replicable,
        slot_pawns,
        command_queues,
        owners,
        weapon_owners,
        open_shots,
        pending_hit_declarations,
        weaponless_fire_logged,
        client_id,
    );

    let Some(placement) = spawn_points.get(placement_index) else {
        log::warn!(
            "[Net] slot {client_id} accepted but player_spawn placement {placement_index} is unavailable; no pawn spawned"
        );
        return None;
    };

    let spawned = on_slot_accepted(
        registry,
        slot_pawns,
        allocator,
        replicable,
        client_id,
        SlotPawnSource::Descriptor {
            placement,
            descriptors,
            agent_params,
            carried_loadout,
        },
    );

    if let Some((pawn, _net_id)) = spawned {
        let entity_class = placement
            .key_values
            .get("entity_class")
            .map(String::as_str)
            .unwrap_or("player");
        remote_materialize::apply_remote_player_viewer_role(
            entity_class,
            descriptors,
            registry,
            pawn,
        );
        // Record the owner mapping (pawn -> client_id) so snapshot production can stamp
        // `owner_client_id` and the resolved cursor. The client's command queue is
        // created lazily on its first ingested command.
        owners.set(pawn, client_id);
        weapon_owners.mark_attachment_dirty(pawn);
        let _ = command_queues;
        return Some(pawn);
    }
    None
}

/// Register the listen host's OWN player pawn for OUTBOUND replication (M15 Phase 3,
/// issue 3b): without this, the host pawn never enters the `ReplicableSet`, so
/// `produce_owned_snapshots` never emits it and clients see no host capsule.
///
/// This is replication/presentation bookkeeping only. The host pawn keeps being driven LOCALLY by
/// `simulate_tick`/`local_movement_pawn` — it is deliberately NOT recorded in
/// `MovementOwners`, NOT command-queued, and NOT predicted/reconciled. Because it has
/// no `owner_client_id`, its per-recipient `local_player` flag is false for every
/// client (clients interpolate it as a normal remote pawn).
///
/// Idempotent and reload-safe: registering the same pawn twice is a no-op (the set and
/// the allocator are both stable per `EntityId`). On a level reload the freshly-spawned
/// pawn is a distinct `EntityId`, so the previously-tracked host pawn (if any) is
/// unregistered and marked for attachment removal first. The new pawn is marked for
/// inventory-derived attachment resolution here so ownership and presentation change
/// atomically.
///
/// Game-logic-owned: it reads the registry through the borrow the caller threads in and
/// only touches host bookkeeping; it never reaches into `App`.
pub fn host_register_own_pawn(
    allocator: &mut NetworkIdAllocator,
    replicable: &mut ReplicableSet,
    host_pawn: &mut Option<EntityId>,
    weapon_owners: &mut WeaponOwners,
    pawn: EntityId,
) {
    // A level reload spawns a fresh host pawn (distinct EntityId). Drop the stale
    // registration before registering the new one so the replicable set never names a
    // despawned id. Re-registering the SAME pawn skips the churn (idempotent install).
    if let Some(previous) = *host_pawn
        && previous != pawn
    {
        replicable.unregister(previous);
        allocator.forget(previous);
        weapon_owners.remove_pawn(previous);
    }
    // Stamp the stable session-monotonic NetworkId and register for replication,
    // mirroring `on_slot_accepted` — but with NO owner mapping, so the host pawn is
    // replicated as an unowned (never-local) remote pawn to every client.
    let net_id = allocator.stamp(pawn);
    replicable.register(pawn);
    *host_pawn = Some(pawn);
    weapon_owners.mark_attachment_dirty(pawn);
    log::info!("[Net] host registered own pawn {pawn:?} as {net_id:?} (outbound replication only)");
}

/// Remove the listen host's prior local pawn from replication and weapon ownership.
/// Level install calls this when the replacement map has no player spawn, so stale
/// ownership cannot survive merely because there is no new pawn to register.
pub fn host_unregister_own_pawn(
    allocator: &mut NetworkIdAllocator,
    replicable: &mut ReplicableSet,
    host_pawn: &mut Option<EntityId>,
    weapon_owners: &mut WeaponOwners,
) -> Option<EntityId> {
    let previous = host_pawn.take()?;
    replicable.unregister(previous);
    allocator.forget(previous);
    weapon_owners.remove_pawn(previous);
    Some(previous)
}

/// Apply participation exits to the host's remote-pawn state. Close and demotion
/// share this cleanup: despawn the slot pawn, drop it from replication, and clear
/// ownership, command, state-slot, tuning, and combat bookkeeping.
///
/// Game-logic-owned: the registry mutation flows through `EntityRegistry::despawn`.
/// The mutable registry borrow is threaded in by the caller so this module never
/// reaches into `App`.
///
/// Returns the `NetworkId` of every pawn despawned by an exit event, so the caller
/// can forget those entries in the host's remote-presentation buffer (which lives on
/// the `Host` endpoint variant, out of reach here). Empty when no exit cleaned up a
/// stamped pawn.
#[allow(clippy::too_many_arguments)]
pub fn host_handle_lifecycle(
    registry: &mut EntityRegistry,
    allocator: &mut NetworkIdAllocator,
    replicable: &mut ReplicableSet,
    replication: &mut ServerReplication,
    state_slots: &mut state_slots::HostStateReplication,
    slot_pawns: &mut SlotPawns,
    command_queues: &mut HostCommandQueues,
    owners: &mut MovementOwners,
    weapon_owners: &mut WeaponOwners,
    open_shots: &mut OpenAuthorizedShots,
    pending_hit_declarations: &mut PendingHitDeclarations,
    weaponless_fire_logged: &mut std::collections::HashSet<EntityId>,
    last_sent_tuning: &mut SentTuning,
    mut seat_table: Option<&mut SeatTable>,
    lifecycle: &[postretro_net::slots::SlotEvent],
    life_state_names: &[String],
) -> Vec<NetworkId> {
    use postretro_net::slots::SlotEvent;
    let mut forgotten_presentation = Vec::new();
    for event in lifecycle {
        match event {
            SlotEvent::Closed { client_id, .. } | SlotEvent::Demoted { client_id, .. } => {
                let durable_pawn = seat_table
                    .as_deref()
                    .and_then(|seats| seats.pawn_for_client(*client_id));
                if let Some(net_id) = host_handle_transport_disconnect(
                    registry,
                    allocator,
                    replicable,
                    replication,
                    state_slots,
                    slot_pawns,
                    command_queues,
                    owners,
                    weapon_owners,
                    open_shots,
                    pending_hit_declarations,
                    weaponless_fire_logged,
                    last_sent_tuning,
                    seat_table.as_deref_mut(),
                    *client_id,
                    durable_pawn,
                    life_state_names,
                ) {
                    forgotten_presentation.push(net_id);
                }
            }
            // Entry is handled by the App's participation seam, which registers
            // replication and spawns the pawn. Kept exhaustive so a new slot event
            // is a compile error here as well.
            SlotEvent::Participating { .. } => {}
        }
    }
    forgotten_presentation
}

/// Tear down one disconnected client's pawn and authority bookkeeping.
///
/// `durable_pawn` is the seat-owned fallback used when suspend has already
/// cleared the endpoint's level-scoped `SlotPawns` map. Repeated calls are safe:
/// a poll can carry both the transport disconnect and a lifecycle exit.
///
/// Returns the despawned pawn's `NetworkId` when it had one, so the caller can
/// forget its entry in the host's remote-presentation buffer (the buffer field
/// lives on the `Host` endpoint variant, out of reach here). `None` when no pawn
/// was cleaned up or the pawn was never stamped.
#[allow(clippy::too_many_arguments)]
pub fn host_handle_transport_disconnect(
    registry: &mut EntityRegistry,
    allocator: &mut NetworkIdAllocator,
    replicable: &mut ReplicableSet,
    replication: &mut ServerReplication,
    state_slots: &mut state_slots::HostStateReplication,
    slot_pawns: &mut SlotPawns,
    command_queues: &mut HostCommandQueues,
    owners: &mut MovementOwners,
    weapon_owners: &mut WeaponOwners,
    open_shots: &mut OpenAuthorizedShots,
    pending_hit_declarations: &mut PendingHitDeclarations,
    weaponless_fire_logged: &mut std::collections::HashSet<EntityId>,
    last_sent_tuning: &mut SentTuning,
    seat_table: Option<&mut SeatTable>,
    client_id: u64,
    durable_pawn: Option<EntityId>,
    life_state_names: &[String],
) -> Option<NetworkId> {
    let previous_pawn = slot_pawns.pawn_for(client_id).or(durable_pawn);
    if let (Some(seats), Some(pawn)) = (seat_table, previous_pawn) {
        seats.harvest_pawn(registry, pawn, life_state_names);
    }
    // A rocket the client declared before leaving lands as declared: its
    // waiting declaration binds before the client's declarations go.
    pending_hit_declarations.bind_leaving_client_marches(open_shots, client_id);
    if let Some(pawn) = previous_pawn {
        pending_hit_declarations.remove_pawn_shots(allocator, pawn);
    }
    let closed = on_slot_closed_with_fallback(
        registry,
        slot_pawns,
        allocator,
        replicable,
        replication,
        client_id,
        durable_pawn,
    );
    command_queues.remove_client(client_id);
    state_slots.remove_client(client_id);
    last_sent_tuning.remove(client_id);
    let despawned = closed.as_ref().map(|closed| closed.pawn);
    if let Some(pawn) = despawned.or(previous_pawn) {
        cleanup_remote_pawn_owned_state(
            registry,
            allocator,
            replicable,
            owners,
            weapon_owners,
            open_shots,
            pending_hit_declarations,
            weaponless_fire_logged,
            client_id,
            pawn,
        );
    }
    closed.and_then(|closed| closed.network_id)
}

/// A listen host ends its session (`endSession`): every bound pawn is
/// harvested, then every connection that has participated, held between
/// levels included, receives its final character (per-owner values and its
/// seat's loadout), then every live slot receives the session-ended cause. Each
/// remote pawn is torn down as a closed slot's is, but no seat is held: the
/// caller releases them with the role change. Takes the host endpoint out of
/// `endpoint` and returns its closing transport, which the caller pumps until
/// it reports `closing_done`; every other part of the endpoint is dropped.
/// Any other endpoint is left in place and `None` returned.
pub fn end_host_session(
    endpoint: &mut Option<NetEndpoint>,
    registry: &mut EntityRegistry,
    mut seat_table: Option<&mut SeatTable>,
    life_state_names: &[String],
    mut final_character: impl FnMut(
        postretro_foundation::Seat,
    ) -> std::collections::BTreeMap<
        String,
        postretro_net::wire::JoinSeedValue,
    >,
) -> Option<Box<NetServer>> {
    if !matches!(endpoint, Some(NetEndpoint::Host { .. })) {
        return None;
    }
    let Some(NetEndpoint::Host {
        mut server,
        mut allocator,
        mut replicable,
        mut replication,
        mut state_slots,
        mut slot_pawns,
        mut command_queues,
        mut owners,
        mut weapon_owners,
        mut open_shots,
        mut pending_hit_declarations,
        mut weaponless_fire_logged,
        mut last_sent_tuning,
        join_seeds,
        mut projectile_presentations,
        ..
    }) = endpoint.take()
    else {
        unreachable!("checked to be a host endpoint above");
    };
    let mut clients = server.connected_clients();
    for client_id in slot_pawns.client_ids() {
        if !clients.contains(&client_id) {
            clients.push(client_id);
        }
    }
    clients.sort_unstable();
    // Each final character holds what its pawn holds now, gear picked up
    // since the last level start included.
    if let Some(seats) = seat_table.as_deref_mut() {
        seats.harvest_bound_pawns(registry, life_state_names);
    }
    for &client_id in &clients {
        if server.is_closed(client_id) || !join_seeds.has_participated(client_id) {
            continue;
        }
        let Some((seat, loadout)) = seat_table.as_deref().and_then(|seats| {
            let seat = seats.seat_for_client(client_id)?;
            Some((seat, carried_to_wire(seats.carried_state(seat))))
        }) else {
            continue;
        };
        server.send_control(
            client_id,
            postretro_net::wire::encode(&ServerControlMessage::FinalCharacter {
                slots: final_character(seat),
                loadout,
            }),
        );
    }
    server.end_session();
    projectile_presentations.despawn_all(registry);
    for &client_id in &clients {
        let durable_pawn = seat_table
            .as_deref()
            .and_then(|seats| seats.pawn_for_client(client_id));
        let _ = host_handle_transport_disconnect(
            registry,
            &mut allocator,
            &mut replicable,
            &mut replication,
            &mut state_slots,
            &mut slot_pawns,
            &mut command_queues,
            &mut owners,
            &mut weapon_owners,
            &mut open_shots,
            &mut pending_hit_declarations,
            &mut weaponless_fire_logged,
            &mut last_sent_tuning,
            seat_table.as_deref_mut(),
            client_id,
            durable_pawn,
            life_state_names,
        );
    }
    log::info!(
        "[Net] session ended; closing {} connection(s)",
        server.connected_clients().len()
    );
    Some(server)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_handle_accept_spawns_registered_replicable_pawn_with_network_id() {
        let mut registry = EntityRegistry::new();
        let mut allocator = NetworkIdAllocator::new();
        let mut replicable = ReplicableSet::new();
        let mut slot_pawns = SlotPawns::new();
        const CLIENT_ID: u64 = 42;

        // Drive the accept through the production dispatch helper (NOT on_slot_accepted).
        host_handle_accept(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut slot_pawns,
            CLIENT_ID,
        );

        // A slot-owned pawn now exists for the client and is live in the registry.
        let pawn = slot_pawns
            .pawn_for(CLIENT_ID)
            .expect("accept spawned a slot-owned pawn for the client");
        assert!(
            registry.exists(pawn),
            "the slot pawn is live in the registry"
        );

        // It is registered for replication.
        assert!(
            replicable.contains(pawn),
            "the accepted pawn is in the replicable set"
        );

        // It has an allocated NetworkId and replicates: produce_owned_snapshots emits
        // exactly the one pawn, keyed by its allocated NetworkId.
        let expected_net_id = allocator.stamp(pawn);
        assert_eq!(
            allocator.network_id_for_entity(pawn),
            Some(expected_net_id),
            "host can name the pawn on the wire"
        );
        assert_eq!(
            allocator.entity_for_network_id(expected_net_id),
            Some(pawn),
            "host can resolve a declared target NetworkId"
        );
        let owned = produce_owned_snapshots(
            &registry,
            &replicable,
            &mut allocator,
            &MovementOwners::new(),
            &HostCommandQueues::new(),
        );
        assert_eq!(owned.len(), 1, "exactly the accepted pawn replicates");
        assert_eq!(
            owned[0].network_id, expected_net_id.0,
            "the replicated pawn carries its allocated NetworkId"
        );

        allocator.forget(pawn);
        assert_eq!(allocator.network_id_for_entity(pawn), None);
        assert_eq!(allocator.entity_for_network_id(expected_net_id), None);
    }

    // The host-side remote role: a network-slot accept materializes the player
    // body through the descriptor spawn and its viewer-role step, which mark it
    // the view body frame, so its model front draws along the slot pawn's view.
    // A re-accept of the same live slot (a rejoin) keeps the pawn and its frame;
    // a host relevel re-runs this accept in the fresh install.
    #[test]
    fn descriptor_accept_marks_the_slot_pawn_body_view_and_a_reaccept_keeps_it() {
        use crate::scripting::builtins::data_archetype_test_fixtures::{
            mesh_descriptor, placement,
        };
        use postretro_entities::Transform;
        use postretro_entities::components::mesh::{BodyFrame, MeshComponent};

        const CLIENT_ID: u64 = 44;
        let mut descriptor = mesh_descriptor("avatar", true);
        descriptor.movement =
            Some(crate::predict_reconcile_harness_test_fixtures::player_descriptor());
        descriptor.mesh.as_mut().unwrap().shadow_only = true;
        let descriptors = [descriptor];
        let mut spawn = placement("player_spawn", &[("entity_class", "avatar")]);
        spawn.angles = glam::Vec3::new(0.0, 1.1, 0.0);
        let spawn_points = [spawn];

        let mut registry = EntityRegistry::new();
        let mut allocator = NetworkIdAllocator::new();
        let mut replicable = ReplicableSet::new();
        let mut slot_pawns = SlotPawns::new();
        let mut command_queues = HostCommandQueues::new();
        let mut owners = MovementOwners::new();
        let mut weapon_owners = WeaponOwners::new();
        let mut open_shots = OpenAuthorizedShots::new();
        let mut pending_hit_declarations = PendingHitDeclarations::new();
        let mut weaponless_fire_logged = std::collections::HashSet::new();

        let mut accepted = Vec::new();
        for _ in 0..2 {
            let pawn = host_handle_accept_descriptor_at_placement(
                &mut registry,
                &mut allocator,
                &mut replicable,
                &mut slot_pawns,
                &mut command_queues,
                &mut owners,
                &mut weapon_owners,
                &mut open_shots,
                &mut pending_hit_declarations,
                &mut weaponless_fire_logged,
                CLIENT_ID,
                &spawn_points,
                0,
                &descriptors,
                None,
                None,
            )
            .expect("descriptor accept spawns the slot pawn");
            let rotation = registry.get_component::<Transform>(pawn).unwrap().rotation;
            assert_eq!(
                rotation,
                spawn_points[0].rotation_quat(),
                "the slot pawn's transform stays in the view frame"
            );
            let mesh = registry.get_component::<MeshComponent>(pawn).unwrap();
            assert_eq!(mesh.body_frame, BodyFrame::View);
            assert!(
                !mesh.shadow_only,
                "peers see the descriptor as a forward avatar"
            );
            assert!(
                (mesh.presentation_rotation(rotation) * glam::Vec3::Z)
                    .abs_diff_eq(rotation * glam::Vec3::NEG_Z, 1e-6),
                "model +Z draws along the slot pawn's view forward"
            );
            accepted.push(pawn);
        }
        assert_eq!(accepted[0], accepted[1], "a re-accept keeps the live pawn");
    }

    // A slot whose `player_spawn` names a descriptor without player movement
    // (an AI behaviour) is no pawn: the wire would not class it `pawn:`, and AI
    // facing writes model-frame rotations. Its spawn takes the model frame and
    // the host's viewer-role step keeps the body `Model`, so it draws forward.
    #[test]
    fn descriptor_accept_of_a_non_movement_slot_body_keeps_it_model() {
        use crate::scripting::builtins::data_archetype_test_fixtures::{
            behavior_enemy_descriptor, placement,
        };
        use postretro_entities::Transform;
        use postretro_entities::components::mesh::{BodyFrame, MeshComponent};

        const CLIENT_ID: u64 = 45;
        let descriptors = [behavior_enemy_descriptor("grunt")];
        let mut spawn = placement("player_spawn", &[("entity_class", "grunt")]);
        spawn.angles = glam::Vec3::new(0.0, 1.1, 0.0);
        let spawn_points = [spawn];

        let mut registry = EntityRegistry::new();
        let mut allocator = NetworkIdAllocator::new();
        let mut replicable = ReplicableSet::new();
        let mut slot_pawns = SlotPawns::new();
        let mut command_queues = HostCommandQueues::new();
        let mut owners = MovementOwners::new();
        let mut weapon_owners = WeaponOwners::new();
        let mut open_shots = OpenAuthorizedShots::new();
        let mut pending_hit_declarations = PendingHitDeclarations::new();
        let mut weaponless_fire_logged = std::collections::HashSet::new();

        let body = host_handle_accept_descriptor_at_placement(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut slot_pawns,
            &mut command_queues,
            &mut owners,
            &mut weapon_owners,
            &mut open_shots,
            &mut pending_hit_declarations,
            &mut weaponless_fire_logged,
            CLIENT_ID,
            &spawn_points,
            0,
            &descriptors,
            None,
            None,
        )
        .expect("descriptor accept spawns the slot body");
        let rotation = registry.get_component::<Transform>(body).unwrap().rotation;
        assert_eq!(
            rotation,
            spawn_points[0].model_rotation_quat(),
            "a non-movement slot body spawns in the model frame"
        );
        let mesh = registry.get_component::<MeshComponent>(body).unwrap();
        assert_eq!(mesh.body_frame, BodyFrame::Model);
        assert!(
            (mesh.presentation_rotation(rotation) * glam::Vec3::Z)
                .abs_diff_eq(spawn_points[0].rotation_quat() * glam::Vec3::NEG_Z, 1e-6),
            "model +Z draws along the placement arrow"
        );
    }

    #[test]
    fn ordered_participation_then_demotion_leaves_no_host_pawn() {
        use postretro_net::handshake::HoldingCause;
        use postretro_net::slots::SlotEvent;

        const CLIENT_ID: u64 = 43;
        let events = [
            SlotEvent::Participating {
                client_id: CLIENT_ID,
            },
            SlotEvent::Demoted {
                client_id: CLIENT_ID,
                cause: HoldingCause::HostLevelAbsent,
            },
        ];
        let mut registry = EntityRegistry::new();
        let mut allocator = NetworkIdAllocator::new();
        let mut replicable = ReplicableSet::new();
        let mut replication = ServerReplication::new();
        let mut state_slots = state_slots::HostStateReplication::new();
        let mut slot_pawns = SlotPawns::new();
        let mut command_queues = HostCommandQueues::new();
        let mut owners = MovementOwners::new();
        let mut weapon_owners = WeaponOwners::new();
        let mut open_shots = OpenAuthorizedShots::new();
        let mut pending_hit_declarations = PendingHitDeclarations::new();
        let mut weaponless_fire_logged = std::collections::HashSet::new();
        let mut last_sent_tuning = SentTuning::default();

        for event in &events {
            host_handle_lifecycle(
                &mut registry,
                &mut allocator,
                &mut replicable,
                &mut replication,
                &mut state_slots,
                &mut slot_pawns,
                &mut command_queues,
                &mut owners,
                &mut weapon_owners,
                &mut open_shots,
                &mut pending_hit_declarations,
                &mut weaponless_fire_logged,
                &mut last_sent_tuning,
                None,
                std::slice::from_ref(event),
                &[],
            );
            if let SlotEvent::Participating { client_id } = event {
                replication.register_client(*client_id);
                state_slots.register_client(*client_id);
                host_handle_accept(
                    &mut registry,
                    &mut allocator,
                    &mut replicable,
                    &mut slot_pawns,
                    *client_id,
                );
            }
        }

        assert!(
            slot_pawns.pawn_for(CLIENT_ID).is_none(),
            "final admitted state owns no pawn"
        );
        assert!(
            replicable.iter().next().is_none(),
            "demotion removes the just-spawned pawn from replication"
        );
    }

    #[test]
    fn life_state_lifecycle_demotion_harvests_bound_pawn_health_and_name_before_despawn() {
        use postretro_entities::components::health::HealthComponent;
        use postretro_foundation::Seat;
        use postretro_scripting_core::data_descriptors::HealthDescriptor;

        const CLIENT_ID: u64 = 44;
        let mut registry = EntityRegistry::new();
        let mut allocator = NetworkIdAllocator::new();
        let mut replicable = ReplicableSet::new();
        let mut replication = ServerReplication::new();
        let mut state_slots = state_slots::HostStateReplication::new();
        let mut slot_pawns = SlotPawns::new();
        let mut command_queues = HostCommandQueues::new();
        let mut owners = MovementOwners::new();
        let mut weapon_owners = WeaponOwners::new();
        let mut open_shots = OpenAuthorizedShots::new();
        let mut pending_hit_declarations = PendingHitDeclarations::new();
        let mut weaponless_fire_logged = std::collections::HashSet::new();
        let mut last_sent_tuning = SentTuning::default();
        let mut seats = SeatTable::from_test_session_id([5; 16]);
        let seat = seats
            .admit_or_reclaim(CLIENT_ID, None, false)
            .expect("seat namespace has room")
            .seat;

        host_handle_accept(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut slot_pawns,
            CLIENT_ID,
        );
        let pawn = slot_pawns
            .pawn_for(CLIENT_ID)
            .expect("accepted pawn exists");
        let mut health = HealthComponent::from_descriptor(&HealthDescriptor {
            max: 100.0,
            hitbox: None,
            zone_multipliers: HashMap::new(),
            ..Default::default()
        });
        health.current = 31.0;
        registry.set_component(pawn, health).unwrap();
        let mut movement = crate::predict_reconcile_harness_test_fixtures::component();
        postretro_foundation::enter_life_state(
            &mut movement,
            1,
            &postretro_foundation::LifeStateProfile::default(),
            0,
        );
        registry.set_component(pawn, movement).unwrap();
        seats.bind_pawn(&mut registry, seat, pawn);

        host_handle_lifecycle(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut replication,
            &mut state_slots,
            &mut slot_pawns,
            &mut command_queues,
            &mut owners,
            &mut weapon_owners,
            &mut open_shots,
            &mut pending_hit_declarations,
            &mut weaponless_fire_logged,
            &mut last_sent_tuning,
            Some(&mut seats),
            &[postretro_net::slots::SlotEvent::Demoted {
                client_id: CLIENT_ID,
                cause: postretro_net::wire::HoldingCause::HostLevelAbsent,
            }],
            &["alive".into(), "down".into()],
        );

        assert!(!registry.exists(pawn), "demotion despawns the remote pawn");
        assert_eq!(
            seats.carried_state(seat).unwrap().life_state.as_deref(),
            Some("down")
        );
        let carried_health = seats
            .carried_state(seat)
            .and_then(|state| state.health_current)
            .expect("harvest precedes the pawn despawn");
        assert!(
            (carried_health - 31.0).abs() <= 1.0e-6,
            "expected carried health 31.0, got {carried_health}"
        );
        assert_ne!(
            seat,
            Seat(0),
            "remote admission never aliases the local seat"
        );
    }

    // Regression: suspend reset the level-scoped slot map before a disconnect,
    // leaving the old pawn alive when the held seat was later reclaimed.
    #[test]
    fn suspend_disconnect_reclaim_despawns_durable_pawn_before_respawn() {
        use postretro_net::wire::{ConnectClaim, PlayerClaimId};

        const ORIGINAL_CLIENT: u64 = 71;
        const REJOINED_CLIENT: u64 = 72;
        let claim = ConnectClaim {
            player_id: PlayerClaimId([0x71; 16]),
            display_name: "Suspend Runner".to_owned(),
        };
        let mut registry = EntityRegistry::new();
        let mut allocator = NetworkIdAllocator::new();
        let mut replicable = ReplicableSet::new();
        let mut replication = ServerReplication::new();
        let mut state_slots = state_slots::HostStateReplication::new();
        let mut slot_pawns = SlotPawns::new();
        let mut command_queues = HostCommandQueues::new();
        let mut owners = MovementOwners::new();
        let mut weapon_owners = WeaponOwners::new();
        let mut open_shots = OpenAuthorizedShots::new();
        let mut pending_hit_declarations = PendingHitDeclarations::new();
        let mut weaponless_fire_logged = std::collections::HashSet::new();
        let mut last_sent_tuning = SentTuning::default();
        let mut seats = SeatTable::from_test_session_id([0x71; 16]);
        let seat = seats
            .admit_or_reclaim(ORIGINAL_CLIENT, Some(claim.clone()), false)
            .expect("seat namespace has room")
            .seat;

        host_handle_accept(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut slot_pawns,
            ORIGINAL_CLIENT,
        );
        let old_pawn = slot_pawns
            .pawn_for(ORIGINAL_CLIENT)
            .expect("participating client owns a pawn");
        seats.bind_pawn(&mut registry, seat, old_pawn);

        // Suspend demotes the connection and resets level-scoped endpoint maps
        // before the resumed transport poll can report its disconnect.
        allocator.reset_for_level_unload();
        replicable = ReplicableSet::new();
        slot_pawns = SlotPawns::new();
        host_handle_lifecycle(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut replication,
            &mut state_slots,
            &mut slot_pawns,
            &mut command_queues,
            &mut owners,
            &mut weapon_owners,
            &mut open_shots,
            &mut pending_hit_declarations,
            &mut weaponless_fire_logged,
            &mut last_sent_tuning,
            Some(&mut seats),
            &[postretro_net::slots::SlotEvent::Demoted {
                client_id: ORIGINAL_CLIENT,
                cause: postretro_net::wire::HoldingCause::HostLevelAbsent,
            }],
            &[],
        );
        assert_eq!(
            seats.hold_disconnected_client(&mut registry, ORIGINAL_CLIENT),
            Some(seat)
        );
        assert!(
            !registry.exists(old_pawn),
            "disconnect cleanup reaches the pawn through its durable seat binding"
        );

        assert_eq!(
            seats
                .admit_or_reclaim(REJOINED_CLIENT, Some(claim), false)
                .map(|admission| admission.seat),
            Some(seat)
        );
        host_handle_accept(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut slot_pawns,
            REJOINED_CLIENT,
        );
        let new_pawn = slot_pawns
            .pawn_for(REJOINED_CLIENT)
            .expect("reclaimed seat materializes one replacement pawn");
        seats.bind_pawn(&mut registry, seat, new_pawn);

        assert_ne!(new_pawn, old_pawn);
        assert!(registry.exists(new_pawn));
        assert_eq!(slot_pawns.len(), 1, "reclaim registers exactly one pawn");
    }
}
