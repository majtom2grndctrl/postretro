// Engine-side netcode glue: role selection, `NetworkId <-> EntityId` maps,
// connection-slot lifecycle, game-logic-owned host serialize/client apply,
// interpolation, prediction, and reconciliation. This is the sole engine code
// that mutates the registry for replication.
// See: context/lib/networking.md

#![deny(unsafe_code)]

mod activation_edges;
pub use activation_edges::LaneRefusal;
pub mod activation_ledger;
mod shot_records;
#[cfg(test)]
use shot_records::MAX_PENDING_HIT_DECLARATIONS_PER_CLIENT;
pub use shot_records::{OpenAuthorizedShots, PendingHitDeclaration, PendingHitDeclarations};

// Simulation dependencies stay private to this crate. The established internal
// paths keep the moved modules readable without re-exporting sim's API from
// the higher netcode layer.
pub(crate) use postretro_physics::{collision, kinematic_mover, movement};
pub(crate) use postretro_sim::{
    emission, impact_policy, presentation_pool, scripting, sim, sprite_collection, weapon,
};
#[cfg(test)]
pub(crate) use postretro_sim::{
    frame_timing, impact_effects, spawner, trigger_bindings, trigger_commands, trigger_pools,
    trigger_system,
};
pub(crate) mod scripting_systems {
    pub(crate) use postretro_sim::scripting_systems::*;
}
extern crate self as netcode;

use std::collections::VecDeque;

mod asks;
mod carried_name;
mod client;
mod client_accepts;
pub use client_accepts::{ActivationAccept, ClientAccepts};
mod client_attack_mode;
pub use client_attack_mode::ClientAttackModeSelections;
mod client_clock;
mod client_spawn_pose_hint;
mod client_switch;
mod command_queue;
pub mod lead_control;
#[cfg(any(test, feature = "test-support"))]
pub use command_queue::CommandQueueTestState;
mod declared_contact;
mod descriptor_class;
pub use descriptor_class::{ReplicatedDescriptorClass, is_host_replicated_descriptor_entity};
mod presentation_state;
pub use presentation_state::validate_presentation_override;
mod emergence_blend;
pub use emergence_blend::LaunchShooter;
mod endpoint;
mod ghost_audio_wire;
pub use ghost_audio_wire::{ghost_audio_from_wire, ghost_audio_to_wire};
mod ghost_link_wire;
pub use ghost_link_wire::{ghost_color_filter_from_wire, ghost_link_state_to_wire};
mod sky_control_wire;
pub use sky_control_wire::{sky_controls_from_wire, sky_controls_to_wire};
// The ordered frame stages of the replicated-state → presentation path (snapshot apply,
// then state-crossing detection). Owns the order via a witness value so `App` and the
// headless co-op harness cannot each invent their own sequencing.
pub mod frame_order;
mod host;
mod host_address;
mod host_assist_facts;
mod host_attack_mode;
mod host_item_views;
pub use host_attack_mode::host_acknowledge_attack_mode_selections;
mod host_input;
// The host returns each seat's loadout to its own client.
mod host_loadout;
pub use host_loadout::{answer_final_character_requests, send_character_loadouts};
// Weapon-switch declarations: intake into the ordered switch lane, then
// validation, application and reply on the fixed tick that releases them.
mod host_switch;
mod host_switch_timing;
pub use host_switch_timing::{host_resolve_remote_commands_with_switches, host_settle_switches};
mod host_ticks;
pub use host_ticks::{
    stamp_of_completed_ticks, stamp_of_host_presented_tick, stamp_of_running_tick,
};
// Fix B: host-side delay-buffered presentation of connected-client pawns. New logic
// lives here; `main.rs`/`interpolation.rs`/`endpoint.rs` carry only thin wiring.
mod host_presentation;
mod interpolation;
mod join_seed;
// A carried loadout across the wire, and the host's join-time gear check.
mod loadout_wire;
pub use loadout_wire::{
    HostGear, carried_from_wire, carried_to_wire, check_join_loadout, loadout_record_from_wire,
    loadout_record_to_wire,
};
// Dev-tools `POSTRETRO_NET_LAG` launch seed for the lag proxy.
#[cfg(feature = "dev-tools")]
mod lag_seed;
mod lifecycle;
mod melee_hits;
mod movement_state;
mod mover_glide;
pub use mover_glide::{
    advance_mover_correction_glides, mover_glide_remaining, settle_mover_correction_snaps,
};

/// Move `delta` into the local pawn's render-only presentation offset: a share
/// of the eye handed between the drawn deck and the world offset.
pub fn shift_local_presentation_offset(prediction: &mut ClientPrediction, delta: glam::Vec3) {
    prediction.shift_presentation_offset(delta);
}

/// The fraction of the local presentation offset one predicted tick keeps. A
/// glide handed into the offset continues on this law, so the eye's residual
/// decays across the hand-off as before it.
pub const PRESENTATION_OFFSET_DECAY_PER_TICK: f32 = prediction::DECAY_PER_STEP;

/// Test seam: one predicted tick's decay of the local presentation offset, as
/// [`client_decay_local_correction`] applies it on a connected client.
#[cfg(feature = "test-support")]
pub fn decay_local_presentation_offset(prediction: &mut ClientPrediction) {
    prediction.decay_presentation_offset();
}

/// Test seam: the mover correction glide's time constant in seconds.
#[cfg(feature = "test-support")]
pub fn mover_glide_tau_secs() -> f32 {
    mover_glide::mover_glide_tau_secs()
}
mod netdiag;
mod prediction;
mod presentation;
pub mod presentation_commands;
mod projectile_presentation;
mod quick_melee_record;
mod reconcile;
mod remote_materialize;
mod removed_bodies;
mod replication;
mod rider_rebase;

// Counts this test binary's allocations for the rider hot-path zero-allocation
// proofs. See: context/lib/testing_guide.md §Resource bounds
#[cfg(test)]
#[global_allocator]
static ALLOCATOR: postretro_sim::alloc_probe::CountingAllocator =
    postretro_sim::alloc_probe::CountingAllocator;
mod seat;
pub mod session_players;
mod snapshot_apply;
mod splash_march;
pub use splash_march::{MarchRelease, host_step_splash_marches};
pub use tuning_resend::{SentTuning, host_resend_changed_tuning, host_send_tuning_if_changed};
mod pawn_weapons;
#[cfg(test)]
mod teleport_tests;
pub use pawn_weapons::{
    HostPawnWeapons, PawnWeaponState, PawnWeaponTimeline, PresentedPawnWeapon, PresentedReload,
    host_present_pawn_weapons, host_record_pawn_weapons,
};
mod weapon_action_records;
pub use weapon_action_records::host_record_weapon_actions;
pub mod weapon_cues;
// Third-person weapon mounts: the one writer, its host and single-player
// synchronizers, and the connected client's own-pawn apply.
mod weapon_mounts;
pub use weapon_mounts::{
    DEFAULT_WIELDER_CLASS, synchronize_weapon_attachment_for_pawn,
    synchronize_weapon_owner_attachments,
};
// M15 Phase 3.5: the replicated-slot schema/fingerprint/lowering, the engine
// production (`HostStateReplication`) and client apply (`ClientStateApply`) glue. The
// schema is the only place the engine maps `StateSlotId <-> dotted name`; the net
// trackers stay registry-blind.
pub mod life_state_elapsed;
pub mod life_state_tables;
mod state_slots;
mod tuning_payload;
mod tuning_resend;
pub mod wire_convert;

// Switch declarations and outcomes on Input across demotion, re-promotion and unload.
#[cfg(test)]
mod client_switch_relay_test;

// A connected client's inventory composes only from the host's tuning payload.
#[cfg(test)]
mod client_tuning_install_tests;

// Ghost-link records across a participation reset, over the real relay transport.
#[cfg(test)]
mod ghost_link_relay_tests;

// The sky-control record, sent as the host sends it, over the real relay transport.
#[cfg(test)]
mod sky_control_relay_tests;

// The integrated in-memory prediction/reconciliation harnesses and their shared test
// scaffolding. All are test-only: they drive the real seams end to end over a renet
// relay pair on the production channel configuration (framed Input, acks and time
// sync on Input, no harness warmup), carried by the dev `PacketConditioner`, and
// introduce no production runtime state. `LoopbackHarness` steps one tick at a time
// with movers, volumes and teleporters; `RelayHarness` runs the production client
// endpoint frame by frame.
#[cfg(test)]
mod client_clock_isolation_tests;
// E16 owner attack-mode convergence over a delayed link, through the host's
// production weapon stage.
#[cfg(test)]
mod attack_mode_convergence_harness_test;
#[cfg(test)]
mod client_lead_control_tests;
#[cfg(test)]
mod client_mover_clock_harness;
#[cfg(test)]
mod client_mover_clock_harness_test_fixtures;
#[cfg(test)]
mod client_mover_clock_probe_test_fixtures;
#[cfg(test)]
mod client_mover_clock_tests;
#[cfg(test)]
mod client_mover_first_bind_tests;
#[cfg(test)]
mod predict_reconcile_harness;
#[cfg(test)]
mod predict_reconcile_harness_test_fixtures;
#[cfg(test)]
mod predict_reconcile_harness_world_test_fixtures;
#[cfg(test)]
mod predict_reconcile_loopback_test_fixtures;
#[cfg(test)]
mod predict_reconcile_relay_harness;
#[cfg(test)]
mod predict_reconcile_relay_link_test_fixtures;
#[cfg(test)]
mod predict_reconcile_relay_test_fixtures;
// Latency and cost over the relay: a lost ack, sliced tuning beside Input, tuning
// across a demotion, upstream bytes, a lost tuning datagram on join.
#[cfg(test)]
mod relay_latency_cost_test;
// Remote presentation timeline over the relay: emergence at the render tick,
// retirement at the drawn contact, and the projectile-horde load measurement.
#[cfg(test)]
mod remote_presentation_harness_test;
// A player's projectile emerging at its shooter's launch point on the client seat.
#[cfg(test)]
mod remote_presentation_emergence_test;
// Time sync over the relay: the min-RTT gate under loss, a lost probe, an outage.
#[cfg(test)]
mod time_sync_relay_test;
// E24 co-op fluid parity: host and client fluid tables through the tuning install.
#[cfg(test)]
mod predict_reconcile_harness_fluid_tables;
// E24 co-op swim parity: swim entry, exit, fluid jump and its latch through reconcile.
#[cfg(test)]
mod predict_reconcile_harness_swim;
// A predicted landing emits once, however often a reconcile replays it.
#[cfg(test)]
mod predict_reconcile_harness_landing;
// Co-op vault parity: a predicted mantle replayed from acked baselines.
#[cfg(test)]
mod predict_reconcile_harness_riders;
#[cfg(test)]
mod predict_reconcile_harness_vault;
// Co-op parity on ramps: feet, crests and changes of face inside a replay.
#[cfg(test)]
mod predict_reconcile_harness_slopes;
// A client's press on one copy of a map group moves that copy on both peers.
#[cfg(test)]
mod predict_reconcile_harness_map_groups;
// Co-op blocking volumes: running into, along and onto them replayed from acked baselines.
#[cfg(test)]
mod predict_reconcile_harness_blocking_volumes;
// E24 swim slots: the output-only immersion component is never read by prediction,
// replay or the wire merge.
#[cfg(test)]
mod predict_reconcile_harness_immersion;
// Teleporter co-op proofs: prediction, host arming, refusal, stamped frames.
#[cfg(test)]
mod predict_reconcile_harness_teleport;
#[cfg(test)]
mod predict_reconcile_harness_teleport_join;
#[cfg(test)]
mod predict_reconcile_harness_teleport_rig;
// M15 Phase 3 regression: the connected-client boot-spawn gate (the boot → baseline
// arm sequence the harness above otherwise skips). Pins "client owns no local pawn
// until baseline".
#[cfg(test)]
mod boot_spawn_gate_test;
// M15 Phase 3.5 Task 6: the conditioned-loss state-slot harness. Drives the real
// host production / client apply glue through the dev `PacketConditioner` under loss,
// proving shared + owner-private slots converge and a dropped baseline repairs via
// `StateBaselineRefresh` without reconnect.
#[cfg(test)]
mod state_slot_loss_harness_test;
#[cfg(test)]
mod timed_slot_receive_test;
// Test-only co-op harness covers trigger-state replication through client presentation.
// It shares production ordering; trigger events remain local and never cross the wire.
#[cfg(test)]
mod e18_timed_reaction_replication_harness_test;
#[cfg(test)]
mod trigger_state_channel_harness_test;
// E10 (Networked Enemy Authority Baseline) Task 7: the integration harness proving the
// whole host→client enemy path end to end (host registration → wire → conditioned link
// → client remote-presentation materialization → interpolation → despawn cleanup →
// late join). Drives the genuine Task 1-6 seams; carries the manual loopback recipe.
#[cfg(test)]
mod enemy_replication_harness_test;
#[cfg(test)]
mod ingest_hit_harness_test;
#[cfg(test)]
mod snapshot_regression_harness_test;

pub use client::{
    AssistPairEntry, AssistProgressSample, ClientPresentationInputs, ClientReplication,
    GhostLinkUpdate, MoverCorrection, RemoteAssistFacts,
};
pub use client_spawn_pose_hint::ClientSpawnPoseHint;
#[cfg(test)]
pub(crate) use client_switch::resolve_switch_outcome;
pub use client_switch::{
    CurrentSwitchResolution, PendingSwitchDeclaration, SwitchOutcome,
    client_resolve_switch_outcomes,
};
#[cfg(any(test, feature = "test-support"))]
pub use command_queue::host_resolve_remote_commands;
pub use command_queue::{
    CadenceVerdict, HostCommandQueues, MovementOwners, PlayoutDiagnostics, PlayoutRecord,
    ResolutionSource, ResolvedPawnCommand, WeaponOwners, active_wieldable_for_pawn,
    host_resolve_remote_commands_in_registry,
};
#[cfg(feature = "dev-tools")]
pub use endpoint::LagProfile;
pub use endpoint::{
    ClientApplyFrameOutcome, ClientArmedLocalPawn, ClientSessionStatus, ClientTimeSync,
    NetEndpoint, WorldLessPoll, apply_client_session_roster,
};
pub use host::{
    DemoMoverState, SERVER_TICK_MICROS, complete_host_fixed_tick, end_host_session,
    host_drive_demo_mover, host_handle_accept, host_handle_accept_descriptor_at_placement,
    host_handle_lifecycle, host_handle_transport_disconnect, host_register_own_pawn,
    host_replicate, host_unregister_own_pawn, observer_cue_tick,
};
#[cfg(test)]
pub(crate) use host_input::host_handle_client_message_inner;
pub use host_input::{host_handle_client_messages, send_shot_verdict};
pub use host_presentation::{
    present_client_pawns as host_present_client_pawns,
    presented_client_pawn_host_tick as host_presented_client_pawn_tick,
    presented_client_pawn_state_tick as host_presented_client_pawn_state_tick,
    presented_client_pawn_transform as host_presented_client_pawn_transform,
    probe_presented_client_pawn_feet as host_probe_presented_client_pawn_feet,
    record_client_pawn_poses as host_record_client_pawn_poses,
    restore_client_pawn_authoritative_poses as host_restore_client_pawn_authoritative_poses,
    take_client_pawn_teleports as host_take_client_pawn_teleports,
};
// Legacy names below are confined to settlement fixture tests.
pub use host_switch::host_retain_switch_declaration;
#[cfg(test)]
use host_switch::{
    SettlementOnlySwitchDecision as HostSwitchDecision,
    apply_settlement_only_switch_fixture as apply_host_switch_declaration,
};
#[cfg(feature = "dev-tools")]
pub use lag_seed::seed_lag_profile_from_environment;
// `ResolvedCommand` / `ResolutionSource` are produced by the command queue and consumed
// via the submodule path only; not re-exported here.
pub use host_address::{dialable_host_address, probe_lan_address};
pub use host_item_views::HostItems;
pub use interpolation::ObservedTeleport;
pub use interpolation::RemoteInterpolationBuffer;
pub(crate) use interpolation::{DemoMover, InterpolationDelayState};
pub use join_seed::{HostJoinSeeds, JoinSeedArrival, ParticipationSeed};
#[cfg(any(test, feature = "test-support"))]
pub use lifecycle::SlotPawns as TestSlotPawns;
pub(crate) use lifecycle::{
    SlotPawnSource, SlotPawns, on_slot_accepted, on_slot_closed_with_fallback,
};
pub use prediction::ClientPrediction;
pub use presentation::{
    ClientOverlayFactState, HostOverlayFactTracker, ingest_client_presentation_messages,
    route_host_presentation_spawns, update_client_overlay_anchors, update_host_overlay_roster,
};
pub use projectile_presentation::{
    HostProjectilePresentations, ProjectileContact, ProjectileContactPresentation,
};
pub use seat::clear_released_seat_slot_values;
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub use state_slots::ClientStateApply;
#[cfg(feature = "test-support")]
pub use state_slots::test_support::apply_received_state_for_test;
pub use state_slots::{HostStateReplication, ReplicatedSlotIdentity};
// Correction-classification API + thresholds and the reconcile entry point.
// Re-exported for test consumers (the integrated latency harness asserts classification
// directly against the pinned AC thresholds); production code uses the direct submodule path.
pub use prediction::LocalTeleportAdoption;
#[allow(unused_imports)]
pub(crate) use prediction::{
    CorrectionClass, DASH_CORRECTION_MAX_M, ORDINARY_CORRECTION_MAX_M, TELEPORT_CORRECTION_MIN_M,
    classify_correction,
};
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use reconcile::reconcile_local_pawn;
#[cfg(any(test, feature = "test-support"))]
#[allow(unused_imports)]
pub(crate) use replication::produce_owned_snapshots;
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub use replication::produce_owned_snapshots_with_host_aim;
pub use replication::{
    ReplicableSet, host_forget_stale_descriptor_entities, host_register_descriptor_entities,
    host_register_descriptor_entity, host_register_loaded_ghost_links, host_register_loaded_movers,
    host_register_loaded_teleporters, host_register_presentation_overrides,
    keep_placement_overrides, log_registered_descriptor_entities,
};
pub use seat::{HOLD_WINDOW, SeatTable, SessionIdSource, finish_host_poll};
pub(crate) use wire_convert::sim_command_to_input;

pub const PROJECTILE_CONTACT_DESPAWN_REASON: postretro_net::replication::DespawnReason = 1;
const PRESENTATION_CONTACT_TARGET: u32 = u32::MAX;

// The conversion/merge helpers (`wire_convert`, `movement_state`) live in their focused
// submodules and are imported by callers via the direct submodule path.

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use glam::{Quat, Vec3};
use postretro_collision::{EnvironmentView, EnvironmentVolumes};
use postretro_combat_model::{
    AuthorizedShot, EnvironmentTuning, FluidMovementTable, HIT_RANGE_TOLERANCE, ShotId,
    TuningPayload, WieldableTuningPayload,
};
#[cfg(test)]
use postretro_combat_model::{
    MAX_OPEN_SHOT_AGE_TICKS, TUNING_PAYLOAD_EPOCH, projectile_timeout_budget_ticks,
};
#[cfg(test)]
use postretro_entities::components::health::HealthComponent;
use postretro_entities::components::inventory::{
    HandQuickMelee, Inventory, WIELDABLE_SLOT_CAPACITY,
};
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::provenance::DescriptorProvenance;
use postretro_entities::reactions::emitter::ContactHit;
use postretro_entities::{
    ComponentKind, ComponentValue, EntityId, EntityRegistry, EntityTypeDescriptor, FactionRegistry,
    FactionSentimentState, FriendlyFireState, LiveFriendlyFire, SlotTable, Transform,
};
use postretro_foundation::{
    NavAgentParams, PlayerMovementComponent, QuickMeleeChoice, WeaponPlacementDescriptor,
};
use postretro_net::replication::ServerReplication;
use postretro_net::timesync::{
    self, ClockEstimator, MonotonicClock, TimeSyncRequest, TimeSyncSender,
};
use postretro_net::transport::{NetClient, NetServer, ServerPoll};
use postretro_net::wire::{
    self, ClientSwitchDeclaration, ComponentPayload, EntityRecord, NETCODE_USER_DATA_BYTES,
    NetworkId, RawSnapshotMessage, ServerControlMessage, ServerSwitchAccepted, ServerSwitchRefused,
    SessionRosterMessage, SnapshotMessage, ValidationError, WireError, WireKinematicMoverState,
    WireMovementState, WirePlayerMovementState, WireTransform,
};

use crate::collision::CollisionWorld;
use crate::collision::MovingBody;
use crate::movement::{MovementCollisionSource, MovementEvents};
use crate::sim::SimCommand;
use crate::weapon::{ActivationOutcome, WeaponImpact};
#[cfg(test)]
use tuning_payload::decode_tuning_payload;
#[cfg(test)]
mod tuning_partial_update_tests;
#[cfg(test)]
mod tuning_stress_tests;
#[cfg(test)]
mod version_gate_tests;
#[cfg(test)]
mod weapon_slot_ceiling_tests;

/// Default listen port for `--host` when no port is supplied.
pub const DEFAULT_HOST_PORT: u16 = 27015;

// Max clients a listen server accepts. It lives in foundation because the
// per-seat player list sizes from it.
use postretro_foundation::seat::MAX_CLIENTS;

/// Network role selected at startup from CLI args.
///
/// Default is single-player (net inert — no endpoint is constructed). `--host
/// [port]` opens a listen server; `--connect <ip:port>` opens a client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetRole {
    /// No networking. The endpoint is `None`; serialize/apply never run.
    SinglePlayer,
    /// Listen server bound to `port`.
    Host { port: u16 },
    /// Client connecting to `addr`.
    Connect { addr: SocketAddr },
}

/// Whether `role` must suppress the level-install boot player spawn
/// (`spawn_from_player_starts`) — M15 Phase 3, Task 3/6 contract. A CONNECTED
/// CLIENT owns ZERO `PlayerMovement` pawns until the host's `local_player`
/// baseline arms exactly one; spawning a boot pawn would create a second,
/// never-replicated, never-despawned pawn (camera glued to a frozen pawn pre-arm,
/// then an entity jump + spurious boot-pos → host-pos reconcile teleport at arm).
/// Single-player and the listen host KEEP their boot spawn (they need their own /
/// authoritative pawns). The install path keys this off the live endpoint
/// (`App::is_connected_client`); this is the equivalent role-level statement used
/// where only the parsed role is in hand (and by the regression test).
#[cfg(test)]
pub fn role_suppresses_boot_player_spawn(role: &NetRole) -> bool {
    matches!(role, NetRole::Connect { .. })
}

/// Parsed net configuration: the role and the session password. Its `Debug`
/// never shows the password.
#[derive(Clone, PartialEq, Eq)]
pub struct NetConfig {
    pub role: NetRole,
    /// `--password <text>`: the session password `--host` challenges for and
    /// `--connect` answers with. Never logged.
    pub password: Option<String>,
}

impl std::fmt::Debug for NetConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NetConfig")
            .field("role", &self.role)
            .field("password", &self.password.as_ref().map(|_| "<set>"))
            .finish()
    }
}

/// Error parsing the net CLI flags. Carries an operator-facing message; `main.rs`
/// logs it and falls back to single-player rather than aborting boot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetArgError(pub String);

impl NetArgError {
    /// The role flag whose value failed to parse, when the error names one:
    /// `--connect` for an address, `--host` for a port. A conflict between
    /// flags, or a bad `--password`, names none.
    #[must_use]
    pub fn failed_role_flag(&self) -> Option<&'static str> {
        if self.0.starts_with("--connect") {
            Some("--connect")
        } else if self.0.contains("--host port") {
            Some("--host")
        } else {
            None
        }
    }
}

impl std::fmt::Display for NetArgError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Parse the net role from the full `argv` slice (including `argv[0]`).
///
/// Recognized flags, scanned independently of the positional PRL-map path (which
/// the existing `resolve_map_path` handling owns — this parser never consumes it):
/// - `--host [port]` — listen server; bare `--host` uses [`DEFAULT_HOST_PORT`].
/// - `--connect <ip[:port]>` — client; IPv4 with an optional port, as
///   [`parse_join_address`] reads it, which refuses IPv6 and hostnames with a
///   clear message rather than failing on the first send.
/// - `--password <text>` — the session password both roles use. It takes the
///   next token unless that is a flag; an empty value is passwordless.
///
/// Absent both flags, the role is [`NetRole::SinglePlayer`]. `--host` and
/// `--connect` are mutually exclusive — supplying both is an error.
pub fn parse_net_config(args: &[String]) -> Result<NetConfig, NetArgError> {
    let mut role: Option<NetRole> = None;
    let mut password: Option<String> = None;

    let mut iter = args.iter().skip(1).peekable();
    while let Some(arg) = iter.next() {
        // `--password <text>` or `--password=<text>`. An empty value is a
        // passwordless session.
        let password_inline = arg.strip_prefix("--password=");
        if arg == "--password" || password_inline.is_some() {
            // The next token unless it is a flag, an empty one included: the
            // engine's map-path scan steps over the same token.
            let value = match password_inline {
                Some(value) => value.to_string(),
                None => iter
                    .next_if(|value| !value.starts_with("--"))
                    .cloned()
                    .ok_or_else(|| NetArgError("--password requires a value".into()))?,
            };
            password = Some(value);
            continue;
        }

        // `--host` with an optional inline (`--host=PORT`) or following port.
        let host_inline = arg.strip_prefix("--host=");
        if arg == "--host" || host_inline.is_some() {
            if role.is_some() {
                return Err(NetArgError(
                    "--host and --connect are mutually exclusive".into(),
                ));
            }
            let port = if let Some(value) = host_inline {
                parse_port(value)?
            } else if let Some(value) = iter.next_if(|v| !v.is_empty() && !v.starts_with("--")) {
                parse_port(value)?
            } else {
                DEFAULT_HOST_PORT
            };
            role = Some(NetRole::Host { port });
            continue;
        }

        // `--connect <ip:port>` with optional inline (`--connect=ip:port`).
        let connect_inline = arg.strip_prefix("--connect=");
        if arg == "--connect" || connect_inline.is_some() {
            if role.is_some() {
                return Err(NetArgError(
                    "--host and --connect are mutually exclusive".into(),
                ));
            }
            let value = if let Some(value) = connect_inline {
                value.to_string()
            } else {
                iter.next_if(|v| !v.is_empty() && !v.starts_with("--"))
                    .cloned()
                    .ok_or_else(|| {
                        NetArgError("--connect requires an <ip[:port]> address".into())
                    })?
            };
            let addr = parse_join_address(&value)
                .map_err(|err| NetArgError(format!("--connect: {err}")))?;
            role = Some(NetRole::Connect { addr });
            continue;
        }
    }

    Ok(NetConfig {
        role: role.unwrap_or(NetRole::SinglePlayer),
        password,
    })
}

/// Parse the address a join dials: an IPv4 literal with an optional port,
/// defaulting to [`DEFAULT_HOST_PORT`]. The `--connect` flag and in-app join
/// share it. IPv6 is refused because the host binds IPv4 only, a hostname
/// because DNS would be a second failure mode with its own notice, and port 0
/// because nothing listens there.
pub fn parse_join_address(text: &str) -> Result<SocketAddr, NetArgError> {
    let text = text.trim();
    let addr = match text.parse::<SocketAddr>() {
        Ok(addr) => addr,
        Err(_) => match text.parse::<std::net::IpAddr>() {
            Ok(ip) => SocketAddr::new(ip, DEFAULT_HOST_PORT),
            Err(_) => {
                return Err(NetArgError(format!(
                    "`{text}` is not an IPv4 address with an optional port"
                )));
            }
        },
    };
    if addr.is_ipv6() {
        return Err(NetArgError(format!(
            "IPv6 addresses are not supported yet; use the host's IPv4 address (got {text})"
        )));
    }
    if addr.port() == 0 {
        return Err(NetArgError(format!("port 0 cannot be dialed (got {text})")));
    }
    Ok(addr)
}

/// A listen port players can be told in advance. Port 0 (an OS-chosen
/// ephemeral port) is refused: direct connect has no way to discover it.
fn parse_port(value: &str) -> Result<u16, NetArgError> {
    match value.parse::<u16>() {
        Ok(0) => Err(NetArgError(
            "--host port must be 1-65535; port 0 would pick a random port players cannot know"
                .into(),
        )),
        Ok(port) => Ok(port),
        Err(_) => Err(NetArgError(format!("invalid --host port: {value}"))),
    }
}

fn apply_installed_movement_tuning_to_armed_pawn(
    armed: &client::ArmedLocalPawn,
    tuning: Option<&TuningPayload>,
    tuning_generation: u64,
    applied_generation: &mut u64,
    descriptors: &[EntityTypeDescriptor],
    registry: &mut EntityRegistry,
    life_state_tables: &life_state_tables::LifeStateTables,
) {
    remote_materialize::materialize_armed_local_pawn(
        armed,
        descriptors,
        registry,
        tuning.and_then(|payload| payload.movement.as_ref()),
        tuning,
        *applied_generation != tuning_generation,
        life_state_tables,
    );
    *applied_generation = tuning_generation;
}

fn discard_world_less_snapshots(client: &mut NetClient) {
    drop(client.drain_snapshots());
    drop(client.drain_presentation());
}

/// The host instance in each wieldable slot of a payload, then those of its quick-melee
/// weapons, as the client's adoption reads them.
type HostInstances = ([Option<u32>; WIELDABLE_SLOT_CAPACITY], Vec<u32>);

fn host_instances(payload: &TuningPayload) -> HostInstances {
    let slots = payload.wieldables.each_ref();
    let quick = payload.quick_weapons.iter().map(|row| row.instance);
    (
        slots.map(|row| row.as_ref().map(|row| row.instance)),
        quick.collect(),
    )
}

fn replace_client_tuning(
    tuning: &mut Option<Box<TuningPayload>>,
    tuning_generation: &mut u64,
    bytes: &[u8],
    life_state_tables: &mut life_state_tables::LifeStateTables,
    pinned_revision: Option<u8>,
) -> Result<(), tuning_payload::TuningPayloadError> {
    // Invalidate first. A bad replacement must never leave the last accepted
    // descriptor-derived prediction state live. This reaches only the queued
    // tuning value: live Inventory instances are intentionally untouched, so an
    // in-flight equip keeps its already-latched duration and state.
    let previous = tuning.take();
    let payload = match tuning_payload::decode_and_apply_tuning(previous.as_deref(), bytes) {
        Ok(payload) => payload,
        Err(error) => {
            *tuning_generation = tuning_generation.wrapping_add(1);
            return Err(error);
        }
    };
    // An environment-only change (the host's level gravity) applies on arrival:
    // prediction and replay read it from the installed payload, as the next
    // switch press reads a changed switch speed. The generation holds so the
    // pawn's live movement component is not rebuilt for either.
    if previous
        .as_deref()
        .is_none_or(|previous| !previous.same_pawn_tuning(&payload))
    {
        *tuning_generation = tuning_generation.wrapping_add(1);
    }
    life_state_tables.install(&payload, pinned_revision);
    *tuning = Some(Box::new(payload));
    Ok(())
}

/// The environment a connected client predicts and replays against: its own
/// digest-bound volumes, whose fluid names resolved against the HOST's fluid
/// table ([`client_fluid_table`]), under the host's level gravity and fluid
/// viscosities from the installed tuning payload. The client never reads its
/// own level gravity or fluid registry (`networking.md` §What gates, and what
/// replicates instead), so there is no local fallback: `None` until a payload
/// installs, and movement prediction and reconcile stay off until then, as
/// movement tuning already gates them.
pub fn client_environment_view<'a>(
    host_tuning: Option<&'a TuningPayload>,
    volumes: &'a EnvironmentVolumes,
) -> Option<EnvironmentView<'a>> {
    host_tuning.map(|payload| {
        EnvironmentView::new(
            payload.environment.level_gravity,
            volumes,
            payload.environment.fluids.viscosities(),
        )
    })
}

/// The fluid table a connected client resolves level fluid names against: the
/// host's, from the installed tuning payload. `None` before one installs, when
/// every fluid volume resolves dry. Never the client's own registry: admission
/// gates on mod id, not version, so a client's fluid declarations may differ.
pub fn client_fluid_table(host_tuning: Option<&TuningPayload>) -> Option<&FluidMovementTable> {
    host_tuning.map(|payload| &payload.environment.fluids)
}

fn now() -> Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is after the unix epoch")
}

/// Host-side monotonic `EntityId -> NetworkId` allocator. Ids are never recycled:
/// each newly-seen `EntityId` gets the next counter value, and the mapping is
/// stable for the entity's lifetime so the client's `NetworkId -> EntityId` map
/// stays coherent across snapshots.
pub struct NetworkIdAllocator {
    next: u32,
    map: HashMap<EntityId, NetworkId>,
    reverse: HashMap<NetworkId, EntityId>,
    /// Canonical name of each live body a client was told of.
    body_names: HashMap<NetworkId, std::sync::Arc<str>>,
    removed_bodies: removed_bodies::RemovedBodies,
}

impl NetworkIdAllocator {
    pub(crate) fn new() -> Self {
        Self {
            next: 0,
            map: HashMap::new(),
            reverse: HashMap::new(),
            body_names: HashMap::new(),
            removed_bodies: Default::default(),
        }
    }

    #[cfg(feature = "test-support")]
    pub fn for_test() -> Self {
        Self::new()
    }

    fn reset_for_level_unload(&mut self) {
        self.map.clear();
        self.reverse.clear();
        self.body_names.clear();
        self.removed_bodies.clear();
    }

    /// Note what the stamped `id` is, so its name outlives it. An entity from no
    /// descriptor has none, and a projectile is no body.
    pub(crate) fn note_body(&mut self, registry: &EntityRegistry, id: EntityId) {
        let Some(&network_id) = self.map.get(&id) else {
            return;
        };
        if self.body_names.contains_key(&network_id) {
            return;
        }
        if let Ok(from) = registry.get_component::<DescriptorProvenance>(id)
            && from.spawn_path
                != postretro_entities::provenance::DescriptorSpawnPath::ProjectilePresentation
        {
            self.body_names
                .insert(network_id, from.canonical_name.as_str().into());
        }
    }

    /// The canonical name of a body clients were told of, live or among the
    /// last removed. `None` for one never known here.
    pub(crate) fn body_name(&self, network_id: NetworkId) -> Option<std::sync::Arc<str>> {
        self.body_names
            .get(&network_id)
            .cloned()
            .or_else(|| self.removed_bodies.name(network_id))
    }

    /// Removed bodies still remembered, for the bound tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn removed_body_count(&self) -> usize {
        self.removed_bodies.len()
    }

    /// Stamp `id` with its stable `NetworkId`, allocating a fresh one on first
    /// sight. Monotonic counter; never recycled.
    pub fn stamp(&mut self, id: EntityId) -> NetworkId {
        if let Some(net_id) = self.map.get(&id) {
            return *net_id;
        }
        let net_id = NetworkId(self.next);
        self.next += 1;
        self.map.insert(id, net_id);
        self.reverse.insert(net_id, id);
        net_id
    }

    #[cfg(feature = "test-support")]
    pub fn stamp_for_test(&mut self, id: EntityId) -> NetworkId {
        self.stamp(id)
    }

    /// Drop the dead `EntityId -> NetworkId` mapping for an entity that no longer
    /// replicates (e.g. unregistered on level reload), so the map does not accrue
    /// one dead entry per ever-spawned replicable for the host's lifetime. Does
    /// not touch `next`: NetworkIds stay monotonic and are never recycled — only
    /// the stale mapping entry is pruned.
    pub fn forget(&mut self, id: EntityId) {
        if let Some(net_id) = self.map.remove(&id) {
            self.reverse.remove(&net_id);
            if let Some(name) = self.body_names.remove(&net_id) {
                self.removed_bodies.remember(net_id, name);
            }
        }
    }

    /// Retire mappings for entities game logic already destroyed, including
    /// current inventory auxiliaries destroyed with a pawn before slot cleanup.
    fn forget_dead(&mut self, registry: &EntityRegistry, replicable: &mut ReplicableSet) {
        let dead: Vec<EntityId> = self
            .map
            .keys()
            .copied()
            .filter(|&id| !registry.exists(id))
            .collect();
        for id in dead {
            self.forget(id);
            replicable.unregister(id);
        }
    }

    /// Resolve a host-side `EntityId` to its stable `NetworkId`, if it has been
    /// stamped.
    pub fn network_id_for_entity(&self, id: EntityId) -> Option<NetworkId> {
        self.map.get(&id).copied()
    }

    /// Resolve a declared wire `NetworkId` back to the current host entity, if the
    /// mapping is still live.
    pub(crate) fn entity_for_network_id(&self, net_id: NetworkId) -> Option<EntityId> {
        self.reverse.get(&net_id).copied()
    }

    /// Test-only: is an `EntityId -> NetworkId` mapping currently retained?
    #[cfg(test)]
    pub(crate) fn maps_entity(&self, id: EntityId) -> bool {
        self.map.contains_key(&id)
    }

    /// Test-only: is a `NetworkId -> EntityId` mapping currently retained?
    #[cfg(test)]
    pub(crate) fn maps_network_id(&self, net_id: NetworkId) -> bool {
        self.reverse.contains_key(&net_id)
    }
}

/// Engine-aligned `u16` wire discriminant for a `ComponentKind`, via an
/// exhaustive match (no enum-layout reliance, no `_` arm). A renamed/removed
/// variant is a compile error here, which is the drift guard's whole point:
/// keep this numerically equal to `ComponentPayload::kind()` in `postretro-net`.
pub(crate) fn component_kind_discriminant(kind: ComponentKind) -> u16 {
    match kind {
        ComponentKind::Transform => postretro_net::wire::COMPONENT_KIND_TRANSFORM,
        ComponentKind::Light => postretro_net::wire::COMPONENT_KIND_LIGHT,
        ComponentKind::BillboardEmitter => postretro_net::wire::COMPONENT_KIND_BILLBOARD_EMITTER,
        ComponentKind::SpriteVisual => postretro_net::wire::COMPONENT_KIND_SPRITE_VISUAL,
        ComponentKind::FogVolume => postretro_net::wire::COMPONENT_KIND_FOG_VOLUME,
        ComponentKind::PlayerMovement => postretro_net::wire::COMPONENT_KIND_PLAYER_MOVEMENT_STATE,
        ComponentKind::Weapon => postretro_net::wire::COMPONENT_KIND_WEAPON,
        ComponentKind::DescriptorProvenance => {
            postretro_net::wire::COMPONENT_KIND_DESCRIPTOR_PROVENANCE
        }
        ComponentKind::Mesh => postretro_net::wire::COMPONENT_KIND_MESH_ANIMATION_STATE,
        ComponentKind::Health => postretro_net::wire::COMPONENT_KIND_HEALTH,
        ComponentKind::Agent => postretro_net::wire::COMPONENT_KIND_AGENT,
        ComponentKind::Brain => postretro_net::wire::COMPONENT_KIND_BRAIN,
        ComponentKind::KinematicMover => postretro_net::wire::COMPONENT_KIND_KINEMATIC_MOVER_STATE,
        ComponentKind::TriggerVolume => postretro_net::wire::COMPONENT_KIND_TRIGGER_VOLUME,
        ComponentKind::AmmoReserve => postretro_net::wire::COMPONENT_KIND_AMMO_RESERVE,
        ComponentKind::Spawner => postretro_net::wire::COMPONENT_KIND_SPAWNER,
        ComponentKind::EntityState => postretro_net::wire::COMPONENT_KIND_ENTITY_STATE,
        ComponentKind::DeferredEffect => postretro_net::wire::COMPONENT_KIND_DEFERRED_EFFECT,
        ComponentKind::Inventory => postretro_net::wire::COMPONENT_KIND_INVENTORY,
        ComponentKind::Touchable => postretro_net::wire::COMPONENT_KIND_TOUCHABLE,
        ComponentKind::Projectile => postretro_net::wire::COMPONENT_KIND_PROJECTILE,
        ComponentKind::HitVolume => postretro_net::wire::COMPONENT_KIND_HIT_VOLUME,
        ComponentKind::MapOrdinal => postretro_net::wire::COMPONENT_KIND_MAP_ORDINAL,
        ComponentKind::Immersion => postretro_net::wire::COMPONENT_KIND_IMMERSION,
        ComponentKind::Teleporter => postretro_net::wire::COMPONENT_KIND_TELEPORTER,
        ComponentKind::ProjectileTrap => postretro_net::wire::COMPONENT_KIND_PROJECTILE_TRAP,
        ComponentKind::GhostLink => postretro_net::wire::COMPONENT_KIND_GHOST_LINK,
        ComponentKind::DefenseLayers => postretro_net::wire::COMPONENT_KIND_DEFENSE_LAYERS,
        ComponentKind::AttackPool => postretro_net::wire::COMPONENT_KIND_ATTACK_POOL,
        ComponentKind::Seam => postretro_net::wire::COMPONENT_KIND_SEAM,
        ComponentKind::StatusPresence => postretro_net::wire::COMPONENT_KIND_STATUS_PRESENCE,
        ComponentKind::EmissiveVolume => postretro_net::wire::COMPONENT_KIND_EMISSIVE_VOLUME,
        ComponentKind::WeaponSpeed => postretro_net::wire::COMPONENT_KIND_WEAPON_SPEED,
        ComponentKind::ItemSpawn => postretro_net::wire::COMPONENT_KIND_ITEM_SPAWN,
    }
}

/// Convert an engine `Transform` to its wire mirror. Phase 2 replicates scale
/// alongside position + rotation. glam `Quat` is `xyzw`, mirrored to the wire's
/// fixed `[x, y, z, w]` order.
pub(crate) fn transform_to_wire(transform: &Transform) -> WireTransform {
    let p = transform.position;
    let q = transform.rotation;
    let s = transform.scale;
    WireTransform {
        position: [p.x, p.y, p.z],
        rotation: [q.x, q.y, q.z, q.w],
        scale: [s.x, s.y, s.z],
    }
}

/// Inverse of [`transform_to_wire`]. Rotation is rebuilt from the `[x, y, z, w]`
/// wire order via `Quat::from_xyzw`; scale is now carried on the wire.
pub(crate) fn wire_to_transform(wire: &WireTransform) -> Transform {
    Transform {
        position: Vec3::new(wire.position[0], wire.position[1], wire.position[2]),
        rotation: Quat::from_xyzw(
            wire.rotation[0],
            wire.rotation[1],
            wire.rotation[2],
            wire.rotation[3],
        ),
        scale: Vec3::new(wire.scale[0], wire.scale[1], wire.scale[2]),
    }
}

/// Every position/rotation/scale component of a wire `Transform` is finite (no
/// NaN, no ±Inf). A snapshot arrives from an untrusted peer; a non-finite pose
/// round-trips byte-faithfully through the codec and would poison downstream
/// interpolation and camera/culling math if stored. The apply path drops any
/// entry that fails this check.
fn wire_transform_is_finite(t: &WireTransform) -> bool {
    t.position.iter().all(|c| c.is_finite())
        && t.rotation.iter().all(|c| c.is_finite())
        && t.scale.iter().all(|c| c.is_finite())
}

/// A wire `ComponentPayload` is safe to apply: all numeric fields are finite. The
/// exhaustive match (no `_` arm) means a new payload variant is a compile error
/// here until its finite-check is written.
fn payload_is_finite(payload: &ComponentPayload) -> bool {
    match payload {
        ComponentPayload::Transform(wire) => wire_transform_is_finite(wire),
        ComponentPayload::TeleporterState(state) => {
            state.index != postretro_net::wire::NO_WIRE_TELEPORTER
        }
        ComponentPayload::GhostLinkState(state) => state.validate().is_ok(),
        ComponentPayload::StatusPresence(_) => true,
        // The movement payload is received and validated here but not yet applied
        // to any local `PlayerMovementComponent` — the authoritative mover is
        // Transform-only. Validate its floats now so a non-finite payload is
        // dropped at the ingest boundary rather than propagated.
        ComponentPayload::PlayerMovementState(m) => player_movement_is_finite(m),
        ComponentPayload::MeshAnimationState(_) => true,
        ComponentPayload::KinematicMoverState(m) => kinematic_mover_is_finite(m),
        // Reuse the presentation producer/receive gate, including curve bounds.
        ComponentPayload::LightState(state) => state.validate().is_ok(),
        ComponentPayload::FogState(state) => state.validate().is_ok(),
        ComponentPayload::EmitterState(state) => state.validate().is_ok(),
        ComponentPayload::EmissiveState(state) => state.validate().is_ok(),
    }
}

fn kinematic_mover_is_finite(m: &WireKinematicMoverState) -> bool {
    m.segment_elapsed_ms.is_finite()
        && m.wait_remaining_ms.is_finite()
        && m.velocity.iter().all(|c| c.is_finite())
        && m.spin_angle_rad.is_finite()
        && m.spin_angle_before_tick_rad.is_finite()
        && m.spin_rate_rad_s.is_finite()
        && m.spin_target_rate_rad_s.is_finite()
}

/// Every f32 field of a wire movement payload is finite. Mirrors the untrusted-
/// wire guard `wire_transform_is_finite` applies to poses.
fn player_movement_is_finite(m: &WirePlayerMovementState) -> bool {
    if !m.teleport.is_valid() {
        return false;
    }
    let state_finite = match m.movement_state {
        WireMovementState::Normal | WireMovementState::Swim { .. } => true,
        WireMovementState::Dash { elapsed_ms, boost } => {
            elapsed_ms.is_finite() && boost.iter().all(|c| c.is_finite())
        }
        WireMovementState::Crouching { eye_current } => eye_current.is_finite(),
        WireMovementState::Sliding {
            elapsed_ms,
            boost,
            eye_current,
            floor_normal,
        } => {
            elapsed_ms.is_finite()
                && boost.iter().all(|c| c.is_finite())
                && eye_current.is_finite()
                && floor_normal
                    .as_ref()
                    .is_none_or(|normal| normal.iter().all(|c| c.is_finite()))
        }
        WireMovementState::Vault {
            elapsed_ms,
            target,
            start_offset,
            mover: _,
            entry_speed,
        } => {
            elapsed_ms.is_finite()
                && target.iter().all(|c| c.is_finite())
                && start_offset.iter().all(|c| c.is_finite())
                && entry_speed.is_finite()
        }
    };
    m.velocity.iter().all(|c| c.is_finite())
        && m.knockback_velocity.iter().all(|c| c.is_finite())
        && m.push_velocity.iter().all(|c| c.is_finite())
        && m.dash_cooldown_ms.is_finite()
        && m.coyote_timer_ms.is_finite()
        && m.jump_buffer_timer_ms.is_finite()
        && m.capsule_half_height.is_finite()
        && m.capsule_eye_height.is_finite()
        && m.aim_pitch.is_finite()
        && state_finite
}

/// Decode Phase 2 wire bytes into the typed [`SnapshotMessage`] apply model. Decodes
/// the raw envelope (corrupt bytes -> `Err`), then validates it into the typed model
/// (invalid kinds/version -> `Err`). The full record set — `FullBaseline`, `Delta`,
/// and `Despawn` — is preserved for the client apply state machine; nothing is
/// flattened or dropped here. Production decodes through
/// [`decode_snapshot_for_recipient`]; tests read the snapshot alone.
#[cfg(test)]
pub(crate) fn decode_snapshot(bytes: &[u8]) -> Result<SnapshotMessage, SnapshotDecodeError> {
    decode_snapshot_for_recipient(bytes).map(|(snapshot, _)| snapshot)
}

/// What a snapshot's envelope holds for this client alone, already validated.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RecipientRecords {
    pub(crate) input_playout: Option<wire::WireInputPlayout>,
    pub(crate) quick_melee: Option<wire::WireQuickMelee>,
}

/// The typed snapshot plus the records the host sent this client alone.
pub(crate) fn decode_snapshot_for_recipient(
    bytes: &[u8],
) -> Result<(SnapshotMessage, RecipientRecords), SnapshotDecodeError> {
    let raw: RawSnapshotMessage = wire::decode(bytes).map_err(SnapshotDecodeError::Decode)?;
    let snapshot = raw.validate().map_err(SnapshotDecodeError::Validate)?;
    let recipient = RecipientRecords {
        input_playout: raw.input_playout,
        quick_melee: raw.quick_melee,
    };
    Ok((snapshot, recipient))
}

/// Drive the client's receive + apply + ack path for one frame (game-logic-owned).
/// Drains every snapshot received this frame, decodes + validates each (a corrupt or
/// invalid packet is logged and dropped, never a panic), applies it through the
/// [`ClientReplication`] state machine, and sends the resulting ack + any
/// baseline-refresh requests back on `Channel::Input`. Then advances the
/// pending-repair 5 Hz cadence by `frame_dt` and sends any due resends.
///
/// The mutable registry borrow is threaded in by the caller (`main.rs`), so this
/// module never reaches into `App`.
///
/// The outcome's `materialized_remote_entity_presentation` is set when this pass
/// materialized a presentation or changed a pawn's weapon mounts, so the
/// caller resolves late-spawned clip indices and attachment bindings against the
/// already-loaded model tables. An NPC's equipment recompose binds its own entity
/// and sets nothing.
#[allow(clippy::too_many_arguments)]
pub fn client_receive_and_apply(
    registry: &mut EntityRegistry,
    slot_table: &mut SlotTable,
    factions: &FactionRegistry,
    faction_sentiment: &std::cell::RefCell<FactionSentimentState>,
    friendly_fire: &std::cell::RefCell<FriendlyFireState>,
    defense: &postretro_foundation::defense::DefenseVocabulary,
    replication_identity: &ReplicatedSlotIdentity<'_>,
    client: &mut NetClient,
    replication: &mut ClientReplication,
    state_slots: &mut state_slots::ClientStateApply,
    prediction: &mut ClientPrediction,
    descriptors: &[EntityTypeDescriptor],
    hit_zone_store: &crate::scripting_systems::hit_zones::HitZoneStore,
    mesh_clip_tables: &crate::scripting_systems::mesh_anim::MeshClipTables,
    agent_params: Option<NavAgentParams>,
    collision: &impl MovementCollisionSource,
    environment_volumes: &EnvironmentVolumes,
    tick_dt: f32,
    frame_dt: Duration,
    host_movement_tuning: Option<&postretro_foundation::PlayerMovementDescriptor>,
    host_tuning: Option<&TuningPayload>,
    rebuild_movement_tuning: bool,
    presentation_bindings: &mut dyn postretro_entities::presentation_binding::PresentationBindingResolver,
    local_script_time: f64,
    rtt_micros: Option<f64>,
    life_state_tables: &life_state_tables::LifeStateTables,
) -> ClientApplyFrameOutcome {
    let mut frame_outcome = ClientApplyFrameOutcome::default();
    let mut presentation_payloads = Vec::new();
    // The predicted-tick clock notes this pass's participation epoch, so the
    // frame applying a new entry's first snapshot sets it silently.
    client_clock::begin_client_receive(prediction, client.participation_epoch());
    prediction.advance_lead_clock(frame_dt);
    for bytes in client.drain_snapshots() {
        let (snapshot, recipient) = match decode_snapshot_for_recipient(&bytes) {
            Ok(decoded) => decoded,
            Err(err) => {
                log::warn!("[Net] dropping undecodable snapshot: {err}");
                continue;
            }
        };
        if descriptors.is_empty() && snapshot_requires_descriptor_table(&snapshot) {
            log::trace!(
                "[Net] deferring descriptor-backed snapshot {} until level descriptors load",
                snapshot.sequence
            );
            continue;
        }
        // Registry-blind validation cannot see record classes. Reject the whole
        // snapshot here, before the clock below rebases on it.
        if !client::attachments::snapshot_has_valid_npc_equipment_classes(&snapshot)
            || !client::press_choice::snapshot_prices_name_resources(registry, &snapshot)
        {
            continue;
        }
        // Rebase the clock on a newest snapshot before any of its records
        // apply; its movers step to the clock's tick (`client_clock`).
        // Only the test frame record reads the rebase.
        #[cfg_attr(not(test), allow(unused_variables))]
        let (target_tick, rebase) =
            client_clock::prepare_snapshot_apply(prediction, replication, &snapshot);
        let mut outcome = replication.apply_snapshot_with_presentation(
            registry,
            &snapshot,
            target_tick,
            tick_dt,
            presentation_bindings,
            local_script_time,
        );
        presentation_payloads.append(&mut outcome.presentation_payloads);
        // Lead control reads only the newest snapshot's record; the controller
        // itself ignores any sequence it has already passed.
        if outcome.accepted_newest_snapshot {
            prediction.on_input_playout(snapshot.sequence, recipient.input_playout);
            state_slots.hold_quick_melee(recipient.quick_melee);
        }
        #[cfg(test)]
        frame_outcome
            .applied_snapshots
            .push(endpoint::AppliedSnapshotSample {
                server_tick: snapshot.server_tick,
                accepted_newest: outcome.accepted_newest_snapshot,
                // The record's own ack, as the clock reads it: reconcile does
                // not run on a record that arrives before its pawn arms.
                acked_tick: client_clock::local_pawn_ack(&snapshot),
                newest_sent: prediction.newest_sent_client_tick(),
                mover_corrections: outcome.mover_corrections.clone(),
                predicted_tick: Some(target_tick),
                entry_set: rebase == client_clock::Rebase::EntrySet,
                input_playout: recipient.input_playout,
            });
        for correction in &outcome.mover_corrections {
            if let Some(existing) = frame_outcome
                .mover_corrections
                .iter_mut()
                .find(|existing| existing.mover_id == correction.mover_id)
            {
                *existing = *correction;
            } else {
                frame_outcome.mover_corrections.push(*correction);
            }
        }

        // M15 Phase 3.5: apply this snapshot's replicated-state records. Validated as a
        // whole batch against the local schema, then committed all-or-nothing through
        // the engine store-write path (type/range/enum/finite checks run). Runs only on
        // a new highest-sequence snapshot. A late first entity baseline can produce
        // an additive ack, but its superseded state/faction batch must stay skipped.
        // Applied BEFORE the UI read snapshot is built (the receive path runs in
        // the Game-logic stage, well before render). Raw readers see the final host
        // sample this frame; the UI substitutes display-only timer targets. Ordered
        // raw timer observations reach crossings after local game logic settles.
        // The state acks ride back in the SAME `AckMessage` as the
        // entity acks (one ack per snapshot); refresh requests go out as their own
        // `ClientMessage::StateBaselineRefresh`.
        if outcome.accepted_newest_snapshot {
            let state_outcome = state_slots.apply_snapshot_state(
                slot_table,
                replication_identity,
                snapshot.sequence,
                &snapshot.state_schema_fingerprint,
                &snapshot.state_records,
            );
            state_slots.accept_timed_slot_sample(
                snapshot.server_tick,
                slot_table,
                &state_outcome,
                replication.received_required_ticks(),
            );
            frame_outcome
                .assist_progress_samples
                .extend(AssistProgressSample::from_applied_batch(
                    outcome
                        .local_reconcile
                        .as_ref()
                        .and_then(|local| local.acked_tick),
                    state_slots,
                    slot_table,
                    &state_outcome,
                ));
            let faction_sentiment_baseline = state_slots.apply_faction_sentiment(
                factions,
                faction_sentiment,
                snapshot.faction_sentiment_record.as_ref(),
            );
            let friendly_fire_baseline = state_slots.apply_friendly_fire(
                factions,
                defense,
                friendly_fire,
                snapshot.friendly_fire_record.as_ref(),
            );
            frame_outcome.replicated_state_changed |= !state_outcome.fresh_slots.is_empty();
            frame_outcome
                .owner_private_weapon
                .merge(&state_outcome.fresh_weapon_projection);
            if let Some(ack) = outcome.ack.as_mut() {
                ack.slot_baselines = state_outcome.slot_baselines;
                ack.faction_sentiment_baseline = faction_sentiment_baseline;
                ack.friendly_fire_baseline = friendly_fire_baseline;
            }
            for req in state_outcome.refresh_requests {
                client.send_input(wire::encode(&wire::ClientMessage::StateBaselineRefresh(
                    req,
                )));
            }
        }
        // M15 Phase 3 Task 3 + Task 7: a `local_player` baseline arms client prediction
        // with the marked local pawn AND materializes its descriptor-backed presentation.
        // Arm and materialize BEFORE reconcile so the just-armed pawn reconciles on its
        // arming snapshot too.
        if let Some(armed) = &outcome.armed_local_pawn {
            prediction.arm(armed.network_id, armed.entity_id);
            frame_outcome.armed_local_pawn = Some(ClientArmedLocalPawn {
                entity_id: armed.entity_id,
                entity_class: armed.entity_class.as_deref().map(|class| {
                    descriptor_class::decode_replicated_descriptor_class(class)
                        .canonical_name()
                        .to_string()
                }),
            });
        }
        frame_outcome.materialized_remote_entity_presentation |=
            snapshot_apply::materialize_snapshot_presentation(
                &outcome,
                descriptors,
                registry,
                replication,
                snapshot.server_tick,
                agent_params,
                hit_zone_store,
                host_movement_tuning,
                host_tuning,
                rebuild_movement_tuning,
                life_state_tables,
                mesh_clip_tables,
            );
        // M15 Phase 3 Task 5: reconcile the local predicted pawn against the
        // authoritative record this snapshot delivered — merge the movement subset,
        // restore the transform, prune through the host ack, replay the unacked tail,
        // snap the reconciled gameplay state, and compose the correction onto the
        // decaying presentation offset. Genuine teleports and non-finite offsets
        // cut; the magnitude floor cuts outside a protected finite life-state
        // glide. The registry-touching orchestration
        // lives in `reconcile`; long-lived prediction/smoothing state lives in
        // `prediction`.
        // Replay runs under the host's installed level gravity; with no payload
        // installed there is no movement tuning to replay with either.
        if let Some(local) = &outcome.local_reconcile
            && let Some(environment) = client_environment_view(host_tuning, environment_volumes)
        {
            #[cfg(test)]
            let (predicted, first_record_adoption) = (
                registry
                    .get_component::<Transform>(local.entity_id)
                    .ok()
                    .map(|transform| transform.position),
                prediction.first_record_pending(),
            );
            let pawn_before = mover_glide::pawn_before_reconcile(registry, local.entity_id);
            let _class = reconcile::reconcile_local_pawn_with_mover_history(
                registry,
                prediction,
                local.entity_id,
                local.transform,
                local.movement.as_ref(),
                local.acked_tick,
                local.server_tick,
                Some(replication.mover_history_mut()),
                collision,
                environment,
                tick_dt,
                life_state_tables,
            );
            mover_glide::exclude_mover_share_from_offset(
                prediction,
                pawn_before,
                &outcome.mover_corrections,
            );
            #[cfg(test)]
            if let (Some(class), Some(predicted), Ok(reconciled)) = (
                _class,
                predicted,
                registry.get_component::<Transform>(local.entity_id),
            ) {
                frame_outcome
                    .local_corrections
                    .push(endpoint::LocalCorrectionSample {
                        server_tick: local.server_tick,
                        acked_tick: local.acked_tick,
                        magnitude: (predicted - reconciled.position).length(),
                        class,
                        first_record_adoption,
                    });
            }
        }
        frame_outcome
            .local_teleport_adoptions
            .append(&mut prediction.teleport_adoptions);
        if let Some(pawn) = prediction.first_record_hold.take() {
            frame_outcome.local_first_record_hold = Some(pawn);
        }
        for buffer in client::encode_client_messages(&outcome) {
            client.send_input(buffer);
        }
    }

    replication.set_movers_land_whole(false);

    // NPC equipment redraws on the render tick. Remote sampling runs later in
    // the frame, so this pass reads the tick the previous frame reached;
    // `client_present_due_npc_equipment` after sampling draws on the frame itself.
    snapshot_apply::present_due_npc_equipment(
        registry,
        replication,
        descriptors,
        hit_zone_store,
        mesh_clip_tables,
    );

    // Apply once after every drained snapshot has materialized, using the newest
    // accepted header clock. Empty drains still release pre-sync deferred state.
    replication.apply_presentation_batch(
        registry,
        presentation_payloads,
        local_script_time,
        rtt_micros,
        presentation_bindings,
    );

    // A record that could not merge (no tuning yet) leaves the pawn without its
    // teleport record; prediction stays inert and a full baseline is requested
    // until one merges. Judged per frame, not per received record: an idle pawn's
    // stream carries records only while its resolved cursor advances. Nothing is asked for while
    // no merge could succeed: without tuning, or while the host's tuning gives the
    // pawn no movement component.
    let unmerged_wanted = prediction.first_record_pending()
        && client_environment_view(host_tuning, environment_volumes).is_some()
        && prediction.armed().is_some_and(|pawn| {
            registry
                .get_component::<PlayerMovementComponent>(pawn.entity_id)
                .is_ok()
        });
    if let Some(req) = replication.refresh_unmerged_local_pawn(unmerged_wanted) {
        client.send_input(wire::encode(&wire::ClientMessage::BaselineRefresh(req)));
    }

    // Resend pending baseline-refresh requests on the 5 Hz cadence. A request is one
    // BaselineRefresh ClientMessage on the reliable Input channel; the matching full
    // baseline clears the pending entry so the resend stops.
    let due = replication.tick_pending_repairs(frame_dt.as_secs_f32() * 1000.0);
    for req in due {
        let buffer = wire::encode(&wire::ClientMessage::BaselineRefresh(req));
        client.send_input(buffer);
    }
    frame_outcome.observed_teleports = replication.take_observed_teleports();
    frame_outcome
}

/// Flash each remote projectile that reached its drawn contact this frame,
/// once, at the contact. Runs after remote sampling, which retires them.
/// See: context/lib/networking.md §Wire/codec invariants · §Presentation events
/// vs. replicated state.
pub fn spawn_projectile_contact_flashes(
    registry: &mut EntityRegistry,
    descriptors: &[EntityTypeDescriptor],
    replication: &mut ClientReplication,
) {
    for retired in replication.take_projectile_flashes() {
        let (weapon_name, mode) =
            postretro_foundation::split_projectile_presentation_name(&retired.entity_class);
        let Some(config) = descriptors
            .iter()
            .find(|descriptor| descriptor.canonical_name.as_deref() == Some(weapon_name))
            .and_then(|descriptor| descriptor.weapon.as_ref())
            .and_then(|weapon| weapon.projectile_for_mode(mode))
            .and_then(|projectile| projectile.visual.impact_light.as_ref())
        else {
            continue;
        };
        weapon::spawn_projectile_impact_light(registry, retired.transform.position, config);
    }
}

fn snapshot_requires_descriptor_table(snapshot: &SnapshotMessage) -> bool {
    snapshot.records.iter().any(|record| match record {
        EntityRecord::FullBaseline { entity_class, .. }
        | EntityRecord::Delta { entity_class, .. } => entity_class.is_some(),
        EntityRecord::Despawn { .. } => false,
    })
}

/// Drive one connected-client predicted fixed tick (M15 Phase 3 Task 3). Sends
/// exactly one `ClientMessage::Input` for `command` (stamped with the next
/// monotonic `client_tick`) on the reliable `Channel::Input`, then — once
/// prediction is armed — advances the local pawn through the movement-only replay
/// helper and writes the predicted `Transform` + `PlayerMovementComponent` back to
/// the registry. Returns the sent `client_tick` even when prediction is not yet
/// armed, so the caller can bind current-frame client fire to the command it sent.
///
/// This is the connected-client substitute for the local movement stage of
/// `sim::simulate_tick`: it advances ONLY the local pawn's movement (no AI, weapons,
/// death sweep, or reactions — those stay host-authoritative and arrive via
/// snapshots). The caller skips `simulate_tick` for local gameplay movement when
/// this returns. Before the `local_player` baseline arms prediction, the client
/// still sends input but drives no provisional pawn (`false`).
///
/// Game-logic-owned: the mutable registry borrow is threaded in by the caller so
/// this module never reaches into `App`.
pub struct ClientPredictionTickContext<'a, C: MovementCollisionSource> {
    pub command: &'a SimCommand,
    pub collision: &'a C,
    /// The replicated bodies the pawn keeps its distance from.
    pub replication: &'a ClientReplication,
    /// This client's own environment volumes; the level gravity comes from
    /// `host_tuning` through [`client_environment_view`].
    pub environment_volumes: &'a EnvironmentVolumes,
    pub host_tuning: Option<&'a TuningPayload>,
    pub tick_dt: f32,
}

/// One connected-client input send plus its local forward-prediction outcome.
/// Reconciliation deliberately does not construct this type: replayed movement
/// events must never re-fire local presentation or reaction effects.
pub struct ClientPredictionTickResult {
    pub client_tick: u32,
    pub movement_events: MovementEvents,
}

pub fn client_predict_tick<C: MovementCollisionSource>(
    registry: &mut EntityRegistry,
    client: &mut NetClient,
    prediction: &mut ClientPrediction,
    context: ClientPredictionTickContext<'_, C>,
) -> ClientPredictionTickResult {
    client_predict_tick_with_sender(
        registry,
        &mut |bytes| client.send_input(bytes),
        prediction,
        context,
    )
}

/// [`client_predict_tick`] with the transport send injected. The conditioned-link
/// harness drives this same body, so its proofs exercise the production stamp,
/// armed-state read and registry write rather than a mirror of them.
pub(crate) fn client_predict_tick_with_sender<C: MovementCollisionSource>(
    registry: &mut EntityRegistry,
    send_input: &mut dyn FnMut(Vec<u8>),
    prediction: &mut ClientPrediction,
    context: ClientPredictionTickContext<'_, C>,
) -> ClientPredictionTickResult {
    let ClientPredictionTickContext {
        command,
        collision,
        replication,
        environment_volumes,
        host_tuning,
        tick_dt,
    } = context;
    // 1. Send exactly one Input command for this predicted tick, stamped with the
    //    next monotonic client_tick. Sent even before the baseline arms prediction
    //    so the host's command stream starts immediately on connect.
    let input = stamped_client_input(prediction, command, registry);
    let client_tick = input.client_tick;
    send_input(wire::encode(&wire::ClientMessage::Input(input)));
    prediction.diag_record_predict_send();

    // 2. Before the local baseline arms prediction, or before the host's tuning
    //    installs its level gravity, drive no provisional pawn.
    let (Some(armed), Some(environment)) = (
        prediction.armed(),
        client_environment_view(host_tuning, environment_volumes),
    ) else {
        return ClientPredictionTickResult {
            client_tick,
            movement_events: MovementEvents::default(),
        };
    };

    // 3. Read the armed pawn's current applied state (seeded from the authoritative
    //    baseline / last reconcile). A missing pawn means the mapping went stale
    //    between arming and now; skip this tick rather than predict from nothing.
    let prev = match (
        registry.get_component::<Transform>(armed.entity_id),
        registry.get_component::<PlayerMovementComponent>(armed.entity_id),
    ) {
        (Ok(transform), Ok(movement)) => {
            // The vault bar comes from the pawn's declared profile stamp, or for
            // an undeclared pawn from its HP, as on the host. Death and profile
            // changes are host-authoritative; a client that predicts past one
            // takes one correction, inside the vault tolerance. The bar also
            // refuses vault entry this tick; reconcile replay has no registry
            // and keeps the bar this call leaves.
            let mut movement = movement.clone();
            crate::sim::drop_vault_if_barred(registry, armed.entity_id, &mut movement);
            (*transform, movement)
        }
        _ => {
            return ClientPredictionTickResult {
                client_tick,
                movement_events: MovementEvents::default(),
            };
        }
    };

    // 4. Advance the local pawn one predicted tick through the movement-only helper
    //    and record it, with the bodies it read, in the history ring.
    let bodies = replication.near_bodies(
        collision.combined_collision(MovingBody::Player).poses,
        &prev.1,
        prev.0.position,
    );
    let Some((transform, movement, movement_events)) = prediction
        .predict_tick_with_events_and_armed(
            input,
            prev,
            collision,
            environment,
            tick_dt,
            bodies,
            |index| {
                collision
                    .combined_collision(MovingBody::Player)
                    .static_world
                    .teleporters
                    .armed(registry, index)
            },
        )
    else {
        return ClientPredictionTickResult {
            client_tick,
            movement_events: MovementEvents::default(),
        };
    };

    if let Some(overlap) = &movement_events.static_overlap {
        crate::sim::report_static_overlap(
            collision
                .combined_collision(MovingBody::Player)
                .static_world,
            registry,
            armed.entity_id,
            overlap,
        );
    }

    // 5. Stamp previous = current for the local pawn BEFORE writing the new predicted
    //    pose — the per-tick transform-history bookkeeping the render path needs. The
    //    connected client skips `simulate_tick` (it would rerun AI/weapons/death), so
    //    the registry-wide stage-0 `snapshot_transforms` never runs here; this is its
    //    single-pawn equivalent. Without it `previous_transforms[localpawn]` freezes at
    //    the last reconcile/spawn and the render-stage `interpolated_transform` (local
    //    pawn mesh + any prev/current-derived velocity) lerps live-current against an
    //    ever-staler previous, producing the velocity-proportional first-person jitter.
    registry.snapshot_transform(armed.entity_id);

    // 6. Write the predicted state back to the registry so camera follow, collision,
    //    and the next predicted tick read it. Task 5 reconciles this against the
    //    authoritative snapshot.
    if movement_events.teleport.is_some() {
        let _ = registry.set_presentation_transform(armed.entity_id, transform);
    } else {
        let _ = registry.set_component(armed.entity_id, transform);
    }
    let _ = registry.set_component(armed.entity_id, movement);
    ClientPredictionTickResult {
        client_tick,
        movement_events,
    }
}

/// The local-pawn presentation offset: the decaying composition of smoothed reconcile
/// corrections, added to the local pawn's gameplay-authoritative registry transform to
/// produce the continuous first-person *presentation* eye. `Vec3::ZERO` for
/// single-player, the host, or a client whose prediction is unarmed / fully converged.
/// The connected client's predicted tick reads it at tick rate and folds it into the
/// camera follow before the frame-timing push, so every render-rate consumer
/// interpolates presented eyes and none re-adds it. Gameplay reads the snapped
/// registry transform.
pub fn client_local_presentation_offset(endpoint: Option<&NetEndpoint>) -> Vec3 {
    match endpoint {
        Some(NetEndpoint::Client { prediction, .. }) => prediction.presentation_offset(),
        _ => Vec3::ZERO,
    }
}

/// The fixed-tick time scale for the frame about to begin: lead control's
/// held scale on a connected client, 1 everywhere else (single player, the
/// host seat, the frontend, after leaving a session). `commit` marks a level's
/// commit frame, which returns the scale to 1. Call before
/// `FrameTiming::begin_frame`.
pub fn client_time_scale(endpoint: Option<&mut NetEndpoint>, commit: bool) -> f64 {
    match endpoint {
        Some(NetEndpoint::Client { prediction, .. }) => prediction.lead_time_scale(commit),
        _ => 1.0,
    }
}

/// The connected client's predicted tick: the server tick at which the host
/// will run its newest command, which live movers and reconcile replay share.
/// `None` on any other role, and before a participation entry sets the clock.
/// Test rows read it; the engine reads the clock through the mover seams.
#[cfg(test)]
pub(crate) fn client_predicted_server_tick(endpoint: Option<&NetEndpoint>) -> Option<u32> {
    match endpoint {
        Some(NetEndpoint::Client { prediction, .. }) => prediction.predicted_server_tick(),
        _ => None,
    }
}

/// After a connected client's live mover tick, before its pawn predicts
/// against the movers: a mover sample that arrived ahead of the predicted tick
/// takes over once the movers reach its tick, as replay already seeds from
/// it. The movers have stepped and this tick's command is not yet stamped, so
/// they stand one tick past the clock. Returns the corrections for the caller
/// to publish and settle as it does an apply's; empty almost always, since
/// samples wait only before an entry's first ack.
pub fn client_reseed_reached_movers(
    endpoint: Option<&mut NetEndpoint>,
    registry: &mut EntityRegistry,
    tick_dt: f32,
) -> Vec<MoverCorrection> {
    let Some(NetEndpoint::Client {
        prediction,
        replication,
        ..
    }) = endpoint
    else {
        return Vec::new();
    };
    let Some(predicted) = prediction.predicted_server_tick() else {
        return Vec::new();
    };
    replication.reseed_reached_movers_on_tick(registry, predicted.wrapping_add(1), tick_dt)
}

/// Before a connected client's live mover tick: the movers it must not step.
/// A mover first bound by a sample ahead of the predicted tick holds that
/// sample's pose until the tick reaches it, then runs on from it, so the live
/// tick leaves it still (publishing it at rest) while the tick it advances to
/// has not passed the sample's. Collision then reads the held pose, as replay
/// does at those ticks. Empty, without allocating, almost always: holds
/// happen only before an entry's first ack.
pub fn client_held_mover_entities(endpoint: Option<&NetEndpoint>) -> Vec<EntityId> {
    let Some(NetEndpoint::Client {
        prediction,
        replication,
        ..
    }) = endpoint
    else {
        return Vec::new();
    };
    let Some(predicted) = prediction.predicted_server_tick() else {
        return Vec::new();
    };
    // The tick has not stamped its command yet: the movers step to one past
    // the clock, as [`client_reseed_reached_movers`] reads it.
    replication.held_mover_entities(predicted.wrapping_add(1))
}

/// Whether a connected client holds a mover sample waiting ahead of its
/// predicted tick, so [`client_reseed_reached_movers`] may correct a mover.
/// Lets the live tick skip its eye hand-off work on the usual empty case.
pub fn client_has_waiting_mover_samples(endpoint: Option<&NetEndpoint>) -> bool {
    match endpoint {
        Some(NetEndpoint::Client { replication, .. }) => replication.has_waiting_mover_samples(),
        _ => false,
    }
}

/// Close a connected client's frame, once, after its fixed ticks and before
/// anything presents movers. At the end of a participation entry's first
/// frame, while the stream is unacked, the predicted-tick clock rebases to the
/// entry snapshot's tick plus only the commands sent after this frame, so the
/// catch-up ticks of a frame that hitched while applying the entry never enter
/// it, and every bound mover lands whole on its newest sample stepped to the
/// rebased tick. Returns the corrections for the caller to publish and settle
/// as it does an apply's; empty on every other frame and role.
pub fn client_end_frame(
    endpoint: Option<&mut NetEndpoint>,
    registry: &mut EntityRegistry,
    tick_dt: f32,
) -> Vec<MoverCorrection> {
    let Some(NetEndpoint::Client {
        prediction,
        replication,
        ..
    }) = endpoint
    else {
        return Vec::new();
    };
    client_clock::end_client_frame(prediction, replication, registry, tick_dt)
}

/// Whether [`client_end_frame`] will rebase the clock and land movers now:
/// the end of an unacked entry frame that sent a command since its applies.
/// Lets the frame loop skip its eye hand-off work on every other frame.
pub fn client_end_frame_rebases(endpoint: Option<&NetEndpoint>) -> bool {
    match endpoint {
        Some(NetEndpoint::Client { prediction, .. }) => prediction
            .clock()
            .end_frame_rebases(prediction.newest_sent_client_tick()),
        _ => false,
    }
}

/// Test seam: stamp one command tick, as each client predicted tick does, for
/// a fixture whose client sends no input, so its predicted tick advances one
/// per fixed tick as production's does. Returns the stamped tick.
#[cfg(feature = "test-support")]
pub fn client_prediction_stamp_command_tick(prediction: &mut ClientPrediction) -> u32 {
    prediction.next_client_tick()
}

pub fn client_peek_next_command_tick(endpoint: Option<&NetEndpoint>) -> Option<u32> {
    match endpoint {
        Some(NetEndpoint::Client { prediction, .. }) => Some(prediction.peek_next_client_tick()),
        _ => None,
    }
}

/// Allocate the next command tick and stamp it with the teleport frame its facing
/// was sampled in: the armed pawn's accumulated teleport yaw, read from the same
/// registry state the camera follows. Before the client's first record for its pawn
/// (and after a level unload disarms prediction) nothing has turned the facing, so
/// the stamp is zero. Only [`client_predict_tick`] calls this: one client tick is
/// one predicted step, and nothing else (a cancel included) allocates a tick.
pub(crate) fn stamped_client_input(
    prediction: &mut ClientPrediction,
    command: &SimCommand,
    registry: &EntityRegistry,
) -> wire::InputCommand {
    let mut input = sim_command_to_input(command, prediction.next_client_tick());
    input.teleport_yaw_stamp = prediction
        .armed()
        .and_then(|pawn| {
            registry
                .get_component::<PlayerMovementComponent>(pawn.entity_id)
                .ok()
        })
        .map_or(0.0, |movement| movement.teleport.accumulated_yaw);
    input
}

pub fn client_local_pawn_network_id(endpoint: Option<&NetEndpoint>) -> Option<NetworkId> {
    match endpoint {
        Some(NetEndpoint::Client { replication, .. }) => replication.local_pawn_network_id(),
        _ => None,
    }
}

/// The connected client's owner-private weapon values as last committed, each
/// with the host wieldable slot it describes. Empty on any other role.
pub fn client_weapon_projection(
    endpoint: Option<&NetEndpoint>,
) -> weapon::ReplicatedWeaponProjection {
    match endpoint {
        Some(NetEndpoint::Client { state_slots, .. }) => *state_slots.weapon_projection(),
        _ => weapon::ReplicatedWeaponProjection::default(),
    }
}

pub fn shot_id(
    pawn: NetworkId,
    start_tick: u32,
    lane: postretro_foundation::ActivationLane,
    ordinal: u8,
) -> ShotId {
    ShotId::from_parts(pawn.0, start_tick, lane, ordinal)
}

/// `client_tick` is the tick a strike touched these bodies on; a gun's shot
/// sends 0, and its host reads none.
pub fn client_send_hit_declaration(
    endpoint: Option<&mut NetEndpoint>,
    shot_id: postretro_foundation::ShotId,
    client_tick: u32,
    hits: &[weapon::LocalHitRecord],
    world_contacts: &[weapon::WorldContact],
) -> Option<usize> {
    let Some(NetEndpoint::Client {
        client,
        replication,
        ..
    }) = endpoint
    else {
        return None;
    };

    let records = local_hits_to_wire_records(hits, world_contacts, |entity_id| {
        replication.network_id_for_entity(entity_id)
    });
    let record_count = records.len();
    client.send_input(wire::encode(&wire::ClientMessage::HitDeclaration(
        wire::HitDeclaration {
            shot_id: crate::wire_convert::shot_id_to_wire(shot_id),
            records,
            client_tick,
        },
    )));
    Some(record_count)
}

/// Retire one predicted projectile shot. A contact always carries one record so
/// the host can preserve presentation contact independently of damage-target
/// validation. `u32::MAX` is the target sentinel for world or no-longer-nameable
/// entity contacts; normal range/ownership checks still gate the declaration.
pub fn client_send_projectile_resolution_declaration(
    endpoint: Option<&mut NetEndpoint>,
    shot_id: postretro_foundation::ShotId,
    impact: Option<&weapon::WeaponImpact>,
) -> Option<usize> {
    let Some(NetEndpoint::Client {
        client,
        replication,
        ..
    }) = endpoint
    else {
        return None;
    };

    let records = impact
        .map(|impact| {
            let target = impact
                .target
                .and_then(|target| replication.network_id_for_entity(target))
                .map_or(PRESENTATION_CONTACT_TARGET, |target| target.0);
            vec![wire::HitRecord {
                target,
                point: impact.point.to_array(),
                zone: impact.zone.clone(),
                normal: impact.normal.to_array(),
            }]
        })
        .unwrap_or_default();
    let record_count = records.len();
    client.send_input(wire::encode(&wire::ClientMessage::HitDeclaration(
        wire::HitDeclaration {
            shot_id: crate::wire_convert::shot_id_to_wire(shot_id),
            records,
            client_tick: 0,
        },
    )));
    Some(record_count)
}

/// Entity hits become damage claims; world contacts ride as presentation-only
/// records under the reserved target, so the host holds every contact.
fn local_hits_to_wire_records(
    hits: &[weapon::LocalHitRecord],
    world_contacts: &[weapon::WorldContact],
    mut resolve: impl FnMut(EntityId) -> Option<NetworkId>,
) -> Vec<wire::HitRecord> {
    hits.iter()
        .filter_map(|hit| {
            let target = resolve(hit.target)?;
            Some(wire::HitRecord {
                target: target.0,
                point: hit.point.to_array(),
                zone: hit.zone.clone(),
                normal: hit.normal.to_array(),
            })
        })
        .chain(world_contacts.iter().map(|contact| wire::HitRecord {
            target: PRESENTATION_CONTACT_TARGET,
            point: contact.point.to_array(),
            zone: None,
            normal: contact.normal.to_array(),
        }))
        .collect()
}

/// Connected-client [`shift_local_presentation_offset`]; a no-op elsewhere.
pub fn client_shift_local_presentation_offset(
    endpoint: Option<&mut NetEndpoint>,
    delta: glam::Vec3,
) {
    if let Some(NetEndpoint::Client { prediction, .. }) = endpoint {
        prediction.shift_presentation_offset(delta);
    }
}

/// Decay the local-pawn presentation offset once per predicted tick, after the
/// tick-rate camera follow has folded it into the camera pose and before that pose
/// is pushed to frame timing. The render stage interpolates those presented poses
/// directly, so the offset enters the frame-timing endpoints exactly once. A no-op
/// for single-player, the host, or a client with no correction in flight.
pub fn client_decay_local_correction(endpoint: Option<&mut NetEndpoint>) {
    if let Some(NetEndpoint::Client { prediction, .. }) = endpoint {
        prediction.decay_presentation_offset();
    }
}

/// Sample every remote entity's interpolation buffer and write the resulting poses
/// through the registry's remote-presentation helper. Game-logic-owned:
/// called once per frame, **after** `client_receive_and_apply` (which fills the
/// buffers) and **before** the render collectors read entities, so the renderer stays
/// read-only over the registry.
///
/// The render target is `estimated_server_tick - interpolation_delay`. Half the
/// smoothed RTT covers snapshot transit, jitter sets the buffer delay on top, and
/// recent held-newest starvation temporarily adds headroom. The delay never drops
/// below the decaying peak of measured snapshot arrival lag plus one snapshot
/// interval, and the render target slews toward its new value when the delay steps
/// (see `InterpolationDelayState`).
/// Before the time-sync estimator has folded its first echo (`estimated_server_tick`
/// is `None`), there is no trustworthy clock to render against, so the buffers are
/// left unsampled and remote entities stay at their last-applied snapshot pose. Their
/// walk rate still derives from that held pose's zero XZ speed, while avatar aim uses
/// its newest finite held pitch. No server tick is invented before initialization.
///
/// The mutable registry borrow is threaded in by the caller (`main.rs`), so this
/// module never reaches into `App`.
///
/// `frame_dt_secs` is the frame's wall-clock delta (the same per-frame delta the frame
/// loop computes); it drives the framerate-independent starvation feedback so the
/// adaptive delay's time-constant does not scale with frame rate, and it is the
/// render target's nominal playback, so an estimate jump slews rather than jumps.
/// `frame_anim_time` is the slow-mo/freeze-gated animation clock used by mesh sampling;
/// remote walk-rate rebases must use this exact clock for clip-time continuity.
pub fn client_sample_interpolation(
    registry: &mut EntityRegistry,
    replication: &mut ClientReplication,
    time_sync: &ClientTimeSync,
    interpolation_delay: &mut InterpolationDelayState,
    frame_dt_secs: f64,
    frame_anim_time: f64,
    mover_alpha: f32,
) -> ClientPresentationInputs {
    // No estimate yet: retain the last-applied pose until the clock initializes,
    // while deriving walk playback from that held (zero-speed) presentation.
    let Some(estimated_tick) = time_sync.estimated_server_tick() else {
        replication.note_presented_tick(None);
        replication.apply_all_enemy_states(registry);
        replication.end_pending_presentation_without_clock(registry);
        replication.apply_held_remote_enemy_walk_playback_rates(registry, frame_anim_time);
        replication.apply_held_remote_player_presentation(registry, frame_anim_time);
        // Nothing was rebased this frame: no remote stands on a drawn deck.
        replication.clear_rebased_riders();
        return replication.presented_player_inputs().clone();
    };
    // Jitter and RTT are available whenever the estimate is; default to 0 defensively.
    let jitter = time_sync.jitter_micros().unwrap_or(0.0);
    let rtt = time_sync.rtt_micros().unwrap_or(0.0);
    // Measured arrival lag of the newest accepted snapshot. This runs in the same
    // frame as `client_receive_and_apply`, so the estimate is read at receive time
    // to within the frame; a snapshot already folded is skipped.
    if let Some(newest_snapshot_tick) = replication.latest_server_tick() {
        interpolation_delay.observe_newest_snapshot(
            estimated_tick,
            newest_snapshot_tick,
            SERVER_TICK_MICROS,
        );
    }
    let render_server_tick = interpolation_delay.render_server_tick(
        estimated_tick,
        frame_dt_secs,
        jitter,
        rtt,
        SERVER_TICK_MICROS,
    );
    let stats = replication.sample_into_registry(
        registry,
        render_server_tick,
        frame_anim_time,
        mover_alpha,
    );
    if stats.presented > 0 {
        interpolation_delay.observe_sampled_frame(stats.starvation_feedback > 0, frame_dt_secs);
    }
    ClientPresentationInputs {
        render_server_tick: Some(render_server_tick),
        ..replication.presented_player_inputs().clone()
    }
}

/// Redraw each remote NPC's equipment change the render tick has reached, so
/// its hand and holsters change on the frame its clip reaches the swap. Call
/// after [`client_sample_interpolation`], which records that tick; before the
/// render clock names one, every queued change draws. `client_receive_and_apply`
/// also redraws, a frame late, what this call has not.
/// See: context/lib/networking.md §Time sync (Enemy animation)
pub fn client_present_due_npc_equipment(
    registry: &mut EntityRegistry,
    replication: &mut ClientReplication,
    descriptors: &[EntityTypeDescriptor],
    hit_zone_store: &crate::scripting_systems::hit_zones::HitZoneStore,
    mesh_clip_tables: &crate::scripting_systems::mesh_anim::MeshClipTables,
) {
    snapshot_apply::present_due_npc_equipment(
        registry,
        replication,
        descriptors,
        hit_zone_store,
        mesh_clip_tables,
    );
}

/// Move every pawn's weapon to the tick the pawn is drawn at and mount what it then
/// holds, so a switch draws with the pose it belongs to. Call once a frame after
/// [`client_sample_interpolation`] and
/// [`ClientStateApply::advance_timed_slot_targets`], which name those ticks, and ahead
/// of whatever follows [`ClientReplication::presented_pawn_weapons`] or reads the
/// timed slots' targets.
/// See: context/lib/networking.md §Host-side remote-pawn presentation
pub fn client_present_pawn_weapons(
    registry: &mut EntityRegistry,
    replication: &mut ClientReplication,
    state_slots: &mut state_slots::ClientStateApply,
    descriptors: &[EntityTypeDescriptor],
    hit_zone_store: &crate::scripting_systems::hit_zones::HitZoneStore,
    mesh_clip_tables: &crate::scripting_systems::mesh_anim::MeshClipTables,
) {
    replication.present_pawn_weapons(
        state_slots.timed_slot_clock(),
        registry,
        descriptors,
        hit_zone_store,
        mesh_clip_tables,
    );
    let own = replication.presented_own_weapon();
    state_slots.show_recorded_reload(own.map(|own| own.timeline));
}

/// Sample every remote at a caller-chosen render tick, as
/// [`client_sample_interpolation`] does once time sync names one. Binary-level
/// harnesses drive a deterministic render clock through it; production derives
/// the tick from time sync.
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub fn client_sample_interpolation_at(
    registry: &mut EntityRegistry,
    replication: &mut ClientReplication,
    render_server_tick: f64,
    frame_anim_time: f64,
    mover_alpha: f32,
) -> ClientPresentationInputs {
    replication.sample_into_registry(registry, render_server_tick, frame_anim_time, mover_alpha);
    ClientPresentationInputs {
        render_server_tick: Some(render_server_tick),
        ..replication.presented_player_inputs().clone()
    }
}

/// Resolve the host-authoritative prediction values for one spawned slot pawn.
/// The wieldable rows come from its live inventory, not the authored loadout: a
/// descriptor refresh retunes existing instances, while loadout changes wait for
/// the next pawn install. `environment` is the host's current level state
/// ([`host_environment_tuning`]), shared by every pawn's payload. The payload's
/// `spawn_active_slot` is the inventory's composition-time selection, and its
/// weapon speeds the ones last evaluated for the pawn: never the reload speed,
/// because a client predicts no reload. The net crate carries the
/// resulting JSON bytes without learning this vocabulary.
/// Build one host-resolved wieldable row from a live weapon entity.
pub(crate) fn build_wieldable_row(
    registry: &EntityRegistry,
    weapon_id: EntityId,
    descriptors: &[EntityTypeDescriptor],
    default_weapon_placement: Option<&WeaponPlacementDescriptor>,
) -> Option<WieldableTuningPayload> {
    let canonical_name = registry
        .get_component::<DescriptorProvenance>(weapon_id)
        .ok()?
        .canonical_name
        .clone();
    let weapon = registry.get_component::<WeaponComponent>(weapon_id).ok()?;
    let authored = descriptors
        .iter()
        .find(|descriptor| descriptor.canonical_name.as_deref() == Some(canonical_name.as_str()))
        .and_then(|descriptor| descriptor.weapon.as_ref());
    let authored_placement = authored.and_then(|weapon| weapon.placement.as_ref());
    let (modes, mode_numbers) = WieldableTuningPayload::modes_from_weapon(weapon);
    let (ammo, heat) = WieldableTuningPayload::ammo_and_heat_from_weapon(weapon);
    let mut row = WieldableTuningPayload {
        canonical_name,
        placement: postretro_foundation::resolve_weapon_placement(
            default_weapon_placement,
            None,
            authored_placement,
            None,
        ),
        muzzle_offset: weapon.muzzle_offset.map(|offset| offset.to_array()),
        range: weapon.range,
        primary: (*weapon.primary).clone(),
        secondary: weapon.secondary.as_deref().cloned(),
        damage: weapon.damage,
        knockback: weapon.knockback,
        projectile: weapon.projectile.clone(),
        splash: weapon.splash.clone(),
        ammo,
        heat,
        pellet_count: weapon.pellet_count,
        spread_degrees: weapon.spread_degrees,
        bloom_per_shot_degrees: weapon.bloom_per_shot_degrees,
        bloom_max_degrees: weapon.bloom_max_degrees,
        bloom_decay_degrees_per_second: weapon.bloom_decay_degrees_per_second,
        bloom_decay_delay_ms: weapon.bloom_decay_delay_ms,
        movement_spread_degrees: weapon.movement_spread_degrees,
        spread_vertical_bias: weapon.spread_vertical_bias,
        resolution: weapon.resolution,
        lower_ms: weapon.lower_ms,
        raise_ms: weapon.raise_ms,
        block_during_reload: weapon.block_during_reload,
        secondary_route: weapon.secondary_route.clone(),
        modes,
        mode_numbers,
        // The authored default, while the instance still lists it.
        default_mode: authored
            .and_then(|authored| authored.default_mode.clone())
            .filter(|name| weapon.attack_modes.iter().any(|mode| &*mode.name == name)),
        mode_switch_ms: weapon.mode_switch_ms,
        quick_melee: QuickMeleeChoice::Omitted,
        instance: weapon_id.to_raw(),
        applied_mode: postretro_scripting_core::player_slots::applied_attack_mode_number(weapon),
    };
    weapon.activation_programs.write_timings(
        &mut row.primary,
        row.secondary.as_mut(),
        &mut row.modes,
    );
    Some(row)
}

pub fn tuning_payload_for_pawn(
    registry: &EntityRegistry,
    pawn: EntityId,
    descriptors: &[EntityTypeDescriptor],
    default_weapon_placement: Option<&WeaponPlacementDescriptor>,
    environment: &EnvironmentTuning,
    life_state_names: &[String],
    life_state_table_revision: u8,
) -> TuningPayload {
    let class = registry
        .get_component::<DescriptorProvenance>(pawn)
        .ok()
        .map(|provenance| provenance.canonical_name.as_str())
        .unwrap_or("player");
    let descriptor = descriptors
        .iter()
        .find(|descriptor| descriptor.canonical_name.as_deref() == Some(class));
    let movement = descriptor.and_then(|descriptor| descriptor.movement.clone());
    let row_of = |weapon_id: EntityId| {
        build_wieldable_row(registry, weapon_id, descriptors, default_weapon_placement)
    };
    let inventory = registry.get_component::<Inventory>(pawn).ok();
    let quick_weapons: Vec<_> = inventory
        .into_iter()
        .flat_map(Inventory::quick_weapons)
        .filter_map(row_of)
        .collect();
    // Only a weapon with a row: a client refuses a payload that names another.
    let quick_name = |weapon: EntityId| {
        let instance = weapon.to_raw();
        let row = quick_weapons.iter().find(|row| row.instance == instance);
        row.map(|row| row.canonical_name.clone())
    };
    let own_quick_melee = inventory
        .and_then(|inventory| inventory.own_quick_melee)
        .and_then(quick_name);
    let mut wieldables = TuningPayload::empty_wieldables();
    if let Some(inventory) = inventory {
        for slot in 0..WIELDABLE_SLOT_CAPACITY {
            let Some(weapon_id) = inventory.wieldables[slot] else {
                continue;
            };
            let Some(mut row) = row_of(weapon_id) else {
                continue;
            };
            // As the live inventory holds it, not as authored: a client swings what its host
            // swings.
            row.quick_melee = match inventory.hand_quick_melee[slot] {
                HandQuickMelee::Unresolved | HandQuickMelee::Pawns => QuickMeleeChoice::Omitted,
                HandQuickMelee::Off => QuickMeleeChoice::Off,
                HandQuickMelee::Weapon(weapon) => {
                    quick_name(weapon).map_or(QuickMeleeChoice::Off, QuickMeleeChoice::Weapon)
                }
            };
            wieldables[slot] = Some(row);
        }
    }
    // The composition-time selection, not the live active slot: a switch must
    // never read as changed tuning under the whole-struct dedupe.
    let spawn_active_slot = registry
        .get_component::<Inventory>(pawn)
        .map_or(0, |inventory| inventory.spawn_active_slot);
    let mut payload = TuningPayload::new(movement, wieldables, environment.clone())
        .with_quick_melee(own_quick_melee, quick_weapons)
        .with_spawn_active_slot(spawn_active_slot)
        .with_weapon_switch_speed(postretro_entities::components::weapon_speed::switch_speed(
            registry, pawn,
        ))
        .with_weapon_attack_speed(postretro_entities::components::weapon_speed::attack_speed(
            registry, pawn,
        ));
    payload.life_state_names =
        tuning_payload::project_player_life_state_names(descriptors, life_state_names);
    payload.life_state_table_revision = life_state_table_revision;
    payload.life_state_profiles = descriptor
        .and_then(|descriptor| descriptor.life_states.as_ref())
        .map(|states| {
            states
                .state_ids
                .values()
                .filter_map(|id| states.profile(*id).cloned().map(|profile| (*id, profile)))
                .collect()
        })
        .unwrap_or_default();
    payload
}

/// The host's current level state for the tuning payload, read live at every
/// send so a pawn materialized after a mid-level `setGravity` or a manifest
/// reload receives the current values. The fluid table is the host registry's
/// movement half, the same table its own volumes resolve against. The one
/// place host environment tuning is resolved.
pub fn host_environment_tuning(script_ctx: &postretro_entities::ScriptCtx) -> EnvironmentTuning {
    EnvironmentTuning {
        level_gravity: script_ctx.gravity.get(),
        fluids: FluidMovementTable::from_registry(&script_ctx.data_registry.borrow().fluids),
        status_names: script_ctx
            .data_registry
            .borrow()
            .defense
            .statuses
            .iter()
            .map(|status| status.name.clone())
            .collect(),
    }
}

#[allow(clippy::too_many_arguments)]
fn cleanup_stale_slot_replacement(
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
) {
    let Some(pawn) = slot_pawns.pawn_for(client_id) else {
        return;
    };
    if registry.exists(pawn) {
        return;
    }

    let Some(_removed_pawn) = slot_pawns.remove_client(client_id) else {
        return;
    };
    command_queues.remove_client(client_id);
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

#[allow(clippy::too_many_arguments)]
fn cleanup_remote_pawn_owned_state(
    registry: &mut EntityRegistry,
    allocator: &mut NetworkIdAllocator,
    replicable: &mut ReplicableSet,
    owners: &mut MovementOwners,
    weapon_owners: &mut WeaponOwners,
    open_shots: &mut OpenAuthorizedShots,
    pending_hit_declarations: &mut PendingHitDeclarations,
    weaponless_fire_logged: &mut std::collections::HashSet<EntityId>,
    client_id: u64,
    pawn: EntityId,
) {
    // Pawn and sibling weapon are one runtime ownership unit. Despawning both
    // prevents a non-cancellable reload from surviving without the reserve-owning
    // pawn that must finish its transfer.
    // A declaration still waiting binds to its march first, so a rocket the
    // client declared lands as declared.
    pending_hit_declarations.bind_leaving_client_marches(open_shots, client_id);
    pending_hit_declarations.remove_client(client_id);
    open_shots.remove_client(client_id);
    open_shots.remove_pawn(pawn);
    weaponless_fire_logged.remove(&pawn);
    owners.remove_pawn(pawn);
    weapon_owners.remove_pawn(pawn);
    replicable.unregister(pawn);
    allocator.forget(pawn);
    let _ = registry.despawn(pawn);
    allocator.forget_dead(registry, replicable);
}

struct HostHitIngestContext<'a> {
    registry: &'a mut EntityRegistry,
    friendly_fire: LiveFriendlyFire<'a>,
    collision_world: &'a CollisionWorld,
    allocator: &'a NetworkIdAllocator,
    owners: &'a MovementOwners,
    open_shots: &'a mut OpenAuthorizedShots,
}

#[derive(Debug, Default, Clone, PartialEq)]
struct HitDeclarationResult {
    sounds: Option<std::sync::Arc<postretro_foundation::ActivationSounds>>,
    action: Option<std::sync::Arc<postretro_foundation::WeaponActivationDescriptor>>,
    fire_accepted: bool,
    hit_accepted: bool,
    projectile_contact: Option<Vec3>,
    /// `projectile_contact` is on a sky face: the flight ends there, and
    /// nothing is presented on any peer. `contacts` is then empty.
    on_sky: bool,
    /// Every validated contact of the shot, for its one `impact` event.
    contacts: Vec<emission::ImpactContact>,
    /// Canonical name of the shot's weapon, whose sounds the impact plays.
    weapon: Option<String>,
    /// The type the shot deals, frozen at its FIRE, the mod's default included.
    damage_type: Option<std::sync::Arc<str>>,
    /// Where the contacts were reached from; `None` when the shot froze none.
    origin: Option<Vec3>,
    /// A splash declaration bound to its shot's march: the verdict and the
    /// blast wait for the march's release (`splash_march`).
    deferred: bool,
    /// A later tick's contacts of a swing whose verdict already went.
    repeat: bool,
    /// Player pawns the health chokepoint took this shot's contacts or blast
    /// as damage on, in dispatch order; its observer impact cue names them.
    damaged_pawns: Vec<EntityId>,
}

/// How far short of a declared world contact the line-of-sight probe stops, so
/// the surface the pellet struck never blocks its own validation.
const WORLD_CONTACT_LOS_PULLBACK: f32 = 0.01;

/// How far from unit length a declared normal may be and still count.
const DECLARED_NORMAL_TOLERANCE: f32 = 1.0e-2;

/// A declared normal is contact data only: finite and unit length, or zero so
/// an accepted contact keeps its burst along the upward fallback. Damage
/// validation never reads it.
fn declared_normal(record: &wire::HitRecord) -> Vec3 {
    let normal = Vec3::from_array(record.normal);
    if normal.is_finite() && (normal.length() - 1.0).abs() <= DECLARED_NORMAL_TOLERANCE {
        normal.normalize()
    } else {
        Vec3::ZERO
    }
}

/// A presentation-only hitscan world contact: within range of the shooter's
/// live eye, with a clear line to just short of the struck surface.
fn valid_hitscan_world_contact(
    registry: &EntityRegistry,
    collision_world: &CollisionWorld,
    shot: &AuthorizedShot,
    record: &wire::HitRecord,
) -> Option<Vec3> {
    let point = Vec3::from_array(record.point);
    if !point.is_finite() {
        return None;
    }
    let eye = attacker_eye(registry, shot.pawn)?;
    let max_range = shot.range * HIT_RANGE_TOLERANCE;
    if !max_range.is_finite() || eye.distance(point) > max_range {
        return None;
    }
    let short_of_surface = point + (eye - point).normalize_or_zero() * WORLD_CONTACT_LOS_PULLBACK;
    collision::line_of_sight(
        eye,
        short_of_surface,
        collision_world,
        collision::StopRule::Shots,
    )
    .then_some(point)
}

#[allow(clippy::too_many_arguments)]
pub fn host_flush_pending_hit_declarations(
    server: &mut NetServer,
    registry: &mut EntityRegistry,
    friendly_fire: LiveFriendlyFire<'_>,
    world: &collision::moving::CombinedCollisionWorld<'_>,
    allocator: &NetworkIdAllocator,
    owners: &MovementOwners,
    command_queues: &HostCommandQueues,
    open_shots: &mut OpenAuthorizedShots,
    pending_hit_declarations: &mut PendingHitDeclarations,
    current_tick: u32,
    mut on_impact: impl FnMut(&mut EntityRegistry),
    mut on_projectile_contact: impl FnMut(
        &EntityRegistry,
        ShotId,
        ProjectileContact,
    ) -> Option<ProjectileContactPresentation>,
    mut on_remote_impact: impl FnMut(emission::WeaponEmission),
) -> bool {
    host_close_cut_swings(registry, command_queues, open_shots);
    let ready = host_take_ready_hit_declarations(
        command_queues,
        open_shots,
        pending_hit_declarations,
        current_tick,
    );
    host_ingest_ready_hit_declarations(
        server,
        registry,
        friendly_fire,
        world,
        allocator,
        owners,
        open_shots,
        ready,
        current_tick,
        &mut on_impact,
        &mut on_projectile_contact,
        &mut on_remote_impact,
    )
}

/// Send one settled declaration's verdict and present its contacts: the
/// host's own bursts, the observer impact cue, and the `impact` emission.
/// `client_id` is `None` for an orphaned march, whose client left: no verdict,
/// and the cue goes to every participant.
/// `contact_tick` is the host tick counter the contact is known on.
/// `on_projectile_contact` hears where a projectile ended and names the shot's
/// projectile presentation, which the cue then carries, and when its flight
/// reaches the contact; a hitscan names none. The cue's tick is
/// [`observer_cue_tick`] of that arrival. `world` is this tick's, movers
/// included, for what each contact struck.
#[allow(clippy::too_many_arguments)]
fn finish_hit_declaration(
    server: &mut NetServer,
    registry: &mut EntityRegistry,
    world: &collision::moving::CombinedCollisionWorld<'_>,
    allocator: &NetworkIdAllocator,
    client_id: Option<u64>,
    shot_id: ShotId,
    fire_authorized: bool,
    result: HitDeclarationResult,
    contact_tick: u32,
    on_projectile_contact: &mut impl FnMut(
        &EntityRegistry,
        ShotId,
        ProjectileContact,
    ) -> Option<ProjectileContactPresentation>,
    on_remote_impact: &mut impl FnMut(emission::WeaponEmission),
) -> bool {
    let hit_accepted = result.hit_accepted;
    if let Some(client_id) = client_id.filter(|_| !result.repeat) {
        send_shot_verdict(
            server,
            client_id,
            shot_id,
            fire_authorized || result.fire_accepted,
            result.hit_accepted,
        );
    }
    let projectile = result.projectile_contact.and_then(|point| {
        let contact = ProjectileContact {
            point,
            on_sky: result.on_sky,
        };
        on_projectile_contact(registry, shot_id, contact)
    });
    let cue_tick = observer_cue_tick(
        contact_tick.wrapping_add(projectile.map_or(0, |projectile| projectile.arrival_ticks)),
    );
    // A remote shot's validated contacts are its one `impact`, as a local shot's are.
    // The host's own screen bursts once per contact here, splash included, unless
    // its flight has yet to reach the contact: then it bursts on the arrival
    // (`HostProjectilePresentations::present_impacts_on_arrival`). Every other
    // peer bursts from the cue below.
    if !result.contacts.is_empty() {
        if !projectile.is_some_and(|projectile| projectile.presents_on_arrival) {
            weapon::spawn_impact_effects_for_contacts(
                registry,
                &result.contacts,
                &weapon::BurstSource {
                    weapon: result.weapon.as_deref(),
                    damage_type: result.damage_type.as_ref(),
                    world: Some(world),
                    late_secs: 0.0,
                },
            );
        }
        let emitter = emission::Emitter::Contacts(result.contacts);
        if let Some(cue) = weapon_cues::freeze_observer_weapon_cue(
            shot_id,
            NetworkId(shot_id.pawn),
            weapon_cues::WeaponCueKind::Impact,
            result.action.as_deref(),
            result
                .sounds
                .as_ref()
                .and_then(|sounds| sounds.impact.as_deref()),
            None,
            weapon_cues::CueShot {
                weapon: result.weapon.as_deref(),
                damage_type: result.damage_type.as_deref(),
                origin: result.origin,
            },
            &emitter,
            allocator,
            cue_tick,
            projectile.map(|projectile| projectile.network_id),
            weapon_cues::damaged_pawn_ids(result.damaged_pawns, allocator),
        ) {
            weapon_cues::send_observer_weapon_cue_to_server(server, client_id, cue);
        }
        on_remote_impact(emission::WeaponEmission {
            sounds: result.sounds,
            action: result.action,
            shot_id: Some(shot_id),
            address: "impact",
            emitter,
            weapon: result.weapon,
            shooter: None,
            damage_type: result.damage_type,
            origin: result.origin,
        });
    }
    hit_accepted
}

/// Close the window of every open swing something cut. Call after each tick has
/// simulated and before its declarations are judged.
pub fn host_close_cut_swings(
    registry: &EntityRegistry,
    command_queues: &HostCommandQueues,
    open_shots: &mut OpenAuthorizedShots,
) {
    open_shots.close_cut_swings(registry, command_queues);
}

pub fn host_take_ready_hit_declarations(
    command_queues: &HostCommandQueues,
    open_shots: &mut OpenAuthorizedShots,
    pending_hit_declarations: &mut PendingHitDeclarations,
    current_tick: u32,
) -> Vec<PendingHitDeclaration> {
    open_shots.prune_stale(command_queues, current_tick);
    pending_hit_declarations.drain_ready(command_queues, open_shots, current_tick)
}

/// Validation reads only what stands still in `world`; its movers say what a
/// contact on one struck.
#[allow(clippy::too_many_arguments)]
pub fn host_ingest_ready_hit_declarations(
    server: &mut NetServer,
    registry: &mut EntityRegistry,
    friendly_fire: LiveFriendlyFire<'_>,
    world: &collision::moving::CombinedCollisionWorld<'_>,
    allocator: &NetworkIdAllocator,
    owners: &MovementOwners,
    open_shots: &mut OpenAuthorizedShots,
    ready: Vec<PendingHitDeclaration>,
    current_tick: u32,
    mut on_impact: impl FnMut(&mut EntityRegistry),
    mut on_projectile_contact: impl FnMut(
        &EntityRegistry,
        ShotId,
        ProjectileContact,
    ) -> Option<ProjectileContactPresentation>,
    mut on_remote_impact: impl FnMut(emission::WeaponEmission),
) -> bool {
    // A HIT's contact is known to the host on the tick it is ingested, late or
    // not: a hitscan cue names that tick (a late client hitscan presents
    // late); a direct projectile's names the tick its host flight reaches it.
    let mut accepted_any_hit = false;
    for pending in ready {
        let shot_id = crate::wire_convert::shot_id_from_wire(pending.declaration.shot_id);
        if pending.undecided_expiry
            && open_shots
                .get(shot_id)
                .is_none_or(|open| open.owner_client_id != pending.client_id)
        {
            server.send_input(
                pending.client_id,
                wire::encode(&wire::ServerMessage::HitRefused(
                    pending.declaration.shot_id,
                )),
            );
            continue;
        }
        let mut context = HostHitIngestContext {
            registry: &mut *registry,
            friendly_fire,
            collision_world: world.static_world,
            allocator,
            owners,
            open_shots: &mut *open_shots,
        };
        let result = match melee_hits::ingest(&mut context, &pending, &mut on_impact) {
            Some(result) => result,
            None => ingest_hit_declaration(
                context,
                pending.client_id,
                &pending.declaration,
                &mut on_impact,
            ),
        };
        if result.deferred {
            continue;
        }
        accepted_any_hit |= finish_hit_declaration(
            server,
            registry,
            world,
            allocator,
            Some(pending.client_id),
            crate::wire_convert::shot_id_from_wire(pending.declaration.shot_id),
            pending.fire_authorized,
            result,
            current_tick,
            &mut on_projectile_contact,
            &mut on_remote_impact,
        );
    }
    accepted_any_hit
}

fn ingest_hit_declaration(
    context: HostHitIngestContext<'_>,
    client_id: u64,
    declaration: &wire::HitDeclaration,
    mut on_impact: impl FnMut(&mut EntityRegistry),
) -> HitDeclarationResult {
    if !wire_convert::valid_wire_shot_id(declaration.shot_id) {
        return HitDeclarationResult::default();
    }
    let shot_id = crate::wire_convert::shot_id_from_wire(declaration.shot_id);
    let Some(open) = context.open_shots.get(shot_id) else {
        return HitDeclarationResult::default();
    };
    if open.owner_client_id != client_id
        || context.owners.owner_of(open.shot.pawn) != Some(client_id)
    {
        return HitDeclarationResult::default();
    }

    // Once the declaration binds to this client's still-open authorized FIRE,
    // consume it even if every record below fails validation. That keeps a client
    // from retrying the same authorized shot until a declaration happens to land.
    // The peek above already confirmed the entry; nothing mutates the store between,
    // so retire for its removal side effect and reuse the peeked shot.
    context.open_shots.retire(shot_id);
    let weapon = open
        .shot
        .source_weapon
        .clone()
        .or_else(|| emission::descriptor_name(context.registry, open.shot.weapon));
    let damage_type = context
        .registry
        .dealt_damage_type_name(open.shot.damage_type);
    let action = open.shot.action.clone();
    let sounds = open.shot.sounds.clone();
    let pellet_count = open.shot.pellet_count;
    if pellet_count == 0 {
        // No record can count: the shot settles here, and its march with it.
        context.open_shots.drop_march(shot_id);
        return HitDeclarationResult {
            sounds,
            action,
            fire_accepted: true,
            hit_accepted: false,
            projectile_contact: None,
            on_sky: false,
            contacts: Vec::new(),
            weapon,
            damage_type,
            origin: None,
            deferred: false,
            repeat: false,
            damaged_pawns: Vec::new(),
        };
    }

    // A splash declaration binds to its shot's march, which releases the
    // blast and the verdict when it reaches its deciding point.
    if open.shot.is_projectile && open.shot.splash.is_some() {
        let bound = context
            .open_shots
            .bind_splash_declaration(shot_id, declaration);
        return HitDeclarationResult {
            sounds,
            action,
            fire_accepted: true,
            hit_accepted: false,
            projectile_contact: None,
            on_sky: false,
            contacts: Vec::new(),
            weapon,
            damage_type,
            origin: None,
            deferred: bound,
            repeat: false,
            damaged_pawns: Vec::new(),
        };
    }

    // A direct projectile presents its first valid declared contact. A body
    // the shot passes, or one its row reduces to nothing, draws no impact:
    // the contact keeps its point and names no target, as a splash blast's
    // does.
    let projectile_record = if open.shot.is_projectile {
        declaration
            .records
            .iter()
            .take(pellet_count)
            .find(|record| valid_projectile_contact(&open.shot, record))
    } else {
        None
    };
    let on_sky = projectile_record.is_some_and(|record| {
        record.target == PRESENTATION_CONTACT_TARGET
            && collision::shot_queries::contact_is_sky(
                context.collision_world,
                Vec3::from_array(record.point),
                open.shot.projectile_radius.unwrap_or(0.0),
                declared_normal(record),
            )
    });
    let mut contacts = Vec::new();
    if let Some(record) = projectile_record.filter(|_| !on_sky) {
        let mut contact = declared_contact::declared_contact(
            context.registry,
            context.allocator,
            &open.shot,
            record,
        );
        if let ContactHit::Entity(target) = contact.hit
            && !shot_lands_on(
                &*context.registry,
                context.friendly_fire,
                &open.shot,
                target,
            )
        {
            contact.hit = ContactHit::World;
            contact.body = None;
        }
        contacts.push(contact);
    }
    // Every ray's body is read before the first ray's damage: a body one ray
    // kills and its policy removes is still named by the rays behind it.
    let rays: Vec<emission::ImpactContact> = if open.shot.is_projectile {
        Vec::new()
    } else {
        declaration
            .records
            .iter()
            .take(pellet_count)
            .map(|record| {
                declared_contact::declared_contact(
                    context.registry,
                    context.allocator,
                    &open.shot,
                    record,
                )
            })
            .collect()
    };
    let mut rays = rays.into_iter();

    let mut hit_accepted = false;
    let mut damaged_pawns = Vec::new();
    for record in declaration.records.iter().take(pellet_count) {
        let accepted = apply_valid_hit_record(
            context.registry,
            context.friendly_fire,
            context.collision_world,
            context.allocator,
            &open.shot,
            record,
            &mut damaged_pawns,
        );
        if accepted {
            // One remote pellet is one impact fire. Its policy effects must
            // settle before validation and damage for the next record observe
            // the target again.
            on_impact(context.registry);
            hit_accepted = true;
        }
        // Every validated hitscan pellet is a contact of the shot's one impact:
        // an accepted entity hit, or a presentation-only one. That is a world
        // contact, or a hit on a body the host has removed or is about to, as
        // an earlier pellet's policy may have asked: either deals nothing and is
        // checked as a world contact is. A body the shot passes shows nothing.
        let Some(contact) = rays.next() else {
            continue;
        };
        let on_sky = || {
            collision::shot_queries::contact_is_sky(
                context.collision_world,
                contact.point,
                0.0,
                contact.normal,
            )
        };
        let presents = match contact.hit {
            _ if accepted => true,
            ContactHit::World => !on_sky(),
            ContactHit::AbsentBody(_) => true,
            ContactHit::Entity(target) => {
                let registry = &*context.registry;
                !registry.exists(target)
                    || (!crate::scripting_systems::health::shot_damage_eligible(
                        registry, target, false,
                    ) && shot_lands_on(registry, context.friendly_fire, &open.shot, target))
            }
        };
        if presents
            && (accepted
                || valid_hitscan_world_contact(
                    context.registry,
                    context.collision_world,
                    &open.shot,
                    record,
                )
                .is_some())
        {
            contacts.push(contact);
        }
    }

    HitDeclarationResult {
        origin: declared_contact::contacts_origin(&open.shot, &contacts),
        damage_type,
        sounds,
        action,
        fire_accepted: true,
        hit_accepted,
        projectile_contact: projectile_record.map(|record| Vec3::from_array(record.point)),
        on_sky,
        contacts,
        weapon,
        deferred: false,
        repeat: false,
        damaged_pawns,
    }
}

fn valid_projectile_contact(shot: &AuthorizedShot, record: &wire::HitRecord) -> bool {
    let point = Vec3::from_array(record.point);
    if !point.is_finite() || !shot.fire_origin.is_finite() {
        return false;
    }
    let max_range = shot.range * HIT_RANGE_TOLERANCE;
    max_range.is_finite() && shot.fire_origin.distance(point) <= max_range
}

/// Test-only bridge for cross-stage projectile coverage. Production intake reaches the
/// same ingester through [`host_ingest_ready_hit_declarations`]; this keeps tests from
/// duplicating its authorization and damage rules just to observe the result.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn ingest_hit_declaration_for_test(
    registry: &mut EntityRegistry,
    friendly_fire: LiveFriendlyFire<'_>,
    collision_world: &CollisionWorld,
    hit_zone_store: &crate::scripting_systems::hit_zones::HitZoneStore,
    allocator: &NetworkIdAllocator,
    owners: &MovementOwners,
    open_shots: &mut OpenAuthorizedShots,
    client_id: u64,
    declaration: &wire::HitDeclaration,
) -> (bool, bool) {
    if !wire_convert::valid_wire_shot_id(declaration.shot_id) {
        return (false, false);
    }
    let shot_id = crate::wire_convert::shot_id_from_wire(declaration.shot_id);
    let budget = open_shots
        .get(shot_id)
        .map(|open| (open.shot.fire_tick, open.shot.timeout_budget_ticks));
    let result = ingest_hit_declaration(
        HostHitIngestContext {
            registry: &mut *registry,
            friendly_fire,
            collision_world,
            allocator,
            owners,
            open_shots: &mut *open_shots,
        },
        client_id,
        declaration,
        |_| {},
    );
    if !result.deferred {
        return (result.fire_accepted, result.hit_accepted);
    }
    // A splash declaration releases when its march reaches its deciding point.
    let world =
        collision::moving::CombinedCollisionWorld::static_only(collision_world, MovingBody::Nobody);
    let (fire_tick, timeout_budget_ticks) = budget.unwrap_or_default();
    for tick in fire_tick.wrapping_add(1)..=fire_tick.wrapping_add(timeout_budget_ticks) {
        if let Some(released) = crate::splash_march::step_and_release(
            registry,
            friendly_fire,
            &world,
            hit_zone_store,
            0.0,
            allocator,
            open_shots,
            tick,
            &mut |_| {},
        )
        .into_iter()
        .find(|released| released.shot_id == shot_id)
        {
            return (released.result.fire_accepted, released.result.hit_accepted);
        }
    }
    (true, false)
}

/// Validate and apply one declared record, returning whether it was accepted.
/// A record naming a body the shot passes under the host's live table is
/// refused, as one the shot's row reduces to nothing is, before it
/// lands. A record the health chokepoint took as damage on a player pawn adds
/// that pawn to `damaged_pawns`.
#[allow(clippy::too_many_arguments)]
fn apply_valid_hit_record(
    registry: &mut EntityRegistry,
    friendly_fire: LiveFriendlyFire<'_>,
    collision_world: &CollisionWorld,
    allocator: &NetworkIdAllocator,
    shot: &AuthorizedShot,
    record: &wire::HitRecord,
    damaged_pawns: &mut Vec<EntityId>,
) -> bool {
    let Some(target) = allocator.entity_for_network_id(NetworkId(record.target)) else {
        return false;
    };
    if !crate::scripting_systems::health::shot_damage_eligible(registry, target, shot.is_projectile)
    {
        return false;
    }
    let point = Vec3::from_array(record.point);
    if !point.is_finite() || !shot.fire_origin.is_finite() {
        return false;
    }
    let origin = if shot.is_projectile {
        // A later projectile declaration is valid after the pawn moved or took
        // cover. The fire-time origin measures its travel; present-eye LOS is
        // intentionally a hitscan-only corruption check in co-op PvE.
        shot.fire_origin
    } else {
        // Preserve the shipped hitscan/pellet validation exactly: live eye for
        // both static-world LOS and its range check.
        let Some(eye) = attacker_eye(registry, shot.pawn) else {
            return false;
        };
        if !collision::line_of_sight(eye, point, collision_world, collision::StopRule::Shots) {
            return false;
        }
        eye
    };
    let distance = origin.distance(point);
    let max_range = shot.range * HIT_RANGE_TOLERANCE;
    if !max_range.is_finite() || distance > max_range {
        return false;
    }
    let stamp = crate::sim::allegiance::AllegianceStamp::frozen(shot.pawn, shot.pawn_faction);
    let verdict = shot_verdict(registry, friendly_fire, shot, target);
    if !verdict_lands(verdict) {
        return false;
    }

    let impact = WeaponImpact {
        point,
        // A malformed declared normal leaves the impact normal-less; damage
        // never depends on it.
        normal: declared_normal(record),
        direction: declared_contact::shot_flight(shot, point),
        target: Some(target),
        zone: record.zone.clone(),
        outcome: ActivationOutcome::Hit(weapon::DamagePayload {
            amount: shot.damage,
            impulse: shot.knockback.as_ref().map_or(Vec3::ZERO, |knockback| {
                // Movement after FIRE must not rotate the accepted hit's push.
                let direction = shot
                    .projectile_direction
                    .unwrap_or(point - shot.fire_origin);
                knockback.impulse(shot.facing_yaw, direction)
            }),
            damage_type: shot.damage_type,
        }),
    };
    if crate::sim::apply_gated_weapon_impact(
        registry,
        verdict,
        stamp,
        shot.weapon,
        registry.exists(shot.pawn).then_some(shot.pawn),
        Some(shot.pawn_life),
        &impact,
        shot.credit_source.clone(),
        shot.damage,
        Some(point),
    ) && crate::sim::player_life::is_player_pawn(registry, target)
    {
        damaged_pawns.push(target);
    }
    true
}

/// The friendly-fire verdict for `shot` on `target`: the shot's frozen stamp
/// and damage type against the host's live table.
fn shot_verdict(
    registry: &EntityRegistry,
    friendly_fire: LiveFriendlyFire<'_>,
    shot: &AuthorizedShot,
    target: EntityId,
) -> postretro_entities::FriendlyFireVerdict {
    crate::sim::allegiance::ShotAllegiance::new(
        registry,
        friendly_fire,
        crate::sim::allegiance::AllegianceStamp::frozen(shot.pawn, shot.pawn_faction),
        shot.damage_type,
    )
    .verdict(registry, target)
}

/// A hit lands on a body the shot neither passes nor is reduced to nothing on.
fn verdict_lands(verdict: postretro_entities::FriendlyFireVerdict) -> bool {
    !verdict.passes && !verdict.is_reduced_to_nothing()
}

/// Whether a declared record's `target` may stand as the shot's impact
/// target under the host's live table.
pub(crate) fn shot_lands_on(
    registry: &EntityRegistry,
    friendly_fire: LiveFriendlyFire<'_>,
    shot: &AuthorizedShot,
    target: EntityId,
) -> bool {
    verdict_lands(shot_verdict(registry, friendly_fire, shot, target))
}

fn attacker_eye(registry: &EntityRegistry, attacker: EntityId) -> Option<Vec3> {
    let transform = registry.get_component::<Transform>(attacker).ok()?;
    let movement = registry
        .get_component::<PlayerMovementComponent>(attacker)
        .ok()?;
    Some(transform.position + Vec3::new(0.0, movement.capsule.eye_height, 0.0))
}

/// Ordered shot facts drained for immediate application in this client frame.
/// HIT refusal settles declaration bookkeeping without claiming FIRE authority.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientShotFact {
    Verdict(wire::ShotVerdict),
    HitRefused(ShotId),
}

/// Drive one frame of the client's `Channel::Input` exchange: emit a 5 Hz time-sync
/// probe (stamped with the client's local sim tick and monotonic microseconds), then
/// drain every host message received this frame. Echoes fold into the clock
/// estimator. Activation outcomes, weapon cues, switch outcomes and menus to open
/// are retained on `time_sync` for their own drains. Shot facts (verdicts and HIT refusals) return in
/// arrival order for the caller to apply this frame. `client_tick` is the client's
/// local monotonic sim tick. Undecodable bytes are logged and dropped, never a panic.
///
/// The estimator and sender read time through the `ClientTimeSync` monotonic
/// clock (wrapping the engine `Instant`), so this path never touches wall-clock.
pub fn client_drive_time_sync(
    client: &mut NetClient,
    time_sync: &mut ClientTimeSync,
    client_tick: u32,
) -> Vec<ClientShotFact> {
    // 1. Emit a probe if the 5 Hz cadence is due. `maybe_send_probe` records the
    //    issued sample id with the estimator so the matching echo passes the
    //    provenance guard (forgetting that would freeze the clock estimate).
    if let Some(req) = time_sync.maybe_send_probe(client_tick) {
        let msg = wire::ClientMessage::TimeSync(req);
        client.send_input(wire::encode(&msg));
    }

    // 2. Fold any echoes that arrived this frame. The receive time is read from
    //    the same monotonic clock, so RTT is purely client-local.
    let echoes = client.drain_input();
    if echoes.is_empty() {
        return Vec::new();
    }
    let recv_us = time_sync.clock.now_micros();
    let mut verdicts = Vec::new();
    for bytes in echoes {
        match wire::decode::<wire::ServerMessage>(&bytes) {
            Ok(wire::ServerMessage::TimeSync(echo)) => {
                time_sync.estimator.ingest_echo(&echo, recv_us);
            }
            Ok(wire::ServerMessage::ShotVerdicts(message)) => {
                verdicts.extend(
                    message
                        .verdicts
                        .into_iter()
                        .filter(|v| wire_convert::valid_wire_shot_id(v.shot_id))
                        .map(ClientShotFact::Verdict),
                );
            }
            Ok(wire::ServerMessage::ActivationOutcomes(outcomes)) => {
                time_sync.retain_activation_outcomes(outcomes);
            }
            Ok(wire::ServerMessage::WeaponCues(message)) => {
                time_sync.retain_weapon_cues(message.cues);
            }
            Ok(wire::ServerMessage::HitRefused(shot_id)) => {
                if wire_convert::valid_wire_shot_id(shot_id) {
                    verdicts.push(ClientShotFact::HitRefused(wire_convert::shot_id_from_wire(
                        shot_id,
                    )));
                }
            }
            // Retained for `client_resolve_switch_outcomes`; no epoch filter
            // (see that function).
            Ok(wire::ServerMessage::SwitchAccepted(accepted)) => {
                time_sync.retain_switch_outcome(SwitchOutcome::Accepted(accepted));
            }
            Ok(wire::ServerMessage::SwitchRefused(refused)) => {
                time_sync.retain_switch_outcome(SwitchOutcome::Refused(refused));
            }
            Ok(wire::ServerMessage::AttackModeAcknowledged(acknowledgement)) => {
                time_sync.attack_mode_selections.retain(acknowledgement);
            }
            Ok(wire::ServerMessage::OpenMenu(menu)) => time_sync.retain_open_menu(menu),
            Err(err) => {
                log::warn!("[Net] dropping undecodable server input message: {err}");
            }
        }
    }
    verdicts
}

/// Failure decoding a wire snapshot into a [`Snapshot`]: a corrupt buffer (bitcode
/// decode) or a structurally-decodable but invalid envelope (bad version/kind).
#[derive(Debug)]
pub(crate) enum SnapshotDecodeError {
    Decode(WireError),
    Validate(ValidationError),
}

impl std::fmt::Display for SnapshotDecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SnapshotDecodeError::Decode(e) => write!(f, "{e}"),
            SnapshotDecodeError::Validate(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for SnapshotDecodeError {}

/// Standing-player collision-capsule dimensions, used to size the debug
/// wireframe drawn over each meshless replicated entity (while the Network
/// tab's marker toggle is on) so it matches the real player volume. Sourced from the canonical standing descriptor
/// (`scripting/components/player_movement.rs` and `main.rs`'s built-in pawn:
/// `CapsuleParams { radius: 0.4, half_height: 0.8, .. }`). Duplicated here as
/// named consts rather than threading a deep movement-descriptor dependency
/// into the client render path; if the canonical standing capsule changes,
/// update these to match.
///
/// `dev-tools`-gated: the only consumer is the client debug-capsule draw, which
/// lives behind the same feature (the debug-line renderer is `dev-tools` only).
#[cfg(feature = "dev-tools")]
pub const REMOTE_CAPSULE_RADIUS: f32 = 0.4;
#[cfg(feature = "dev-tools")]
pub const REMOTE_CAPSULE_HALF_HEIGHT: f32 = 0.8;

/// Seed and advance the emergence offset of every player's projectile this
/// seat draws: on a client, the host's and other clients' shots; on the host,
/// clients' shots. Each starts its first drawn frame at its shooter's launch
/// point, which `launch_point` resolves from the shooter's drawn pose, eye
/// height and aim, and converges onto its flight by travel. Call once per
/// render frame after `host_present_client_pawns` and the client's avatar
/// pose-input pass, and before ghost links and every draw collector. The client
/// overlay anchor pass reads the surface earlier: its anchors are damaged
/// enemies, which never carry an offset. `alpha` is the host's render sub-tick
/// fraction; the client's poses are alpha-free.
pub fn seed_emergence_offsets(
    endpoint: &mut NetEndpoint,
    registry: &mut EntityRegistry,
    alpha: f32,
    mut launch_point: impl FnMut(&EntityRegistry, LaunchShooter) -> Option<Vec3>,
) {
    match endpoint {
        NetEndpoint::Client { replication, .. } => {
            replication.seed_emergence_offsets(registry, &mut launch_point);
        }
        NetEndpoint::Host {
            projectile_presentations,
            allocator,
            client_pawn_presentation,
            tick,
            ..
        } => projectile_presentations.seed_emergence_offsets(
            registry,
            allocator,
            client_pawn_presentation,
            *tick,
            alpha,
            &mut launch_point,
        ),
    }
}

/// Collect world-space positions for meshless replicated-entity debug wireframes.
/// On the CLIENT, checks each non-local `NetworkId -> EntityId` mapping. On the HOST,
/// checks the authoritative `ReplicableSet`. Entities with a `MeshComponent` already
/// have their presentation, so capsules remain only a fallback for meshless or
/// unresolved replicated entities. Empty for single-player.
///
/// Read-only: borrows the registry immutably and never touches wgpu — the
/// caller hands these positions to the renderer, which owns the capsule draw
/// (Renderer-owns-GPU). The returned position is the capsule center, matching
/// the pawn `Transform.position` convention (the collision capsule is symmetric
/// about it; see `movement/substrate.rs`).
///
/// Positions read through the registry's presentation surface, so an undrawn
/// entity gets no capsule (`entity_model.md` §5).
///
/// The overlay can cover AI enemies, pawns, movers, and other networked gameplay
/// objects. It uses standing-player dimensions only for its meshless fallback, so
/// an unresolved non-player entity gets an approximate marker rather than no aid.
///
/// `dev-tools`-gated: the sole consumer is the host/client debug-capsule draw behind
/// that feature (the debug-line renderer is `dev-tools` only).
#[cfg(feature = "dev-tools")]
pub fn remote_entity_positions(endpoint: &NetEndpoint, registry: &EntityRegistry) -> Vec<Vec3> {
    match endpoint {
        // Client: draw only non-local mapped entities. The local predicted pawn is
        // also in the map, but it is camera/prediction driven and must not get a
        // duplicate "remote" capsule marker.
        NetEndpoint::Client { replication, .. } => replication
            .remote_debug_entity_ids()
            .filter_map(|id| {
                (!registry
                    .has_component_kind(id, ComponentKind::Mesh)
                    .unwrap_or(false))
                .then(|| {
                    registry
                        .presentation()
                        .transform(id)
                        .ok()
                        .map(|t| t.position)
                })
                .flatten()
            })
            .collect(),
        // Host: there is no client `NetworkId -> EntityId` map, so source the overlay
        // from the host's OWN authoritative replicated entities — the `ReplicableSet`
        // (the registered slot/client pawns, and the host's own pawn after issue 3b).
        // Read-only and dev-tools-only; no wire change. The set is keyed by `EntityId`,
        // which the registry resolves to a `Transform` directly.
        NetEndpoint::Host { replicable, .. } => replicable
            .iter()
            .filter_map(|id| {
                (!registry
                    .has_component_kind(id, ComponentKind::Mesh)
                    .unwrap_or(false))
                .then(|| {
                    registry
                        .presentation()
                        .transform(id)
                        .ok()
                        .map(|t| t.position)
                })
                .flatten()
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    mod allegiance_shot_tests;
    mod authored_push_tests;
    mod blocking_volume_tests;
    mod life_state_projectile_tests;
    mod melee_hit_tests;
    mod mover_enclosure_march_tests;
    mod mover_shot_tests;
    mod removed_body_shot_tests;
    mod see_through_shot_tests;
    mod splash_march_scale_tests;
    mod splash_march_tests;
    use super::tuning_resend::tuning_control_if_changed;
    use super::*;
    use glam::Vec3;
    use postretro_entities::components::health::Hitbox;
    use postretro_entities::components::weapon::{ReloadFeedback, WeaponComponent};
    use postretro_entities::provenance::DescriptorSpawnPath;
    use postretro_foundation::{
        KnockbackDescriptor, ResolutionMode, SplashDescriptor, WeaponDescriptor,
    };

    // Float epsilon for transform round-trips (testing_guide §Floating-point:
    // approximate comparison for computed/converted floats).
    const EPSILON: f32 = 1e-6;

    /// `world` with no mover in it.
    fn still(world: &CollisionWorld) -> collision::moving::CombinedCollisionWorld<'_> {
        collision::moving::CombinedCollisionWorld::static_only(world, MovingBody::Nobody)
    }

    #[test]
    fn host_liveness_repoint_marks_attachment_dirty_before_already_active_acceptance() {
        // Regression: declaration-time liveness repair repointed the active slot,
        // then the already-active early return skipped third-person attachment work.
        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        let stale = registry.spawn(Transform::default());
        let live = registry.spawn(Transform::default());
        registry
            .set_component(stale, test_weapon(1.0, 10.0))
            .unwrap();
        registry
            .set_component(live, test_weapon(1.0, 10.0))
            .unwrap();
        let mut inventory = Inventory::default();
        inventory.wieldables[0] = Some(stale);
        inventory.wieldables[1] = Some(live);
        registry.set_component(pawn, inventory).unwrap();
        registry.despawn(stale).unwrap();
        let mut weapon_owners = WeaponOwners::new();

        assert_eq!(
            apply_host_switch_declaration(&mut registry, pawn, &mut weapon_owners, 1, false),
            HostSwitchDecision::Accepted
        );
        assert_eq!(
            registry
                .get_component::<Inventory>(pawn)
                .unwrap()
                .active_slot,
            1
        );
        assert!(weapon_owners.has_attachment_changes());
    }

    #[test]
    fn o28_duplicate_declaration_for_already_active_slot_is_an_idempotent_accept() {
        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        let slot_a = registry.spawn(Transform::default());
        let slot_b = registry.spawn(Transform::default());
        registry
            .set_component(slot_a, test_weapon(1.0, 10.0))
            .unwrap();
        registry
            .set_component(slot_b, test_weapon(1.0, 10.0))
            .unwrap();
        let mut inventory = Inventory::default();
        inventory.wieldables[0] = Some(slot_a);
        inventory.wieldables[1] = Some(slot_b);
        registry.set_component(pawn, inventory).unwrap();
        let mut weapon_owners = WeaponOwners::new();

        assert_eq!(
            apply_host_switch_declaration(&mut registry, pawn, &mut weapon_owners, 1, false),
            HostSwitchDecision::Accepted
        );
        let first = registry.get_component::<Inventory>(pawn).unwrap().clone();
        assert_eq!(
            apply_host_switch_declaration(&mut registry, pawn, &mut weapon_owners, 1, false),
            HostSwitchDecision::Accepted
        );
        assert_eq!(registry.get_component::<Inventory>(pawn).unwrap(), &first);
        assert_eq!(first.active_slot, 1);
    }

    fn sample_transform() -> Transform {
        Transform {
            position: Vec3::new(1.5, -2.0, 3.25),
            // A non-axis-aligned unit quaternion.
            rotation: Quat::from_xyzw(0.182_574_2, 0.365_148_4, 0.547_722_6, 0.730_296_8)
                .normalize(),
            scale: Vec3::splat(2.0),
        }
    }

    fn sample_wire_transform() -> WireTransform {
        WireTransform {
            position: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0, 1.0, 1.0],
        }
    }

    /// The host's fluid table in the test payloads: water, then sludge.
    fn test_fluids() -> FluidMovementTable {
        FluidMovementTable::new(vec![
            postretro_combat_model::FluidMovementTuning {
                name: "water".to_string(),
                viscosity: 2.0,
            },
            postretro_combat_model::FluidMovementTuning {
                name: "sludge".to_string(),
                viscosity: 6.5,
            },
        ])
        .expect("valid test fluid table")
    }

    fn test_environment() -> EnvironmentTuning {
        EnvironmentTuning {
            level_gravity: -9.81,
            fluids: test_fluids(),
            status_names: Vec::new(),
        }
    }

    fn install_test_tuning(
        tuning: &mut Option<Box<TuningPayload>>,
        generation: &mut u64,
    ) -> Vec<u8> {
        let mut wieldables = std::array::from_fn(|_| None);
        wieldables[0] = Some(WieldableTuningPayload {
            canonical_name: "reference_pistol".to_string(),
            placement: WeaponPlacementDescriptor::default(),
            muzzle_offset: None,
            range: 12.0,
            primary: postretro_foundation::WeaponActivationDescriptor::single(
                postretro_foundation::ActivationTrigger::Press,
                90.0,
            ),
            secondary: None,
            damage: 10.0,
            knockback: None,
            projectile: None,
            splash: None,
            ammo: None,
            heat: None,
            pellet_count: 1,
            spread_degrees: 0.0,
            bloom_per_shot_degrees: 0.0,
            bloom_max_degrees: 0.0,
            bloom_decay_degrees_per_second: 0.0,
            bloom_decay_delay_ms: 0.0,
            movement_spread_degrees: 0.0,
            spread_vertical_bias: 0.0,
            resolution: ResolutionMode::Hitscan,
            lower_ms: 25,
            raise_ms: 35,
            block_during_reload: None,
            secondary_route: None,
            modes: Vec::new(),
            mode_numbers: Vec::new(),
            default_mode: None,
            mode_switch_ms: 0,
            quick_melee: Default::default(),
            instance: 0,
            applied_mode: 0,
        });
        let encoded = tuning_payload::encode_tuning_payload(&TuningPayload::new(
            host_player_descriptor().movement,
            Box::new(wieldables),
            test_environment(),
        ));
        replace_client_tuning(tuning, generation, &encoded, &mut Default::default(), None)
            .expect("valid tuning installs");
        encoded
    }

    #[test]
    fn tuning_payload_omits_npc_only_names_and_keeps_shared_ids() {
        use postretro_entities::{
            DataRegistry, LifeStatesDescriptor, NpcBody, NpcLifeStateProfile,
        };
        use postretro_foundation::LifeStateProfile;

        let mut player = host_player_descriptor();
        player.life_states = Some(LifeStatesDescriptor {
            initial: "alive".into(),
            states: [
                ("alive".into(), LifeStateProfile::default()),
                (
                    "down".into(),
                    LifeStateProfile {
                        fire: false,
                        ..Default::default()
                    },
                ),
            ]
            .into(),
            npc_states: Default::default(),
            rejoin: Default::default(),
            state_ids: Default::default(),
            table_revision: 0,
        });
        let mut data = DataRegistry::new();
        data.replace_entity_types(vec![player]);
        data.default_npc_life_states = Some(LifeStatesDescriptor {
            initial: "alive".into(),
            states: Default::default(),
            npc_states: std::sync::Arc::new(
                [
                    ("alive".into(), NpcLifeStateProfile::default()),
                    (
                        "corpse".into(),
                        NpcLifeStateProfile {
                            body: NpcBody::Corpse,
                            ..Default::default()
                        },
                    ),
                    (
                        "down".into(),
                        NpcLifeStateProfile {
                            body: NpcBody::Down,
                            ..Default::default()
                        },
                    ),
                ]
                .into(),
            ),
            rejoin: Default::default(),
            state_ids: Default::default(),
            table_revision: 0,
        });
        data.rebuild_life_state_table();
        assert_eq!(data.life_state_names, ["alive", "corpse", "down"]);

        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        let payload = tuning_payload_for_pawn(
            &registry,
            pawn,
            &data.entities,
            None,
            &test_environment(),
            &data.life_state_names,
            data.life_state_table_revision,
        );
        assert_eq!(
            payload.life_state_names,
            [(0, String::from("alive")), (2, String::from("down"))]
        );
        assert!(
            !payload
                .life_state_profiles
                .iter()
                .find(|(id, _)| *id == 2)
                .unwrap()
                .1
                .fire
        );
        assert_eq!(
            decode_tuning_payload(&tuning_payload::encode_tuning_payload(&payload)).unwrap(),
            payload,
        );
    }

    #[test]
    fn o44_tuning_payload_reads_live_inventory_not_changed_authored_loadout() {
        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        let weapon_id = registry.spawn(Transform::default());
        let mut weapon = test_weapon(10.0, 96.0);
        weapon.primary =
            std::sync::Arc::new(postretro_foundation::WeaponActivationDescriptor::single(
                postretro_foundation::ActivationTrigger::Hold,
                180.0,
            ));
        weapon.activation_programs = postretro_foundation::WeaponActivationPrograms::install(
            &weapon.primary,
            weapon.secondary.as_deref(),
        );
        weapon.pellet_count = 8;
        weapon.spread_degrees = 4.0;
        weapon.bloom_per_shot_degrees = 1.5;
        weapon.bloom_max_degrees = 6.0;
        weapon.bloom_decay_degrees_per_second = 2.5;
        weapon.bloom_decay_delay_ms = 175.0;
        weapon.movement_spread_degrees = 3.0;
        weapon.spread_vertical_bias = 0.2;
        weapon.lower_ms = 45;
        weapon.raise_ms = 70;
        registry.set_component(weapon_id, weapon).unwrap();
        registry
            .set_component(
                weapon_id,
                DescriptorProvenance {
                    canonical_name: "live_ion_rifle".to_string(),
                    owned_components: Default::default(),
                    map_overrides: Default::default(),
                    spawn_path: DescriptorSpawnPath::DefaultWeapon,
                },
            )
            .unwrap();
        let mut inventory = Inventory::default();
        inventory.wieldables[3] = Some(weapon_id);
        inventory.active_slot = 3;
        registry.set_component(pawn, inventory).unwrap();

        let mut changed_player = host_player_descriptor();
        changed_player.inventory = Some(
            postretro_entities::data_descriptors::types::inventory::InventoryDescriptor {
                quick_melee: Default::default(),
                loadout: vec!["new_slot_a".to_string(), "new_slot_b".to_string()],
                slots: None,
                when_full: Default::default(),
            },
        );
        let payload = tuning_payload_for_pawn(
            &registry,
            pawn,
            &[changed_player],
            None,
            &test_environment(),
            &[],
            0,
        );

        assert!(payload.movement.is_some());
        assert!(
            payload.wieldables[0].is_none() && payload.wieldables[1].is_none(),
            "mid-level authored loadout additions do not enter the live payload"
        );
        let slot = payload.wieldables[3].as_ref().unwrap();
        assert_eq!(slot.canonical_name, "live_ion_rifle");
        assert_eq!(slot.range, 96.0);
        assert_eq!(slot.primary.recovery_ms, 180.0);
        assert_eq!(slot.pellet_count, 8);
        const EPSILON: f32 = 1.0e-6;
        assert!((slot.spread_degrees - 4.0).abs() <= EPSILON);
        assert!((slot.bloom_per_shot_degrees - 1.5).abs() <= EPSILON);
        assert!((slot.bloom_max_degrees - 6.0).abs() <= EPSILON);
        assert!((slot.bloom_decay_degrees_per_second - 2.5).abs() <= EPSILON);
        assert!((slot.bloom_decay_delay_ms - 175.0).abs() <= EPSILON);
        assert!((slot.movement_spread_degrees - 3.0).abs() <= EPSILON);
        assert!((slot.spread_vertical_bias - 0.2).abs() <= EPSILON);
        assert_eq!(
            slot.primary.trigger,
            postretro_foundation::ActivationTrigger::Hold
        );
        assert_eq!(slot.lower_ms, 45);
        assert_eq!(slot.raise_ms, 70);
    }

    // The payload names the slot the pawn was composed active with, never its
    // live selection: a switch after spawn must leave the whole-struct dedupe
    // quiet, or every switch would resend (and reinstall) the pawn's tuning.
    #[test]
    fn tuning_payload_spawn_active_slot_is_fixed_at_composition_across_switches() {
        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        let mut inventory = Inventory::default();
        for (slot, name) in [(0, "shotgun"), (2, "plasma")] {
            let weapon_id = registry.spawn(Transform::default());
            registry
                .set_component(weapon_id, test_weapon(10.0, 96.0))
                .unwrap();
            registry
                .set_component(
                    weapon_id,
                    DescriptorProvenance {
                        canonical_name: name.to_string(),
                        owned_components: Default::default(),
                        map_overrides: Default::default(),
                        spawn_path: DescriptorSpawnPath::DefaultWeapon,
                    },
                )
                .unwrap();
            inventory.wieldables[slot] = Some(weapon_id);
        }
        // As composition leaves a carried plasma selection.
        inventory.active_slot = 2;
        inventory.spawn_active_slot = 2;
        registry.set_component(pawn, inventory.clone()).unwrap();
        let payload = |registry: &EntityRegistry| {
            tuning_payload_for_pawn(registry, pawn, &[], None, &test_environment(), &[], 0)
        };

        let mut last_sent = SentTuning::default();
        assert_eq!(payload(&registry).spawn_active_slot, 2);
        assert!(tuning_control_if_changed(&mut last_sent, 1, payload(&registry), 0).is_some());

        // Mid-switch, then switched to the shotgun: nothing to resend.
        inventory.switch_target = Some(0);
        inventory.switch_origin = Some(2);
        registry.set_component(pawn, inventory.clone()).unwrap();
        assert!(tuning_control_if_changed(&mut last_sent, 1, payload(&registry), 0).is_none());
        inventory.active_slot = 0;
        inventory.switch_target = None;
        inventory.switch_origin = None;
        registry.set_component(pawn, inventory).unwrap();
        assert_eq!(payload(&registry).spawn_active_slot, 2);
        assert!(tuning_control_if_changed(&mut last_sent, 1, payload(&registry), 0).is_none());
    }

    // Regression: connected clients resolved first-person placement from their
    // own manifest while the rest of their wieldable tuning came from the host.
    #[test]
    fn tuning_payload_tracks_effective_weapon_placement_across_live_defaults() {
        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        let weapon_id = registry.spawn(Transform::default());
        registry
            .set_component(weapon_id, test_weapon(10.0, 96.0))
            .unwrap();
        registry
            .set_component(
                weapon_id,
                DescriptorProvenance {
                    canonical_name: "live_ion_rifle".to_string(),
                    owned_components: Default::default(),
                    map_overrides: Default::default(),
                    spawn_path: DescriptorSpawnPath::DefaultWeapon,
                },
            )
            .unwrap();
        let mut inventory = Inventory::default();
        inventory.wieldables[0] = Some(weapon_id);
        registry.set_component(pawn, inventory).unwrap();

        let default_a = WeaponPlacementDescriptor {
            offset: postretro_foundation::PlacementOffset {
                right: 0.3,
                up: -0.2,
                forward: 0.6,
            },
            rotation: postretro_foundation::PlacementRotation::default(),
        };
        let default_b = WeaponPlacementDescriptor {
            offset: postretro_foundation::PlacementOffset {
                right: 0.4,
                ..default_a.offset.clone()
            },
            rotation: default_a.rotation.clone(),
        };
        let before = tuning_payload_for_pawn(
            &registry,
            pawn,
            &[],
            Some(&default_a),
            &test_environment(),
            &[],
            0,
        );
        let after = tuning_payload_for_pawn(
            &registry,
            pawn,
            &[],
            Some(&default_b),
            &test_environment(),
            &[],
            0,
        );
        assert_eq!(before.wieldables[0].as_ref().unwrap().placement, default_a);
        assert_eq!(after.wieldables[0].as_ref().unwrap().placement, default_b);
        assert_ne!(
            before, after,
            "host change detection must publish a new payload"
        );

        let authored = WeaponPlacementDescriptor {
            offset: postretro_foundation::PlacementOffset {
                right: 0.1,
                up: 0.2,
                forward: 0.7,
            },
            rotation: postretro_foundation::PlacementRotation {
                yaw: 5.0,
                pitch: 6.0,
                roll: 7.0,
            },
        };
        let descriptor = EntityTypeDescriptor {
            life_states: None,
            ghost: false,
            faction: None,
            tolerance: None,
            canonical_name: Some("live_ion_rifle".to_string()),
            inventory: None,
            light: None,
            emitter: None,
            npc_movement: None,
            movement: None,
            weapon: Some(WeaponDescriptor {
                secondary_route: None,
                sounds: None,
                knockback: None,
                damage: 10.0,
                pellet_count: 1,
                spread_degrees: 0.0,
                bloom_per_shot_degrees: 0.0,
                bloom_max_degrees: 0.0,
                bloom_decay_degrees_per_second: 0.0,
                bloom_decay_delay_ms: 0.0,
                movement_spread_degrees: 0.0,
                spread_vertical_bias: 0.0,
                range: 96.0,
                primary: postretro_foundation::WeaponActivationDescriptor::single(
                    postretro_foundation::ActivationTrigger::Press,
                    100.0,
                ),
                secondary: None,
                resolution: ResolutionMode::Hitscan,
                projectile: None,
                splash: None,
                credit_source: None,
                viewmodel: None,
                placement: Some(authored.clone()),
                viewmodel_motion: None,
                quick_melee: Default::default(),
                clips: None,
                glow: None,
                impact: None,
                muzzle_offset: None,
                ammo: None,
                heat: None,
                lower_ms: 0,
                raise_ms: 0,
                block_during_reload: None,
                damage_type: None,
                modes: Vec::new(),
                default_mode: None,
                mode_switch_ms: 0,
            }),
            weapon_speed: None,
            touchable: None,
            mesh: None,
            health: None,
            behavior: None,
            equipment: None,
            arms: None,
        };
        let overridden = tuning_payload_for_pawn(
            &registry,
            pawn,
            &[descriptor],
            Some(&default_b),
            &test_environment(),
            &[],
            0,
        );
        assert_eq!(
            overridden.wieldables[0].as_ref().unwrap().placement,
            authored,
            "per-weapon placement wholly overrides the mod default in host tuning"
        );
    }

    // Regression: staged descriptor refresh updated the live host component but the
    // connected client kept its old equip durations because change detection never
    // observed a rebuilt payload.
    #[test]
    fn o43_live_retune_changes_durations_without_restarting_inflight_timer() {
        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        let weapon_id = registry.spawn(Transform::default());
        let mut weapon = test_weapon(10.0, 96.0);
        weapon.lower_ms = 20;
        weapon.raise_ms = 30;
        weapon.cooldown_remaining_ms = 77.0;
        weapon.state = postretro_entities::components::wieldable_state::WieldableState::Lowering;
        weapon.state_total_ms = 30;
        weapon.state_remaining_ms = 12;
        registry.set_component(weapon_id, weapon).unwrap();
        registry
            .set_component(
                weapon_id,
                DescriptorProvenance {
                    canonical_name: "live_ion_rifle".to_string(),
                    owned_components: Default::default(),
                    map_overrides: Default::default(),
                    spawn_path: DescriptorSpawnPath::DefaultWeapon,
                },
            )
            .unwrap();
        let mut inventory = Inventory::default();
        inventory.wieldables[0] = Some(weapon_id);
        inventory.switch_origin = Some(0);
        registry.set_component(pawn, inventory.clone()).unwrap();

        let before =
            tuning_payload_for_pawn(&registry, pawn, &[], None, &test_environment(), &[], 0);
        let mut last_sent = HashMap::from([(41_u64, before.clone())]);
        let refreshed = WeaponDescriptor {
            secondary_route: None,
            sounds: None,
            knockback: None,
            damage: 14.0,
            pellet_count: 8,
            spread_degrees: 4.0,
            bloom_per_shot_degrees: 0.0,
            bloom_max_degrees: 0.0,
            bloom_decay_degrees_per_second: 0.0,
            bloom_decay_delay_ms: 0.0,
            movement_spread_degrees: 0.0,
            spread_vertical_bias: 0.0,
            range: 140.0,
            primary: postretro_foundation::WeaponActivationDescriptor::single(
                postretro_foundation::ActivationTrigger::Hold,
                180.0,
            ),
            secondary: None,
            resolution: ResolutionMode::Hitscan,
            projectile: None,
            splash: None,
            credit_source: Some("weapon.test.retuned".to_string()),
            viewmodel: None,
            placement: None,
            viewmodel_motion: None,
            quick_melee: Default::default(),
            clips: None,
            glow: None,
            impact: None,
            muzzle_offset: None,
            ammo: None,
            heat: None,
            lower_ms: 45,
            raise_ms: 70,
            block_during_reload: None,
            damage_type: None,
            modes: Vec::new(),
            default_mode: None,
            mode_switch_ms: 0,
        };
        let mut live = registry
            .get_component::<WeaponComponent>(weapon_id)
            .unwrap()
            .clone();
        live.refresh_from_descriptor(&refreshed);
        registry.set_component(weapon_id, live).unwrap();

        let after =
            tuning_payload_for_pawn(&registry, pawn, &[], None, &test_environment(), &[], 0);

        assert_ne!(last_sent.get(&41), Some(&after));
        last_sent.insert(41, after.clone());
        assert_eq!(last_sent.get(&41), Some(&after));
        assert_eq!(after.wieldables[0].as_ref().unwrap().lower_ms, 45);
        assert_eq!(after.wieldables[0].as_ref().unwrap().raise_ms, 70);
        assert_eq!(after.wieldables[0].as_ref().unwrap().pellet_count, 8);
        assert_eq!(after.wieldables[0].as_ref().unwrap().spread_degrees, 4.0);
        assert_eq!(
            registry.get_component::<Inventory>(pawn).unwrap(),
            &inventory,
            "tuning refresh must not recompose live loadout or switch state"
        );
        let live = registry
            .get_component::<WeaponComponent>(weapon_id)
            .unwrap();
        assert_eq!(live.cooldown_remaining_ms, 77.0);
        assert_eq!(live.state_remaining_ms, 12);
        assert_eq!(
            live.state_total_ms, 30,
            "the in-flight lower keeps its old total"
        );
        assert_eq!(
            live.lower_ms, 45,
            "the next switch uses the refreshed lower"
        );
    }

    // Regression: a malformed replacement retained the previously accepted
    // payload and generation, leaving descriptor-derived prediction live.
    #[test]
    fn o42_malformed_tuning_replacement_invalidates_previous_install() {
        let mut tuning = None;
        let mut generation = 0;
        install_test_tuning(&mut tuning, &mut generation);
        let accepted_generation = generation;
        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        let weapon_id = registry.spawn(Transform::default());
        let mut weapon = test_weapon(10.0, 96.0);
        weapon.state = postretro_entities::components::wieldable_state::WieldableState::Lowering;
        weapon.state_total_ms = 30;
        weapon.state_remaining_ms = 12;
        registry.set_component(weapon_id, weapon).unwrap();
        let mut inventory = Inventory::default();
        inventory.wieldables[0] = Some(weapon_id);
        inventory.switch_target = Some(1);
        inventory.switch_origin = Some(0);
        registry.set_component(pawn, inventory.clone()).unwrap();

        let result = replace_client_tuning(
            &mut tuning,
            &mut generation,
            b"not json",
            &mut Default::default(),
            None,
        );

        assert!(matches!(
            result,
            Err(tuning_payload::TuningPayloadError::Malformed { .. })
        ));
        assert!(tuning.is_none());
        assert_ne!(generation, accepted_generation);
        assert_eq!(
            registry.get_component::<Inventory>(pawn).unwrap(),
            &inventory
        );
        let latched = registry
            .get_component::<WeaponComponent>(weapon_id)
            .unwrap();
        assert_eq!(latched.state_remaining_ms, 12);
        assert_eq!(latched.state_total_ms, 30);
    }

    // Regression: an unknown-epoch replacement retained the previously
    // accepted payload and descriptor-derived prediction state.
    #[test]
    fn unknown_epoch_tuning_replacement_invalidates_previous_install() {
        let mut tuning = None;
        let mut generation = 0;
        let encoded = install_test_tuning(&mut tuning, &mut generation);
        let accepted_generation = generation;
        let unknown_epoch = String::from_utf8(encoded).unwrap().replacen(
            &format!("\"epoch\":{TUNING_PAYLOAD_EPOCH}"),
            &format!("\"epoch\":{}", TUNING_PAYLOAD_EPOCH + 1),
            1,
        );

        let result = replace_client_tuning(
            &mut tuning,
            &mut generation,
            unknown_epoch.as_bytes(),
            &mut Default::default(),
            None,
        );

        assert!(matches!(
            result,
            Err(tuning_payload::TuningPayloadError::EpochMismatch { .. })
        ));
        assert!(tuning.is_none());
        assert_ne!(generation, accepted_generation);
    }

    // A host `setGravity` or fluid-table reload changes only the environment half
    // of the payload. The client installs the host's values on arrival without
    // bumping the pawn-tuning generation, so its live movement component is not
    // rebuilt for them.
    #[test]
    fn environment_only_tuning_replacement_installs_host_environment_and_keeps_generation() {
        let mut tuning = None;
        let mut generation = 0;
        let encoded = install_test_tuning(&mut tuning, &mut generation);
        let accepted_generation = generation;
        let installed = tuning.as_deref().cloned().unwrap();
        assert_eq!(installed.environment.level_gravity, -9.81);

        let regravitated = TuningPayload::new(
            installed.movement.clone(),
            installed.wieldables.clone(),
            EnvironmentTuning {
                level_gravity: -3.0,
                fluids: test_fluids(),
                status_names: Vec::new(),
            },
        );
        let rebytes = tuning_payload::encode_tuning_payload(&regravitated);
        assert_ne!(rebytes, encoded);
        replace_client_tuning(
            &mut tuning,
            &mut generation,
            &rebytes,
            &mut Default::default(),
            None,
        )
        .expect("gravity-only payload installs");
        assert_eq!(generation, accepted_generation);
        assert_eq!(
            tuning.as_deref().unwrap().environment.level_gravity,
            -3.0,
            "the client installs the host's level gravity on arrival"
        );

        // A host manifest reload that drops sludge and adds lava.
        let refluided = TuningPayload::new(
            installed.movement.clone(),
            installed.wieldables.clone(),
            EnvironmentTuning {
                level_gravity: -3.0,
                status_names: Vec::new(),
                fluids: FluidMovementTable::new(vec![
                    postretro_combat_model::FluidMovementTuning {
                        name: "water".to_string(),
                        viscosity: 2.0,
                    },
                    postretro_combat_model::FluidMovementTuning {
                        name: "lava".to_string(),
                        viscosity: 9.0,
                    },
                ])
                .unwrap(),
            },
        );
        replace_client_tuning(
            &mut tuning,
            &mut generation,
            &tuning_payload::encode_tuning_payload(&refluided),
            &mut Default::default(),
            None,
        )
        .expect("fluid-table-only payload installs");
        assert_eq!(generation, accepted_generation);
        assert_eq!(
            tuning.as_deref().unwrap().environment.fluids.names(),
            ["water", "lava"],
            "the client installs the host's fluid table on arrival"
        );

        let mut retuned_movement = installed.movement.clone().unwrap();
        retuned_movement.ground.speed.run += 1.0;
        let retuned = TuningPayload::new(
            Some(retuned_movement),
            installed.wieldables,
            EnvironmentTuning {
                level_gravity: -3.0,
                fluids: test_fluids(),
                status_names: Vec::new(),
            },
        );
        replace_client_tuning(
            &mut tuning,
            &mut generation,
            &tuning_payload::encode_tuning_payload(&retuned),
            &mut Default::default(),
            None,
        )
        .expect("retuned payload installs");
        assert_ne!(
            generation, accepted_generation,
            "a pawn-tuning change still rebuilds"
        );
    }

    // The client's prediction environment comes only from the host's installed
    // payload: no view and no fluid table before install, and the host's gravity
    // and fluid viscosities after it.
    #[test]
    fn client_environment_view_reads_only_the_installed_host_environment() {
        let volumes = postretro_collision::EnvironmentVolumes::empty();
        assert!(client_environment_view(None, &volumes).is_none());
        assert!(client_fluid_table(None).is_none());

        let mut tuning = None;
        let mut generation = 0;
        install_test_tuning(&mut tuning, &mut generation);
        let view = client_environment_view(tuning.as_deref(), &volumes)
            .expect("installed tuning yields a view");
        assert_eq!(view.level_gravity, -9.81);
        assert_eq!(view.fluid_viscosity, [2.0, 6.5]);
        assert_eq!(
            client_fluid_table(tuning.as_deref()).map(FluidMovementTable::names),
            Some(["water".to_string(), "sludge".to_string()].as_slice())
        );
    }

    // The per-poll resend skips a participating slot with no pawn, so a slot
    // that gains its pawn after a mid-level `setGravity` must get the current
    // value from its materialization send. Both sends share one dedupe.
    #[test]
    fn tuning_send_reaches_a_pawn_gained_after_set_gravity_with_the_current_value() {
        let mut registry = EntityRegistry::new();
        let joined_pawn = registry.spawn(Transform::default());
        let late_pawn = registry.spawn(Transform::default());
        let mut last_sent = SentTuning::default();
        let mut installed: Option<TuningPayload> = None;
        let mut sent_gravity = |message: Option<Vec<u8>>| -> Option<f32> {
            let ServerControlMessage::Tuning(bytes) = wire::decode(&message?).unwrap() else {
                panic!("tuning sends a Tuning control message");
            };
            let decoded =
                tuning_payload::decode_and_apply_tuning(installed.as_ref(), &bytes).unwrap();
            let gravity = decoded.environment.level_gravity;
            installed = Some(decoded);
            Some(gravity)
        };
        let payload_at = |pawn: EntityId, level_gravity: f32| {
            tuning_payload_for_pawn(
                &registry,
                pawn,
                &[],
                None,
                &EnvironmentTuning {
                    level_gravity,
                    fluids: test_fluids(),
                    status_names: Vec::new(),
                },
                &[],
                0,
            )
        };

        // Client 1 joins at the level's initial gravity; an unchanged poll is quiet.
        assert_eq!(
            sent_gravity(tuning_control_if_changed(
                &mut last_sent,
                1,
                payload_at(joined_pawn, -9.81),
                0,
            )),
            Some(-9.81)
        );
        assert_eq!(
            sent_gravity(tuning_control_if_changed(
                &mut last_sent,
                1,
                payload_at(joined_pawn, -9.81),
                0,
            )),
            None
        );

        // Mid-level `setGravity`: the joined slot's next poll resends.
        assert_eq!(
            sent_gravity(tuning_control_if_changed(
                &mut last_sent,
                1,
                payload_at(joined_pawn, -2.5),
                0,
            )),
            Some(-2.5)
        );

        // Client 2 gains its pawn afterwards: its materialization send carries the
        // current value, not the level's initial one.
        assert_eq!(
            sent_gravity(tuning_control_if_changed(
                &mut last_sent,
                2,
                payload_at(late_pawn, -2.5),
                0,
            )),
            Some(-2.5)
        );
    }

    // Regression: Control tuning arriving after the local-player baseline was
    // stored but never rebuilt movement until another arming snapshot arrived.
    #[test]
    fn late_and_idle_retune_rebuild_armed_movement_and_keep_local_view_feel() {
        let mut local_descriptor = host_player_descriptor();
        local_descriptor.movement.as_mut().unwrap().view_feel = Some(ViewFeelParams {
            bob: None,
            tilt: None,
            sway: None,
            impulse: None,
            pose: None,
        });
        let descriptors = [local_descriptor.clone()];
        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        let armed = client::ArmedLocalPawn {
            network_id: NetworkId(9),
            entity_id: pawn,
            entity_class: Some("player".to_string()),
        };
        let mut applied_generation = 0;

        let mut host_movement = local_descriptor.movement.unwrap();
        host_movement.ground.speed.run = 29.0;
        host_movement.view_feel = None;
        let first = TuningPayload::new(
            Some(host_movement.clone()),
            TuningPayload::empty_wieldables(),
            test_environment(),
        );
        apply_installed_movement_tuning_to_armed_pawn(
            &armed,
            Some(&first),
            1,
            &mut applied_generation,
            &descriptors,
            &mut registry,
            &Default::default(),
        );

        let installed = registry
            .get_component::<PlayerMovementComponent>(pawn)
            .expect("late tuning materializes movement immediately");
        assert_eq!(installed.ground_params.speed.run, 29.0);
        assert_eq!(
            installed.view_feel,
            descriptors[0].movement.as_ref().unwrap().view_feel,
            "host tuning cannot overwrite local presentation feel"
        );
        assert_eq!(applied_generation, 1);

        host_movement.ground.speed.run = 37.0;
        let retuned = TuningPayload::new(
            Some(host_movement),
            TuningPayload::empty_wieldables(),
            test_environment(),
        );
        apply_installed_movement_tuning_to_armed_pawn(
            &armed,
            Some(&retuned),
            2,
            &mut applied_generation,
            &descriptors,
            &mut registry,
            &Default::default(),
        );
        assert_eq!(
            registry
                .get_component::<PlayerMovementComponent>(pawn)
                .unwrap()
                .ground_params
                .speed
                .run,
            37.0,
            "idle staged retune rebuilds without waiting for another snapshot"
        );
        assert_eq!(applied_generation, 2);
    }

    fn snapshot_with_record(record: EntityRecord) -> SnapshotMessage {
        SnapshotMessage {
            sequence: 1,
            server_tick: 1,
            records: vec![record],
            state_schema_fingerprint: [0u8; 32],
            state_records: Vec::new(),
            faction_sentiment_record: None,
            friendly_fire_record: None,
            ghost_audio: None,
            sky_controls: None,
            server_script_time: 0.0,
            level_tick: 0,
        }
    }

    fn test_weapon(damage: f32, range: f32) -> WeaponComponent {
        WeaponComponent::from_descriptor(&WeaponDescriptor {
            secondary_route: None,
            sounds: None,
            knockback: None,
            damage,
            pellet_count: 1,
            spread_degrees: 0.0,
            bloom_per_shot_degrees: 0.0,
            bloom_max_degrees: 0.0,
            bloom_decay_degrees_per_second: 0.0,
            bloom_decay_delay_ms: 0.0,
            movement_spread_degrees: 0.0,
            spread_vertical_bias: 0.0,
            range,
            primary: postretro_foundation::WeaponActivationDescriptor::single(
                postretro_foundation::ActivationTrigger::Press,
                100.0,
            ),
            secondary: None,
            resolution: ResolutionMode::Hitscan,
            projectile: None,
            splash: None,
            credit_source: Some("weapon.test.net".to_string()),
            viewmodel: None,
            placement: None,
            viewmodel_motion: None,
            quick_melee: Default::default(),
            clips: None,
            glow: None,
            impact: None,
            muzzle_offset: None,
            ammo: None,
            heat: None,
            lower_ms: 0,
            raise_ms: 0,
            block_during_reload: None,
            damage_type: None,
            modes: Vec::new(),
            default_mode: None,
            mode_switch_ms: 0,
        })
    }

    fn set_active_inventory(registry: &mut EntityRegistry, pawn: EntityId, weapon: EntityId) {
        let mut inventory = postretro_entities::components::inventory::Inventory::default();
        inventory.wieldables[0] = Some(weapon);
        registry.set_component(pawn, inventory).unwrap();
    }

    // Regression: world-less polling retained a current-epoch snapshot and
    // applied its old-world bytes after the replacement level installed.
    #[test]
    fn world_less_snapshot_drain_discards_current_epoch_bytes() {
        const CLIENT_ID: u64 = 71;
        let server_socket = std::net::UdpSocket::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .expect("bind relay server");
        let server_addr = server_socket.local_addr().expect("relay server address");
        let mut server =
            NetServer::new(server_socket, server_addr, 2, Duration::from_secs(1), None)
                .expect("construct relay server");
        let client_socket = std::net::UdpSocket::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .expect("bind relay client");
        let mut client = NetClient::new(
            client_socket,
            server_addr,
            CLIENT_ID,
            Duration::from_secs(1),
            None,
            None,
        )
        .expect("construct relay client");
        server.add_relay_connection(CLIENT_ID, None);
        client.set_connected();
        server.set_mod_identity("postretro.test".to_string(), "1".to_string());
        server.set_mod_digest(Some([7; 32]));
        server.set_level_parity(Some(("test-level".to_string(), [9; 32])));
        client.set_mod_identity("postretro.test".to_string(), "1".to_string());
        client.set_mod_digest(Some([7; 32]));
        client.set_level_parity(Some(("test-level".to_string(), [9; 32])));
        postretro_net::harness::reveal_both(&mut server, &mut client, "test-level");
        client.update_connections(Duration::from_millis(16));
        for packet in client.packets_to_send() {
            server.process_packet_from(&packet, CLIENT_ID);
        }
        let poll = server.poll_handshakes();
        assert!(matches!(
            poll.lifecycle.as_slice(),
            [postretro_net::slots::SlotEvent::Participating { .. }]
        ));
        for packet in server.packets_to_send(CLIENT_ID) {
            client.process_packet(&packet);
        }
        assert!(client.drain_control().is_empty());

        assert!(server.send_snapshot(CLIENT_ID, vec![1, 2, 3]));
        for packet in server.packets_to_send(CLIENT_ID) {
            client.process_packet(&packet);
        }
        discard_world_less_snapshots(&mut client);
        assert!(
            client.drain_snapshots().is_empty(),
            "no old-world snapshot survives the world-less frame"
        );
    }

    // Regression: a 1 -> 2 -> 3 catch-up redraw skipped the qualifying tick-2
    // snapshot because cadence was checked only once against the final tick.
    #[test]
    fn host_catch_up_preserves_snapshot_cadence_and_zero_tick_ack_semantics() {
        const CLIENT_ID: u64 = 72;
        const SERVER_SCRIPT_TIME: f64 = 12.5;
        let server_socket = std::net::UdpSocket::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .expect("bind relay server");
        let server_addr = server_socket.local_addr().expect("relay server address");
        let mut server =
            NetServer::new(server_socket, server_addr, 2, Duration::from_secs(1), None)
                .expect("construct relay server");
        let client_socket = std::net::UdpSocket::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .expect("bind relay client");
        let mut client = NetClient::new(
            client_socket,
            server_addr,
            CLIENT_ID,
            Duration::from_secs(1),
            None,
            None,
        )
        .expect("construct relay client");
        server.add_relay_connection(CLIENT_ID, None);
        client.set_connected();
        server.set_mod_identity("postretro.test".to_string(), "1".to_string());
        server.set_mod_digest(Some([7; 32]));
        server.set_level_parity(Some(("test-level".to_string(), [9; 32])));
        client.set_mod_identity("postretro.test".to_string(), "1".to_string());
        client.set_mod_digest(Some([7; 32]));
        client.set_level_parity(Some(("test-level".to_string(), [9; 32])));
        postretro_net::harness::reveal_both(&mut server, &mut client, "test-level");
        client.update_connections(Duration::from_millis(16));
        for packet in client.packets_to_send() {
            server.process_packet_from(&packet, CLIENT_ID);
        }
        let poll = server.poll_handshakes();
        assert!(matches!(
            poll.lifecycle.as_slice(),
            [postretro_net::slots::SlotEvent::Participating { .. }]
        ));
        for packet in server.packets_to_send(CLIENT_ID) {
            client.process_packet(&packet);
        }
        assert!(client.drain_control().is_empty());

        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        let weapon_id = registry.spawn(Transform::default());
        let mut weapon = test_weapon(10.0, 100.0);
        let start_tick = weapon.begin_reload_feedback_tick();
        weapon.publish_reload_feedback(ReloadFeedback::Started, start_tick);
        let completed_tick = weapon.begin_reload_feedback_tick();
        weapon.publish_reload_feedback(ReloadFeedback::Completed, completed_tick);
        registry.set_component(weapon_id, weapon).unwrap();

        let mut allocator = NetworkIdAllocator::new();
        allocator.stamp(pawn);
        let mut replicable = ReplicableSet::new();
        replicable.register(pawn);
        let mut owners = MovementOwners::new();
        owners.set(pawn, CLIENT_ID);
        let weapon_owners = WeaponOwners::new();
        set_active_inventory(&mut registry, pawn, weapon_id);
        let mut command_queues = HostCommandQueues::new();
        let slot_table = SlotTable::new();
        let faction_sentiment = postretro_entities::FactionSentimentState::default();
        let mut replication = ServerReplication::new();
        let mut state_slots = state_slots::HostStateReplication::new();
        let mut last_emitted_snapshot_tick = None;
        let mut timing = crate::frame_timing::FrameTiming::new(
            crate::frame_timing::InterpolableState::new(Vec3::ZERO),
        );
        let catch_up = timing.accumulate(crate::frame_timing::TICK_DURATION * 3);
        assert_eq!(catch_up.ticks, 3);
        let mut tick = 0;
        let mut snapshot_due = false;
        for _ in 0..catch_up.ticks {
            complete_host_fixed_tick(&mut tick, &mut snapshot_due);
        }
        assert_eq!(tick, 3);
        assert!(
            snapshot_due,
            "the completed-tick wiring must retain the tick-2 cadence edge"
        );

        let sampled = host_replicate(
            &registry,
            &slot_table,
            &faction_sentiment,
            &Default::default(),
            &Default::default(),
            &Default::default(),
            &[],
            &ReplicatedSlotIdentity::default(),
            &mut server,
            &mut allocator,
            &mut replication,
            &mut state_slots,
            &replicable,
            &owners,
            &weapon_owners,
            &mut command_queues,
            None,
            tick,
            SERVER_SCRIPT_TIME,
            0,
            snapshot_due,
            &mut last_emitted_snapshot_tick,
            &Default::default(),
            &Default::default(),
            None,
        );
        assert_eq!(sampled, vec![weapon_id]);
        crate::sim::clear_owner_reload_feedback_for_weapons(&mut registry, &sampled);
        assert_eq!(
            registry
                .get_component::<WeaponComponent>(weapon_id)
                .unwrap()
                .owner_reload_status(),
            (1.0, true)
        );

        let zero_tick_redraw = timing.accumulate(Duration::ZERO);
        assert_eq!(zero_tick_redraw.ticks, 0);
        let mut snapshot_due = false;
        for _ in 0..zero_tick_redraw.ticks {
            complete_host_fixed_tick(&mut tick, &mut snapshot_due);
        }
        let sampled = host_replicate(
            &registry,
            &slot_table,
            &faction_sentiment,
            &Default::default(),
            &Default::default(),
            &Default::default(),
            &[],
            &ReplicatedSlotIdentity::default(),
            &mut server,
            &mut allocator,
            &mut replication,
            &mut state_slots,
            &replicable,
            &owners,
            &weapon_owners,
            &mut command_queues,
            None,
            tick,
            0.0,
            0,
            snapshot_due,
            &mut last_emitted_snapshot_tick,
            &Default::default(),
            &Default::default(),
            None,
        );
        assert!(sampled.is_empty());
        crate::sim::clear_owner_reload_feedback_for_weapons(&mut registry, &sampled);
        assert_eq!(
            registry
                .get_component::<WeaponComponent>(weapon_id)
                .unwrap()
                .owner_reload_status(),
            (1.0, true),
            "the second redraw must not acknowledge the completed endpoint"
        );
        for packet in server.packets_to_send(CLIENT_ID) {
            client.process_packet(&packet);
        }
        let snapshots = client.drain_snapshots();
        assert_eq!(
            snapshots.len(),
            1,
            "one catch-up redraw emits one current snapshot batch"
        );
        let snapshot = decode_snapshot(&snapshots[0]).expect("host snapshot validates");
        assert!(
            (snapshot.server_script_time - SERVER_SCRIPT_TIME).abs() < f64::EPSILON,
            "the host stamps the frame's bridge clock into its snapshot"
        );

        let next_tick = timing.accumulate(crate::frame_timing::TICK_DURATION);
        assert_eq!(next_tick.ticks, 1);
        let mut snapshot_due = false;
        for _ in 0..next_tick.ticks {
            complete_host_fixed_tick(&mut tick, &mut snapshot_due);
        }
        assert_eq!(tick, 4);
        assert!(snapshot_due);
        let sampled = host_replicate(
            &registry,
            &slot_table,
            &faction_sentiment,
            &Default::default(),
            &Default::default(),
            &Default::default(),
            &[],
            &ReplicatedSlotIdentity::default(),
            &mut server,
            &mut allocator,
            &mut replication,
            &mut state_slots,
            &replicable,
            &owners,
            &weapon_owners,
            &mut command_queues,
            None,
            tick,
            0.0,
            0,
            snapshot_due,
            &mut last_emitted_snapshot_tick,
            &Default::default(),
            &Default::default(),
            None,
        );
        assert_eq!(sampled, vec![weapon_id]);
        crate::sim::clear_owner_reload_feedback_for_weapons(&mut registry, &sampled);
        assert_eq!(
            registry
                .get_component::<WeaponComponent>(weapon_id)
                .unwrap()
                .owner_reload_status(),
            (0.0, false),
            "the next qualifying fixed tick advances the next endpoint"
        );
        for packet in server.packets_to_send(CLIENT_ID) {
            client.process_packet(&packet);
        }
        assert_eq!(client.drain_snapshots().len(), 1);
    }

    // Regression: client level unload reset entity replication but retained the
    // old state-slot schema and held baselines into the replacement level.

    // Regression: host level reset reconstructed the allocator and reused old
    // NetworkIds while the transport connection survived.

    fn authorized_test_shot(
        shot_id: ShotId,
        pawn: EntityId,
        weapon: EntityId,
        fire_tick: u32,
        damage: f32,
        range: f32,
    ) -> AuthorizedShot {
        AuthorizedShot {
            sounds: None,
            action: None,
            source_weapon: None,
            knockback: None,
            shot_id,
            pawn,
            pawn_life: 0,
            pawn_faction: None,
            weapon,
            fire_tick,
            damage,
            range,
            pellet_count: 1,
            credit_source: "weapon.test.net".to_string(),
            splash: None,
            projectile_radius: None,
            projectile_direction: None,
            projectile_speed: None,
            projectile_lifetime_seconds: None,
            projectile_tick_seconds: None,
            splash_on_path_tolerance: None,
            is_projectile: false,
            fire_origin: Vec3::ZERO,
            facing_yaw: 0.0,
            timeout_budget_ticks: MAX_OPEN_SHOT_AGE_TICKS,
            melee: None,
            damage_type: None,
        }
    }

    #[test]
    fn authorized_direct_knockback_uses_frozen_tuning_and_consumes_shot_once() {
        let mut fixture = HitIngestFixture::new(CollisionWorld::new());
        fixture
            .registry
            .set_component(fixture.target, movement_component_with_eye_height(0.5))
            .unwrap();
        let mut shot = fixture.open_shots.get(fixture.shot_id).unwrap().shot;
        shot.damage = 0.0;
        shot.fire_origin = attacker_eye(&fixture.registry, fixture.pawn).unwrap();
        shot.knockback = Some(KnockbackDescriptor {
            speed: 12.0,
            upward_bias: 0.0,
            direction: None,
        });
        fixture.open_shots.record(shot, 7);
        // A delayed declaration arrives after the shooter strafed. Live-eye LOS
        // and range still pass, but the shot's original +X direction must survive.
        let mut shooter_transform = *fixture
            .registry
            .get_component::<Transform>(fixture.pawn)
            .unwrap();
        shooter_transform.position.z = 2.0;
        fixture
            .registry
            .set_component(fixture.pawn, shooter_transform)
            .unwrap();
        // The live weapon has no authored push; the immutable FIRE authorization
        // still supplies it, independently from the zero damage amount.
        let declaration = fixture.declaration(vec![fixture.record(Vec3::new(4.0, 0.5, 0.0), None)]);
        assert!(fixture.ingest(7, &declaration));
        let first = fixture
            .registry
            .get_component::<PlayerMovementComponent>(fixture.target)
            .unwrap()
            .knockback_velocity;
        assert!((first - Vec3::new(12.0, 0.0, 0.0)).length() < 1.0e-4);
        assert!(!fixture.ingest(7, &declaration));
        let repeated = fixture
            .registry
            .get_component::<PlayerMovementComponent>(fixture.target)
            .unwrap()
            .knockback_velocity;
        assert!((repeated - first).length() < 1.0e-4);
        assert!(
            (fixture
                .registry
                .get_component::<HealthComponent>(fixture.target)
                .unwrap()
                .current
                - 100.0)
                .abs()
                < 1.0e-4
        );
    }

    #[test]
    fn shot_id_preserves_pawn_start_lane_and_ordinal() {
        let raw = shot_id(
            NetworkId(0xABCD_EF01),
            0x1234_5678,
            postretro_foundation::ActivationLane::Primary,
            0,
        );
        assert_eq!(raw.pawn, 0xABCD_EF01);
        assert_eq!(raw.start_tick, 0x1234_5678);
    }

    #[test]
    fn local_hit_wire_conversion_drops_unnamed_targets_and_keeps_empty_valid() {
        let named = EntityId::from_raw(1);
        let unnamed = EntityId::from_raw(2);
        let records = local_hits_to_wire_records(
            &[
                weapon::LocalHitRecord {
                    normal: Vec3::Y,
                    target: named,
                    point: Vec3::new(1.0, 2.0, 3.0),
                    zone: Some("head".to_string()),
                },
                weapon::LocalHitRecord {
                    normal: Vec3::Y,
                    target: unnamed,
                    point: Vec3::new(4.0, 5.0, 6.0),
                    zone: None,
                },
            ],
            &[],
            |entity_id| (entity_id == named).then_some(NetworkId(77)),
        );

        assert_eq!(
            records,
            vec![wire::HitRecord {
                normal: [0.0, 1.0, 0.0],
                target: 77,
                point: [1.0, 2.0, 3.0],
                zone: Some("head".to_string()),
            }]
        );

        let empty = local_hits_to_wire_records(&[], &[], |_| Some(NetworkId(1)));
        assert!(empty.is_empty(), "empty declarations remain valid misses");
    }

    #[test]
    fn local_hit_wire_conversion_preserves_all_named_pellet_records() {
        let target = EntityId::from_raw(1);
        let hits = (0..8)
            .map(|pellet| weapon::LocalHitRecord {
                normal: Vec3::Y,
                target,
                point: Vec3::new(pellet as f32, 2.0, 3.0),
                zone: None,
            })
            .collect::<Vec<_>>();

        let records = local_hits_to_wire_records(&hits, &[], |_| Some(NetworkId(77)));

        assert_eq!(records.len(), 8);
        for (pellet, record) in records.iter().enumerate() {
            assert_eq!(record.target, 77);
            assert_eq!(record.point, [pellet as f32, 2.0, 3.0]);
        }
    }

    // Wall hits ride the declaration as presentation-only contacts, so the host
    // holds every contact of the shot, normals included.
    fn world_contact(point: Vec3, normal: Vec3) -> wire::HitRecord {
        wire::HitRecord {
            target: PRESENTATION_CONTACT_TARGET,
            point: point.to_array(),
            zone: None,
            normal: normal.to_array(),
        }
    }

    // Row 15 (remote half): the host holds every contact of a remote hitscan
    // shot, entity and world, each with its declared normal.
    #[test]
    fn remote_hitscan_declaration_yields_every_contact_with_its_normal() {
        let mut fixture = HitIngestFixture::new(wall_at_x(8.0));
        fixture.set_live_pellet_count(2);
        fixture.mint_shot_from_live_weapon();
        let mut entity_hit = fixture.record(Vec3::new(4.0, 0.5, 0.0), None);
        entity_hit.normal = [-1.0, 0.0, 0.0];
        let wall_hit = world_contact(Vec3::new(8.0, 0.5, 0.0), Vec3::NEG_X);

        let result = fixture.ingest_result(7, &fixture.declaration(vec![entity_hit, wall_hit]));

        assert!(result.hit_accepted, "the entity pellet still deals damage");
        assert_eq!(
            result.contacts,
            vec![
                emission::ImpactContact::new(
                    Vec3::new(4.0, 0.5, 0.0),
                    Vec3::NEG_X,
                    Some(fixture.target),
                ),
                emission::ImpactContact::new(Vec3::new(8.0, 0.5, 0.0), Vec3::NEG_X, None),
            ],
        );
    }

    // A malformed normal never voids an accepted contact: the contact keeps a
    // zero normal, and damage validation never reads it. A wall contact the
    // shooter cannot see is not a contact.
    #[test]
    fn remote_contacts_zero_malformed_normals_and_drop_unseen_world_contacts() {
        let mut fixture = HitIngestFixture::new(wall_at_x(2.0));
        fixture.set_live_pellet_count(2);
        fixture.mint_shot_from_live_weapon();
        let mut bad_normal = fixture.record(Vec3::new(1.5, 0.5, 0.0), None);
        bad_normal.target = PRESENTATION_CONTACT_TARGET;
        bad_normal.normal = [0.0, 0.0, 0.0];
        let behind_wall = world_contact(Vec3::new(8.0, 0.5, 0.0), Vec3::NEG_X);
        let result = fixture.ingest_result(7, &fixture.declaration(vec![bad_normal, behind_wall]));
        assert_eq!(
            result.contacts,
            vec![emission::ImpactContact::new(
                Vec3::new(1.5, 0.5, 0.0),
                Vec3::ZERO,
                None
            )],
            "the visible contact keeps a zero normal; the hidden one is dropped",
        );

        let mut fixture = HitIngestFixture::new(wall_at_x(8.0));
        let health_before = fixture.target_health().current;
        let mut entity_hit = fixture.record(Vec3::new(4.0, 0.5, 0.0), None);
        entity_hit.normal = [f32::NAN, 0.0, 0.0];
        let result = fixture.ingest_result(7, &fixture.declaration(vec![entity_hit]));
        assert!(result.hit_accepted, "damage validation ignores the normal");
        assert!(fixture.target_health().current < health_before);
        assert_eq!(
            result.contacts,
            vec![emission::ImpactContact::new(
                Vec3::new(4.0, 0.5, 0.0),
                Vec3::ZERO,
                Some(fixture.target),
            )],
            "the accepted hit keeps its contact with a zero normal",
        );
    }

    /// What one pass of the production host intake produced at one host tick.
    struct HostIntake {
        /// The impact bursts the host's own next frame draws.
        bursts: Vec<postretro_foundation::ImpactParticleRequest>,
        /// Every `impact` emission raised for the host's scripts and sounds;
        /// its emitter is what the observer impact cue freezes.
        impacts: Vec<emission::WeaponEmission>,
        projectile_contacts: Vec<Vec3>,
        hit_accepted: bool,
    }

    /// Runs the production host intake at `tick` over whatever `pending`
    /// holds ready by then.
    fn host_intake_at(
        fixture: &mut HitIngestFixture,
        pending: &mut PendingHitDeclarations,
        tick: u32,
    ) -> HostIntake {
        fixture.arm_march();
        let ready = host_take_ready_hit_declarations(
            &HostCommandQueues::new(),
            &mut fixture.open_shots,
            pending,
            tick,
        );
        let (mut server, _client) = hit_refusal_link();
        let mut impacts = Vec::new();
        let mut projectile_contacts = Vec::new();
        let mut hit_accepted = host_ingest_ready_hit_declarations(
            &mut server,
            &mut fixture.registry,
            postretro_entities::LiveFriendlyFire::engine_defaults(),
            &still(&fixture.collision_world),
            &fixture.allocator,
            &fixture.owners,
            &mut fixture.open_shots,
            ready,
            tick,
            |_| {},
            |_, _, contact| {
                projectile_contacts.push(contact.point);
                None
            },
            |emission| impacts.push(emission),
        );
        let world = crate::collision::moving::CombinedCollisionWorld::new(
            &fixture.collision_world,
            &fixture.movers,
            &fixture.poses,
            crate::collision::MovingBody::Nobody,
        );
        hit_accepted |= host_step_splash_marches(
            &mut server,
            &mut fixture.registry,
            postretro_entities::LiveFriendlyFire::engine_defaults(),
            &world,
            &fixture.hit_zone_store,
            0.0,
            &fixture.allocator,
            &mut fixture.open_shots,
            tick,
            |_| {},
            |_, release| {
                projectile_contacts.extend(release.blast);
                None
            },
            |emission| impacts.push(emission),
        );
        let mut bursts = Vec::new();
        fixture
            .registry
            .drain_impact_particle_requests_into(&mut bursts);
        HostIntake {
            bursts,
            impacts,
            projectile_contacts,
            hit_accepted,
        }
    }

    /// Ingests `declaration` through the production host intake and returns the
    /// normal of each of the host's bursts and its `impact` emission count.
    fn host_burst_after_ingest(
        fixture: &mut HitIngestFixture,
        declaration: wire::HitDeclaration,
    ) -> (Vec<Vec3>, usize) {
        // Late enough after the fixture's FIRE (tick 99) for any fixture splash
        // declaration's host travel to cover its contact.
        const INTAKE_TICK: u32 = 110;
        let mut pending = PendingHitDeclarations::new();
        assert!(pending.push_at(7, declaration, 100));
        let intake = host_intake_at(fixture, &mut pending, INTAKE_TICK);
        assert_eq!(
            pending.len(),
            0,
            "the declaration is ready by tick {INTAKE_TICK}"
        );
        let normals = intake.bursts.iter().map(|burst| burst.normal).collect();
        (normals, intake.impacts.len())
    }

    /// The contacts of the one `impact` an intake raised, frozen into the
    /// observer impact cue every other peer bursts from.
    fn observer_cue_contacts(
        fixture: &HitIngestFixture,
        intake: &HostIntake,
    ) -> Vec<wire::WeaponCueContact> {
        let [impact] = intake.impacts.as_slice() else {
            panic!("expected one impact, got {}", intake.impacts.len());
        };
        let cue = weapon_cues::freeze_observer_weapon_cue(
            fixture.shot_id,
            NetworkId(fixture.shot_id.pawn),
            weapon_cues::WeaponCueKind::Impact,
            None,
            None,
            None,
            weapon_cues::CueShot::default(),
            &impact.emitter,
            &fixture.allocator,
            0,
            None,
            Vec::new(),
        )
        .expect("an impact with contacts freezes a cue");
        let wire::WeaponCueAnchor::Contacts(contacts) = cue.anchor else {
            panic!("a contact impact freezes a contact-anchored cue");
        };
        contacts
    }

    // The host's screen bursts once per validated hitscan contact, entity and
    // world alike, beside the one `impact` it raises for the shot.
    #[test]
    fn host_ingest_bursts_once_per_validated_remote_hitscan_contact() {
        let mut fixture = HitIngestFixture::new(wall_at_x(8.0));
        fixture.set_live_pellet_count(2);
        fixture.mint_shot_from_live_weapon();
        let mut entity_hit = fixture.record(Vec3::new(4.0, 0.5, 0.0), None);
        entity_hit.normal = [-1.0, 0.0, 0.0];
        let wall_hit = world_contact(Vec3::new(8.0, 0.5, 0.0), Vec3::NEG_X);
        let declaration = fixture.declaration(vec![entity_hit, wall_hit]);

        let (normals, impacts) = host_burst_after_ingest(&mut fixture, declaration);

        assert_eq!(impacts, 1, "one impact per remote shot");
        assert_eq!(normals, [Vec3::NEG_X; 2]);
    }

    // A contact the host rejects is not presented: no burst for a wall the
    // shooter cannot see.
    #[test]
    fn host_ingest_does_not_burst_for_rejected_remote_contacts() {
        let mut fixture = HitIngestFixture::new(wall_at_x(2.0));
        fixture.mint_shot_from_live_weapon();
        let behind_wall = world_contact(Vec3::new(8.0, 0.5, 0.0), Vec3::NEG_X);
        let declaration = fixture.declaration(vec![behind_wall]);

        let (normals, impacts) = host_burst_after_ingest(&mut fixture, declaration);

        assert_eq!((normals.len(), impacts), (0, 0));
    }

    // Regression: an accepted contact whose declared normal was zero, non-unit
    // or non-finite lost its contact, so damage applied with no burst and no
    // observer cue.
    #[test]
    fn host_ingest_keeps_accepted_contacts_with_invalid_normals_on_the_burst_fallback() {
        let mut fixture = HitIngestFixture::new(wall_at_x(8.0));
        fixture.set_live_pellet_count(2);
        fixture.mint_shot_from_live_weapon();
        let mut entity_hit = fixture.record(Vec3::new(4.0, 0.5, 0.0), None);
        entity_hit.normal = [f32::NAN, 0.0, 0.0];
        let mut wall_hit = world_contact(Vec3::new(8.0, 0.5, 0.0), Vec3::NEG_X);
        wall_hit.normal = [-2.0, 0.0, 0.0];
        let mut pending = PendingHitDeclarations::new();
        assert!(pending.push_at(7, fixture.declaration(vec![entity_hit, wall_hit]), 100));

        let hitscan = host_intake_at(&mut fixture, &mut pending, 100);

        assert!(hitscan.hit_accepted);
        assert_eq!(hitscan.bursts.len(), 2);
        assert!(
            hitscan
                .bursts
                .iter()
                .all(|burst| burst.normal == Vec3::ZERO)
        );
        let cue_contacts = observer_cue_contacts(&fixture, &hitscan);
        assert_eq!(cue_contacts.len(), 2, "{cue_contacts:?}");
        assert!(
            cue_contacts
                .iter()
                .all(|contact| contact.normal == [0.0; 3]),
            "observers burst along the fallback too: {cue_contacts:?}",
        );

        let mut fixture = HitIngestFixture::new(CollisionWorld::new());
        fixture.mint_shot_from_live_weapon();
        fixture.shot_mut().is_projectile = true;
        let mut direct_hit = fixture.record(Vec3::new(4.0, 0.5, 0.0), None);
        direct_hit.normal = [0.0, 0.0, 0.0];
        let mut pending = PendingHitDeclarations::new();
        assert!(pending.push_at(7, fixture.declaration(vec![direct_hit]), 100));

        let direct = host_intake_at(&mut fixture, &mut pending, 100);

        assert!(direct.hit_accepted);
        let [burst] = direct.bursts.as_slice() else {
            panic!("one burst: {:?}", direct.bursts);
        };
        assert_eq!(burst.normal, Vec3::ZERO);
        assert_eq!(direct.projectile_contacts, vec![Vec3::new(4.0, 0.5, 0.0)]);
        let cue_contacts = observer_cue_contacts(&fixture, &direct);
        assert_eq!(cue_contacts.len(), 1, "{cue_contacts:?}");
        assert_eq!(cue_contacts[0].normal, [0.0; 3]);
    }

    #[test]
    fn host_ingest_bursts_once_for_a_remote_direct_projectile_contact() {
        let mut fixture = HitIngestFixture::new(CollisionWorld::new());
        fixture.mint_shot_from_live_weapon();
        fixture.shot_mut().is_projectile = true;
        let mut hit = fixture.record(Vec3::new(4.0, 0.5, 0.0), None);
        hit.normal = [-1.0, 0.0, 0.0];
        let declaration = fixture.declaration(vec![hit]);

        let (normals, impacts) = host_burst_after_ingest(&mut fixture, declaration);

        assert_eq!(impacts, 1);
        assert_eq!(normals.len(), 1);
    }

    // Splash ingestion bursts at the host-resolved contact and nowhere else:
    // one burst per contact.
    #[test]
    fn host_ingest_bursts_exactly_once_for_a_remote_splash_contact() {
        let mut fixture = HitIngestFixture::new(wall_at_x(0.5));
        fixture.configure_projectile_splash(0.0);
        let declaration = fixture.declaration(vec![wire::HitRecord {
            normal: [0.0, 1.0, 0.0],
            target: PRESENTATION_CONTACT_TARGET,
            point: Vec3::new(0.5, 0.0, 0.0).to_array(),
            zone: None,
        }]);

        let (normals, impacts) = host_burst_after_ingest(&mut fixture, declaration);

        assert_eq!(impacts, 1);
        assert_eq!(normals.len(), 1);
    }

    // Regression: a splash declaration was held only one tick past FIRE. A start
    // admitted late after a stall carries a late fire tick while the client's
    // rocket had already struck a near wall; the march releases on the tick it
    // reaches that wall, never sooner.
    #[test]
    fn late_admitted_splash_waits_for_host_travel_to_reach_its_declared_contact() {
        // `configure_projectile_splash` flies 1 m per host tick.
        const WALL_X: f32 = 5.0;
        const LATE_FIRE_TICK: u32 = 200;
        let mut fixture = HitIngestFixture::new(wall_at_x(WALL_X));
        let beside_wall = fixture.spawn_splash_target(Vec3::new(WALL_X - 0.5, 0.0, 0.75));
        fixture.configure_projectile_splash(0.0);
        fixture.shot_mut().fire_tick = LATE_FIRE_TICK;
        // The declaration arrived with the stalled start, before its late FIRE.
        let mut pending = PendingHitDeclarations::new();
        assert!(pending.push_at(
            7,
            fixture.declaration(vec![world_contact(
                Vec3::new(WALL_X, 0.0, 0.0),
                Vec3::NEG_X
            )]),
            LATE_FIRE_TICK - 20,
        ));

        let mut resolved = None;
        for tick in LATE_FIRE_TICK + 1..LATE_FIRE_TICK + 60 {
            let intake = host_intake_at(&mut fixture, &mut pending, tick);
            if !intake.projectile_contacts.is_empty() {
                resolved = Some((tick, intake));
                break;
            }
            assert!(intake.impacts.is_empty() && intake.bursts.is_empty());
        }
        let (tick, intake) = resolved.expect("the held declaration resolves within its lifetime");

        assert!(
            tick - LATE_FIRE_TICK >= WALL_X as u32,
            "resolved at {tick}, before host travel covered the wall"
        );
        assert!(intake.hit_accepted, "the wall blast damages its neighbour");
        assert!(
            fixture
                .registry
                .get_component::<HealthComponent>(beside_wall)
                .expect("target beside the wall remains live")
                .current
                < 100.0,
        );
        assert_eq!(intake.bursts.len(), 1);
        let [contact] = intake.projectile_contacts.as_slice() else {
            panic!("one projectile contact: {:?}", intake.projectile_contacts);
        };
        assert!(
            (contact.x - WALL_X).abs() <= 1.0e-4,
            "the observer flight ends at the wall, not the muzzle: {contact}"
        );
        assert_eq!(observer_cue_contacts(&fixture, &intake).len(), 1);
    }

    // P17: a late start fires from the pawn's live eye along its captured aim.
    // After a strafe the client's declared point lies off the host's path, so
    // the host's own march contact (a slanted wall beyond it) decides, never a
    // point in open air.
    #[test]
    fn late_splash_fired_after_a_strafe_detonates_at_the_hosts_own_march_contact() {
        const LATE_FIRE_TICK: u32 = 200;
        // A 45-degree wall through the client's contact at (10, 0, 0).
        let slanted_wall = CollisionWorld::from_triangles_for_test(
            vec![
                Vec3::new(0.0, -5.0, -10.0),
                Vec3::new(0.0, 5.0, -10.0),
                Vec3::new(20.0, 5.0, 10.0),
                Vec3::new(20.0, -5.0, 10.0),
            ],
            vec![[0, 1, 2], [0, 2, 3]],
        );
        let mut fixture = HitIngestFixture::new(slanted_wall);
        fixture.configure_projectile_splash(0.25);
        // The pawn strafed 2 m before the late FIRE; the captured aim stayed +X.
        let fire_origin = Vec3::new(0.0, 0.0, 2.0);
        let declared = Vec3::new(10.0, 0.0, 0.0);
        let shot = fixture.shot_mut();
        shot.fire_origin = fire_origin;
        shot.range = 30.0;
        shot.projectile_speed = Some(30.0);
        shot.fire_tick = LATE_FIRE_TICK;
        let mut pending = PendingHitDeclarations::new();
        assert!(pending.push_at(
            7,
            fixture.declaration(vec![world_contact(declared, Vec3::NEG_X)]),
            LATE_FIRE_TICK - 20,
        ));

        let mut resolved = None;
        for tick in LATE_FIRE_TICK + 1..LATE_FIRE_TICK + 120 {
            let intake = host_intake_at(&mut fixture, &mut pending, tick);
            if !intake.projectile_contacts.is_empty() {
                resolved = Some(intake);
                break;
            }
        }
        let intake = resolved.expect("the march resolves within its reach");

        let [contact] = intake.projectile_contacts.as_slice() else {
            panic!(
                "the host's flight reaches its own wall contact: {:?}",
                intake.projectile_contacts
            );
        };
        assert!(
            (contact.x - contact.z - 10.0).abs() <= 0.5,
            "detonates on the slanted wall: {contact}"
        );
        assert!(
            (contact.z - 2.0).abs() <= 1.0e-4,
            "along the host's frozen ray, not at the declared point: {contact}"
        );
        assert_eq!(intake.bursts.len(), 1);
        assert_eq!(observer_cue_contacts(&fixture, &intake).len(), 1);
    }

    // An entity contact must not wait for the wall behind it: the blast lands at
    // the declared point once the march covers it.
    #[test]
    fn splash_entity_contact_is_not_held_for_the_wall_behind_it() {
        // `configure_projectile_splash` flies 1 m per host tick.
        const WALL_X: f32 = 20.0;
        let mut fixture = HitIngestFixture::new(wall_at_x(WALL_X));
        let struck = fixture.spawn_splash_target(Vec3::new(5.0, 0.0, 0.0));
        let struck_net = fixture.allocator.stamp(struck);
        fixture.configure_projectile_splash(0.0);
        let shot = fixture.shot_mut();
        shot.range = 30.0;
        let fire_tick = shot.fire_tick;
        let mut pending = PendingHitDeclarations::new();
        assert!(pending.push_at(
            7,
            fixture.declaration(vec![wire::HitRecord {
                normal: [-1.0, 0.0, 0.0],
                target: struck_net.0,
                point: Vec3::new(4.9, 0.0, 0.0).to_array(),
                zone: None,
            }]),
            fire_tick,
        ));

        // One metre a tick: the march covers the declared point on its fifth step.
        for tick in fire_tick + 1..fire_tick + 5 {
            let intake = host_intake_at(&mut fixture, &mut pending, tick);
            assert!(intake.projectile_contacts.is_empty(), "tick {tick}");
        }
        let intake = host_intake_at(&mut fixture, &mut pending, fire_tick + 5);

        assert!(intake.hit_accepted);
        let [contact] = intake.projectile_contacts.as_slice() else {
            panic!("one projectile contact: {:?}", intake.projectile_contacts);
        };
        assert!(
            contact.distance(Vec3::new(4.9, 0.0, 0.0)) <= 1.0e-4,
            "detonates at the declared point on the entity: {contact}"
        );
    }

    // A direct projectile has no march: its declared endpoint is taken on the
    // tick after FIRE, however far the client's projectile flew.
    #[test]
    fn direct_projectile_declaration_is_ready_on_the_tick_after_fire() {
        let mut fixture = HitIngestFixture::new(CollisionWorld::new());
        fixture.configure_projectile_splash(0.0);
        let shot = fixture.shot_mut();
        shot.splash = None;
        let fire_tick = shot.fire_tick;
        let mut pending = PendingHitDeclarations::new();
        pending.push(
            7,
            fixture.declaration(vec![fixture.record(Vec3::new(9.0, 0.0, 0.0), None)]),
        );

        assert_eq!(
            pending
                .drain_ready(
                    &HostCommandQueues::new(),
                    &fixture.open_shots,
                    fire_tick + 1
                )
                .len(),
            1,
        );
    }

    #[test]
    fn local_hit_wire_conversion_declares_world_contacts_with_their_normals() {
        let target = EntityId::from_raw(1);
        let records = local_hits_to_wire_records(
            &[weapon::LocalHitRecord {
                normal: Vec3::X,
                target,
                point: Vec3::new(1.0, 2.0, 3.0),
                zone: None,
            }],
            &[weapon::WorldContact {
                point: Vec3::new(0.0, 0.0, -5.0),
                normal: Vec3::Z,
            }],
            |_| Some(NetworkId(77)),
        );
        assert_eq!(
            records,
            vec![
                wire::HitRecord {
                    target: 77,
                    point: [1.0, 2.0, 3.0],
                    zone: None,
                    normal: [1.0, 0.0, 0.0],
                },
                wire::HitRecord {
                    target: PRESENTATION_CONTACT_TARGET,
                    point: [0.0, 0.0, -5.0],
                    zone: None,
                    normal: [0.0, 0.0, 1.0],
                },
            ],
        );
    }

    fn movement_component_with_eye_height(eye_height: f32) -> PlayerMovementComponent {
        let mut descriptor = host_player_descriptor()
            .movement
            .expect("test player descriptor has movement");
        descriptor.capsule.eye_height = eye_height;
        PlayerMovementComponent::from_descriptor(&descriptor)
    }

    fn wall_at_x(x: f32) -> CollisionWorld {
        let points = vec![
            Vec3::new(x, -1.0, -1.0),
            Vec3::new(x, 1.0, -1.0),
            Vec3::new(x, 1.0, 1.0),
            Vec3::new(x, -1.0, 1.0),
        ];
        let triangles = vec![[0u32, 1, 2], [0, 2, 3]];
        CollisionWorld::from_triangles_for_test(points, triangles)
    }

    struct HitIngestFixture {
        registry: EntityRegistry,
        allocator: NetworkIdAllocator,
        owners: MovementOwners,
        open_shots: OpenAuthorizedShots,
        collision_world: CollisionWorld,
        hit_zone_store: crate::scripting_systems::hit_zones::HitZoneStore,
        /// Movers a splash march steps against, at `poses`.
        movers: Vec<crate::collision::moving::MoverCollider>,
        poses: crate::collision::test_movers::DoorPoses,
        /// The friendly-fire table declarations and marches read.
        factions: postretro_entities::FactionRegistry,
        pawn: EntityId,
        weapon: EntityId,
        target: EntityId,
        target_net: NetworkId,
        shot_id: ShotId,
    }

    impl HitIngestFixture {
        fn new(collision_world: CollisionWorld) -> Self {
            let mut registry = EntityRegistry::new();
            let pawn = registry.spawn(Transform {
                position: Vec3::ZERO,
                ..Transform::default()
            });
            registry
                .set_component(pawn, movement_component_with_eye_height(0.5))
                .unwrap();
            let weapon = registry.spawn(Transform::default());
            registry
                .set_component(weapon, test_weapon(10.0, 10.0))
                .unwrap();
            let target = registry.spawn(Transform {
                position: Vec3::new(4.0, 0.0, 0.0),
                ..Transform::default()
            });
            registry
                .set_component(
                    target,
                    HealthComponent {
                        max: 100.0,
                        current: 100.0,
                        hitbox: None,
                        death_handled: false,
                        pending_kill_credit: None,
                        zone_multipliers: Default::default(),
                        contributor_ledger: Default::default(),
                    },
                )
                .unwrap();

            let mut allocator = NetworkIdAllocator::new();
            let pawn_net = allocator.stamp(pawn);
            let target_net = allocator.stamp(target);
            let shot_id = ShotId::from_parts(
                (pawn_net).0,
                11,
                postretro_foundation::ActivationLane::Primary,
                0,
            );
            let mut owners = MovementOwners::new();
            owners.set(pawn, 7);
            set_active_inventory(&mut registry, pawn, weapon);
            let mut open_shots = OpenAuthorizedShots::new();
            open_shots.record(
                authorized_test_shot(shot_id, pawn, weapon, 99, 10.0, 10.0),
                7,
            );

            Self {
                registry,
                allocator,
                owners,
                open_shots,
                collision_world,
                hit_zone_store: crate::scripting_systems::hit_zones::HitZoneStore::new(),
                movers: Vec::new(),
                poses: Default::default(),
                factions: Default::default(),
                pawn,
                weapon,
                target,
                target_net,
                shot_id,
            }
        }

        fn declaration(&self, records: Vec<wire::HitRecord>) -> wire::HitDeclaration {
            wire::HitDeclaration {
                shot_id: crate::wire_convert::shot_id_to_wire(self.shot_id),
                records,
                client_tick: 0,
            }
        }

        fn record(&self, point: Vec3, zone: Option<&str>) -> wire::HitRecord {
            wire::HitRecord {
                normal: [0.0, 1.0, 0.0],
                target: self.target_net.0,
                point: point.to_array(),
                zone: zone.map(str::to_string),
            }
        }

        fn ingest_result(
            &mut self,
            client_id: u64,
            declaration: &wire::HitDeclaration,
        ) -> HitDeclarationResult {
            ingest_hit_declaration(
                HostHitIngestContext {
                    registry: &mut self.registry,
                    friendly_fire: LiveFriendlyFire::with_empty_overlay(&self.factions),
                    collision_world: &self.collision_world,
                    allocator: &self.allocator,
                    owners: &self.owners,
                    open_shots: &mut self.open_shots,
                },
                client_id,
                declaration,
                |_| {},
            )
        }

        fn ingest(&mut self, client_id: u64, declaration: &wire::HitDeclaration) -> bool {
            self.ingest_result(client_id, declaration).hit_accepted
        }

        fn mint_shot_from_live_weapon(&mut self) {
            let stats = self
                .registry
                .get_component::<WeaponComponent>(self.weapon)
                .expect("fixture weapon stays live")
                .effective();
            self.open_shots.retire(self.shot_id);
            self.open_shots.record(
                AuthorizedShot {
                    sounds: None,
                    action: None,
                    source_weapon: None,
                    knockback: stats.knockback,
                    shot_id: self.shot_id,
                    pawn: self.pawn,
                    pawn_life: 0,
                    pawn_faction: None,
                    weapon: self.weapon,
                    fire_tick: 99,
                    damage: stats.damage,
                    range: stats.range,
                    pellet_count: stats.pellet_count as usize,
                    credit_source: stats.credit_source.to_string(),
                    splash: None,
                    projectile_radius: None,
                    projectile_direction: None,
                    projectile_speed: None,
                    projectile_lifetime_seconds: None,
                    projectile_tick_seconds: None,
                    splash_on_path_tolerance: None,
                    is_projectile: false,
                    fire_origin: Vec3::ZERO,
                    facing_yaw: 0.0,
                    timeout_budget_ticks: MAX_OPEN_SHOT_AGE_TICKS,
                    melee: None,
                    damage_type: None,
                },
                7,
            );
        }

        fn set_live_pellet_count(&mut self, pellet_count: u32) {
            let mut weapon = self
                .registry
                .get_component::<WeaponComponent>(self.weapon)
                .expect("fixture weapon stays live")
                .clone();
            weapon.pellet_count = pellet_count;
            self.registry.set_component(self.weapon, weapon).unwrap();
        }

        fn target_health(&self) -> HealthComponent {
            self.registry
                .get_component::<HealthComponent>(self.target)
                .unwrap()
                .clone()
        }

        fn shot_mut(&mut self) -> &mut AuthorizedShot {
            &mut self
                .open_shots
                .shots
                .get_mut(&self.shot_id)
                .expect("fixture shot remains open")
                .shot
        }

        fn configure_projectile_splash(&mut self, radius: f32) {
            let shot = self.shot_mut();
            shot.is_projectile = true;
            shot.projectile_radius = Some(radius);
            shot.projectile_direction = Some(Vec3::X);
            shot.projectile_speed = Some(60.0);
            shot.projectile_lifetime_seconds = Some(10.0);
            shot.projectile_tick_seconds = Some(1.0 / 60.0);
            shot.fire_origin = Vec3::ZERO;
            shot.damage = 100.0;
            shot.splash = Some(SplashDescriptor {
                knockback: None,
                radius: 2.0,
                min_fraction: 0.0,
                self_damage: true,
            });
            shot.splash_on_path_tolerance = Some(radius + 0.25);
        }

        /// Open the march for the open splash shot as it now stands, as
        /// recording its FIRE does. A march already running is kept.
        fn arm_march(&mut self) {
            if self.open_shots.march(self.shot_id).is_some() {
                return;
            }
            if let Some(open) = self.open_shots.get(self.shot_id)
                && open.shot.is_projectile
                && open.shot.splash.is_some()
            {
                self.open_shots.record(open.shot, open.owner_client_id);
            }
        }

        /// One host tick of every open march, against the fixture's world and
        /// movers; what each release settled.
        fn march_tick(&mut self, tick: u32) -> Vec<crate::splash_march::Released> {
            let world = crate::collision::moving::CombinedCollisionWorld::new(
                &self.collision_world,
                &self.movers,
                &self.poses,
                crate::collision::MovingBody::Nobody,
            );
            crate::splash_march::step_and_release(
                &mut self.registry,
                LiveFriendlyFire::with_empty_overlay(&self.factions),
                &world,
                &self.hit_zone_store,
                0.0,
                &self.allocator,
                &mut self.open_shots,
                tick,
                &mut |_| {},
            )
        }

        /// Bind `declaration` and march the shot from the tick after FIRE
        /// until it releases; the release tick and what it settled.
        fn march_result(
            &mut self,
            client_id: u64,
            declaration: &wire::HitDeclaration,
        ) -> (u32, HitDeclarationResult) {
            self.arm_march();
            let (fire_tick, budget) = self
                .open_shots
                .march(self.shot_id)
                .map(|march| (march.shot.fire_tick, march.shot.timeout_budget_ticks))
                .expect("a splash shot marches");
            let bound = self.ingest_result(client_id, declaration);
            assert!(bound.deferred, "a splash declaration binds to its march");
            for tick in fire_tick + 1..=fire_tick + budget {
                if let Some(released) = self.march_tick(tick).pop() {
                    return (tick, released.result);
                }
            }
            panic!("the march releases within its reach");
        }

        fn spawn_splash_target(&mut self, position: Vec3) -> EntityId {
            let target = self.registry.spawn(Transform {
                position,
                ..Transform::default()
            });
            self.registry
                .set_component(
                    target,
                    HealthComponent {
                        max: 100.0,
                        current: 100.0,
                        hitbox: Some(Hitbox {
                            half_extents: Vec3::splat(0.1),
                            offset: Vec3::ZERO,
                        }),
                        death_handled: false,
                        pending_kill_credit: None,
                        zone_multipliers: Default::default(),
                        contributor_ledger: Default::default(),
                    },
                )
                .expect("splash target health attaches");
            target
        }
    }

    #[test]
    fn open_authorized_shots_store_records_and_retires_by_shot_id() {
        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        let weapon = registry.spawn(Transform::default());
        let shot_id = ShotId::from_parts(
            (NetworkId(0xABCD_EF01)).0,
            0x1234_5678,
            postretro_foundation::ActivationLane::Primary,
            0,
        );
        assert_eq!(shot_id.pawn, 0xABCD_EF01);

        let mut shots = OpenAuthorizedShots::new();
        shots.record(
            authorized_test_shot(shot_id, pawn, weapon, 99, 10.0, 10.0),
            7,
        );

        let open = shots.get(shot_id).expect("shot should be open");
        assert_eq!(open.owner_client_id, 7);
        assert_eq!(open.shot.pawn, pawn);
        assert_eq!(open.shot.weapon, weapon);
        assert_eq!(open.shot.damage, 10.0);
        assert_eq!(open.shot.range, 10.0);
        assert_eq!(open.shot.pellet_count, 1);
        assert_eq!(open.shot.fire_tick, 99);
        assert_eq!(shots.len(), 1);
        assert_eq!(shots.retire(shot_id), Some(open));
        assert!(shots.get(shot_id).is_none());
        assert_eq!(shots.len(), 0);
    }

    #[test]
    fn activation_pending_overflow_preserves_owned_fire_acceptance_and_refuses_only_hit() {
        let pawn = EntityId::from_raw(4);
        let weapon = EntityId::from_raw(9);
        let mut shots = OpenAuthorizedShots::new();
        let mut pending = PendingHitDeclarations::new();
        let make = |start_tick| wire::HitDeclaration {
            shot_id: wire::WireShotId {
                pawn: 4,
                start_tick,
                lane: 1,
                ordinal: 0,
            },
            records: Vec::new(),
            client_tick: 0,
        };
        for tick in 0..64 {
            assert!(pending.push_at(7, make(tick), 100));
        }
        let shot_id = ShotId::from_parts(4, 64, postretro_foundation::ActivationLane::Secondary, 0);
        shots.record(
            authorized_test_shot(shot_id, pawn, weapon, 99, 10.0, 10.0),
            7,
        );
        let ledger = activation_ledger::HostActivationLedger::default();
        // Another owner cannot consume the authorized shot.
        assert!(
            shots
                .refuse_overflowed_hit(&ledger, 8, shot_id, 100)
                .is_none(),
            "another owner's undecided FIRE receives only HIT refusal"
        );
        assert_eq!(shots.len(), 1);
        assert!(!pending.push_at(7, make(64), 100));
        let verdict = shots
            .refuse_overflowed_hit(&ledger, 7, shot_id, 100)
            .unwrap();
        assert!(
            verdict.accept,
            "overflow cannot roll back already debited FIRE"
        );
        assert!(!verdict.hit_accepted);
        assert_eq!(verdict.shot_id, make(64).shot_id);
        assert_eq!(
            shots.len(),
            0,
            "refused HIT consumes its owned authorization"
        );
        assert_eq!(pending.len(), 64);
    }

    #[test]
    fn activation_pending_overflow_does_not_reject_undecided_future_fire() {
        let mut ledger = activation_ledger::HostActivationLedger::default();
        let shot_id = ShotId::from_parts(4, 64, postretro_foundation::ActivationLane::Secondary, 0);
        let program = postretro_foundation::ActivationProgram::new(
            vec![postretro_foundation::ActivationStep::Shot],
            None,
            18,
        )
        .unwrap();
        assert!(ledger.accept(
            7,
            shot_id.activation(),
            EntityId::from_raw(9),
            &program,
            100
        ));
        assert!(
            OpenAuthorizedShots::new()
                .refuse_overflowed_hit(&ledger, 7, shot_id, 100)
                .is_none()
        );
        assert_eq!(
            ledger.status(7, shot_id, 100),
            activation_ledger::OrdinalStatus::Pending { deadline: 220 }
        );
    }

    fn hit_refusal_link() -> (NetServer, NetClient) {
        let server_socket = std::net::UdpSocket::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = server_socket.local_addr().unwrap();
        let mut server =
            NetServer::new(server_socket, address, 2, Duration::from_secs(1), None).unwrap();
        let client_socket = std::net::UdpSocket::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        let mut client = NetClient::new(
            client_socket,
            address,
            7,
            Duration::from_secs(1),
            None,
            None,
        )
        .unwrap();
        server.add_relay_connection(7, None);
        client.set_connected();
        (server, client)
    }

    fn settled_hit_without_open_shot(expired: bool, fire_accepted: bool) {
        use postretro_foundation::{ActivationProgram, ActivationStep};

        let mut fixture = HitIngestFixture::new(CollisionWorld::new());
        let mut queues = HostCommandQueues::new();
        let program = ActivationProgram::new(
            vec![
                ActivationStep::Shot,
                ActivationStep::Wait { ticks: 600 },
                ActivationStep::Shot,
            ],
            None,
            18,
        )
        .unwrap();
        assert!(queues.activations.accept(
            7,
            fixture.shot_id.activation(),
            fixture.weapon,
            &program,
            99,
        ));
        queues
            .activations
            .settle_shot(7, fixture.shot_id, fire_accepted);
        let declaration = fixture.declaration(vec![fixture.record(Vec3::new(4.0, 0.5, 0.0), None)]);
        let tick = if expired {
            let open = fixture.open_shots.get(fixture.shot_id).unwrap();
            open.shot.fire_tick + open.shot.timeout_budget_ticks + 1
        } else {
            queues
                .activations
                .terminal(7, fixture.shot_id.activation(), 99);
            if fire_accepted {
                let first = fixture.ingest_result(7, &declaration);
                assert!(first.fire_accepted);
                assert!(first.hit_accepted);
            } else {
                fixture.open_shots.retire(fixture.shot_id);
            }
            100
        };
        assert_eq!(
            queues.activations.status(7, fixture.shot_id, tick),
            if fire_accepted {
                activation_ledger::OrdinalStatus::Authorized
            } else {
                activation_ledger::OrdinalStatus::Rejected
            }
        );
        let health_before = fixture.target_health().current;
        let mut pending = PendingHitDeclarations::new();
        assert!(pending.push_at(7, declaration, tick));
        let ready =
            host_take_ready_hit_declarations(&queues, &mut fixture.open_shots, &mut pending, tick);
        assert_eq!(ready.len(), 1);
        assert!(!ready[0].undecided_expiry);
        assert_eq!(ready[0].fire_authorized, fire_accepted);
        assert!(fixture.open_shots.get(fixture.shot_id).is_none());
        let (mut server, mut client) = hit_refusal_link();
        assert!(!host_ingest_ready_hit_declarations(
            &mut server,
            &mut fixture.registry,
            postretro_entities::LiveFriendlyFire::engine_defaults(),
            &still(&fixture.collision_world),
            &fixture.allocator,
            &fixture.owners,
            &mut fixture.open_shots,
            ready,
            tick,
            |_| panic!("a retired HIT cannot apply damage again"),
            |_, _, _| panic!("a retired HIT cannot dispatch projectile contact"),
            |_| panic!("a retired HIT cannot dispatch impact presentation"),
        ));
        for packet in server.packets_to_send(7) {
            client.process_packet(&packet);
        }
        assert_eq!(
            client_drive_time_sync(&mut client, &mut ClientTimeSync::new(), tick),
            vec![ClientShotFact::Verdict(wire::ShotVerdict {
                shot_id: wire_convert::shot_id_to_wire(fixture.shot_id),
                accept: fire_accepted,
                hit_accepted: false,
            })]
        );
        assert!((fixture.target_health().current - health_before).abs() < EPSILON);
        assert_eq!(pending.len(), 0);
        assert_eq!(fixture.open_shots.len(), 0);
    }

    // Regression: a duplicate HIT fabricated FIRE denial after consuming its open shot.
    #[test]
    fn activation_consumed_hit_preserves_authorized_fire_verdict() {
        settled_hit_without_open_shot(false, true);
    }

    // Regression: open-shot budget expiry fabricated denial of an authorized live ordinal.
    #[test]
    fn activation_expired_open_hit_preserves_authorized_fire_verdict() {
        settled_hit_without_open_shot(true, true);
    }

    #[test]
    fn activation_rejected_hit_keeps_authoritative_fire_denial() {
        settled_hit_without_open_shot(false, false);
    }

    fn overflowed_activation_hit(ordinal: u8) {
        use postretro_foundation::{ActivationInput, ActivationLane};
        use weapon::execution::{ActivationCommand, advance_weapon_activation};

        let mut fixture = HitIngestFixture::new(CollisionWorld::new());
        fixture.open_shots.retire(fixture.shot_id);
        fixture.shot_id.ordinal = ordinal;
        let descriptor: WeaponDescriptor = serde_json::from_value(serde_json::json!({
            "damage": 10, "range": 100, "resolution": "hitscan",
            "primary": { "trigger": "press", "recoveryMs": 300, "steps": [
                { "kind": "shot" }, { "kind": "wait", "durationMs": 16 },
                { "kind": "shot" }
            ] },
            "ammo": { "resource": { "kind": "resource", "name": "rounds" }, "magazine": 4, "reserve": 0 }
        }))
        .unwrap();
        let mut component = WeaponComponent::from_descriptor(&descriptor.validate().unwrap());
        let mut queues = HostCommandQueues::new();
        let token = fixture.shot_id.activation().token;
        let start = wire::InputCommand {
            quick_button: postretro_net::wire::WireFireButtonState {
                pressed: false,
                active: false,
            },
            teleport_yaw_stamp: 0.0,
            client_tick: token.start_tick,
            movement: wire::WireMovementInput {
                assist_held: false,
                wish_dir: [0.0, 0.0],
                jump_pressed: false,
                dash_pressed: false,
                running: false,
                crouch_intent: false,
                facing_yaw: 0.0,
                use_pressed: false,
                drop_pressed: false,
                trade_pressed: false,
                aim_pitch: 0.0,
                firing_slot: 0,
            },
            fire_button: wire::WireFireButtonState {
                pressed: false,
                active: false,
            },
            secondary_button: wire::WireFireButtonState {
                pressed: false,
                active: false,
            },
            activation: wire::WireActivationInput {
                initiation: Some(wire::WireActivationToken {
                    start_tick: token.start_tick,
                    lane: token.lane as u8,
                }),
                ..Default::default()
            },
            reload: false,
        };
        assert!(queues.ingest(7, &start));
        let follow = wire::InputCommand {
            teleport_yaw_stamp: 0.0,
            client_tick: token.start_tick.wrapping_add(1),
            activation: wire::WireActivationInput::default(),
            ..start
        };
        assert!(queues.ingest(7, &follow));
        let resolved = queues.resolve_tick(7).unwrap();
        assert_eq!(resolved.source, ResolutionSource::Real);
        assert_eq!(resolved.command.activation.initiation, Some(token));
        let activation_command = |tick, input| ActivationCommand {
            quick: Default::default(),
            tick,
            pawn: fixture.shot_id.pawn,
            real_command: true,
            input,
            controller_starts: false,
            primary: weapon::FireButtonState {
                pressed: false,
                active: false,
            },
            secondary: weapon::FireButtonState {
                pressed: false,
                active: false,
            },
        };
        let mut first = None;
        if ordinal == 1 {
            let advance = advance_weapon_activation(
                &mut component,
                activation_command(100, resolved.command.activation),
                16.0,
                false,
                true,
            );
            assert!(queues.activations.accept(
                7,
                fixture.shot_id.activation(),
                fixture.weapon,
                &advance.program.as_ref().unwrap().timing,
                100,
            ));
            queues
                .activations
                .settle_shot(7, advance.attempted.unwrap(), true);
            first = Some(advance);
            assert_eq!(component.magazine, 3);
            assert!(matches!(
                queues.activations.status(7, fixture.shot_id, 100),
                activation_ledger::OrdinalStatus::Pending { .. }
            ));
        } else {
            assert_eq!(
                queues.activations.status(7, fixture.shot_id, 100),
                activation_ledger::OrdinalStatus::Unknown
            );
        }
        let mut pending = PendingHitDeclarations::new();
        for tick in 1000..1064 {
            assert!(pending.push_at(
                7,
                wire::HitDeclaration {
                    shot_id: wire::WireShotId {
                        pawn: fixture.shot_id.pawn,
                        start_tick: tick,
                        lane: ActivationLane::Primary as u8,
                        ordinal: 0,
                    },
                    records: Vec::new(),
                    client_tick: 0,
                },
                100
            ));
        }
        let declaration = fixture.declaration(vec![fixture.record(Vec3::new(4.0, 0.5, 0.0), None)]);
        let (mut server, mut client) = hit_refusal_link();
        host_handle_client_message_inner(
            &mut server,
            &mut ServerReplication::new(),
            &mut state_slots::HostStateReplication::new(),
            &mut queues,
            &MovementOwners::new(),
            &mut pending,
            &mut fixture.open_shots,
            7,
            100,
            0,
            wire::ClientMessage::HitDeclaration(declaration),
        );
        for packet in server.packets_to_send(7) {
            client.process_packet(&packet);
        }
        let facts = client_drive_time_sync(&mut client, &mut ClientTimeSync::new(), 100);
        assert_eq!(facts, vec![ClientShotFact::HitRefused(fixture.shot_id)]);
        assert_eq!(pending.len(), 64);
        let resolution = weapon::ClientFireResolution {
            client_tick: token.start_tick,
            hits: Vec::new(),
            world_contacts: Vec::new(),
            fluid_splashes: Vec::new(),
            projectile_launch: None,
        };
        let mut predicted = weapon::ClientPredictedShots::new();
        predicted.predict(
            fixture.shot_id,
            fixture.weapon,
            &resolution,
            0.0,
            300.0,
            weapon::ClientPullPresentation::Fire,
        );
        assert!(predicted.refuse_hit(fixture.shot_id).is_some());
        assert!(
            predicted.refuse_hit(fixture.shot_id).is_none(),
            "HIT refusal retires its record once"
        );
        let tick = if ordinal == 0 { 100 } else { 101 };
        let advance = advance_weapon_activation(
            &mut component,
            activation_command(
                tick,
                if ordinal == 0 {
                    resolved.command.activation
                } else {
                    ActivationInput::default()
                },
            ),
            16.0,
            false,
            true,
        );
        if first.is_none() {
            assert!(queues.activations.accept(
                7,
                fixture.shot_id.activation(),
                fixture.weapon,
                &advance.program.as_ref().unwrap().timing,
                tick
            ));
        }
        assert_eq!(advance.shot.as_ref().unwrap().shot_id, fixture.shot_id);
        queues.activations.settle_shot(7, fixture.shot_id, true);
        assert_eq!(component.magazine, if ordinal == 0 { 3 } else { 2 });
        assert_eq!(
            queues.activations.status(7, fixture.shot_id, tick),
            activation_ledger::OrdinalStatus::Authorized
        );
        fixture.open_shots.record(
            authorized_test_shot(
                fixture.shot_id,
                fixture.pawn,
                fixture.weapon,
                tick,
                10.0,
                100.0,
            ),
            7,
        );
        assert!(
            pending
                .drain_ready(&queues, &fixture.open_shots, tick)
                .is_empty(),
            "the discarded HIT cannot apply when FIRE later authorizes"
        );
        assert!(
            advance_weapon_activation(
                &mut component,
                activation_command(tick, ActivationInput::default()),
                16.0,
                false,
                true
            )
            .shot
            .is_none()
        );
        assert_eq!(
            component.magazine,
            if ordinal == 0 { 3 } else { 2 },
            "duplicate tick never debits twice"
        );
        assert!((fixture.target_health().current - 100.0).abs() < EPSILON);
    }

    // Regression: overflow rejected FIRE before its queued real initiation was admitted.
    #[test]
    fn activation_hit_refusal_unknown_queued_start_preserves_fire_and_retires_client_record() {
        overflowed_activation_hit(0);
    }

    // Regression: overflowed future HIT never settled if its later FIRE authorized.
    #[test]
    fn activation_hit_refusal_pending_ordinal_preserves_fire_and_retires_client_record() {
        overflowed_activation_hit(1);
    }

    // Regression: early HIT expiry denied FIRE while its sparse queued start remained eligible.
    #[test]
    fn activation_unknown_hit_expiry_preserves_queued_fire_authority() {
        use postretro_foundation::{ActivationInput, ActivationLane};
        use weapon::execution::{ActivationCommand, advance_weapon_activation};

        let mut fixture = HitIngestFixture::new(CollisionWorld::new());
        fixture.open_shots.retire(fixture.shot_id);
        fixture.shot_id.start_tick = 1000;
        let token = fixture.shot_id.activation().token;
        let command = |client_tick, initiation: Option<postretro_foundation::ActivationToken>| {
            wire::InputCommand {
                quick_button: postretro_net::wire::WireFireButtonState {
                    pressed: false,
                    active: false,
                },
                teleport_yaw_stamp: 0.0,
                client_tick,
                movement: wire::WireMovementInput {
                    assist_held: false,
                    wish_dir: [0.0, 0.0],
                    jump_pressed: false,
                    dash_pressed: false,
                    running: false,
                    crouch_intent: false,
                    facing_yaw: 0.0,
                    use_pressed: false,
                    drop_pressed: false,
                    trade_pressed: false,
                    aim_pitch: 0.0,
                    firing_slot: 0,
                },
                fire_button: wire::WireFireButtonState {
                    pressed: false,
                    active: false,
                },
                secondary_button: wire::WireFireButtonState {
                    pressed: false,
                    active: false,
                },
                activation: wire::WireActivationInput {
                    initiation: initiation.map(|token| wire::WireActivationToken {
                        start_tick: token.start_tick,
                        lane: token.lane as u8,
                    }),
                    ..Default::default()
                },
                reload: false,
            }
        };
        let mut queues = HostCommandQueues::new();
        for tick in 0..=1 {
            assert!(queues.ingest(7, &command(tick, None)));
        }
        for tick in 0..=1 {
            let resolved = queues.resolve_tick(7).unwrap();
            assert_eq!(resolved.source, ResolutionSource::Real);
            assert_eq!(resolved.client_tick, tick);
        }
        assert!(queues.ingest(7, &command(1000, Some(token))));
        assert!(queues.ingest(7, &command(1001, None)));

        let declaration = fixture.declaration(vec![fixture.record(Vec3::new(4.0, 0.5, 0.0), None)]);
        let mut pending = PendingHitDeclarations::new();
        let (mut server, mut client) = hit_refusal_link();
        host_handle_client_message_inner(
            &mut server,
            &mut ServerReplication::new(),
            &mut state_slots::HostStateReplication::new(),
            &mut queues,
            &MovementOwners::new(),
            &mut pending,
            &mut fixture.open_shots,
            7,
            100,
            0,
            wire::ClientMessage::HitDeclaration(declaration.clone()),
        );
        let mut ready = Vec::new();
        for tick in 101..=220 {
            if tick == 219 {
                assert!(pending.push_at(7, declaration.clone(), tick));
            }
            ready = host_take_ready_hit_declarations(
                &queues,
                &mut fixture.open_shots,
                &mut pending,
                tick,
            );
            assert_eq!(ready.len(), usize::from(tick == 220));
            let resolved = queues.resolve_tick(7).unwrap();
            assert_eq!(resolved.client_tick, tick - 99);
            assert_ne!(resolved.source, ResolutionSource::Real);
            assert!(resolved.command.activation.initiation.is_none());
        }
        assert_eq!(queues.resolved_cursor(7), Some(121));
        assert_eq!(pending.len(), 0);
        assert_eq!(
            queues.activations.status(7, fixture.shot_id, 220),
            activation_ledger::OrdinalStatus::Unknown
        );
        assert!(
            queues
                .activations
                .can_accept(7, fixture.shot_id.activation(), 220)
        );
        assert!(!host_ingest_ready_hit_declarations(
            &mut server,
            &mut fixture.registry,
            postretro_entities::LiveFriendlyFire::engine_defaults(),
            &still(&fixture.collision_world),
            &fixture.allocator,
            &fixture.owners,
            &mut fixture.open_shots,
            ready,
            220,
            |_| panic!("expired undecided HIT cannot dispatch damage"),
            |_, _, _| panic!("expired undecided HIT cannot dispatch projectile contact"),
            |_| panic!("expired undecided HIT cannot dispatch impact presentation"),
        ));
        for packet in server.packets_to_send(7) {
            client.process_packet(&packet);
        }
        let facts = client_drive_time_sync(&mut client, &mut ClientTimeSync::new(), 220);
        assert_eq!(facts, vec![ClientShotFact::HitRefused(fixture.shot_id)]);
        let mut predicted = weapon::ClientPredictedShots::new();
        predicted.predict(
            fixture.shot_id,
            fixture.weapon,
            &weapon::ClientFireResolution {
                client_tick: 1000,
                hits: Vec::new(),
                world_contacts: Vec::new(),
                fluid_splashes: Vec::new(),
                projectile_launch: None,
            },
            0.0,
            300.0,
            weapon::ClientPullPresentation::Fire,
        );
        let ClientShotFact::HitRefused(refused) = facts[0] else {
            panic!("expiry must not fabricate a FIRE verdict")
        };
        assert!(predicted.refuse_hit(refused).is_some());
        assert!(predicted.refuse_hit(refused).is_none());

        // Continue resolving the actual sparse queue; its depth never triggers trim.
        for client_tick in 122..1000 {
            let resolved = queues.resolve_tick(7).unwrap();
            assert_eq!(resolved.client_tick, client_tick);
            assert_eq!(resolved.source, ResolutionSource::Neutral);
            assert!(resolved.command.activation.initiation.is_none());
        }
        let resolved = queues.resolve_tick(7).unwrap();
        assert_eq!(resolved.client_tick, 1000);
        assert_eq!(resolved.source, ResolutionSource::Real);
        assert_eq!(resolved.command.activation.initiation, Some(token));
        let descriptor: WeaponDescriptor = serde_json::from_value(serde_json::json!({
            "damage": 10, "range": 100, "resolution": "hitscan",
            "primary": { "trigger": "press", "recoveryMs": 300,
                "steps": [{ "kind": "shot" }] },
            "ammo": { "resource": { "kind": "resource", "name": "rounds" }, "magazine": 4, "reserve": 0 }
        }))
        .unwrap();
        let mut component = WeaponComponent::from_descriptor(&descriptor.validate().unwrap());
        let activation_command = |input| ActivationCommand {
            quick: Default::default(),
            tick: 1099,
            pawn: fixture.shot_id.pawn,
            real_command: true,
            input,
            controller_starts: false,
            primary: weapon::FireButtonState {
                pressed: false,
                active: false,
            },
            secondary: weapon::FireButtonState {
                pressed: false,
                active: false,
            },
        };
        assert_eq!(token.lane, ActivationLane::Primary);
        assert!(
            queues
                .activations
                .can_accept(7, fixture.shot_id.activation(), 1099)
        );
        let advance = advance_weapon_activation(
            &mut component,
            activation_command(resolved.command.activation),
            16.0,
            false,
            true,
        );
        assert!(queues.activations.accept(
            7,
            fixture.shot_id.activation(),
            fixture.weapon,
            &advance.program.as_ref().unwrap().timing,
            1099,
        ));
        assert_eq!(advance.shot.as_ref().unwrap().shot_id, fixture.shot_id);
        queues.activations.settle_shot(7, fixture.shot_id, true);
        fixture.open_shots.record(
            authorized_test_shot(
                fixture.shot_id,
                fixture.pawn,
                fixture.weapon,
                1099,
                10.0,
                100.0,
            ),
            7,
        );
        assert_eq!(component.magazine, 3);
        assert!(
            host_take_ready_hit_declarations(&queues, &mut fixture.open_shots, &mut pending, 1099,)
                .is_empty()
        );
        assert!(
            advance_weapon_activation(
                &mut component,
                activation_command(ActivationInput::default()),
                16.0,
                false,
                true,
            )
            .shot
            .is_none()
        );
        assert_eq!(component.magazine, 3, "duplicate tick cannot debit twice");
        assert_eq!(
            queues.activations.status(7, fixture.shot_id, 1099),
            activation_ledger::OrdinalStatus::Authorized
        );
        assert_eq!(fixture.open_shots.len(), 1);
        assert!((fixture.target_health().current - 100.0).abs() < EPSILON);
    }

    #[test]
    fn activation_hit_refusal_decoder_filters_invalid_ids_and_drains_each_frame() {
        let (mut server, mut client) = hit_refusal_link();
        let valid = wire::WireShotId {
            pawn: 4,
            start_tick: u32::MAX,
            lane: 1,
            ordinal: 15,
        };
        for shot_id in [
            wire::WireShotId {
                lane: wire::MAX_ACTIVATION_LANE + 1,
                ..valid
            },
            wire::WireShotId {
                ordinal: 16,
                ..valid
            },
            valid,
        ] {
            server.send_input(7, wire::encode(&wire::ServerMessage::HitRefused(shot_id)));
        }
        for packet in server.packets_to_send(7) {
            client.process_packet(&packet);
        }
        let mut time_sync = ClientTimeSync::new();
        assert_eq!(
            client_drive_time_sync(&mut client, &mut time_sync, 100),
            vec![ClientShotFact::HitRefused(wire_convert::shot_id_from_wire(
                valid
            ))]
        );
        assert!(client_drive_time_sync(&mut client, &mut time_sync, 100).is_empty());
    }

    #[test]
    fn open_authorized_shots_prune_stale_and_remove_client_or_pawn_state() {
        let mut registry = EntityRegistry::new();
        let pawn_a = registry.spawn(Transform::default());
        let pawn_b = registry.spawn(Transform::default());
        let weapon = registry.spawn(Transform::default());
        let stale = ShotId::from_parts(
            (NetworkId(10)).0,
            19,
            postretro_foundation::ActivationLane::Primary,
            0,
        );
        let newest_retained = ShotId::from_parts(
            (NetworkId(10)).0,
            20,
            postretro_foundation::ActivationLane::Primary,
            0,
        );
        let other_client = ShotId::from_parts(
            (NetworkId(11)).0,
            21,
            postretro_foundation::ActivationLane::Primary,
            0,
        );
        let mut shots = OpenAuthorizedShots::new();
        shots.record(
            authorized_test_shot(stale, pawn_a, weapon, 19, 10.0, 10.0),
            7,
        );
        shots.record(
            authorized_test_shot(newest_retained, pawn_a, weapon, 20, 10.0, 10.0),
            7,
        );
        shots.record(
            authorized_test_shot(other_client, pawn_b, weapon, 200, 10.0, 10.0),
            8,
        );

        shots.prune_stale(&HostCommandQueues::new(), 200);
        assert!(shots.get(stale).is_none());
        assert!(shots.get(newest_retained).is_some());
        assert!(shots.get(other_client).is_some());

        shots.remove_pawn(pawn_a);
        assert!(shots.get(newest_retained).is_none());
        assert!(shots.get(other_client).is_some());

        shots.remove_client(8);
        assert_eq!(shots.len(), 0);
    }

    #[test]
    fn projectile_open_shot_timeout_covers_travel_and_generous_rtt_margin() {
        assert_eq!(
            projectile_timeout_budget_ticks(128.0, 80.0, 4.0, 1.0 / 60.0),
            216,
            "1.6 seconds of flight plus the two-second margin exceeds the hitscan floor"
        );
        assert_eq!(
            projectile_timeout_budget_ticks(64.0, 80.0, 4.0, 1.0 / 60.0),
            MAX_OPEN_SHOT_AGE_TICKS,
            "the existing 180-tick floor remains the hitscan and fast-projectile minimum"
        );
    }

    #[test]
    fn projectile_open_shot_timeout_saturates_finite_f32_extremes() {
        // Regression: f32 division overflowed to infinity and selected the
        // short hitscan fallback, false-rejecting a still-live projectile.
        assert_eq!(
            projectile_timeout_budget_ticks(
                f32::MAX,
                f32::MIN_POSITIVE,
                f32::MAX,
                f32::MIN_POSITIVE,
            ),
            u32::MAX / 2,
        );
    }

    #[test]
    fn projectile_open_shot_prune_uses_its_flight_budget_and_keeps_the_store_bounded() {
        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        let weapon = registry.spawn(Transform::default());
        let kept_id = ShotId::from_parts(
            (NetworkId(12)).0,
            10,
            postretro_foundation::ActivationLane::Primary,
            0,
        );
        let expired_id = ShotId::from_parts(
            (NetworkId(12)).0,
            11,
            postretro_foundation::ActivationLane::Primary,
            0,
        );
        let timeout = projectile_timeout_budget_ticks(128.0, 80.0, 4.0, 1.0 / 60.0);
        let mut kept = authorized_test_shot(kept_id, pawn, weapon, 10, 10.0, 128.0);
        kept.is_projectile = true;
        kept.timeout_budget_ticks = timeout;
        let mut expired = authorized_test_shot(expired_id, pawn, weapon, 11, 10.0, 128.0);
        expired.is_projectile = true;
        expired.timeout_budget_ticks = timeout;
        let mut shots = OpenAuthorizedShots::new();
        shots.record(kept, 7);
        shots.record(expired, 7);

        shots.prune_stale(&HostCommandQueues::new(), 10 + timeout);
        assert!(
            shots.get(kept_id).is_some(),
            "the budget is inclusive at its final tick"
        );
        assert!(shots.get(expired_id).is_some());

        shots.prune_stale(&HostCommandQueues::new(), 11 + timeout);
        assert!(shots.get(kept_id).is_none());
        assert!(
            shots.get(expired_id).is_some(),
            "the later shot retains its own budget"
        );
        shots.prune_stale(&HostCommandQueues::new(), 12 + timeout);
        assert_eq!(
            shots.len(),
            0,
            "unreported projectiles cannot accumulate indefinitely"
        );
    }

    #[test]
    fn pending_hit_declarations_are_bounded_per_client_and_cleanable() {
        let mut pending = PendingHitDeclarations::new();
        for tick in 0..=MAX_PENDING_HIT_DECLARATIONS_PER_CLIENT {
            pending.push(
                7,
                wire::HitDeclaration {
                    shot_id: crate::wire_convert::shot_id_to_wire(ShotId::from_parts(
                        (NetworkId(4)).0,
                        tick as u32,
                        postretro_foundation::ActivationLane::Primary,
                        0,
                    )),
                    records: Vec::new(),
                    client_tick: 0,
                },
            );
        }
        pending.push(
            8,
            wire::HitDeclaration {
                shot_id: crate::wire_convert::shot_id_to_wire(ShotId::from_parts(
                    (NetworkId(5)).0,
                    1,
                    postretro_foundation::ActivationLane::Primary,
                    0,
                )),
                records: Vec::new(),
                client_tick: 0,
            },
        );

        assert_eq!(pending.len(), MAX_PENDING_HIT_DECLARATIONS_PER_CLIENT + 1);
        assert_eq!(
            pending
                .declarations
                .iter()
                .filter(|declaration| declaration.client_id == 7)
                .count(),
            MAX_PENDING_HIT_DECLARATIONS_PER_CLIENT
        );
        assert!(
            pending
                .declarations
                .iter()
                .all(|declaration| declaration.declaration.shot_id
                    != crate::wire_convert::shot_id_to_wire(ShotId::from_parts(
                        (NetworkId(4)).0,
                        MAX_PENDING_HIT_DECLARATIONS_PER_CLIENT as u32,
                        postretro_foundation::ActivationLane::Primary,
                        0
                    ))),
            "the newest declaration for the overflowing client is rejected"
        );

        let mut allocator = NetworkIdAllocator::new();
        let pawn = EntityId::from_raw(99);
        allocator.stamp(pawn);
        pending.push(
            9,
            wire::HitDeclaration {
                shot_id: crate::wire_convert::shot_id_to_wire(ShotId::from_parts(
                    (NetworkId(0)).0,
                    777,
                    postretro_foundation::ActivationLane::Primary,
                    0,
                )),
                records: Vec::new(),
                client_tick: 0,
            },
        );
        pending.remove_pawn_shots(&allocator, pawn);
        assert!(
            pending
                .declarations
                .iter()
                .all(|declaration| declaration.declaration.shot_id
                    != crate::wire_convert::shot_id_to_wire(ShotId::from_parts(
                        (NetworkId(0)).0,
                        777,
                        postretro_foundation::ActivationLane::Primary,
                        0
                    )))
        );
        pending.remove_client(7);
        assert!(
            pending
                .declarations
                .iter()
                .all(|declaration| declaration.client_id != 7)
        );
    }

    #[test]
    fn pending_hit_declaration_succeeds_after_same_frame_fire_authorization_opens_shot() {
        let mut fixture = HitIngestFixture::new(CollisionWorld::new());
        let declaration = fixture.declaration(vec![fixture.record(Vec3::new(4.0, 0.5, 0.0), None)]);
        fixture.open_shots.retire(fixture.shot_id);
        let mut pending = PendingHitDeclarations::new();
        pending.push(7, declaration.clone());

        assert!(
            host_take_ready_hit_declarations(
                &HostCommandQueues::new(),
                &mut fixture.open_shots,
                &mut pending,
                100,
            )
            .is_empty(),
            "before FIRE authorization the declaration remains queued"
        );
        fixture.open_shots.record(
            authorized_test_shot(
                fixture.shot_id,
                fixture.pawn,
                fixture.weapon,
                100,
                10.0,
                10.0,
            ),
            7,
        );
        let ready = host_take_ready_hit_declarations(
            &HostCommandQueues::new(),
            &mut fixture.open_shots,
            &mut pending,
            100,
        );
        assert_eq!(ready.len(), 1);
        assert_eq!(ready[0].client_id, 7);

        let result = fixture.ingest_result(ready[0].client_id, &ready[0].declaration);
        assert!(result.fire_accepted);
        assert!(result.hit_accepted);
        assert_eq!(fixture.target_health().current, 90.0);
    }

    #[test]
    fn pending_projectile_declaration_waits_until_after_its_fire_tick() {
        // Regression: FIRE authorization and declaration drain shared one host
        // tick, allowing an impossible zero-flight-time projectile impact.
        let mut fixture = HitIngestFixture::new(CollisionWorld::new());
        fixture.open_shots.retire(fixture.shot_id);
        let mut shot = authorized_test_shot(
            fixture.shot_id,
            fixture.pawn,
            fixture.weapon,
            100,
            10.0,
            10.0,
        );
        shot.is_projectile = true;
        fixture.open_shots.record(shot, 7);
        let mut pending = PendingHitDeclarations::new();
        pending.push(7, fixture.declaration(Vec::new()));

        assert!(
            pending
                .drain_ready(&HostCommandQueues::new(), &fixture.open_shots, 100)
                .is_empty(),
            "a projectile declaration cannot resolve on its authorization tick"
        );
        assert_eq!(pending.len(), 1);
        assert_eq!(
            pending
                .drain_ready(&HostCommandQueues::new(), &fixture.open_shots, 101)
                .len(),
            1,
            "the same declaration becomes eligible on the next host tick"
        );
    }

    #[test]
    fn hit_declaration_without_open_shot_rejects_without_damage() {
        let mut fixture = HitIngestFixture::new(CollisionWorld::new());
        fixture.open_shots.retire(fixture.shot_id);
        let declaration = fixture.declaration(vec![fixture.record(Vec3::new(4.0, 0.5, 0.0), None)]);

        assert_eq!(
            fixture.ingest_result(7, &declaration),
            HitDeclarationResult::default()
        );
        assert_eq!(fixture.target_health().current, 100.0);
    }

    #[test]
    fn hit_declaration_consumes_authorized_shot_once_and_credits_attacker() {
        let mut fixture = HitIngestFixture::new(CollisionWorld::new());
        let declaration = fixture.declaration(vec![fixture.record(Vec3::new(4.0, 0.5, 0.0), None)]);

        let result = fixture.ingest_result(7, &declaration);
        assert!(result.fire_accepted);
        assert!(result.hit_accepted);
        assert_eq!(fixture.target_health().current, 90.0);
        assert_eq!(
            fixture.ingest_result(7, &declaration),
            HitDeclarationResult::default()
        );
        let health = fixture.target_health();
        assert_eq!(health.current, 90.0);
        let entry = health.contributor_ledger.entries().first().unwrap();
        assert_eq!(entry.last_attacker, Some(fixture.pawn));
        assert_eq!(entry.last_weapon, Some(fixture.weapon));
    }

    #[test]
    fn empty_projectile_declaration_retires_the_authorized_shot_without_damage() {
        let mut fixture = HitIngestFixture::new(CollisionWorld::new());
        fixture.open_shots.retire(fixture.shot_id);
        let mut shot = authorized_test_shot(
            fixture.shot_id,
            fixture.pawn,
            fixture.weapon,
            99,
            10.0,
            10.0,
        );
        shot.is_projectile = true;
        shot.fire_origin = Vec3::new(0.0, 0.5, 0.0);
        fixture.open_shots.record(shot, 7);
        let declaration = fixture.declaration(Vec::new());

        let result = fixture.ingest_result(7, &declaration);

        assert!(result.fire_accepted);
        assert!(!result.hit_accepted);
        assert!((fixture.target_health().current - 100.0).abs() <= f32::EPSILON);
        assert!(
            fixture.open_shots.get(fixture.shot_id).is_none(),
            "the client's expiry declaration retires flight immediately instead of waiting for prune"
        );
    }

    // Regression: hitscan HIT validation rejected persistent zero-HP targets,
    // so gib policies saw local impacts but never authoritative remote ones.
    #[test]
    fn hit_declaration_on_zero_health_target_reaches_common_impact_dispatch() {
        let mut fixture = HitIngestFixture::new(CollisionWorld::new());
        let mut health = fixture.target_health();
        health.current = 0.0;
        fixture
            .registry
            .set_component(fixture.target, health)
            .unwrap();
        let declaration = fixture.declaration(vec![fixture.record(Vec3::new(4.0, 0.5, 0.0), None)]);

        let result = fixture.ingest_result(7, &declaration);

        assert!(result.fire_accepted);
        assert!(result.hit_accepted);
        assert!(fixture.target_health().current.abs() <= f32::EPSILON);
        let dispatches = fixture.registry.take_impact_dispatches();
        assert_eq!(dispatches.len(), 1);
        assert_eq!(dispatches[0].target, fixture.target);
        assert!(dispatches[0].health_before.abs() <= f32::EPSILON);
        assert!((dispatches[0].health_after + 10.0).abs() <= f32::EPSILON);
    }

    #[test]
    fn projectile_declaration_rejects_target_that_died_during_flight() {
        let mut fixture = HitIngestFixture::new(CollisionWorld::new());
        let mut health = fixture.target_health();
        health.current = 0.0;
        fixture
            .registry
            .set_component(fixture.target, health)
            .unwrap();
        fixture.open_shots.retire(fixture.shot_id);
        let mut shot = authorized_test_shot(
            fixture.shot_id,
            fixture.pawn,
            fixture.weapon,
            99,
            10.0,
            10.0,
        );
        shot.is_projectile = true;
        shot.fire_origin = Vec3::new(0.0, 0.5, 0.0);
        fixture.open_shots.record(shot, 7);
        let declaration = fixture.declaration(vec![fixture.record(Vec3::new(4.0, 0.5, 0.0), None)]);

        let result = fixture.ingest_result(7, &declaration);

        assert!(result.fire_accepted);
        assert!(!result.hit_accepted);
        assert!(fixture.target_health().current.abs() <= f32::EPSILON);
        assert!(fixture.registry.take_impact_dispatches().is_empty());
    }

    // Regression: multi-pellet declarations used to batch every damage record
    // before running impact policy, so later pellets observed stale policy state.
    #[test]
    fn hit_declaration_runs_impact_consumer_after_each_accepted_pellet() {
        let mut fixture = HitIngestFixture::new(CollisionWorld::new());
        fixture.open_shots.retire(fixture.shot_id);
        let mut shot = authorized_test_shot(
            fixture.shot_id,
            fixture.pawn,
            fixture.weapon,
            99,
            10.0,
            10.0,
        );
        shot.pellet_count = 2;
        fixture.open_shots.record(shot, 7);
        let declaration = fixture.declaration(vec![
            fixture.record(Vec3::new(4.0, 0.5, 0.0), None),
            fixture.record(Vec3::new(4.0, 0.5, 0.0), None),
        ]);
        let target = fixture.target;
        let mut health_seen_by_consumer = Vec::new();

        let result = ingest_hit_declaration(
            HostHitIngestContext {
                registry: &mut fixture.registry,
                friendly_fire: LiveFriendlyFire::engine_defaults(),
                collision_world: &fixture.collision_world,
                allocator: &fixture.allocator,
                owners: &fixture.owners,
                open_shots: &mut fixture.open_shots,
            },
            7,
            &declaration,
            |registry| {
                health_seen_by_consumer.push(
                    registry
                        .get_component::<HealthComponent>(target)
                        .expect("target stays live")
                        .current,
                );
            },
        );

        assert!(result.hit_accepted);
        assert_eq!(health_seen_by_consumer, [90.0, 80.0]);
    }

    // Regression: a remote pellet policy could queue target despawn, but the
    // next record still damaged and dispatched the registry-live target.
    #[test]
    fn hit_declaration_skips_later_pellet_after_target_commits_to_despawn() {
        let mut fixture = HitIngestFixture::new(CollisionWorld::new());
        fixture.open_shots.retire(fixture.shot_id);
        let mut shot = authorized_test_shot(
            fixture.shot_id,
            fixture.pawn,
            fixture.weapon,
            99,
            10.0,
            10.0,
        );
        shot.pellet_count = 2;
        fixture.open_shots.record(shot, 7);
        let declaration = fixture.declaration(vec![
            fixture.record(Vec3::new(4.0, 0.5, 0.0), None),
            fixture.record(Vec3::new(4.0, 0.5, 0.0), None),
        ]);
        let target = fixture.target;
        let mut policy_fires = 0;

        let result = ingest_hit_declaration(
            HostHitIngestContext {
                registry: &mut fixture.registry,
                friendly_fire: LiveFriendlyFire::engine_defaults(),
                collision_world: &fixture.collision_world,
                allocator: &fixture.allocator,
                owners: &fixture.owners,
                open_shots: &mut fixture.open_shots,
            },
            7,
            &declaration,
            |registry| {
                policy_fires += 1;
                crate::impact_effects::despawn(registry, target, Some(1000.0));
            },
        );

        assert!(result.fire_accepted);
        assert!(result.hit_accepted);
        assert_eq!(policy_fires, 1);
        assert!((fixture.target_health().current - 90.0).abs() <= f32::EPSILON);
        assert_eq!(
            fixture
                .target_health()
                .contributor_ledger
                .total_recorded_hits(),
            1
        );
        assert!(
            crate::scripting_systems::health::is_terminally_committed_to_removal(
                &fixture.registry,
                target,
            )
        );
    }

    #[test]
    fn hit_declaration_uses_authorization_time_weapon_facts_after_switch_and_despawn() {
        let mut fixture = HitIngestFixture::new(CollisionWorld::new());
        let mut shot = fixture.open_shots.get(fixture.shot_id).unwrap().shot;
        shot.sounds = Some(std::sync::Arc::new(
            postretro_foundation::ActivationSounds {
                fire: Some("frozen_common_fire".into()),
                impact: Some("frozen_common_impact".into()),
            },
        ));
        let mut action = postretro_foundation::WeaponActivationDescriptor::single(
            postretro_foundation::ActivationTrigger::Press,
            300.0,
        );
        action.emits = Some(postretro_foundation::ActivationEmits {
            activate: Some("old_alt_activate".into()),
            impact: Some("old_alt_impact".into()),
        });
        shot.action = Some(std::sync::Arc::new(action));
        fixture.open_shots.retire(fixture.shot_id);
        fixture.open_shots.record(shot, 7);
        let original_weapon = fixture.weapon;
        let switched_weapon = fixture.registry.spawn(Transform::default());
        fixture
            .registry
            .set_component(switched_weapon, test_weapon(90.0, 100.0))
            .unwrap();
        set_active_inventory(&mut fixture.registry, fixture.pawn, switched_weapon);
        fixture
            .registry
            .despawn(original_weapon)
            .expect("authorized-time weapon can despawn before HIT arrives");
        let declaration = fixture.declaration(vec![fixture.record(Vec3::new(4.0, 0.5, 0.0), None)]);

        let result = fixture.ingest_result(7, &declaration);
        assert!(result.fire_accepted);
        assert!(result.hit_accepted);
        assert_eq!(
            result.sounds.as_ref().unwrap().impact.as_deref(),
            Some("frozen_common_impact")
        );
        let cue = weapon_cues::freeze_observer_weapon_cue(
            fixture.shot_id,
            NetworkId(fixture.shot_id.pawn),
            weapon_cues::WeaponCueKind::Impact,
            result.action.as_deref(),
            result
                .sounds
                .as_ref()
                .and_then(|sounds| sounds.impact.as_deref()),
            None,
            weapon_cues::CueShot::default(),
            &emission::Emitter::Contacts(result.contacts.clone()),
            &fixture.allocator,
            0,
            None,
            Vec::new(),
        )
        .unwrap();
        assert_eq!(cue.sound.as_deref(), Some("frozen_common_impact"));
        assert_eq!(cue.alias.as_deref(), Some("old_alt_impact"));
        let health = fixture.target_health();
        assert_eq!(
            health.current, 90.0,
            "HIT applies the 10 damage captured when FIRE was authorized, not the switched weapon's damage"
        );
        let entry = health.contributor_ledger.entries().first().unwrap();
        assert_eq!(entry.last_weapon, Some(original_weapon));
        assert_eq!(entry.source_id, "weapon.test.net");
    }

    #[test]
    fn hit_declaration_with_wrong_owner_rejects_without_retiring_other_client_shot() {
        let mut fixture = HitIngestFixture::new(CollisionWorld::new());
        let declaration = fixture.declaration(vec![fixture.record(Vec3::new(4.0, 0.5, 0.0), None)]);

        assert_eq!(
            fixture.ingest_result(8, &declaration),
            HitDeclarationResult::default()
        );
        assert_eq!(fixture.target_health().current, 100.0);
        assert!(fixture.open_shots.get(fixture.shot_id).is_some());
    }

    #[test]
    fn hit_declaration_retires_bound_shot_even_when_records_fail_validation() {
        let mut fixture = HitIngestFixture::new(wall_at_x(1.0));
        let declaration = fixture.declaration(vec![fixture.record(Vec3::new(4.0, 0.5, 0.0), None)]);

        let result = fixture.ingest_result(7, &declaration);
        assert!(result.fire_accepted);
        assert!(!result.hit_accepted);
        assert_eq!(fixture.target_health().current, 100.0);
        assert!(fixture.open_shots.get(fixture.shot_id).is_none());
    }

    #[test]
    fn hit_declaration_static_wall_rejects_but_host_pose_mismatch_does_not() {
        let mut behind_wall = HitIngestFixture::new(wall_at_x(1.0));
        let blocked =
            behind_wall.declaration(vec![behind_wall.record(Vec3::new(4.0, 0.5, 0.0), None)]);
        let result = behind_wall.ingest_result(7, &blocked);
        assert!(result.fire_accepted);
        assert!(!result.hit_accepted);
        assert_eq!(behind_wall.target_health().current, 100.0);

        let mut live_pose_mismatch = HitIngestFixture::new(CollisionWorld::new());
        live_pose_mismatch
            .registry
            .set_component(
                live_pose_mismatch.target,
                Transform {
                    position: Vec3::new(-20.0, 0.0, 0.0),
                    ..Transform::default()
                },
            )
            .unwrap();
        let declared_past_pose = live_pose_mismatch.declaration(vec![
            live_pose_mismatch.record(Vec3::new(4.0, 0.5, 0.0), None),
        ]);
        let result = live_pose_mismatch.ingest_result(7, &declared_past_pose);
        assert!(result.fire_accepted);
        assert!(result.hit_accepted);
        assert_eq!(live_pose_mismatch.target_health().current, 90.0);
    }

    #[test]
    fn hitscan_and_pellet_declarations_keep_live_eye_world_los_validation() {
        for pellet_count in [1, 8] {
            let mut fixture = HitIngestFixture::new(wall_at_x(1.0));
            fixture.open_shots.retire(fixture.shot_id);
            let mut shot = authorized_test_shot(
                fixture.shot_id,
                fixture.pawn,
                fixture.weapon,
                99,
                10.0,
                10.0,
            );
            shot.pellet_count = pellet_count;
            fixture.open_shots.record(shot, 7);
            let declaration =
                fixture.declaration(vec![fixture.record(Vec3::new(4.0, 0.5, 0.0), None)]);

            let result = fixture.ingest_result(7, &declaration);

            assert!(
                result.fire_accepted,
                "authorized shell {pellet_count} binds first"
            );
            assert!(
                !result.hit_accepted,
                "hitscan/pellet shell {pellet_count} keeps its live-eye wall check"
            );
            assert!((fixture.target_health().current - 100.0).abs() <= f32::EPSILON);
        }
    }

    #[test]
    fn projectile_declaration_uses_fire_origin_and_skips_late_world_los() {
        let mut fixture = HitIngestFixture::new(wall_at_x(1.0));
        fixture
            .registry
            .set_component(
                fixture.pawn,
                Transform {
                    position: Vec3::new(-100.0, 0.0, 0.0),
                    ..Transform::default()
                },
            )
            .expect("the shooter can move after firing");
        fixture.open_shots.retire(fixture.shot_id);
        let mut shot = authorized_test_shot(
            fixture.shot_id,
            fixture.pawn,
            fixture.weapon,
            99,
            10.0,
            10.0,
        );
        shot.is_projectile = true;
        shot.fire_origin = Vec3::new(0.0, 0.5, 0.0);
        shot.timeout_budget_ticks = projectile_timeout_budget_ticks(10.0, 1.0, 10.0, 1.0 / 60.0);
        fixture.open_shots.record(shot, 7);
        let declaration = fixture.declaration(vec![fixture.record(Vec3::new(4.0, 0.5, 0.0), None)]);

        let result = fixture.ingest_result(7, &declaration);

        assert!(result.fire_accepted);
        assert!(
            result.hit_accepted,
            "later cover and current pose cannot reject a projectile"
        );
        assert_eq!(fixture.target_health().current, 90.0);
        let health = fixture.target_health();
        let credit = health
            .contributor_ledger
            .entries()
            .first()
            .expect("later projectile damage preserves the authorized credit path");
        assert_eq!(credit.last_attacker, Some(fixture.pawn));
        assert_eq!(credit.last_weapon, Some(fixture.weapon));
        assert_eq!(credit.source_id, "weapon.test.net");
    }

    #[test]
    fn enemy_projectile_authority_reuses_the_existing_wire_versions() {
        const {
            assert!(
                postretro_net::handshake::PROTOCOL_ID >= 0x_5052_4C42,
                "player-addressed presentation commands require application protocol PRLB (protocol 11) or later"
            );
            assert!(
                postretro_net::handshake::WIRE_VERSION >= 31,
                "the vault movement state requires wire version 31"
            );
            assert!(
                postretro_net::wire::SNAPSHOT_VERSION >= 20,
                "the vault movement state requires snapshot version 20"
            );
        }
    }

    #[test]
    fn projectile_world_contact_marker_preserves_presentation_without_damage_target() {
        let mut fixture = HitIngestFixture::new(CollisionWorld::new());
        fixture.shot_mut().is_projectile = true;
        let point = Vec3::new(4.0, 0.5, 0.0);
        let declaration = fixture.declaration(vec![wire::HitRecord {
            normal: [0.0, 1.0, 0.0],
            target: PRESENTATION_CONTACT_TARGET,
            point: point.to_array(),
            zone: None,
        }]);

        let result = fixture.ingest_result(7, &declaration);

        assert!(result.fire_accepted);
        assert!(!result.hit_accepted);
        assert_eq!(result.projectile_contact, Some(point));
        assert_eq!(fixture.target_health().current, 100.0);
    }

    // Regression: a remote zero-radius wall contact began its splash LoS ray
    // on the static triangle, occluding both sides of the blast.
    #[test]
    fn remote_zero_radius_world_contact_splash_hits_near_side_and_blocks_far_side() {
        let mut fixture = HitIngestFixture::new(wall_at_x(1.0));
        let near_side = fixture.spawn_splash_target(Vec3::new(0.5, 0.0, 0.75));
        let far_side = fixture.spawn_splash_target(Vec3::new(1.5, 0.0, 0.75));
        fixture.configure_projectile_splash(0.0);
        let point = Vec3::new(1.0, 0.0, 0.0);
        let declaration = fixture.declaration(vec![wire::HitRecord {
            normal: [0.0, 1.0, 0.0],
            target: PRESENTATION_CONTACT_TARGET,
            point: point.to_array(),
            zone: None,
        }]);

        let (_, result) = fixture.march_result(7, &declaration);

        assert!(result.fire_accepted);
        assert!(result.hit_accepted);
        assert!(
            fixture
                .registry
                .get_component::<HealthComponent>(near_side)
                .expect("near-side target remains live")
                .current
                < 100.0,
            "the host reclassifies the sentinel contact as the static wall and clears the near side",
        );
        assert_eq!(
            fixture
                .registry
                .get_component::<HealthComponent>(far_side)
                .expect("far-side target remains live")
                .current,
            100.0,
            "the same wall still blocks the far-side target",
        );
    }

    // A declared world point on the host's path with no host contact before
    // it detonates there once the march covers it; it never detonates before.
    // (Before the march, this in-air point was refused.)
    #[test]
    fn remote_splash_detonates_at_an_on_path_world_point_once_the_march_covers_it() {
        let mut fixture = HitIngestFixture::new(CollisionWorld::new());
        let earlier = fixture.spawn_splash_target(Vec3::new(4.0, 0.0, 0.0));
        let at_point = fixture.spawn_splash_target(Vec3::new(9.0, 0.0, 0.75));
        fixture.configure_projectile_splash(0.0);
        let fire_tick = fixture.shot_mut().fire_tick;
        let declaration = fixture.declaration(vec![wire::HitRecord {
            normal: [0.0, 1.0, 0.0],
            target: PRESENTATION_CONTACT_TARGET,
            point: Vec3::new(9.0, 0.0, 0.0).to_array(),
            zone: None,
        }]);

        let (tick, result) = fixture.march_result(7, &declaration);

        assert_eq!(
            tick,
            fire_tick + 9,
            "one metre a tick reaches 9 m on the ninth"
        );
        assert!(result.hit_accepted);
        assert_eq!(result.projectile_contact, Some(Vec3::new(9.0, 0.0, 0.0)));
        let health = |id| {
            fixture
                .registry
                .get_component::<HealthComponent>(id)
                .expect("target remains allocated")
                .current
        };
        assert_eq!(health(earlier), 100.0, "nothing detonated early");
        assert!(health(at_point) < 100.0);
    }

    // Regression: splash contact validation ignored the projectile lifetime.
    #[test]
    fn remote_splash_rejects_contact_beyond_frozen_projectile_lifetime() {
        let mut fixture = HitIngestFixture::new(wall_at_x(0.5));
        fixture.configure_projectile_splash(0.0);
        fixture.shot_mut().projectile_lifetime_seconds = Some(0.005);
        let declaration = fixture.declaration(vec![wire::HitRecord {
            normal: [0.0, 1.0, 0.0],
            target: PRESENTATION_CONTACT_TARGET,
            point: Vec3::new(0.5, 0.0, 0.0).to_array(),
            zone: None,
        }]);

        let (_, result) = fixture.march_result(7, &declaration);

        assert!(result.fire_accepted);
        assert!(!result.hit_accepted);
        assert_eq!(result.projectile_contact, None);
    }

    // Entities never cut the host's path short: the march tests world contacts
    // only, so an entity standing on the path before the declared point is not
    // where the blast lands. (Before the march, the host's first entity
    // contact took the blast.)
    #[test]
    fn remote_splash_march_passes_entities_on_its_path() {
        let mut fixture = HitIngestFixture::new(CollisionWorld::new());
        let on_path = fixture.spawn_splash_target(Vec3::new(0.5, 0.0, 0.0));
        let on_path_net = fixture.allocator.stamp(on_path);
        let declared = fixture.spawn_splash_target(Vec3::new(9.0, 0.0, 0.0));
        let declared_net = fixture.allocator.stamp(declared);
        fixture.configure_projectile_splash(0.0);
        assert_ne!(on_path_net, declared_net);
        let declaration = fixture.declaration(vec![wire::HitRecord {
            normal: [-1.0, 0.0, 0.0],
            target: declared_net.0,
            point: Vec3::new(8.9, 0.0, 0.0).to_array(),
            zone: None,
        }]);

        let (_, result) = fixture.march_result(7, &declaration);

        assert!(result.hit_accepted);
        let point = result
            .projectile_contact
            .expect("blast at the declared point");
        assert!(point.distance(Vec3::new(8.9, 0.0, 0.0)) <= EPSILON);
        assert_eq!(
            fixture
                .registry
                .get_component::<HealthComponent>(on_path)
                .expect("on-path entity remains allocated")
                .current,
            100.0,
        );
    }

    // Regression: a forged point beyond a wall bypassed the first static
    // collision and used the far-side point as the splash center.
    #[test]
    fn remote_splash_uses_first_host_static_contact_before_through_wall_point() {
        let mut fixture = HitIngestFixture::new(wall_at_x(1.0));
        let near_side = fixture.spawn_splash_target(Vec3::new(0.5, 0.0, 0.75));
        let far_side = fixture.spawn_splash_target(Vec3::new(1.5, 0.0, 0.75));
        fixture.configure_projectile_splash(0.0);
        let declaration = fixture.declaration(vec![wire::HitRecord {
            normal: [0.0, 1.0, 0.0],
            target: PRESENTATION_CONTACT_TARGET,
            point: Vec3::new(4.0, 0.0, 0.0).to_array(),
            zone: None,
        }]);

        let (_, result) = fixture.march_result(7, &declaration);

        assert!(result.fire_accepted);
        assert!(result.hit_accepted);
        let point = result
            .projectile_contact
            .expect("host resolves wall contact");
        assert!((point.x - 1.0).abs() <= EPSILON);
        assert!(
            fixture
                .registry
                .get_component::<HealthComponent>(near_side)
                .expect("near-side entity remains live")
                .current
                < 100.0,
        );
        assert_eq!(
            fixture
                .registry
                .get_component::<HealthComponent>(far_side)
                .expect("far-side entity remains live")
                .current,
            100.0,
        );
    }

    // Regression: the host march must find the local authoritative projectile
    // stage's swept-radius contact instead of trusting the client point.
    #[test]
    fn remote_splash_static_contact_preserves_projectile_radius_semantics() {
        let mut fixture = HitIngestFixture::new(wall_at_x(1.0));
        fixture.configure_projectile_splash(0.25);
        let local_impact = crate::sim::resolve_projectile_impact(
            &postretro_physics::collision::moving::CombinedCollisionWorld::static_only(
                &fixture.collision_world,
                postretro_physics::collision::MovingBody::Nobody,
            ),
            &fixture.registry,
            &fixture.hit_zone_store,
            0.0,
            Vec3::ZERO,
            Vec3::X,
            1.0,
            0.25,
            None,
            fixture.pawn,
            crate::sim::allegiance::ShotAllegiance::unattributed(),
            100.0,
        )
        .expect("the local authoritative sweep reaches the wall");
        assert!(local_impact.target.is_none());
        let declaration = fixture.declaration(vec![wire::HitRecord {
            normal: [0.0, 1.0, 0.0],
            target: PRESENTATION_CONTACT_TARGET,
            point: Vec3::new(4.0, 0.0, 0.0).to_array(),
            zone: None,
        }]);

        let (_, result) = fixture.march_result(7, &declaration);

        assert!(result.fire_accepted);
        let point = result
            .projectile_contact
            .expect("host resolves swept sphere contact");
        assert!(
            point.distance(local_impact.point) <= EPSILON,
            "the march must reach the same contact point as local authoritative flight",
        );
        assert!(
            point.x < 0.9,
            "the projectile radius must contact before its center reaches the wall",
        );
    }

    #[test]
    fn invalid_entity_target_does_not_erase_valid_projectile_contact() {
        let mut fixture = HitIngestFixture::new(CollisionWorld::new());
        fixture.shot_mut().is_projectile = true;
        let point = Vec3::new(4.0, 0.5, 0.0);
        let declaration = fixture.declaration(vec![wire::HitRecord {
            normal: [0.0, 1.0, 0.0],
            target: 999_999,
            point: point.to_array(),
            zone: None,
        }]);

        let result = fixture.ingest_result(7, &declaration);

        assert!(result.fire_accepted);
        assert!(!result.hit_accepted);
        assert_eq!(result.projectile_contact, Some(point));
        assert_eq!(fixture.target_health().current, 100.0);
    }

    #[test]
    fn hit_declaration_rejects_records_beyond_tolerated_range() {
        let mut fixture = HitIngestFixture::new(CollisionWorld::new());
        let declaration =
            fixture.declaration(vec![fixture.record(Vec3::new(13.0, 0.5, 0.0), None)]);

        let result = fixture.ingest_result(7, &declaration);
        assert!(result.fire_accepted);
        assert!(!result.hit_accepted);
        assert_eq!(fixture.target_health().current, 100.0);
    }

    #[test]
    fn hit_declaration_clamps_accepted_records_to_default_pellet_count() {
        let mut fixture = HitIngestFixture::new(CollisionWorld::new());
        let second_target = fixture.registry.spawn(Transform {
            position: Vec3::new(5.0, 0.0, 0.0),
            ..Transform::default()
        });
        fixture
            .registry
            .set_component(
                second_target,
                HealthComponent {
                    max: 100.0,
                    current: 100.0,
                    hitbox: None,
                    death_handled: false,
                    pending_kill_credit: None,
                    zone_multipliers: Default::default(),
                    contributor_ledger: Default::default(),
                },
            )
            .unwrap();
        let second_net = fixture.allocator.stamp(second_target);
        let declaration = fixture.declaration(vec![
            fixture.record(Vec3::new(4.0, 0.5, 0.0), None),
            wire::HitRecord {
                normal: [0.0, 1.0, 0.0],
                target: second_net.0,
                point: Vec3::new(5.0, 0.5, 0.0).to_array(),
                zone: None,
            },
        ]);

        let result = fixture.ingest_result(7, &declaration);
        assert!(result.fire_accepted);
        assert!(result.hit_accepted);
        assert_eq!(fixture.target_health().current, 90.0);
        assert_eq!(
            fixture
                .registry
                .get_component::<HealthComponent>(second_target)
                .unwrap()
                .current,
            100.0
        );
    }

    #[test]
    fn hit_declaration_pellet_clamp_counts_declared_invalid_records() {
        let mut fixture = HitIngestFixture::new(CollisionWorld::new());
        let declaration = fixture.declaration(vec![
            wire::HitRecord {
                normal: [0.0, 1.0, 0.0],
                target: 999_999,
                point: Vec3::new(4.0, 0.5, 0.0).to_array(),
                zone: None,
            },
            fixture.record(Vec3::new(4.0, 0.5, 0.0), None),
        ]);

        let result = fixture.ingest_result(7, &declaration);
        assert!(result.fire_accepted);
        assert!(!result.hit_accepted);
        assert_eq!(
            fixture.target_health().current,
            100.0,
            "the valid second record is beyond the single declared pellet slot"
        );
    }

    #[test]
    fn hit_declaration_eight_pellet_shot_applies_each_record_zone_multiplier() {
        let mut fixture = HitIngestFixture::new(CollisionWorld::new());
        let mut health = fixture.target_health();
        health.max = 1_000.0;
        health.current = 1_000.0;
        health.zone_multipliers.insert("head".to_string(), 2.0);
        fixture
            .registry
            .set_component(fixture.target, health)
            .unwrap();
        fixture.set_live_pellet_count(8);
        fixture.mint_shot_from_live_weapon();

        let declaration = fixture.declaration(
            (0..8)
                .map(|_| fixture.record(Vec3::new(4.0, 0.5, 0.0), Some("head")))
                .collect(),
        );
        let result = fixture.ingest_result(7, &declaration);

        assert!(result.fire_accepted);
        assert!(result.hit_accepted);
        let health = fixture.target_health();
        assert_eq!(health.current, 840.0);
        let entry = health.contributor_ledger.entries().first().unwrap();
        assert_eq!(entry.hit_count, 8);
        assert_eq!(entry.accumulated_damage, 160.0);
        assert_eq!(entry.last_hit_damage, 20.0);
        assert_eq!(entry.last_hit_zone.as_deref(), Some("head"));
    }

    #[test]
    fn hit_declaration_eight_pellet_clamp_spends_budget_on_invalid_network_record() {
        let mut fixture = HitIngestFixture::new(CollisionWorld::new());
        fixture.set_live_pellet_count(8);
        fixture.mint_shot_from_live_weapon();
        let mut records = vec![wire::HitRecord {
            normal: [0.0, 1.0, 0.0],
            target: 999_999,
            point: Vec3::new(4.0, 0.5, 0.0).to_array(),
            zone: None,
        }];
        records.extend((0..8).map(|_| fixture.record(Vec3::new(4.0, 0.5, 0.0), None)));
        let declaration = fixture.declaration(records);

        let result = fixture.ingest_result(7, &declaration);

        assert!(result.fire_accepted);
        assert!(result.hit_accepted);
        let health = fixture.target_health();
        assert_eq!(health.current, 30.0);
        assert_eq!(
            health
                .contributor_ledger
                .entries()
                .first()
                .unwrap()
                .hit_count,
            7,
            "the invalid NetworkId record spends one of the eight authorized pellet slots"
        );
    }

    #[test]
    fn hit_declaration_keeps_eight_pellet_authorization_after_live_retune_down() {
        let mut fixture = HitIngestFixture::new(CollisionWorld::new());
        fixture.set_live_pellet_count(8);
        fixture.mint_shot_from_live_weapon();
        fixture.set_live_pellet_count(4);
        let declaration = fixture.declaration(
            (0..8)
                .map(|_| fixture.record(Vec3::new(4.0, 0.5, 0.0), None))
                .collect(),
        );

        let result = fixture.ingest_result(7, &declaration);

        assert!(result.fire_accepted);
        assert!(result.hit_accepted);
        assert_eq!(fixture.target_health().current, 20.0);
    }

    #[test]
    fn hit_declaration_keeps_four_pellet_authorization_after_live_retune_up() {
        let mut fixture = HitIngestFixture::new(CollisionWorld::new());
        fixture.set_live_pellet_count(4);
        fixture.mint_shot_from_live_weapon();
        fixture.set_live_pellet_count(8);
        let declaration = fixture.declaration(
            (0..8)
                .map(|_| fixture.record(Vec3::new(4.0, 0.5, 0.0), None))
                .collect(),
        );

        let result = fixture.ingest_result(7, &declaration);

        assert!(result.fire_accepted);
        assert!(result.hit_accepted);
        assert_eq!(fixture.target_health().current, 60.0);
    }

    #[test]
    fn hit_declaration_zone_scales_damage_and_keeps_pitched_geometry() {
        let mut fixture = HitIngestFixture::new(CollisionWorld::new());
        let mut health = fixture.target_health();
        health.zone_multipliers.insert("head".to_string(), 2.5);
        fixture
            .registry
            .set_component(fixture.target, health)
            .unwrap();
        let declaration =
            fixture.declaration(vec![fixture.record(Vec3::new(4.0, 1.5, 0.0), Some("head"))]);

        assert!(fixture.ingest(7, &declaration));
        let health = fixture.target_health();
        assert_eq!(health.current, 75.0);
        let entry = health.contributor_ledger.entries().first().unwrap();
        assert_eq!(entry.last_hit_damage, 25.0);
        assert_eq!(entry.last_hit_zone.as_deref(), Some("head"));
        assert_eq!(entry.last_attacker, Some(fixture.pawn));
    }

    #[test]
    fn host_validated_client_hit_takes_type_from_host_weapon() {
        let mut fixture = HitIngestFixture::new(CollisionWorld::new());
        fixture.registry.set_defense_vocabulary(std::sync::Arc::new(
            postretro_foundation::defense::DefenseVocabulary {
                layers: Vec::new(),
                damage_types: vec![postretro_foundation::defense::DamageTypeDeclaration {
                    name: "heavy".to_string(),
                    matrix: std::collections::BTreeMap::from([(
                        "health".to_string(),
                        postretro_foundation::defense::PoolMultiplier::Scale(2.0),
                    )]),
                }],
                default_damage_type: None,
                statuses: Vec::new(),
            },
        ));
        // The type was frozen from the host's weapon at FIRE; the client's
        // declaration carries no type of its own.
        fixture.shot_mut().damage_type = Some(0);
        let declaration = fixture.declaration(vec![fixture.record(Vec3::new(4.0, 1.5, 0.0), None)]);

        assert!(fixture.ingest(7, &declaration));
        let health = fixture.target_health();
        assert_eq!(health.current, 80.0, "a heavy 10-point hit is ×2 on health");
    }

    // A flushed client hit dispatches with the client's pawn as the impact
    // source, so `impact.source.grantLayer` credits the damager.
    #[test]
    fn flushed_client_hit_policy_grants_the_damager() {
        use postretro_entities::components::defense_layers::{
            DefenseLayer, DefenseLayersComponent,
        };
        let vocabulary = std::sync::Arc::new(postretro_foundation::defense::DefenseVocabulary {
            layers: vec!["shield".to_string()],
            ..Default::default()
        });
        let mut fixture = HitIngestFixture::new(CollisionWorld::new());
        fixture
            .registry
            .set_defense_vocabulary(std::sync::Arc::clone(&vocabulary));
        fixture
            .registry
            .set_component(
                fixture.pawn,
                DefenseLayersComponent {
                    descriptor: None,
                    layers: vec![DefenseLayer {
                        name: "shield".to_string(),
                        value: 50.0,
                        capacity: 100.0,
                        recharge_delay_ms: 0.0,
                        recharge_rate: 0.0,
                        resist: Vec::new(),
                        refill: Default::default(),
                    }],
                    health_resist: Vec::new(),
                    last_hit_tick: None,
                },
            )
            .unwrap();
        fixture
            .registry
            .set_tags(fixture.target, vec!["enemy".to_string()])
            .unwrap();
        // The policy binds against the session's vocabulary; the flushed hit
        // lands in the host registry the ingester holds.
        let ctx = postretro_entities::ScriptCtx::new();
        ctx.registry.borrow_mut().set_defense_vocabulary(vocabulary);
        let mut policy = postretro_sim::impact_policy::ImpactPolicyRuntime::new(ctx);
        policy.replace_global_events(vec![postretro_foundation::ImpactEventDescriptor {
            id: "siphon".to_string(),
            is_override: false,
            levels: Vec::new(),
            filter_tag: Some("enemy".to_string()),
            policy: vec![serde_json::json!({
                "primitive": "grantLayer",
                "target": "@impact.source",
                "args": {
                    "layer": { "kind": "defenseLayer", "name": "shield" },
                    "amount": { "op": "const", "value": 10.0 },
                },
            })],
        }]);
        let declaration = fixture.declaration(vec![fixture.record(Vec3::new(4.0, 1.5, 0.0), None)]);

        assert!(fixture.ingest(7, &declaration));
        policy.evaluate_pending_in_registry(&mut fixture.registry);

        let layers = fixture
            .registry
            .get_component::<DefenseLayersComponent>(fixture.pawn)
            .unwrap();
        assert_eq!(
            layers.layers[0].value, 60.0,
            "the client's pawn is the damager"
        );
    }

    // One host tick's producers drain a shield in the tick's stage order: the
    // crusher in the Steering stage, then the host's hitscan in the Weapons
    // stage. A client hit waiting on that tick's FIRE is flushed after the
    // tick's death sweep and drains after both, before the next tick start.
    // Each hit sees the last one's layer state, and only the hit that empties
    // the shield reports broke.
    #[test]
    fn producers_drain_in_stage_order_then_flushed_client_hit() {
        use postretro_entities::components::defense_layers::{
            DefenseLayer, DefenseLayersComponent,
        };
        use postretro_entities::components::health::{
            DamageContext, DamageProducer, apply_damage_with_context,
        };
        let mut fixture = HitIngestFixture::new(CollisionWorld::new());
        fixture.registry.set_defense_vocabulary(std::sync::Arc::new(
            postretro_foundation::defense::DefenseVocabulary {
                layers: vec!["shield".to_string()],
                ..Default::default()
            },
        ));
        fixture
            .registry
            .set_component(
                fixture.target,
                DefenseLayersComponent {
                    descriptor: None,
                    layers: vec![DefenseLayer {
                        name: "shield".to_string(),
                        value: 30.0,
                        capacity: 30.0,
                        recharge_delay_ms: 3_000.0,
                        recharge_rate: 0.0,
                        resist: Vec::new(),
                        refill: Default::default(),
                    }],
                    health_resist: Vec::new(),
                    last_hit_tick: None,
                },
            )
            .unwrap();
        fixture.shot_mut().damage = 20.0;
        let host_pawn = fixture.registry.spawn(Transform::default());
        let host_weapon = fixture.registry.spawn(Transform::default());
        fixture
            .registry
            .set_component(host_weapon, test_weapon(20.0, 10.0))
            .unwrap();
        let target = fixture.target;
        let shield = |registry: &EntityRegistry| {
            registry
                .get_component::<DefenseLayersComponent>(target)
                .unwrap()
                .layers[0]
                .value
        };
        let health = |registry: &EntityRegistry| {
            registry
                .get_component::<HealthComponent>(target)
                .unwrap()
                .current
        };

        // Tick start: the host tick advances and recharge runs before any hit.
        let tick = fixture.registry.advance_host_tick();
        postretro_sim::sim::defense_layers::recharge_defense_layers(&mut fixture.registry);

        // Steering stage: the crusher's hit, as the blocking pass deals it.
        assert!(apply_damage_with_context(
            &mut fixture.registry,
            target,
            &weapon::DamagePayload {
                amount: 20.0,
                impulse: Vec3::ZERO,
                damage_type: None,
            },
            DamageContext::new("mover.crush", DamageProducer::InTick),
        ));
        let crush = fixture.registry.take_impact_dispatches();
        assert_eq!(shield(&fixture.registry), 10.0);
        assert_eq!(health(&fixture.registry), 100.0);
        assert_eq!((crush[0].absorbed, crush[0].broke), (20.0, false));

        // Weapons stage: the host's hitscan takes the last 10 of the shield
        // and spills 10 raw to health.
        crate::sim::apply_authorized_weapon_impact_damage(
            &mut fixture.registry,
            postretro_entities::LiveFriendlyFire::engine_defaults(),
            host_weapon,
            Some(host_pawn),
            &WeaponImpact {
                point: Vec3::new(4.0, 1.5, 0.0),
                normal: Vec3::Y,
                direction: Vec3::ZERO,
                target: Some(target),
                zone: None,
                outcome: ActivationOutcome::Hit(weapon::DamagePayload {
                    amount: 20.0,
                    impulse: Vec3::ZERO,
                    damage_type: None,
                }),
            },
            "weapon.test.host".to_string(),
            20.0,
        );
        let hitscan = fixture.registry.take_impact_dispatches();
        assert_eq!(shield(&fixture.registry), 0.0);
        assert_eq!(health(&fixture.registry), 90.0);
        assert_eq!((hitscan[0].absorbed, hitscan[0].broke), (10.0, true));

        // The tick's death sweep, then the post-tick flush of the client's hit.
        let registry = std::rc::Rc::new(std::cell::RefCell::new(std::mem::replace(
            &mut fixture.registry,
            EntityRegistry::new(),
        )));
        assert!(crate::sim::run_death_sweep(&registry).is_empty());
        fixture.registry = std::rc::Rc::try_unwrap(registry)
            .ok()
            .expect("the sweep keeps no handle on the registry")
            .into_inner();
        let declaration = fixture.declaration(vec![fixture.record(Vec3::new(4.0, 1.5, 0.0), None)]);
        assert!(fixture.ingest(7, &declaration));
        let flushed = fixture.registry.take_impact_dispatches();
        assert_eq!(shield(&fixture.registry), 0.0);
        assert_eq!(health(&fixture.registry), 70.0);
        assert_eq!(
            (flushed[0].absorbed, flushed[0].broke),
            (0.0, false),
            "the empty shield is skipped"
        );
        assert_eq!(flushed[0].source, Some(fixture.pawn));
        assert_eq!(
            fixture
                .registry
                .get_component::<DefenseLayersComponent>(target)
                .unwrap()
                .last_hit_tick,
            Some(tick),
            "the flushed hit restarts the delay from the tick it followed"
        );
    }

    // Regression: connected-client level unload can leave the transport connected
    // while descriptors are empty. Descriptor-backed snapshots must not apply into
    // that empty level state, but classless Transform traffic remains safe.
    #[test]
    fn descriptor_class_snapshots_require_descriptor_table() {
        let classed = snapshot_with_record(EntityRecord::FullBaseline {
            assist_facts: None,
            action_prompt: None,
            network_id: 7,
            baseline_id: 1,
            last_processed_client_tick: None,
            local_player: false,
            entity_class: Some("grunt".to_string()),
            active_weapon_archetype: None,
            npc_equipment: None,
            projectile_presentation: None,
            presentation_binding: None,
            rays_pass: false,
            takes_up_space: None,
            weapon_action: None,
            weapon_mode: 0,
            components: vec![ComponentPayload::Transform(sample_wire_transform())],
        });
        let classless = snapshot_with_record(EntityRecord::FullBaseline {
            assist_facts: None,
            action_prompt: None,
            network_id: 8,
            baseline_id: 1,
            last_processed_client_tick: None,
            local_player: false,
            entity_class: None,
            active_weapon_archetype: None,
            npc_equipment: None,
            projectile_presentation: None,
            presentation_binding: None,
            rays_pass: false,
            takes_up_space: None,
            weapon_action: None,
            weapon_mode: 0,
            components: vec![ComponentPayload::Transform(sample_wire_transform())],
        });

        assert!(
            snapshot_requires_descriptor_table(&classed),
            "descriptor-backed baselines wait for the level descriptor table"
        );
        assert!(
            !snapshot_requires_descriptor_table(&classless),
            "classless transform replication can still apply without descriptors"
        );
    }

    // --- Drift guard: Transform's wire discriminant is pinned to 0, equal to
    // `ComponentKind::Transform as u16`, through the exhaustive mapping. ---
    #[test]
    fn transform_discriminant_pinned_to_zero() {
        assert_eq!(
            component_kind_discriminant(ComponentKind::Transform),
            ComponentKind::Transform as u16
        );
        assert_eq!(component_kind_discriminant(ComponentKind::Transform), 0);
    }

    #[test]
    fn presentation_payload_discriminants_match_engine_components() {
        use postretro_net::wire::{
            COMPONENT_KIND_BILLBOARD_EMITTER, COMPONENT_KIND_FOG_VOLUME, COMPONENT_KIND_LIGHT,
        };
        for (kind, wire_kind) in [
            (ComponentKind::Light, COMPONENT_KIND_LIGHT),
            (
                ComponentKind::BillboardEmitter,
                COMPONENT_KIND_BILLBOARD_EMITTER,
            ),
            (ComponentKind::FogVolume, COMPONENT_KIND_FOG_VOLUME),
        ] {
            assert_eq!(component_kind_discriminant(kind), wire_kind);
            assert_eq!(wire_kind, kind as u16);
        }
    }

    #[test]
    fn discriminant_mapping_matches_enum_layout() {
        // Drift guard (testing_guide §"Drift guards derive from the source"):
        // every `ComponentKind` variant must satisfy
        // `component_kind_discriminant(variant) == variant as u16`. The variant
        // sequence is produced by an exhaustive `match` with NO `_` arm
        // (`next_kind`, mirroring the production `component_kind_discriminant`
        // match), so a newly-added `ComponentKind` variant is a compile error
        // here — not a silently-passing stale hand-written list. The successor
        // walk then guarantees the assertion runs for every variant.
        fn next_kind(kind: ComponentKind) -> Option<ComponentKind> {
            match kind {
                ComponentKind::Transform => Some(ComponentKind::Light),
                ComponentKind::Light => Some(ComponentKind::BillboardEmitter),
                ComponentKind::BillboardEmitter => Some(ComponentKind::SpriteVisual),
                ComponentKind::SpriteVisual => Some(ComponentKind::FogVolume),
                ComponentKind::FogVolume => Some(ComponentKind::PlayerMovement),
                ComponentKind::PlayerMovement => Some(ComponentKind::Weapon),
                ComponentKind::Weapon => Some(ComponentKind::DescriptorProvenance),
                ComponentKind::DescriptorProvenance => Some(ComponentKind::Mesh),
                ComponentKind::Mesh => Some(ComponentKind::Health),
                ComponentKind::Health => Some(ComponentKind::Agent),
                ComponentKind::Agent => Some(ComponentKind::Brain),
                ComponentKind::Brain => Some(ComponentKind::KinematicMover),
                ComponentKind::KinematicMover => Some(ComponentKind::TriggerVolume),
                ComponentKind::TriggerVolume => Some(ComponentKind::AmmoReserve),
                ComponentKind::AmmoReserve => Some(ComponentKind::Spawner),
                ComponentKind::Spawner => Some(ComponentKind::EntityState),
                ComponentKind::EntityState => Some(ComponentKind::DeferredEffect),
                ComponentKind::DeferredEffect => Some(ComponentKind::Inventory),
                ComponentKind::Inventory => Some(ComponentKind::Touchable),
                ComponentKind::Touchable => Some(ComponentKind::Projectile),
                ComponentKind::Projectile => Some(ComponentKind::HitVolume),
                ComponentKind::HitVolume => Some(ComponentKind::MapOrdinal),
                ComponentKind::MapOrdinal => Some(ComponentKind::Immersion),
                ComponentKind::Immersion => Some(ComponentKind::Teleporter),
                ComponentKind::Teleporter => Some(ComponentKind::ProjectileTrap),
                ComponentKind::ProjectileTrap => Some(ComponentKind::GhostLink),
                ComponentKind::GhostLink => Some(ComponentKind::DefenseLayers),
                ComponentKind::DefenseLayers => Some(ComponentKind::AttackPool),
                ComponentKind::AttackPool => Some(ComponentKind::Seam),
                ComponentKind::Seam => Some(ComponentKind::StatusPresence),
                ComponentKind::StatusPresence => Some(ComponentKind::EmissiveVolume),
                ComponentKind::EmissiveVolume => Some(ComponentKind::WeaponSpeed),
                ComponentKind::WeaponSpeed => Some(ComponentKind::ItemSpawn),
                ComponentKind::ItemSpawn => None,
            }
        }

        // Walk the full chain from the first variant, asserting each.
        let mut current = Some(ComponentKind::Transform);
        let mut visited = 0usize;
        while let Some(kind) = current {
            assert_eq!(
                component_kind_discriminant(kind),
                kind as u16,
                "discriminant must equal enum layout for {kind:?}"
            );
            assert_eq!(
                kind as usize, visited,
                "component discriminants must be gapless"
            );
            visited += 1;
            current = next_kind(kind);
        }
        // The successor chain visited every variant exactly once.
        assert_eq!(
            visited,
            ComponentKind::COUNT,
            "the successor walk must cover every ComponentKind variant"
        );
    }

    // --- Round-trip: Transform -> WireTransform -> ComponentValue::Transform
    // preserves position and rotation in [x, y, z, w] order. ---
    #[test]
    fn transform_wire_round_trip_preserves_position_and_rotation() {
        let original = sample_transform();
        let wire = transform_to_wire(&original);

        // Wire stores position in xyz and rotation in [x, y, z, w] order.
        assert!((wire.position[0] - original.position.x).abs() < EPSILON);
        assert!((wire.position[1] - original.position.y).abs() < EPSILON);
        assert!((wire.position[2] - original.position.z).abs() < EPSILON);
        assert!((wire.rotation[0] - original.rotation.x).abs() < EPSILON);
        assert!((wire.rotation[1] - original.rotation.y).abs() < EPSILON);
        assert!((wire.rotation[2] - original.rotation.z).abs() < EPSILON);
        assert!((wire.rotation[3] - original.rotation.w).abs() < EPSILON);

        // Inverse conversion rebuilds the engine Transform from the wire mirror.
        let rebuilt = wire_to_transform(&wire);

        assert!((rebuilt.position - original.position).length() < EPSILON);
        // angle_between is 0 when rotations match.
        assert!(rebuilt.rotation.angle_between(original.rotation) < 1e-4);
        // Phase 2 replicates scale; it must round-trip through the wire mirror.
        assert!((rebuilt.scale - original.scale).length() < EPSILON);
    }

    // Regression: the production host accept seam never spawned the slot-owned pawn.
    // `main.rs`'s `HandshakeOutcome::Accepted` arm only called `register_client`, and
    // `host_handle_lifecycle` reads only `ServerPoll.lifecycle` (which never carries an
    // accept) — so no remote pawn was spawned, no `NetworkId` allocated, nothing entered
    // the replicable set, and nothing replicated in production. The unit lifecycle tests
    // passed only by calling `on_slot_accepted` directly, bypassing this seam. This test
    // drives the accept through `host_handle_accept` — the exact helper the production
    // `HandshakeOutcome::Accepted` arm invokes — and asserts the pawn exists, is
    // replicable, and carries an allocated NetworkId. A future regression that drops the
    // accept-spawn wiring fails here.

    // Regression: processing all exits before all entries let a same-poll
    // Participating -> Demoted sequence spawn a pawn for the final Admitted state.

    // Regression: `client_drive_time_sync` once emitted a probe without recording
    // its sample id, so the estimator's provenance guard rejected every echo and
    // the clock never initialized (a silent client-side freeze). `maybe_send_probe`
    // fuses send+record; this drives that production helper and proves the matching
    // echo initializes the estimator.
    #[test]
    fn time_sync_probe_records_issued_id_so_echo_initializes_estimator() {
        let mut time_sync = ClientTimeSync::new();

        // Emit a probe through the production path (the 5 Hz cadence fires on the
        // first call). This must record the issued sample id with the estimator.
        let req = time_sync
            .maybe_send_probe(0)
            .expect("the first probe fires immediately");

        // The server's echo for that exact sample id must pass the provenance guard
        // and fold in, leaving the estimator initialized.
        let echo = req.echo(600, 0);
        assert!(
            time_sync.estimator.ingest_echo(&echo, 0),
            "an echo for an issued sample id must be accepted"
        );
        assert!(
            time_sync.estimated_server_tick().is_some(),
            "the estimator initializes after a recorded probe's echo is folded in"
        );
    }

    // Ghost links read link state at the exact tick remotes present at, so the
    // reported render tick must be the one the interpolation sampled with.
    #[test]
    fn client_sample_interpolation_reports_the_render_tick_remotes_were_sampled_at() {
        let record = |baseline_id, x: f32| EntityRecord::FullBaseline {
            assist_facts: None,
            action_prompt: None,
            network_id: 7,
            baseline_id,
            last_processed_client_tick: None,
            local_player: false,
            entity_class: None,
            active_weapon_archetype: None,
            npc_equipment: None,
            projectile_presentation: None,
            presentation_binding: None,
            rays_pass: false,
            takes_up_space: None,
            weapon_action: None,
            weapon_mode: 0,
            components: vec![ComponentPayload::Transform(WireTransform {
                position: [x, 0.0, 0.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
                scale: [1.0, 1.0, 1.0],
            })],
        };
        let mut registry = EntityRegistry::new();
        let mut replication = ClientReplication::new();
        // Each sample's x is its own server tick, so the presented x names the
        // tick the buffer was sampled at.
        for (sequence, tick) in [(0u32, 500u32), (1, 700)] {
            replication.apply_snapshot(
                &mut registry,
                &SnapshotMessage {
                    sequence,
                    server_tick: tick,
                    records: vec![record(sequence + 1, tick as f32)],
                    state_schema_fingerprint: [0; 32],
                    state_records: Vec::new(),
                    faction_sentiment_record: None,
                    friendly_fire_record: None,
                    ghost_audio: None,
                    sky_controls: None,
                    server_script_time: 0.0,
                    level_tick: 0,
                },
            );
        }
        let pre_sync = client_sample_interpolation(
            &mut registry,
            &mut replication,
            &ClientTimeSync::new(),
            &mut InterpolationDelayState::new(),
            1.0 / 60.0,
            1.0,
            1.0,
        );
        assert_eq!(
            pre_sync.render_server_tick, None,
            "no clock before time sync"
        );

        let mut time_sync = ClientTimeSync::new();
        let request = time_sync.maybe_send_probe(0).expect("first probe fires");
        assert!(time_sync.estimator.ingest_echo(&request.echo(600, 0), 0));
        let inputs = client_sample_interpolation(
            &mut registry,
            &mut replication,
            &time_sync,
            &mut InterpolationDelayState::new(),
            1.0 / 60.0,
            1.0,
            1.0,
        );
        let render_tick = inputs
            .render_server_tick
            .expect("synced clock names a tick");
        assert!(render_tick > 500.0 && render_tick < 700.0, "{render_tick}");
        let id = replication.entity_for_network_id(NetworkId(7)).unwrap();
        let presented = registry.interpolated_transform(id, 1.0).unwrap().position.x;
        assert!(
            (f64::from(presented) - render_tick).abs() < 1e-2,
            "sampled at {presented}, reported {render_tick}"
        );
    }

    #[test]
    fn pre_sync_interpolation_uses_held_remote_walk_rate() {
        use postretro_entities::components::mesh::{
            AnimationState, DEFAULT_CROSSFADE_MS, InterruptPolicy, MeshAnimation, MeshComponent,
            RATE_MIN, resolve_pending_animation_stamps,
        };
        use std::collections::HashMap;

        let mut registry = EntityRegistry::new();
        let mut replication = ClientReplication::new();
        replication.apply_snapshot(
            &mut registry,
            &SnapshotMessage {
                sequence: 0,
                server_tick: 100,
                records: vec![EntityRecord::FullBaseline {
                    assist_facts: None,
                    action_prompt: None,
                    network_id: 7,
                    baseline_id: 1,
                    last_processed_client_tick: None,
                    local_player: false,
                    entity_class: None,
                    active_weapon_archetype: None,
                    npc_equipment: None,
                    projectile_presentation: None,
                    presentation_binding: None,
                    rays_pass: false,
                    takes_up_space: None,
                    weapon_action: None,
                    weapon_mode: 0,
                    components: vec![ComponentPayload::Transform(WireTransform {
                        position: [4.0, 0.0, 0.0],
                        rotation: [0.0, 0.0, 0.0, 1.0],
                        scale: [1.0, 1.0, 1.0],
                    })],
                }],
                state_schema_fingerprint: [0; 32],
                state_records: Vec::new(),
                faction_sentiment_record: None,
                friendly_fire_record: None,
                ghost_audio: None,
                sky_controls: None,
                server_script_time: 0.0,
                level_tick: 0,
            },
        );
        let id = *replication
            .map()
            .get(&NetworkId(7))
            .expect("remote baseline is mapped");
        let mut states = HashMap::new();
        states.insert(
            "locomotion".to_string(),
            AnimationState {
                clip: "Locomotion".to_string(),
                looping: true,
                crossfade_ms: DEFAULT_CROSSFADE_MS,
                interrupt: InterruptPolicy::Smooth,
                travel_speed: None,
                max_playback_rate: None,
                scale_with_speed: true,
                playback_rate: None,
                clip_index: None,
                glow: None,
            },
        );
        registry
            .set_component(
                id,
                MeshComponent::animated(
                    "models/remote_enemy/scene.gltf".to_string(),
                    MeshAnimation::new(states, "locomotion".to_string()),
                ),
            )
            .unwrap();
        resolve_pending_animation_stamps(&mut registry, 0.0);
        replication.cache_remote_enemy_walk_playback(
            NetworkId(7),
            Some(client::RemoteEnemyWalkPlayback::base(
                60.0,
                "locomotion",
                None,
            )),
        );

        let time_sync = ClientTimeSync::new();
        let mut delay = InterpolationDelayState::new();
        client_sample_interpolation(
            &mut registry,
            &mut replication,
            &time_sync,
            &mut delay,
            1.0 / 60.0,
            1.0,
            1.0,
        );

        let animation = registry
            .get_component::<MeshComponent>(id)
            .unwrap()
            .animation
            .as_ref()
            .unwrap();
        assert!(
            (animation.rate - RATE_MIN).abs() < EPSILON,
            "without an estimated server tick, the held displayed pose has zero speed"
        );
        assert!(
            (registry.interpolated_transform(id, 1.0).unwrap().position.x - 4.0).abs() < EPSILON,
            "pre-sync sampling must not invent a render tick or move the held baseline pose"
        );
    }

    // Regression: pre-sync presentation returned empty pose inputs, so a remote
    // avatar began at neutral pitch and snapped when the first clock echo arrived.
    #[test]
    fn pre_sync_interpolation_exposes_only_newest_held_remote_player_pitch() {
        let movement_payload = |aim_pitch| {
            ComponentPayload::PlayerMovementState(WirePlayerMovementState {
                life_state: 255,
                life_state_elapsed_ticks: 0,
                life_state_table_revision: 0,
                assistable: false,
                teleport: Default::default(),
                knockback_velocity: [0.0; 3],
                push_velocity: [0.0; 3],
                velocity: [12.0, 0.0, 4.0],
                ground: postretro_net::wire::WireGroundRef::World,
                air_jumps_remaining: 1,
                air_dashes_remaining: 1,
                dash_cooldown_ms: 0.0,
                air_ticks: 0,
                movement_state: WireMovementState::Normal,
                coyote_timer_ms: 0.0,
                jump_buffer_timer_ms: 0.0,
                jump_spent: false,
                swim_reentry_latched: false,
                capsule_half_height: 0.8,
                capsule_eye_height: 1.5,
                aim_pitch,
            })
        };
        let record = |baseline_id, transform_x, aim_pitch| EntityRecord::FullBaseline {
            assist_facts: None,
            action_prompt: None,
            network_id: 7,
            baseline_id,
            last_processed_client_tick: None,
            local_player: false,
            entity_class: Some("player".to_string()),
            active_weapon_archetype: None,
            npc_equipment: None,
            projectile_presentation: None,
            presentation_binding: None,
            rays_pass: false,
            takes_up_space: None,
            weapon_action: None,
            weapon_mode: 0,
            components: vec![
                ComponentPayload::Transform(WireTransform {
                    position: [transform_x, 0.0, 0.0],
                    rotation: [0.0, 0.0, 0.0, 1.0],
                    scale: [1.0, 1.0, 1.0],
                }),
                movement_payload(aim_pitch),
            ],
        };

        let mut registry = EntityRegistry::new();
        let mut replication = ClientReplication::new();
        replication.apply_snapshot(
            &mut registry,
            &SnapshotMessage {
                sequence: 0,
                server_tick: 100,
                records: vec![record(1, 2.0, -0.35)],
                state_schema_fingerprint: [0; 32],
                state_records: Vec::new(),
                faction_sentiment_record: None,
                friendly_fire_record: None,
                ghost_audio: None,
                sky_controls: None,
                server_script_time: 0.0,
                level_tick: 0,
            },
        );
        replication.apply_snapshot(
            &mut registry,
            &SnapshotMessage {
                sequence: 1,
                server_tick: 110,
                records: vec![record(2, 4.0, 0.6)],
                state_schema_fingerprint: [0; 32],
                state_records: Vec::new(),
                faction_sentiment_record: None,
                friendly_fire_record: None,
                ghost_audio: None,
                sky_controls: None,
                server_script_time: 0.0,
                level_tick: 0,
            },
        );
        replication.cache_remote_player_locomotion(
            NetworkId(7),
            Some(client::RemotePlayerLocomotionReference::idle_and_walk_forward(60.0)),
        );

        let inputs = client_sample_interpolation(
            &mut registry,
            &mut replication,
            &ClientTimeSync::new(),
            &mut InterpolationDelayState::new(),
            1.0 / 60.0,
            1.0,
            1.0,
        );

        assert_eq!(inputs.aim_pitches.get(&NetworkId(7)), Some(&0.6));
        assert!(
            inputs.heading_yaws.is_empty(),
            "held presentation has no motion-derived heading"
        );
        let id = replication.entity_for_network_id(NetworkId(7)).unwrap();
        assert!(
            (registry.interpolated_transform(id, 1.0).unwrap().position.x - 4.0).abs() < EPSILON,
            "pre-sync presentation holds the newest applied transform"
        );
    }

    // --- Issue 3b: the listen host's OWN pawn replicates outbound ---------------

    use crate::scripting::builtins::spawn_from_player_starts;
    use crate::scripting::map_entity::MapEntity;
    use postretro_entities::components::mesh::MeshComponent;
    use postretro_entities::{EntityTypeDescriptor, MeshDescriptor};
    use postretro_foundation::{
        AirParams, CapsuleParams, FallParams, GroundParams, PlayerMovementDescriptor, SlopeParams,
        SpeedParams, ViewFeelParams,
    };
    use postretro_net::replication::{ServerReplication, typed_records};
    use postretro_net::wire::EntityRecord;

    /// A minimal `"player"` descriptor carrying a movement component, mirroring the
    /// lifecycle-test fixture so `spawn_from_player_starts` materializes a real
    /// `PlayerMovement` pawn and marks it the local player (the host's own pawn).
    fn host_player_descriptor() -> EntityTypeDescriptor {
        EntityTypeDescriptor {
            life_states: None,
            ghost: false,
            faction: None,
            tolerance: None,
            canonical_name: Some("player".to_string()),
            inventory: None,
            light: None,
            emitter: None,
            npc_movement: None,
            movement: Some(PlayerMovementDescriptor {
                sounds: None,
                shared: SlopeParams::footing_only(45.0).into(),
                capsule: CapsuleParams {
                    radius: 0.4,
                    half_height: 0.8,
                    eye_height: 0.5,
                },
                ground: GroundParams {
                    speed: SpeedParams {
                        walk: 7.0,
                        run: 11.0,
                        crouch: 3.0,
                    },
                    accel: 10.0,
                    step_height: 0.3,
                    friction: GroundParams::DEFAULT_FRICTION,
                    stop_speed: GroundParams::DEFAULT_STOP_SPEED,
                },
                air: AirParams {
                    forward_steer: 0.0,
                    accel: 0.7,
                    max_control_speed: 0.5,
                    bunny_hop: false,
                    jumps: 0,
                    jump_velocity: 5.5,
                    climb_jump_cap: 5.5,
                    jump_ceiling: 0.0,
                },
                fall: FallParams {
                    terminal_velocity: 40.0,
                },
                stuck_stop_enabled: PlayerMovementDescriptor::DEFAULT_STUCK_STOP_ENABLED,
                stuck_stop_threshold: PlayerMovementDescriptor::DEFAULT_STUCK_STOP_THRESHOLD,
                dash: None,
                forgiveness: None,
                crouch: None,
                slide: None,
                swim: None,
                vault: None,
                view_feel: None,
            }),
            weapon: None,
            weapon_speed: None,
            touchable: None,
            mesh: Some(MeshDescriptor {
                model: "models/exo_red/model.gltf".to_string(),
                shadow_only: true,
                attachments: Default::default(),
                shadow_bias_scale: 1.0,
                animations: Default::default(),
                default_state: None,
                locomotion: None,
                mounts: None,
                glow: None,
            }),
            health: None,
            behavior: None,
            equipment: None,
            arms: None,
        }
    }

    fn host_player_spawn_placement() -> MapEntity {
        MapEntity {
            map_ordinal: None,
            classname: "player_spawn".to_string(),
            origin: glam::Vec3::new(5.0, 1.0, -2.0),
            angles: glam::Vec3::ZERO,
            key_values: std::collections::HashMap::new(),
            tags: vec![],
        }
    }

    /// Spawn the host's own boot pawn exactly as `install_level_payload` does, returning
    /// the marked `local_player_pawn` `EntityId`.
    fn spawn_host_boot_pawn(registry: &mut EntityRegistry) -> EntityId {
        let descriptors = [host_player_descriptor()];
        let placement = [host_player_spawn_placement()];
        spawn_from_player_starts(&placement, &descriptors, registry, None);
        let pawn = registry
            .local_player_pawn()
            .expect("the host boot pawn is marked the local player");
        assert!(
            registry
                .get_component::<MeshComponent>(pawn)
                .expect("descriptor player mesh materializes without a snapshot")
                .shadow_only,
            "the single-player/listen-host descriptor path attaches the body shadow mesh"
        );
        pawn
    }

    // Regression: the listen host used full descriptor materialization for joined
    // slot pawns, retaining the local-view `shadowOnly` bit and hiding every peer
    // avatar from the host's forward pass.
    #[test]
    fn listen_host_joined_player_avatar_is_forward_visible() {
        let mut registry = EntityRegistry::new();
        let mut allocator = NetworkIdAllocator::new();
        let mut replicable = ReplicableSet::new();
        let mut slot_pawns = SlotPawns::new();
        let mut queues = HostCommandQueues::new();
        let mut owners = MovementOwners::new();
        let mut weapon_owners = WeaponOwners::new();
        let mut open_shots = OpenAuthorizedShots::default();
        let mut pending_hits = PendingHitDeclarations::default();
        let mut weaponless_logged = std::collections::HashSet::new();
        let descriptors = [host_player_descriptor()];
        let spawn_points = [host_player_spawn_placement()];
        const CLIENT_ID: u64 = 77;

        host_handle_accept_descriptor_at_placement(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut slot_pawns,
            &mut queues,
            &mut owners,
            &mut weapon_owners,
            &mut open_shots,
            &mut pending_hits,
            &mut weaponless_logged,
            CLIENT_ID,
            &spawn_points,
            0,
            &descriptors,
            None,
            None,
        );

        let pawn = slot_pawns.pawn_for(CLIENT_ID).expect("join spawns pawn");
        assert!(
            !registry
                .get_component::<MeshComponent>(pawn)
                .expect("joined player carries descriptor mesh")
                .shadow_only,
            "shadowOnly is a local-view exception; the listen host sees joined peers forward"
        );
    }

    // Issue 3b: after host setup the host's own pawn is registered in the ReplicableSet
    // with a NetworkId, and `produce_owned_snapshots` emits a VALID NON-local movement
    // record for it — owner None (so `local_player` false for any recipient), no ack
    // (`last_processed_client_tick` None), carrying Transform + PlayerMovementState +
    // entity_class. It is NEVER local for any recipient and is NOT double-registered on
    // a second install.
    #[test]
    fn host_own_pawn_replicates_as_non_local_movement_record() {
        let mut registry = EntityRegistry::new();
        let pawn = spawn_host_boot_pawn(&mut registry);

        let mut allocator = NetworkIdAllocator::new();
        let mut replicable = ReplicableSet::new();
        let mut host_pawn: Option<EntityId> = None;
        let mut weapon_owners = WeaponOwners::new();

        // Register the host's own pawn for outbound replication (the production seam:
        // `App::host_register_own_pawn_after_install`).
        host_register_own_pawn(
            &mut allocator,
            &mut replicable,
            &mut host_pawn,
            &mut weapon_owners,
            pawn,
        );

        // It is in the replicable set, tracked, and carries an allocated NetworkId.
        assert!(
            replicable.contains(pawn),
            "the host's own pawn is registered for replication"
        );
        assert_eq!(host_pawn, Some(pawn), "the host pawn is tracked for reload");
        let net_id = allocator.stamp(pawn);

        // The host pawn has NO owner mapping (it is driven locally, never command-queued)
        // and NO resolved cursor — produce it with empty owners / queues.
        let owners = MovementOwners::new();
        let queues = HostCommandQueues::new();
        let owned =
            produce_owned_snapshots(&registry, &replicable, &mut allocator, &owners, &queues);
        assert_eq!(owned.len(), 1, "exactly the host's own pawn replicates");
        let snap = &owned[0];
        assert_eq!(snap.network_id, net_id.0, "stamped with its NetworkId");

        // Owner None -> local_player false for EVERY recipient; no ack cursor.
        assert_eq!(
            snap.owner_client_id, None,
            "the host pawn has no remote owner (never local_player on any recipient)"
        );
        assert_eq!(
            snap.last_processed_client_tick, None,
            "the host pawn is not command-driven, so it carries no ack cursor"
        );

        // Carries Transform + PlayerMovementState (the movement subset the producer
        // attaches for a live PlayerMovementComponent).
        assert_eq!(
            snap.components.len(),
            2,
            "host pawn replicates Transform + PlayerMovementState"
        );
        assert!(
            snap.components
                .iter()
                .any(|c| matches!(c, ComponentPayload::Transform(_))),
            "carries a Transform payload"
        );
        assert!(
            snap.components
                .iter()
                .any(|c| matches!(c, ComponentPayload::PlayerMovementState(_))),
            "carries a PlayerMovementState payload"
        );

        // The record is a VALID non-local movement record on the wire: ingest into the
        // tracker and encode for a sample recipient. `local_player` must be false (the
        // recipient is not the owner — there is no owner) and the boot pawn's descriptor
        // class must be present so the client can materialize its remote avatar.
        const RECIPIENT: u64 = 7;
        let mut replication = ServerReplication::new();
        replication.register_client(RECIPIENT);
        let owned2 =
            produce_owned_snapshots(&registry, &replicable, &mut allocator, &owners, &queues);
        replication.ingest_tick(owned2);
        let encoded = replication
            .encode_for_client(RECIPIENT, 1)
            .expect("registered recipient encodes");
        // `typed_records` runs the wire validation; a malformed record would error here.
        let records = typed_records(&encoded);
        let host_record = records
            .iter()
            .find(|r| match r {
                EntityRecord::FullBaseline { network_id, .. }
                | EntityRecord::Delta { network_id, .. } => *network_id == net_id.0,
                _ => false,
            })
            .expect("the host pawn reaches the recipient as a valid record");
        let (local_player, entity_class) = match host_record {
            EntityRecord::FullBaseline {
                local_player,
                entity_class,
                ..
            }
            | EntityRecord::Delta {
                local_player,
                entity_class,
                ..
            } => (*local_player, entity_class.clone()),
            _ => panic!("host pawn record is a movement baseline/delta"),
        };
        assert!(
            !local_player,
            "the host pawn is NEVER marked local_player for any recipient"
        );
        assert_eq!(
            entity_class.as_deref(),
            Some("pawn:player"),
            "the host boot pawn carries the descriptor class needed for remote presentation"
        );

        let mut client_registry = EntityRegistry::new();
        let mut client_replication = ClientReplication::new();
        let client_outcome = client_replication.apply_snapshot(
            &mut client_registry,
            &SnapshotMessage {
                sequence: 1,
                server_tick: 1,
                records,
                state_schema_fingerprint: [0u8; 32],
                state_records: Vec::new(),
                faction_sentiment_record: None,
                friendly_fire_record: None,
                ghost_audio: None,
                sky_controls: None,
                server_script_time: 0.0,
                level_tick: 0,
            },
        );
        let remote = client_outcome
            .remote_entities
            .first()
            .expect("host pawn baseline asks the client to materialize its remote presentation");
        assert_eq!(remote.entity_class, "pawn:player");
        assert!(snapshot_apply::materialize_remote_entities(
            &client_outcome.remote_entities,
            &[host_player_descriptor()],
            &mut client_registry,
            &mut client_replication,
            1,
            None,
            &crate::scripting_systems::hit_zones::HitZoneStore::new(),
            &Default::default(),
        ));
        let mesh = client_registry
            .get_component::<MeshComponent>(remote.entity_id)
            .expect("client materializes the host pawn descriptor mesh");
        assert!(
            !mesh.shadow_only,
            "the peer-facing host avatar is forward-visible rather than owner shadow-only"
        );
    }

    // Issue 3b: a second install (level reload) re-registers the freshly-spawned host
    // pawn and unregisters the stale one — it never double-registers, and the replicable
    // set never names a despawned id.
    #[test]
    fn host_own_pawn_not_double_registered_on_reload() {
        let mut registry = EntityRegistry::new();
        let mut allocator = NetworkIdAllocator::new();
        let mut replicable = ReplicableSet::new();
        let mut host_pawn: Option<EntityId> = None;
        let mut weapon_owners = WeaponOwners::new();

        // First install.
        let first = spawn_host_boot_pawn(&mut registry);
        let first_weapon = registry.spawn(Transform::default());
        set_active_inventory(&mut registry, first, first_weapon);
        host_register_own_pawn(
            &mut allocator,
            &mut replicable,
            &mut host_pawn,
            &mut weapon_owners,
            first,
        );
        assert!(replicable.contains(first));
        assert_eq!(
            active_wieldable_for_pawn(&registry, first),
            Some(first_weapon)
        );

        // Re-registering the SAME pawn (idempotent install) keeps exactly one entry.
        host_register_own_pawn(
            &mut allocator,
            &mut replicable,
            &mut host_pawn,
            &mut weapon_owners,
            first,
        );
        let count_after_idempotent = replicable.iter().count();
        assert_eq!(
            count_after_idempotent, 1,
            "re-registering the same host pawn does not double-register"
        );

        // A level reload: despawn the old pawn and spawn a fresh one (distinct EntityId).
        registry.despawn(first).expect("old host pawn despawns");
        registry.clear_for_level_unload();
        let second = spawn_host_boot_pawn(&mut registry);
        assert_ne!(first, second, "the reloaded host pawn is a distinct entity");

        host_register_own_pawn(
            &mut allocator,
            &mut replicable,
            &mut host_pawn,
            &mut weapon_owners,
            second,
        );
        assert_eq!(host_pawn, Some(second), "tracks the fresh host pawn");
        assert!(
            !replicable.contains(first),
            "the stale host pawn is unregistered on reload"
        );
        assert!(
            replicable.contains(second),
            "the fresh host pawn is registered"
        );
        assert_eq!(
            replicable.iter().count(),
            1,
            "exactly one host pawn is registered after reload"
        );

        let second_weapon = registry.spawn(Transform::default());
        set_active_inventory(&mut registry, second, second_weapon);
        host_register_own_pawn(
            &mut allocator,
            &mut replicable,
            &mut host_pawn,
            &mut weapon_owners,
            second,
        );
        assert_eq!(
            active_wieldable_for_pawn(&registry, second),
            Some(second_weapon)
        );
        assert_eq!(
            host_unregister_own_pawn(
                &mut allocator,
                &mut replicable,
                &mut host_pawn,
                &mut weapon_owners,
            ),
            Some(second),
            "a replacement map without a player spawn unregisters the old host pawn"
        );
        assert_eq!(host_pawn, None);
        assert!(!replicable.contains(second));
    }

    // Issue 3a: `remote_entity_positions` for a Host endpoint sources the overlay from
    // the host's authoritative ReplicableSet (non-empty when pawns are registered);
    // the Client endpoint still sources its own NetworkId -> EntityId map.
    #[cfg(feature = "dev-tools")]
    #[test]
    fn remote_entity_positions_host_sources_replicable_set() {
        // Build a real Host endpoint (binds an ephemeral UDP socket), then move its
        // replicable set out, populate it, and move it back — registering two
        // authoritative pawns at known positions.
        let mut registry = EntityRegistry::new();
        let a = registry.spawn(Transform {
            position: Vec3::new(1.0, 2.0, 3.0),
            ..Transform::default()
        });
        let b = registry.spawn(Transform {
            position: Vec3::new(-4.0, 0.0, 5.0),
            ..Transform::default()
        });

        let mut host = NetEndpoint::from_role(&NetRole::Host { port: 0 }, None)
            .expect("host endpoint constructs")
            .expect("host role yields an endpoint");
        let NetEndpoint::Host { replicable, .. } = &mut host else {
            panic!("from_role(Host) must yield a Host endpoint");
        };
        replicable.register(a);
        replicable.register(b);

        let mut positions = netcode_remote_positions(&host, &registry);
        positions.sort_by(|p, q| p.x.partial_cmp(&q.x).unwrap());
        assert_eq!(
            positions,
            vec![Vec3::new(-4.0, 0.0, 5.0), Vec3::new(1.0, 2.0, 3.0)],
            "the host overlay sources the registered authoritative pawns' positions"
        );

        // A Client endpoint with an empty NetworkId -> EntityId map sources its own
        // (empty) map, NOT the host set — confirming the per-endpoint branch.
        let client = NetEndpoint::from_role(
            &NetRole::Connect {
                addr: SocketAddr::from((Ipv4Addr::LOCALHOST, 1)),
            },
            None,
        )
        .expect("client endpoint constructs")
        .expect("connect role yields an endpoint");
        assert!(
            netcode_remote_positions(&client, &registry).is_empty(),
            "a client with no mapped entities draws nothing (client-map path, not host)"
        );

        registry
            .set_component(
                a,
                MeshComponent::stateless("models/avatar.gltf".to_string()),
            )
            .expect("host fixture entity remains live");
        assert_eq!(
            netcode_remote_positions(&host, &registry),
            vec![Vec3::new(-4.0, 0.0, 5.0)],
            "a rendered host avatar does not also receive a fallback capsule"
        );
    }

    // Regression: the client dev-tools overlay used to draw every mapped entity,
    // including the local predicted pawn. That duplicated the player capsule at the
    // prediction/reconcile seam and made the overlay look like a production jitter.
    #[cfg(feature = "dev-tools")]
    #[test]
    fn remote_entity_positions_client_excludes_local_predicted_pawn() {
        let mut registry = EntityRegistry::new();
        let mut client = NetEndpoint::from_role(
            &NetRole::Connect {
                addr: SocketAddr::from((Ipv4Addr::LOCALHOST, 1)),
            },
            None,
        )
        .expect("client endpoint constructs")
        .expect("connect role yields an endpoint");

        let remote = {
            let NetEndpoint::Client { replication, .. } = &mut client else {
                panic!("from_role(Connect) must yield a Client endpoint");
            };
            replication.apply_snapshot(
                &mut registry,
                &SnapshotMessage {
                    sequence: 0,
                    server_tick: 10,
                    records: vec![
                        postretro_net::wire::EntityRecord::FullBaseline {
                            assist_facts: None,
                            action_prompt: None,
                            network_id: 7,
                            baseline_id: 1,
                            last_processed_client_tick: None,
                            local_player: true,
                            entity_class: Some("player".to_string()),
                            active_weapon_archetype: None,
                            npc_equipment: None,
                            projectile_presentation: None,
                            presentation_binding: None,
                            rays_pass: false,
                            takes_up_space: None,
                            weapon_action: None,
                            weapon_mode: 0,
                            components: vec![
                                ComponentPayload::Transform(WireTransform {
                                    position: [3.0, 0.0, 0.0],
                                    rotation: [0.0, 0.0, 0.0, 1.0],
                                    scale: [1.0, 1.0, 1.0],
                                }),
                                ComponentPayload::PlayerMovementState(WirePlayerMovementState {
                                    life_state: 255,
                                    life_state_elapsed_ticks: 0,
                                    life_state_table_revision: 0,
                                    assistable: false,
                                    teleport: Default::default(),
                                    knockback_velocity: [0.0; 3],
                                    push_velocity: [0.0; 3],
                                    velocity: [0.0, 0.0, 0.0],
                                    ground: postretro_net::wire::WireGroundRef::World,
                                    air_jumps_remaining: 1,
                                    air_dashes_remaining: 1,
                                    dash_cooldown_ms: 0.0,
                                    air_ticks: 0,
                                    movement_state: WireMovementState::Normal,
                                    coyote_timer_ms: 0.0,
                                    jump_buffer_timer_ms: 0.0,
                                    jump_spent: false,
                                    swim_reentry_latched: false,
                                    capsule_half_height: 0.8,
                                    capsule_eye_height: 1.5,
                                    aim_pitch: 0.0,
                                }),
                            ],
                        },
                        postretro_net::wire::EntityRecord::FullBaseline {
                            assist_facts: None,
                            action_prompt: None,
                            network_id: 8,
                            baseline_id: 1,
                            last_processed_client_tick: None,
                            local_player: false,
                            entity_class: None,
                            active_weapon_archetype: None,
                            npc_equipment: None,
                            projectile_presentation: None,
                            presentation_binding: None,
                            rays_pass: false,
                            takes_up_space: None,
                            weapon_action: None,
                            weapon_mode: 0,
                            components: vec![ComponentPayload::Transform(WireTransform {
                                position: [9.0, 0.0, 0.0],
                                rotation: [0.0, 0.0, 0.0, 1.0],
                                scale: [1.0, 1.0, 1.0],
                            })],
                        },
                    ],
                    state_schema_fingerprint: [0u8; 32],
                    state_records: Vec::new(),
                    faction_sentiment_record: None,
                    friendly_fire_record: None,
                    ghost_audio: None,
                    sky_controls: None,
                    server_script_time: 0.0,
                    level_tick: 0,
                },
            );
            replication
                .map()
                .get(&NetworkId(8))
                .copied()
                .expect("remote baseline mapped")
        };

        assert_eq!(
            netcode_remote_positions(&client, &registry),
            vec![Vec3::new(9.0, 0.0, 0.0)],
            "client remote overlay excludes the local predicted pawn"
        );

        // AC 16 (coop--remote-presentation-timeline): an undrawn remote gets
        // no capsule marker; shown again it gets one at its raw pose.
        registry.set_drawn(remote, false).unwrap();
        assert!(
            netcode_remote_positions(&client, &registry).is_empty(),
            "an undrawn remote has no capsule marker"
        );
        registry.set_drawn(remote, true).unwrap();
        assert_eq!(
            netcode_remote_positions(&client, &registry),
            vec![Vec3::new(9.0, 0.0, 0.0)]
        );

        registry
            .set_component(
                remote,
                MeshComponent::stateless("models/avatar.gltf".to_string()),
            )
            .expect("remote remains live after materialization");
        assert!(
            netcode_remote_positions(&client, &registry).is_empty(),
            "a remote with a materialized mesh no longer needs a diagnostic capsule"
        );
    }

    /// Local alias so the dev-tools-gated test reads the same symbol the caller uses.
    #[cfg(feature = "dev-tools")]
    fn netcode_remote_positions(endpoint: &NetEndpoint, registry: &EntityRegistry) -> Vec<Vec3> {
        remote_entity_positions(endpoint, registry)
    }

    // The client apply state machine (spawn, mutate-in-place, despawn, non-finite
    // drop, baseline repair, sequence tracking, ack production) is tested in the
    // `client` submodule, which owns that path. This module's tests cover the wire
    // conversions, the discriminant drift guard, and CLI parsing.

    // --- Argv parsing: default / --host / --connect, coexisting with the map path. ---
    fn argv(parts: &[&str]) -> Vec<String> {
        std::iter::once("postretro")
            .chain(parts.iter().copied())
            .map(String::from)
            .collect()
    }

    #[test]
    fn parse_default_is_single_player() {
        let config = parse_net_config(&argv(&[])).unwrap();
        assert_eq!(config.role, NetRole::SinglePlayer);
    }

    #[test]
    fn parse_host_without_port_uses_default() {
        let config = parse_net_config(&argv(&["--host"])).unwrap();
        assert_eq!(
            config.role,
            NetRole::Host {
                port: DEFAULT_HOST_PORT
            }
        );
    }

    #[test]
    fn parse_host_with_port() {
        let config = parse_net_config(&argv(&["--host", "30000"])).unwrap();
        assert_eq!(config.role, NetRole::Host { port: 30000 });
        let inline = parse_net_config(&argv(&["--host=40000"])).unwrap();
        assert_eq!(inline.role, NetRole::Host { port: 40000 });
    }

    #[test]
    fn parse_connect_with_addr() {
        let config = parse_net_config(&argv(&["--connect", "127.0.0.1:27015"])).unwrap();
        assert_eq!(
            config.role,
            NetRole::Connect {
                addr: "127.0.0.1:27015".parse().unwrap()
            }
        );
    }

    #[test]
    fn parse_connect_missing_addr_is_error() {
        assert!(parse_net_config(&argv(&["--connect"])).is_err());
        assert!(parse_net_config(&argv(&["--connect", "not-an-addr"])).is_err());
    }

    #[test]
    fn parse_host_refuses_port_zero() {
        for args in [&["--host", "0"][..], &["--host=0"][..]] {
            let err = parse_net_config(&argv(args)).unwrap_err();
            assert!(err.0.contains("port 0"), "{args:?}: {err}");
        }
    }

    #[test]
    fn parse_connect_refuses_ipv6_with_a_clear_message() {
        for value in [
            "[::1]:27015",
            "[2001:db8::1]:27015",
            "[::ffff:127.0.0.1]:27015",
        ] {
            let err = parse_net_config(&argv(&["--connect", value])).unwrap_err();
            assert!(err.0.contains("IPv6"), "{value}: {err}");
            assert!(err.0.contains(value), "{value}: {err}");
        }
        let inline = parse_net_config(&argv(&["--connect=[::1]:27015"])).unwrap_err();
        assert!(inline.0.contains("IPv6"));
    }

    // AC F1: the menu and `--connect` share one grammar. A portless IPv4
    // address dials the default; IPv6, hostnames and malformed text refuse.
    #[test]
    fn join_address_grammar_takes_ipv4_with_an_optional_port() {
        assert_eq!(
            parse_join_address("192.168.1.20").unwrap(),
            SocketAddr::from(([192, 168, 1, 20], DEFAULT_HOST_PORT))
        );
        assert_eq!(
            parse_join_address(" 10.0.0.2:30000 ").unwrap(),
            SocketAddr::from(([10, 0, 0, 2], 30000))
        );
        for bad in [
            "",
            "10.0.0",
            "10.0.0.2:",
            "10.0.0.2:99999",
            "10.0.0.2:0",
            "::1",
            "[::1]:27015",
            "localhost",
            "example.com:27015",
        ] {
            assert!(parse_join_address(bad).is_err(), "`{bad}` refuses");
        }
        let config = parse_net_config(&argv(&["--connect", "127.0.0.1"])).unwrap();
        assert_eq!(
            config.role,
            NetRole::Connect {
                addr: SocketAddr::from(([127, 0, 0, 1], DEFAULT_HOST_PORT))
            }
        );
    }

    // AC P-m: `--password` serves both roles, inline or as the next argument.
    #[test]
    fn parse_password_for_either_role() {
        let host = parse_net_config(&argv(&["--host", "--password", "p"])).unwrap();
        assert_eq!(
            host.role,
            NetRole::Host {
                port: DEFAULT_HOST_PORT
            }
        );
        assert_eq!(host.password.as_deref(), Some("p"));
        let client = parse_net_config(&argv(&["--password=p", "--connect", "10.0.0.2"])).unwrap();
        assert_eq!(client.password.as_deref(), Some("p"));
        assert!(!format!("{client:?}").contains("\"p\""), "Debug hides it");
        assert!(parse_net_config(&argv(&["--password"])).is_err());
        assert!(parse_net_config(&argv(&["--password", "--connect", "10.0.0.2"])).is_err());
        assert_eq!(parse_net_config(&argv(&[])).unwrap().password, None);
    }

    #[test]
    fn parse_host_and_connect_are_mutually_exclusive() {
        assert!(parse_net_config(&argv(&["--host", "--connect", "127.0.0.1:1"])).is_err());
    }
}

pub fn send_activation_outcome(
    server: &mut NetServer,
    client_id: u64,
    outcome: wire::ActivationOutcome,
) {
    server.send_input(
        client_id,
        wire::encode(&wire::ServerMessage::ActivationOutcomes(vec![outcome])),
    );
}

#[cfg(test)]
mod activation_harness_test;
#[cfg(test)]
mod coop_resource_limits_tests;
#[cfg(test)]
mod dynamic_health_max_tests;
#[cfg(test)]
mod resource_seed_and_carry_tests;
