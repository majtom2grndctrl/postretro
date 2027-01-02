// The relay prediction/reconciliation harness: a host and the production client
// endpoint over the relay link layer, stepped in production frame order on a virtual
// clock.
// See: context/lib/networking.md §Testing the conditioned link · context/lib/testing_guide.md §4
//
// Test infrastructure only. Nothing here stands in for the transport
// (`predict_reconcile_relay_link_test_fixtures`): input rides `NetClient::send_input` framed by participation, acks and
// time sync ride the reliable-ordered Input channel at the shipped resend, snapshots
// ride the Snapshot channel, and the host queue starts at its production buildup
// latch with no harness warmup.

#![cfg(test)]

use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use postretro_collision::{EnvironmentView, EnvironmentVolumes};
use postretro_combat_model::{EnvironmentTuning, FluidMovementTable, TuningPayload};
use postretro_entities::{
    EntityId, EntityRegistry, EntityTypeDescriptor, FactionRegistry, FactionSentimentState,
    SlotTable, Transform,
};
use postretro_foundation::{
    MovementStateKind, PlayerMovementComponent, PlayerMovementDescriptor, VaultParams,
};
use postretro_net::harness::{LinkConfig, PacketConditioner, ScriptedDrop, VirtualMillis};
use postretro_net::replication::ServerReplication;
use postretro_net::slots::SlotEvent;
use postretro_net::transport::{Channel, NetServer};
use postretro_net::wire::{ClientMessage, DivergenceReason, ServerControlMessage, ServerMessage};

use super::client::{ClientReplication, MoverCorrection, NoPresentationBindings};
use super::client_mover_clock_probe_test_fixtures::MoverClockProbe;
use super::command_queue::{
    HostCommandQueues, MovementOwners, WeaponOwners, host_resolve_remote_commands_in_registry,
};
use super::endpoint::{
    AppliedSnapshotSample, ClientSessionStatus, ClientTimeSync, LocalCorrectionSample, NetEndpoint,
};
use super::interpolation::InterpolationDelayState;
use super::predict_reconcile_harness_test_fixtures::{
    CLIENT_ID, DT, GRAVITY, HostTickTrace, START, client_tick_loaded_movers, component,
    entity_descriptors, floor_world, idle_command, net_slot_provenance, production_snapshot_stamp,
    spawn_dead_bystander,
};
use super::predict_reconcile_relay_link_test_fixtures::{
    CLIENT_CLOCK_ORIGIN_US, DatagramDrop, JOIN_FRAMES_MAX, LinkBytes, LoggedDatagram,
    client_inputs, flush, frame_start_us, relay_pair, server_inputs,
};
use super::prediction::ClientPrediction;
use super::replication::ReplicableSet;
use super::state_slots::{ClientStateApply, HostStateReplication, ReplicatedSlotIdentity};
use super::{
    ClientPredictionTickContext, NetworkIdAllocator, OpenAuthorizedShots, PendingHitDeclarations,
    SERVER_TICK_MICROS, SentTuning, client_decay_local_correction, client_drive_time_sync,
    client_predict_tick, client_receive_and_apply, complete_host_fixed_tick,
    host_handle_client_messages, host_replicate, host_send_tuning_if_changed,
    tuning_payload_for_pawn,
};
use crate::collision::CollisionWorld;
use crate::collision::MovingBody;
use crate::collision::moving::{CombinedCollisionWorld, MoverCollider};
use crate::kinematic_mover::{MoverTickStateTable, run_kinematic_mover_tick};
use crate::movement::MovementInput;
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::sim::SimCommand;

/// A Control message the client drained.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum DrainedControl {
    /// A tuning message, whole or an update, with the level gravity it carries.
    /// An update whose environment is unchanged carries none.
    Tuning { level_gravity: Option<f32> },
    /// The host's hold, which demotes the client.
    Holding,
}

fn carried_level_gravity(bytes: &[u8]) -> Option<f32> {
    use super::tuning_payload::{decode_tuning_payload, partial};
    let environment = if partial::is_full_payload_json(bytes).ok()? {
        decode_tuning_payload(bytes).ok()?.environment
    } else {
        partial::decode_tuning_update(bytes).ok()?.environment?
    };
    Some(environment.level_gravity)
}

/// One own-pawn reconcile the client ran, with the frame it ran in and the
/// pawn's movement state after that frame's apply.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ClientCorrection {
    pub(crate) frame: u64,
    pub(crate) sample: LocalCorrectionSample,
    pub(crate) movement_state: Option<MovementStateKind>,
}

/// Test-only player-event boundary: movement has completed, serialization has not.
pub(crate) type HostPostMovement = Box<dyn FnMut(&mut EntityRegistry, EntityId, u32)>;

/// The client's host command queue around one host fixed tick's resolution.
#[derive(Debug, Clone)]
pub(crate) struct QueueTickTrace {
    /// The host's in-tick counter (`host_tick` before the tick completes).
    pub(crate) server_tick: u32,
    pub(crate) cursor_before: Option<u32>,
    pub(crate) cursor_after: Option<u32>,
    /// Commands still buffered after the resolution.
    pub(crate) pending_after: usize,
    pub(crate) source: Option<super::command_queue::ResolutionSource>,
    /// The client's newest predicted command tick when this host tick ran.
    pub(crate) newest_client_tick: Option<u32>,
    /// The client stream's playout target and backstop counts after the tick.
    pub(crate) playout: Option<super::command_queue::PlayoutDiagnostics>,
}

/// A host and a predicting client joined over a renet relay pair. One frame
/// ([`Self::frame`]) runs the host's frame then the client's at the same
/// virtual time, each polling its endpoint first; what a frame sends leaves at
/// the next frame's poll, as the production transport flushes at poll.
pub(crate) struct RelayHarness {
    pub(crate) world: CollisionWorld,
    pub(crate) mover_colliders: Vec<MoverCollider>,
    pub(crate) descriptors: Vec<EntityTypeDescriptor>,
    pub(crate) host_level_gravity: f32,
    host_environment_volumes: EnvironmentVolumes,
    host_fluid_table: FluidMovementTable,
    client_environment_volumes: EnvironmentVolumes,

    // --- Host ---
    pub(crate) server: NetServer,
    pub(crate) host_registry: EntityRegistry,
    pub(crate) host_pawn: EntityId,
    host_mover_states: MoverTickStateTable,
    pub(crate) command_queues: HostCommandQueues,
    pub(crate) owners: MovementOwners,
    weapon_owners: WeaponOwners,
    pub(crate) replicable: ReplicableSet,
    pub(crate) allocator: NetworkIdAllocator,
    pub(crate) server_replication: ServerReplication,
    server_state: HostStateReplication,
    pending_hit_declarations: PendingHitDeclarations,
    open_shots: OpenAuthorizedShots,
    host_slot_table: SlotTable,
    host_faction_sentiment: FactionSentimentState,
    host_last_sent_tuning: SentTuning,
    /// Completed host fixed ticks: the time-sync echo's server tick.
    pub(crate) host_tick: u32,
    last_emitted_snapshot_tick: Option<u32>,
    /// One record per host fixed tick: how the client's command resolved and
    /// the pawn's state after the tick.
    pub(crate) host_trace: Vec<HostTickTrace>,
    /// One record per host fixed tick: the client's queue around its
    /// resolution, read through the queue's test surface.
    pub(crate) queue_trace: Vec<QueueTickTrace>,
    pub(crate) post_movement: Option<HostPostMovement>,
    /// Movement for the host's other pawns, stepped each tick beside the
    /// client's: the host's own player, or another client's.
    pub(crate) companion_inputs: Vec<(EntityId, MovementInput)>,

    // --- Client ---
    /// The production client endpoint, its transport the relay `NetClient`
    /// and its time sync on the virtual clock.
    pub(crate) endpoint: NetEndpoint,
    pub(crate) client_registry: EntityRegistry,
    pub(crate) client_mover_states: MoverTickStateTable,
    client_slot_table: SlotTable,
    client_factions: FactionRegistry,
    client_faction_sentiment: RefCell<FactionSentimentState>,
    hit_zone_store: HitZoneStore,
    /// The client pawn, once its first baseline armed prediction.
    pub(crate) client_pawn: Option<EntityId>,
    /// A zero-HP entity in each registry that the full `simulate_tick` death
    /// sweep would despawn: its survival shows the movement-only paths never
    /// ran the registry-wide systems.
    host_bystander: EntityId,
    client_bystander: EntityId,
    /// Every own-pawn reconcile, in order.
    pub(crate) corrections: Vec<ClientCorrection>,
    /// Every snapshot the client applied, with the frame that applied it.
    pub(crate) applied_snapshots: Vec<(u64, AppliedSnapshotSample)>,
    /// The latest receive's final mover correction per mover.
    pub(crate) latest_mover_corrections: Vec<MoverCorrection>,
    /// Every mover the end of an unacked entry frame landed whole, with the
    /// frame that landed it (`client_end_frame`).
    pub(crate) end_frame_mover_corrections: Vec<(u64, MoverCorrection)>,
    /// Every mover a live tick reseeded from a sample it reached, with the
    /// frame (`client_reseed_reached_movers`).
    pub(crate) tick_mover_corrections: Vec<(u64, MoverCorrection)>,
    /// Every (acknowledged tick, assist-progress sample) the receive loop
    /// reported, in order.
    pub(crate) assist_samples: Vec<crate::AssistProgressSample>,
    /// The `client_tick` of the client's latest predicted command.
    pub(crate) last_client_tick: Option<u32>,

    // --- Link and clock ---
    pub(crate) to_server: PacketConditioner,
    pub(crate) to_client: PacketConditioner,
    /// Record every flushed datagram in [`Self::up_log`] / [`Self::down_log`].
    pub(crate) log_datagrams: bool,
    pub(crate) up_log: Vec<LoggedDatagram>,
    pub(crate) down_log: Vec<LoggedDatagram>,
    /// Drops host datagrams by content at their flush, on top of the link model.
    pub(crate) down_drop: Option<DatagramDrop>,
    /// Everything the client has emitted, counted at its flush.
    pub(crate) uplink_bytes: LinkBytes,
    /// Every Control message the client drained, in order, with its frame.
    pub(crate) drained_controls: Vec<(u64, DrainedControl)>,
    client_clock_us: Arc<AtomicU64>,
    /// Frames run so far.
    pub(crate) frame: u64,
    frame_dt: Duration,
    /// Sample remote entities through the production render clock
    /// (`client_sample_interpolation`) after every client receive. Off by
    /// default: the movement harness family never draws remotes.
    pub(crate) sample_remotes: bool,
    /// Sample remotes after the fixed tick, as the engine's frame does, so a
    /// predicted tick reads the pose the last frame drew. Off by default:
    /// [`Self::frame`] samples ahead of its tick.
    pub(crate) sample_after_tick: bool,
    /// The render tick each sampling frame presented at, `None` before time
    /// sync names one. One entry per frame while `sample_remotes` is on.
    pub(crate) render_ticks: Vec<Option<f64>>,
    /// Observer cues the client presented, each with its frame, while
    /// `sample_remotes` is on: held from arrival and released after sampling,
    /// as the engine's `release_observer_weapon_cues` does.
    pub(crate) presented_cues: Vec<(u64, postretro_net::wire::WeaponCue)>,
    /// Frames on which a remote projectile's contact flash fired, once per flash.
    pub(crate) flash_frames: Vec<u64>,
    /// Each contact flash's frame and point.
    pub(crate) flash_points: Vec<(u64, glam::Vec3)>,
    /// The launch point the engine's emergence pass resolves, run after
    /// sampling and cue release while `sample_remotes` is on. `None` runs no
    /// emergence pass, as a build without the offset.
    pub(crate) launch_point: Option<HarnessLaunchPoint>,
    /// The mover clock probe, run after every snapshot apply and predicted
    /// tick while set.
    pub(crate) mover_probe: Option<MoverClockProbe>,
    /// Rewrites each client command before it is predicted and sent, given the
    /// client tick it will be stamped with; it may send on the endpoint first,
    /// as a switch declaration rides Input ahead of its own command.
    pub(crate) client_command_hook: Option<ClientCommandHook>,
    /// While set, the host resolves through the production switch resolver
    /// (`host_resolve_remote_commands_with_switches`) and hands each tick's
    /// resolutions to this stand-in for the engine's host weapon machine.
    pub(crate) host_combat_hook: Option<HostCombatHook>,
}

/// A synthetic launch point for the relay client's emergence pass.
pub(crate) type HarnessLaunchPoint =
    Box<dyn FnMut(&EntityRegistry, super::LaunchShooter) -> Option<glam::Vec3>>;

/// See [`RelayHarness::client_command_hook`]: the endpoint, the client tick
/// the command will carry, and the command to rewrite.
pub(crate) type ClientCommandHook = Box<dyn FnMut(&mut NetEndpoint, u32, &mut SimCommand)>;

/// See [`RelayHarness::host_combat_hook`]: the host registry, the command
/// queues, this tick's resolutions and the host's in-tick counter.
pub(crate) type HostCombatHook = Box<
    dyn FnMut(
        &EntityRegistry,
        &mut HostCommandQueues,
        &[super::command_queue::ResolvedPawnCommand],
        u32,
    ),
>;

impl RelayHarness {
    /// A host whose pawn stands at [`START`] on [`floor_world`], and a client
    /// connected to it over `to_server` / `to_client` that has not yet joined:
    /// the first frames run its admission, parity and reveal on Control.
    pub(crate) fn new(to_server: LinkConfig, to_client: LinkConfig) -> Self {
        let descriptors = entity_descriptors();

        let mut host_registry = EntityRegistry::new();
        let host_pawn = host_registry.spawn(Transform {
            position: START,
            ..Transform::default()
        });
        host_registry.set_component(host_pawn, component()).unwrap();
        host_registry
            .set_component(host_pawn, net_slot_provenance())
            .unwrap();
        let mut owners = MovementOwners::new();
        owners.set(host_pawn, CLIENT_ID);
        let mut replicable = ReplicableSet::new();
        replicable.register(host_pawn);
        let mut allocator = NetworkIdAllocator::new();
        allocator.stamp(host_pawn);
        let host_bystander = spawn_dead_bystander(&mut host_registry);
        let mut client_registry = EntityRegistry::new();
        let client_bystander = spawn_dead_bystander(&mut client_registry);

        let (mut server, mut client) = relay_pair();
        server.add_relay_connection(CLIENT_ID, None);
        client.set_connected();

        let client_clock_us = Arc::new(AtomicU64::new(CLIENT_CLOCK_ORIGIN_US));
        let endpoint = NetEndpoint::Client {
            client: Box::new(client),
            replication: Box::new(ClientReplication::new()),
            time_sync: Box::new(ClientTimeSync::with_virtual_clock(Arc::clone(
                &client_clock_us,
            ))),
            interpolation_delay: InterpolationDelayState::new(),
            prediction: ClientPrediction::new(),
            state_slots: Box::new(ClientStateApply::new()),
            tuning: None,
            life_state_tables: Default::default(),
            tuning_generation: 0,
            applied_movement_tuning_generation: 0,
            next_switch_declaration_id: 0,
            pending_switch_declarations: VecDeque::new(),
            session_status: ClientSessionStatus::default(),
            spawn_pose_hint: Default::default(),
        };

        Self {
            world: floor_world(),
            mover_colliders: Vec::new(),
            descriptors,
            host_level_gravity: GRAVITY,
            host_environment_volumes: EnvironmentVolumes::empty(),
            host_fluid_table: FluidMovementTable::default(),
            client_environment_volumes: EnvironmentVolumes::empty(),
            server,
            host_registry,
            host_pawn,
            host_mover_states: MoverTickStateTable::default(),
            command_queues: HostCommandQueues::new(),
            owners,
            weapon_owners: WeaponOwners::new(),
            replicable,
            allocator,
            server_replication: ServerReplication::new(),
            server_state: HostStateReplication::new(),
            pending_hit_declarations: PendingHitDeclarations::new(),
            open_shots: OpenAuthorizedShots::new(),
            host_slot_table: SlotTable::new(),
            host_faction_sentiment: FactionSentimentState::default(),
            host_last_sent_tuning: SentTuning::default(),
            host_tick: 0,
            last_emitted_snapshot_tick: None,
            host_trace: Vec::new(),
            queue_trace: Vec::new(),
            post_movement: None,
            companion_inputs: Vec::new(),
            endpoint,
            client_registry,
            client_mover_states: MoverTickStateTable::default(),
            client_slot_table: SlotTable::new(),
            client_factions: FactionRegistry::default(),
            client_faction_sentiment: RefCell::new(FactionSentimentState::default()),
            hit_zone_store: HitZoneStore::new(),
            client_pawn: None,
            host_bystander,
            client_bystander,
            corrections: Vec::new(),
            applied_snapshots: Vec::new(),
            latest_mover_corrections: Vec::new(),
            end_frame_mover_corrections: Vec::new(),
            tick_mover_corrections: Vec::new(),
            assist_samples: Vec::new(),
            last_client_tick: None,
            to_server: PacketConditioner::new(to_server),
            to_client: PacketConditioner::new(to_client),
            log_datagrams: false,
            up_log: Vec::new(),
            down_log: Vec::new(),
            down_drop: None,
            uplink_bytes: LinkBytes::default(),
            drained_controls: Vec::new(),
            client_clock_us,
            frame: 0,
            frame_dt: Duration::ZERO,
            sample_remotes: false,
            sample_after_tick: false,
            render_ticks: Vec::new(),
            presented_cues: Vec::new(),
            flash_frames: Vec::new(),
            flash_points: Vec::new(),
            launch_point: None,
            mover_probe: None,
            client_command_hook: None,
            host_combat_hook: None,
        }
    }

    /// Give the shared player descriptor a vault block.
    pub(crate) fn with_player_vault(self, vault: VaultParams) -> Self {
        self.with_player_movement(|movement| movement.vault = Some(vault))
    }

    /// Edit the shared player descriptor's movement and rematerialize the host
    /// pawn from it, before the client joins.
    pub(crate) fn with_player_movement(
        mut self,
        edit: impl FnOnce(&mut PlayerMovementDescriptor),
    ) -> Self {
        if let Some(movement) = self.descriptors[0].movement.as_mut() {
            edit(movement);
        }
        let movement = self.descriptors[0]
            .movement
            .as_ref()
            .expect("the shared player descriptor has movement");
        self.host_registry
            .set_component(
                self.host_pawn,
                PlayerMovementComponent::from_descriptor(movement),
            )
            .unwrap();
        self
    }

    /// Drop the player's slide block, on the descriptor and the host pawn,
    /// before the client joins. The full tuning payload exceeds one 1200-byte
    /// slice, so a join carries it in several Control datagrams. These tests
    /// time deliveries, or script losses, of single datagrams; without the
    /// block, which a pawn that never slides does not read, the payload shares
    /// one with the join's other messages.
    pub(crate) fn without_player_slide(mut self) -> Self {
        for descriptor in &mut self.descriptors {
            if let Some(movement) = descriptor.movement.as_mut() {
                movement.slide = None;
            }
        }
        let movement = self.descriptors[0]
            .movement
            .as_ref()
            .expect("the shared player descriptor has movement");
        self.host_registry
            .set_component(
                self.host_pawn,
                PlayerMovementComponent::from_descriptor(movement),
            )
            .unwrap();
        self
    }

    /// Replace the host's fluid table, which rides every tuning payload: a
    /// level declaring many fluids makes the payload span several slices.
    pub(crate) fn with_host_fluids(mut self, fluids: FluidMovementTable) -> Self {
        self.host_fluid_table = fluids;
        self
    }

    /// Spawn a host entity that replicates to the client, at `transform`.
    /// Returns it with its network id.
    pub(crate) fn spawn_replicated_host_entity(
        &mut self,
        transform: Transform,
    ) -> (EntityId, super::NetworkId) {
        let entity = self.host_registry.spawn(transform);
        self.replicable.register(entity);
        let network_id = self.allocator.stamp(entity);
        (entity, network_id)
    }

    /// Spawn a host projectile presentation (`projectile:bolt`, shot by pawn 1
    /// at `start_tick`) and register it for replication, as the host mirrors a
    /// gameplay projectile. Returns it with its network id.
    pub(crate) fn spawn_replicated_host_projectile(
        &mut self,
        transform: Transform,
        start_tick: u32,
    ) -> (EntityId, super::NetworkId) {
        self.spawn_replicated_host_projectile_shot_by(transform, start_tick, 1)
    }

    /// Spawn a replicated player pawn the client maps as a remote player:
    /// movement-bearing, on `spawn_path` (`PlayerSpawn` for the host's own pawn,
    /// `NetworkSlot` for another client's), owned by no client of this harness.
    pub(crate) fn spawn_replicated_host_shooter(
        &mut self,
        transform: Transform,
        spawn_path: postretro_entities::provenance::DescriptorSpawnPath,
    ) -> (EntityId, super::NetworkId) {
        let entity = self.host_registry.spawn(transform);
        self.host_registry
            .set_component(entity, component())
            .unwrap();
        let mut provenance = net_slot_provenance();
        provenance.spawn_path = spawn_path;
        self.host_registry
            .set_component(entity, provenance)
            .unwrap();
        self.replicable.register(entity);
        let network_id = self.allocator.stamp(entity);
        (entity, network_id)
    }

    /// [`Self::spawn_replicated_host_projectile`], shot by the pawn whose
    /// network id is `pawn`.
    pub(crate) fn spawn_replicated_host_projectile_shot_by(
        &mut self,
        transform: Transform,
        start_tick: u32,
        pawn: u32,
    ) -> (EntityId, super::NetworkId) {
        use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
        let entity = self.host_registry.spawn(transform);
        self.host_registry
            .set_component(
                entity,
                DescriptorProvenance {
                    canonical_name: "bolt".into(),
                    owned_components: Default::default(),
                    map_overrides: Default::default(),
                    spawn_path: DescriptorSpawnPath::ProjectilePresentation,
                },
            )
            .unwrap();
        self.replicable.register_projectile_presentation(
            entity,
            postretro_net::wire::WireProjectilePresentation {
                sprite_size: None,
                model_scale: 1.0,
                shot_id: Some(postretro_net::wire::WireShotId {
                    pawn,
                    start_tick,
                    lane: 0,
                    ordinal: 0,
                }),
            },
        );
        let network_id = self.allocator.stamp(entity);
        (entity, network_id)
    }

    /// Whether both zero-HP bystanders are still alive: neither peer's
    /// movement path ran the full `simulate_tick` death sweep.
    pub(crate) fn bystanders_alive(&self) -> bool {
        self.host_registry.exists(self.host_bystander)
            && self.client_registry.exists(self.client_bystander)
    }

    /// The distance between the client's predicted pawn and the host's, once
    /// the client has armed.
    pub(crate) fn position_error(&self) -> Option<f32> {
        let client = self
            .client_registry
            .get_component::<Transform>(self.client_pawn?)
            .ok()?
            .position;
        let host = self
            .host_registry
            .get_component::<Transform>(self.host_pawn)
            .ok()?
            .position;
        Some((client - host).length())
    }

    /// The client pawn's predicted movement state, once armed.
    pub(crate) fn client_movement_state(&self) -> Option<MovementStateKind> {
        let pawn = self.client_pawn?;
        self.client_registry
            .get_component::<PlayerMovementComponent>(pawn)
            .ok()
            .map(|movement| movement.movement_state.kind())
    }

    /// One 60 Hz frame: the host's frame, then the client's, each running one
    /// fixed tick. The client predicts and sends `command`.
    pub(crate) fn frame(&mut self, command: &SimCommand) {
        self.advance_clock();
        self.host_frame();
        self.client_frame(command);
    }

    /// `frames` 60 Hz host frames while the client polls its transport at
    /// `client_poll_hz`, as a client rendering faster than the fixed tick does.
    /// Every client poll receives and reconciles; only the poll a fixed tick
    /// falls due on predicts and sends `command(tick)`, `tick` counting the
    /// client's fixed ticks as [`Self::frame`]'s frame index does. A host frame
    /// and a client poll at one instant run host first, as in [`Self::frame`].
    /// renet resends an unacked message on any poll at least its resend
    /// interval after the last send, so this is the upstream cost of a fast
    /// renderer. Measurement only: the run may end with the client a fixed tick
    /// behind the host, and its records name the host frame.
    pub(crate) fn run_with_client_poll_rate(
        &mut self,
        frames: u64,
        client_poll_hz: u64,
        mut command: impl FnMut(u64) -> SimCommand,
    ) {
        let start_us = frame_start_us(self.frame);
        let end_us = frame_start_us(self.frame + frames);
        let poll_us = |poll: u64| poll * 1_000_000 / client_poll_hz;
        let mut next_poll = start_us * client_poll_hz / 1_000_000 + 1;
        let (mut link_us, mut host_polled_us, mut client_polled_us) =
            (start_us, start_us, start_us);
        let mut client_ticks = self.frame;
        loop {
            let host_next_us = frame_start_us(self.frame + 1);
            let client_next_us = poll_us(next_poll);
            let now_us = host_next_us.min(client_next_us);
            if now_us > end_us {
                break;
            }
            let elapsed_ms: VirtualMillis = now_us / 1000 - link_us / 1000;
            self.to_server.advance(elapsed_ms);
            self.to_client.advance(elapsed_ms);
            link_us = now_us;
            self.client_clock_us
                .store(CLIENT_CLOCK_ORIGIN_US + now_us, Ordering::Relaxed);
            if host_next_us <= client_next_us {
                self.frame += 1;
                self.frame_dt = Duration::from_micros(now_us - host_polled_us);
                host_polled_us = now_us;
                self.host_frame();
            } else {
                next_poll += 1;
                self.frame_dt = Duration::from_micros(now_us - client_polled_us);
                client_polled_us = now_us;
                self.client_poll_and_receive();
                if frame_start_us(client_ticks + 1) <= now_us {
                    client_ticks += 1;
                    self.client_fixed_tick(&command(client_ticks));
                }
            }
        }
    }

    /// Run frames of `command` until the client predicts with an armed pawn and
    /// installed host tuning, and the host has resolved one of its commands for
    /// real, or `max_frames` pass. Returns whether it got there.
    pub(crate) fn run_until_predicting(&mut self, command: &SimCommand, max_frames: u64) -> bool {
        for _ in 0..max_frames {
            self.frame(command);
            let resolved_real = self.host_trace.iter().any(|trace| {
                trace.resolved.as_ref().is_some_and(|resolved| {
                    resolved.source == super::command_queue::ResolutionSource::Real
                })
            });
            if resolved_real && self.client_pawn.is_some() && self.client_tuning().is_some() {
                return true;
            }
        }
        false
    }

    /// Join idle and start predicting within [`JOIN_FRAMES_MAX`] frames.
    pub(crate) fn join(&mut self) {
        assert!(
            self.run_until_predicting(&idle_command(), JOIN_FRAMES_MAX),
            "the client joins and predicts within {JOIN_FRAMES_MAX} frames"
        );
    }

    /// Script the loss of the next Input datagram the client flushes: the one
    /// carrying what it sent this frame, which leaves at the next frame's poll.
    /// Turns datagram logging on, so [`Self::uplink_input`] can read the lost
    /// datagram back. Returns its index among the client's Input datagrams.
    pub(crate) fn drop_next_client_input_datagram(&mut self) -> u64 {
        self.log_datagrams = true;
        let index = self.to_server.enqueued_on_channel(Channel::Input);
        self.to_server.script_drop(ScriptedDrop::NthOnChannel {
            channel: Channel::Input,
            index,
        });
        index
    }

    /// The client messages the `index`th uplink Input datagram carried, read
    /// from the datagram log.
    pub(crate) fn uplink_input(&self, index: u64) -> Vec<ClientMessage> {
        client_inputs(Self::logged_input(&self.up_log, index))
    }

    /// The host messages the `index`th downlink Input datagram carried, read
    /// from the datagram log.
    pub(crate) fn downlink_input(&self, index: u64) -> Vec<ServerMessage> {
        server_inputs(Self::logged_input(&self.down_log, index))
    }

    fn logged_input(log: &[LoggedDatagram], index: u64) -> &LoggedDatagram {
        log.iter()
            .find(|datagram| {
                datagram.channel == Some(Channel::Input) && datagram.index == Some(index)
            })
            .unwrap_or_else(|| panic!("Input datagram {index} was flushed with logging on"))
    }

    /// The client's time sync: its clock and estimator.
    pub(crate) fn time_sync(&self) -> &ClientTimeSync {
        match &self.endpoint {
            NetEndpoint::Client { time_sync, .. } => time_sync,
            NetEndpoint::Host { .. } => unreachable!("the relay endpoint is a client"),
        }
    }

    /// The client's monotonic clock now, in microseconds.
    pub(crate) fn client_clock_us(&self) -> u64 {
        self.client_clock_us.load(Ordering::Relaxed)
    }

    /// Both peers still hold the slot participating: nothing disconnected it.
    pub(crate) fn both_participating(&self) -> bool {
        let NetEndpoint::Client { client, .. } = &self.endpoint else {
            unreachable!("the relay endpoint is a client");
        };
        client.is_participating() && self.server.is_participating(CLIENT_ID)
    }

    /// Cut both directions for `duration_ms` from now: every datagram either
    /// peer flushes in that window is lost, retransmissions included. Returns
    /// the window in conditioner milliseconds.
    pub(crate) fn script_outage(
        &mut self,
        duration_ms: VirtualMillis,
    ) -> (VirtualMillis, VirtualMillis) {
        let start = self.to_server.now();
        debug_assert_eq!(start, self.to_client.now(), "both links share one clock");
        let end = start + duration_ms;
        for link in [&mut self.to_server, &mut self.to_client] {
            link.script_drop(ScriptedDrop::Window { start, end });
        }
        (start, end)
    }

    /// The client's installed host tuning.
    pub(crate) fn client_tuning(&self) -> Option<&TuningPayload> {
        match &self.endpoint {
            NetEndpoint::Client { tuning, .. } => tuning.as_deref(),
            NetEndpoint::Host { .. } => None,
        }
    }

    /// Advance the virtual clock one 60 Hz frame. The conditioners keep whole
    /// milliseconds; the transports and the client clock see the exact frame.
    fn advance_clock(&mut self) {
        let previous_us = frame_start_us(self.frame);
        self.frame += 1;
        let now_us = frame_start_us(self.frame);
        let elapsed_ms: VirtualMillis = now_us / 1000 - previous_us / 1000;
        self.to_server.advance(elapsed_ms);
        self.to_client.advance(elapsed_ms);
        self.client_clock_us
            .store(CLIENT_CLOCK_ORIGIN_US + now_us, Ordering::Relaxed);
        self.frame_dt = Duration::from_micros(now_us - previous_us);
    }

    /// The host frame in `net_poll_and_apply` → fixed tick →
    /// `net_serialize_and_send` order.
    fn host_frame(&mut self) {
        self.host_frame_with_ticks(1);
    }

    /// A host frame that runs `ticks` fixed ticks, as a host frame whose
    /// accumulator drained that many does: one poll and Input drain (the
    /// time-sync echo reads the tick count at the poll), the ticks, then one
    /// send. `frame_dt` is the time since the host's previous poll.
    pub(crate) fn host_frame_with_dt(&mut self, ticks: u32, frame_dt: Duration) {
        self.frame_dt = frame_dt;
        self.host_frame_with_ticks(ticks);
    }

    fn host_frame_with_ticks(&mut self, ticks: u32) {
        // Poll: the relay half of `NetServer::update`, which flushes everything
        // queued since the previous poll.
        self.server.update_connections(self.frame_dt);
        for packet in self.to_server.take_ready() {
            self.server.process_packet_from(&packet, CLIENT_ID);
        }
        let poll = self.server.poll_handshakes();
        let packets = self.server.packets_to_send(CLIENT_ID);
        flush(
            &mut self.to_client,
            packets,
            self.frame,
            self.log_datagrams.then_some(&mut self.down_log),
            self.down_drop.as_mut(),
            None,
        );
        for event in &poll.lifecycle {
            match event {
                // The pawn already exists; entry registers the slot for
                // replication and sends its tuning, as production's
                // participation entry does.
                SlotEvent::Participating { client_id } => {
                    if self.server.is_current_participation_entry(event) {
                        self.server_replication.register_client(*client_id);
                        self.server_state.register_client(*client_id);
                        self.host_send_tuning_if_changed();
                    }
                }
                // The slot-scoped half of production's exit cleanup
                // (`host_handle_transport_disconnect`). The pawn stays, since
                // this harness has no spawn path, but replication, the command
                // queue and the tuning dedupe go, so re-entry sends afresh.
                SlotEvent::Demoted { client_id, .. } | SlotEvent::Closed { client_id, .. } => {
                    self.server_replication.remove_client(*client_id);
                    self.server_state.remove_client(*client_id);
                    self.command_queues.remove_client(*client_id);
                    self.host_last_sent_tuning.remove(*client_id);
                }
            }
        }
        let server_tick = self.host_tick;
        for client_id in self.server.participating_clients() {
            host_handle_client_messages(
                &mut self.server,
                &mut self.server_replication,
                &mut self.server_state,
                &mut self.command_queues,
                &self.owners,
                &mut self.pending_hit_declarations,
                &mut self.open_shots,
                client_id,
                server_tick,
                u64::from(server_tick) * SERVER_TICK_MICROS,
            );
        }

        let mut snapshot_due = false;
        for _ in 0..ticks {
            self.host_fixed_tick();
            if let Some(post_movement) = self.post_movement.as_mut() {
                post_movement(&mut self.host_registry, self.host_pawn, self.host_tick);
            }
            complete_host_fixed_tick(&mut self.host_tick, &mut snapshot_due);
        }

        // Serialize: changed tuning queues ahead of the snapshot it shapes, for
        // a participating slot only, as `host_resend_changed_tuning` sends it.
        if self.server.is_participating(CLIENT_ID) {
            self.host_send_tuning_if_changed();
        }
        host_replicate(
            &self.host_registry,
            &self.host_slot_table,
            &self.host_faction_sentiment,
            &Default::default(),
            &Default::default(),
            &Default::default(),
            &[],
            &ReplicatedSlotIdentity::default(),
            &mut self.server,
            &mut self.allocator,
            &mut self.server_replication,
            &mut self.server_state,
            &self.replicable,
            &self.owners,
            &self.weapon_owners,
            &mut self.command_queues,
            None,
            production_snapshot_stamp(self.host_tick),
            0.0,
            0,
            snapshot_due,
            &mut self.last_emitted_snapshot_tick,
            &Default::default(),
            &Default::default(),
            None,
        );
    }

    /// The host's movement tick for the client pawn: one command resolved by the
    /// gap policy, then the multi-pawn movement seam.
    fn host_fixed_tick(&mut self) {
        self.host_registry.snapshot_transforms();
        run_kinematic_mover_tick(&mut self.host_registry, &mut self.host_mover_states, DT);
        let before = self.command_queues.queue_state_for_test(CLIENT_ID);
        let resolved = if let Some(combat) = self.host_combat_hook.as_mut() {
            let resolved = super::host_resolve_remote_commands_with_switches(
                &mut self.host_registry,
                &mut self.server,
                &self.owners,
                &mut self.command_queues,
                &mut self.weapon_owners,
                false,
                DT,
                self.host_tick,
            );
            combat(
                &self.host_registry,
                &mut self.command_queues,
                &resolved,
                self.host_tick,
            );
            resolved
        } else {
            host_resolve_remote_commands_in_registry(
                &self.owners,
                &mut self.command_queues,
                &self.host_registry,
            )
        };
        let after = self.command_queues.queue_state_for_test(CLIENT_ID);
        self.queue_trace.push(QueueTickTrace {
            server_tick: self.host_tick,
            cursor_before: before.as_ref().and_then(|state| state.resolved_cursor),
            cursor_after: after.as_ref().and_then(|state| state.resolved_cursor),
            pending_after: after.map_or(0, |state| state.pending_ticks.len()),
            source: resolved.first().map(|resolved| resolved.source),
            newest_client_tick: self.last_client_tick,
            playout: self.command_queues.playout_diagnostics(CLIENT_ID),
        });
        let pawn_inputs = resolved
            .iter()
            .map(|resolved| (resolved.pawn, resolved.command.movement.clone()))
            .chain(self.companion_inputs.iter().cloned())
            .collect::<Vec<_>>();
        let collision = CombinedCollisionWorld::new(
            &self.world,
            &self.mover_colliders,
            &self.host_mover_states,
            MovingBody::Player,
        );
        crate::sim::run_host_movement_tick(
            &mut self.host_registry,
            &collision,
            EnvironmentView::new(
                self.host_level_gravity,
                &self.host_environment_volumes,
                self.host_fluid_table.viscosities(),
            ),
            &pawn_inputs,
            DT,
        );
        self.host_trace.push(HostTickTrace::capture(
            &self.host_registry,
            self.host_pawn,
            self.host_tick,
            resolved.first().cloned(),
        ));
    }

    /// The whole tuning the host holds for its pawn now.
    pub(crate) fn host_tuning(&self) -> TuningPayload {
        // Use the same lowered mod table that the production host supplies.
        let life_states = self
            .descriptors
            .iter()
            .find_map(|descriptor| descriptor.life_states.as_ref());
        let life_names: Vec<String> = life_states
            .map(|states| states.state_ids.keys().cloned().collect())
            .unwrap_or_default();
        let life_revision = life_states.map_or(0, |states| states.table_revision);
        tuning_payload_for_pawn(
            &self.host_registry,
            self.host_pawn,
            &self.descriptors,
            None,
            &EnvironmentTuning {
                level_gravity: self.host_level_gravity,
                fluids: self.host_fluid_table.clone(),
                status_names: Vec::new(),
            },
            &life_names,
            life_revision,
        )
    }

    fn host_send_tuning_if_changed(&mut self) {
        let payload = self.host_tuning();
        host_send_tuning_if_changed(
            &mut self.server,
            &mut self.host_last_sent_tuning,
            CLIENT_ID,
            payload,
            self.host_tick,
        );
    }

    /// The client frame in production order: the transport poll, Control, time
    /// sync, snapshot receive and reconcile, then the fixed tick that predicts
    /// and sends `command` and decays the presentation offset once.
    fn client_frame(&mut self, command: &SimCommand) {
        self.client_poll_and_receive();
        if self.sample_remotes && !self.sample_after_tick {
            self.client_sample_remotes();
        }
        self.client_fixed_tick(command);
        self.client_end_frame();
        if self.sample_remotes && self.sample_after_tick {
            self.client_sample_remotes();
        }
    }

    /// The engine's frame close after the fixed ticks
    /// (`App::client_end_frame`): the end of an unacked entry frame rebases
    /// the clock and lands movers whole; their corrections publish and settle
    /// as an apply's do.
    fn client_end_frame(&mut self) {
        let corrections =
            super::client_end_frame(Some(&mut self.endpoint), &mut self.client_registry, DT);
        for correction in &corrections {
            self.client_mover_states
                .publish(correction.mover_id, correction.authoritative_state);
        }
        let _ = super::settle_mover_correction_snaps(
            &mut self.client_registry,
            &corrections,
            &self.mover_colliders,
        );
        let frame = self.frame;
        self.end_frame_mover_corrections.extend(
            corrections
                .into_iter()
                .map(|correction| (frame, correction)),
        );
        if let Some(probe) = self.mover_probe.as_mut() {
            let NetEndpoint::Client {
                replication,
                prediction,
                ..
            } = &self.endpoint
            else {
                unreachable!("the relay endpoint is a client");
            };
            probe.on_end_frame_rebase(self.frame, &self.client_registry, prediction, replication);
        }
    }

    /// A client frame in the engine's `frame_loop::redraw` order, for a frame
    /// whose accumulator drained `ticks`: the poll and snapshot apply, then
    /// production's snap settle for the movers it corrected, `ticks` fixed
    /// ticks predicting `command(i)`, then the mover glides advance by
    /// `frame_dt` and, while `sample_remotes` is on, remotes sample at the
    /// frame's `alpha`. `frame_dt` is the time since the client's previous
    /// poll; the frame counter, the client's local tick, advances by one.
    pub(crate) fn client_frame_with_ticks(
        &mut self,
        ticks: u32,
        frame_dt: Duration,
        alpha: f32,
        mut command: impl FnMut(u32) -> SimCommand,
    ) {
        self.frame += 1;
        self.frame_dt = frame_dt;
        self.client_poll_and_receive();
        let _ = super::settle_mover_correction_snaps(
            &mut self.client_registry,
            &self.latest_mover_corrections,
            &self.mover_colliders,
        );
        for tick in 0..ticks {
            self.client_fixed_tick(&command(tick));
        }
        self.client_end_frame();
        super::advance_mover_correction_glides(&mut self.client_registry, frame_dt.as_secs_f32());
        if self.sample_remotes {
            self.client_sample_remotes_at(alpha);
        }
        if let Some(probe) = self.mover_probe.as_mut() {
            let NetEndpoint::Client {
                replication,
                prediction,
                ..
            } = &self.endpoint
            else {
                unreachable!("the relay endpoint is a client");
            };
            probe.on_frame_end(self.frame, &self.client_registry, prediction, replication);
        }
    }

    /// Set the client's monotonic clock, which its time sync reads, to
    /// `local_us` past its origin.
    pub(crate) fn set_client_clock_us(&self, local_us: u64) {
        self.client_clock_us
            .store(CLIENT_CLOCK_ORIGIN_US + local_us, Ordering::Relaxed);
    }

    /// The engine's `net_sample_remote_interpolation`: present every remote at
    /// the render tick time sync and the interpolation delay name this frame.
    fn client_sample_remotes(&mut self) {
        self.client_sample_remotes_at(1.0);
    }

    /// [`Self::client_sample_remotes`] with riders placed through movers'
    /// presented poses at `mover_alpha`.
    fn client_sample_remotes_at(&mut self, mover_alpha: f32) {
        let NetEndpoint::Client {
            replication,
            time_sync,
            interpolation_delay,
            ..
        } = &mut self.endpoint
        else {
            unreachable!("the relay endpoint is a client");
        };
        let presented = super::client_sample_interpolation(
            &mut self.client_registry,
            replication,
            time_sync,
            interpolation_delay,
            self.frame_dt.as_secs_f64(),
            self.frame as f64 / 60.0,
            mover_alpha,
        );
        self.render_ticks.push(presented.render_server_tick);
        let mut released = Vec::new();
        replication.release_observer_weapon_cues(
            &mut self.client_registry,
            presented.render_server_tick,
            &mut released,
        );
        let frame = self.frame;
        let flashes = replication.take_projectile_flashes();
        self.flash_frames
            .extend(std::iter::repeat_n(frame, flashes.len()));
        self.flash_points.extend(
            flashes
                .iter()
                .map(|flash| (frame, flash.transform.position)),
        );
        self.presented_cues
            .extend(released.into_iter().map(|cue| (frame, cue)));
        // The engine's emergence pass, after every avatar writer.
        if let Some(launch_point) = self.launch_point.as_mut() {
            super::seed_emergence_offsets(
                &mut self.endpoint,
                &mut self.client_registry,
                0.0,
                |registry, shooter| launch_point(registry, shooter),
            );
        }
    }

    /// The part of a client frame every render frame runs, fixed tick due or
    /// not: the transport poll, Control, time sync, snapshot receive and
    /// reconcile.
    fn client_poll_and_receive(&mut self) {
        let controls = {
            let NetEndpoint::Client { client, .. } = &mut self.endpoint else {
                unreachable!("the relay endpoint is a client");
            };
            // The relay half of `NetClient::update`.
            client.update_connections(self.frame_dt);
            for packet in self.to_client.take_ready() {
                client.process_packet(&packet);
            }
            flush(
                &mut self.to_server,
                client.packets_to_send(),
                self.frame,
                self.log_datagrams.then_some(&mut self.up_log),
                None,
                Some(&mut self.uplink_bytes),
            );
            client.drain_control()
        };
        for control in controls {
            match control {
                ServerControlMessage::Tuning(bytes) => {
                    let level_gravity = carried_level_gravity(&bytes);
                    self.drained_controls
                        .push((self.frame, DrainedControl::Tuning { level_gravity }));
                    self.endpoint.install_tuning_payload(
                        &bytes,
                        &mut self.client_registry,
                        &self.descriptors,
                    );
                }
                // Production's Holding arm: demotion drops the installed
                // tuning and every mapped entity, the armed pawn included.
                ServerControlMessage::Divergence(DivergenceReason::Holding(_)) => {
                    self.drained_controls
                        .push((self.frame, DrainedControl::Holding));
                    self.endpoint.demote_client_state(&mut self.client_registry);
                    self.client_pawn = None;
                }
                _ => {}
            }
        }

        self.client_receive();
    }

    /// The client's fixed tick: movers, then the predicted tick that sends
    /// `command`, then one presentation-offset decay.
    fn client_fixed_tick(&mut self, command: &SimCommand) {
        let hooked;
        let command = match self.client_command_hook.as_mut() {
            Some(hook) => {
                let NetEndpoint::Client { prediction, .. } = &self.endpoint else {
                    unreachable!("the relay endpoint is a client");
                };
                let client_tick = prediction.peek_next_client_tick();
                let mut rewritten = command.clone();
                hook(&mut self.endpoint, client_tick, &mut rewritten);
                hooked = rewritten;
                &hooked
            }
            None => command,
        };
        // As the engine's live mover tick does: a mover held at a first-bound
        // sample stands still, and a waiting sample the movers reached takes
        // over before the pawn predicts against them.
        let held = super::client_held_mover_entities(Some(&self.endpoint));
        client_tick_loaded_movers(
            &mut self.client_registry,
            &mut self.client_mover_states,
            &held,
            DT,
        );
        let reseeded = super::client_reseed_reached_movers(
            Some(&mut self.endpoint),
            &mut self.client_registry,
            DT,
        );
        for correction in &reseeded {
            self.client_mover_states
                .publish(correction.mover_id, correction.authoritative_state);
        }
        let _ = super::settle_mover_correction_snaps(
            &mut self.client_registry,
            &reseeded,
            &self.mover_colliders,
        );
        let frame = self.frame;
        self.tick_mover_corrections
            .extend(reseeded.into_iter().map(|correction| (frame, correction)));
        {
            let NetEndpoint::Client {
                client,
                prediction,
                replication,
                tuning,
                ..
            } = &mut self.endpoint
            else {
                unreachable!("the relay endpoint is a client");
            };
            let collision = CombinedCollisionWorld::new(
                &self.world,
                &self.mover_colliders,
                &self.client_mover_states,
                MovingBody::Player,
            );
            let result = client_predict_tick(
                &mut self.client_registry,
                client,
                prediction,
                ClientPredictionTickContext {
                    command,
                    collision: &collision,
                    replication,
                    environment_volumes: &self.client_environment_volumes,
                    host_tuning: tuning.as_deref(),
                    tick_dt: DT,
                },
            );
            self.last_client_tick = Some(result.client_tick);
            if let Some(probe) = self.mover_probe.as_mut() {
                probe.on_tick(
                    self.frame,
                    &self.client_registry,
                    prediction,
                    replication,
                    result.client_tick,
                );
            }
        }
        client_decay_local_correction(Some(&mut self.endpoint));
    }

    /// Time sync, then every snapshot through `client_receive_and_apply`, whose
    /// acks and refresh requests go out on Input.
    fn client_receive(&mut self) {
        let NetEndpoint::Client {
            client,
            replication,
            time_sync,
            prediction,
            state_slots,
            tuning,
            life_state_tables,
            tuning_generation,
            applied_movement_tuning_generation,
            ..
        } = &mut self.endpoint
        else {
            unreachable!("the relay endpoint is a client");
        };
        // The client's local tick is its frame counter, as the engine's is.
        let _shot_facts = client_drive_time_sync(client, time_sync, self.frame as u32);
        let collision = CombinedCollisionWorld::new(
            &self.world,
            &self.mover_colliders,
            &self.client_mover_states,
            MovingBody::Player,
        );
        let outcome = client_receive_and_apply(
            &mut self.client_registry,
            &mut self.client_slot_table,
            &self.client_factions,
            &self.client_faction_sentiment,
            &Default::default(),
            &Default::default(),
            &ReplicatedSlotIdentity::default(),
            client,
            replication,
            state_slots,
            prediction,
            &self.descriptors,
            &self.hit_zone_store,
            &Default::default(),
            None,
            &collision,
            &self.client_environment_volumes,
            DT,
            self.frame_dt,
            tuning
                .as_deref()
                .and_then(|payload| payload.movement.as_ref()),
            tuning.as_deref(),
            *applied_movement_tuning_generation != *tuning_generation,
            &mut NoPresentationBindings,
            0.0,
            time_sync.rtt_micros(),
            life_state_tables,
        );
        // Cues are held on arrival, after snapshot apply, as the engine's
        // `net_poll_and_apply` holds them; they release after sampling.
        if self.sample_remotes {
            replication.hold_observer_weapon_cues(time_sync.drain_weapon_cues());
        }
        if let Some(armed) = &outcome.armed_local_pawn {
            self.client_pawn = Some(armed.entity_id);
            if tuning
                .as_deref()
                .and_then(|payload| payload.movement.as_ref())
                .is_some()
            {
                *applied_movement_tuning_generation = *tuning_generation;
            }
        }
        self.assist_samples
            .extend_from_slice(&outcome.assist_progress_samples);
        let frame = self.frame;
        self.applied_snapshots.extend(
            outcome
                .applied_snapshots
                .iter()
                .map(|sample| (frame, sample.clone())),
        );
        self.latest_mover_corrections = outcome.mover_corrections.clone();
        let movement_state = self.client_movement_state();
        self.corrections.extend(
            outcome
                .local_corrections
                .iter()
                .map(|&sample| ClientCorrection {
                    frame,
                    sample,
                    movement_state,
                }),
        );
        if let Some(probe) = self.mover_probe.as_mut() {
            let NetEndpoint::Client {
                replication,
                prediction,
                ..
            } = &mut self.endpoint
            else {
                unreachable!("the relay endpoint is a client");
            };
            probe.on_apply(
                frame,
                &self.client_registry,
                prediction,
                replication,
                &outcome.applied_snapshots,
            );
        }
    }
}
