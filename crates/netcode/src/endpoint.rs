// Network endpoint ownership and lifecycle resets.
// See: context/lib/networking.md

use super::*;
use std::collections::BTreeMap;

use postretro_combat_model::{EnvironmentTuning, TuningPayload};
use postretro_foundation::{PlayerMovementDescriptor, Seat};
use postretro_net::wire::JoinSeedValue;

#[cfg(feature = "dev-tools")]
pub use postretro_net::lag_proxy::LagProfile;

/// The active network endpoint held by `App`. `None` for single-player; a
/// `Host`/`Client` variant once the role's transport is constructed.
///
/// Construction can fail (socket bind, transport init); failures are logged at
/// the call site and degrade to single-player (the field stays `None`) so a
/// netcode setup error never blocks boot.
// The host endpoint necessarily retains several live replication maps. Boxing
// those individually would add indirection to its hot lifecycle paths without
// reducing the singleton's meaningful footprint.
#[allow(clippy::large_enum_variant)]
pub enum NetEndpoint {
    /// Listen server plus the host-side `EntityId -> NetworkId` allocator. The
    /// `NetServer` is boxed: it is by far the largest endpoint payload (the renet
    /// connection layer + netcode transport), so an unboxed variant would inflate
    /// every `NetEndpoint` to its size (clippy::large_enum_variant). Boxing keeps
    /// the enum compact; the endpoint is a per-process singleton, so the extra
    /// indirection is paid once.
    Host {
        server: Box<NetServer>,
        /// Boxed to keep the endpoint variants compact. It remains owned by the
        /// host endpoint with the slot lifecycle it serves.
        allocator: Box<NetworkIdAllocator>,
        /// Monotonic fixed-simulation tick stamp written into each snapshot.
        /// Advanced once per completed host fixed tick, not once per network send.
        tick: u32,
        /// Last fixed tick that emitted a snapshot batch. Redraws may run the
        /// send path again without advancing `tick`; they must not emit or sample
        /// owner-private projection twice for that tick.
        last_emitted_snapshot_tick: Option<u32>,
        /// Phase 2 per-client replication tracker (acked baselines, deltas,
        /// tombstones, refresh queue), keyed by `NetworkId`. Registry-blind: fed
        /// owned wire-mirror snapshots, never the registry.
        replication: Box<ServerReplication>,
        /// The Phase 2 replicable set: entities explicitly registered as
        /// authoritative networked gameplay objects (slot pawns, demo mover).
        replicable: ReplicableSet,
        /// Task 4 connection-lifecycle state: the slot -> remote-pawn `EntityId`
        /// map. An accepted client gets one slot-owned inert pawn here; a closed
        /// slot despawns it. Owned alongside `allocator`/`replicable` because the
        /// accept/close cleanup mutates all three together.
        slot_pawns: SlotPawns,
        /// M15 Phase 3 host authoritative command queues, keyed by client id. Inbound
        /// `ClientMessage::Input` is sanitized + queued here; the movement stage
        /// resolves one command per pawn per fixed tick via the deterministic gap
        /// policy.
        command_queues: HostCommandQueues,
        /// M15 Phase 3 movement-authority owner map: `EntityId -> owning client id`.
        /// Stamps `owner_client_id` + the resolved cursor onto each owned pawn's
        /// snapshot so the net crate can derive per-recipient `local_player`.
        owners: MovementOwners,
        /// E16 host dirty attachment queue. Fire, owner-private projections, snapshot
        /// archetypes, and hit-declaration ingest resolve a pawn's active weapon from
        /// its `Inventory`; this queue only schedules mesh attachment refreshes.
        weapon_owners: WeaponOwners,
        /// E16 host-authorized shots that are still open for a future client HIT
        /// declaration. Keyed by deterministic `ShotId`; Task 6 validates ownership
        /// and retires entries from this store.
        open_shots: OpenAuthorizedShots,
        /// Presentation-only projectile copies for remote observers. Their flight
        /// state is host-local; clients receive transforms, descriptor class,
        /// frozen visual scale and shot identity.
        projectile_presentations: projectile_presentation::HostProjectilePresentations,
        /// E16 client HIT declarations received before the matching fixed-sim FIRE
        /// authorization has opened its shot. Flushed after host weapon simulation
        /// records authorized shots. Hitscan declarations may settle then;
        /// projectile declarations stay queued until a later host tick.
        pending_hit_declarations: PendingHitDeclarations,
        /// De-dup latch for weaponless remote pawns that try to fire. Missing weapons
        /// are a normal descriptor state, so this logs once per pawn rather than as an
        /// error every tick.
        weaponless_fire_logged: std::collections::HashSet<EntityId>,
        /// The listen host's OWN player pawn, registered for OUTBOUND replication
        /// only (M15 Phase 3, issue 3b). The host pawn is driven LOCALLY by
        /// `simulate_tick`/`local_movement_pawn` exactly as in single-player — it is
        /// never command-queued, predicted, or reconciled. This field only tracks
        /// the registered pawn `EntityId` so a level reload can unregister the stale
        /// pawn before registering the freshly-spawned one (the registry bumps the
        /// generation on despawn, so the reloaded pawn is a distinct entity). `None`
        /// until the first level install registers the host pawn, and on maps with no
        /// player_spawn (a headless/observer host).
        ///
        /// Its snapshot carries `owner_client_id = None` (no remote owner), so the
        /// per-recipient `local_player` flag is false for EVERY client — clients treat
        /// it as a normal remote pawn (interpolated, drawn as a capsule). No second
        /// local-player marker exists; the host pawn stays the host's own
        /// `local_player_pawn` registry-side and is replicated outbound, that is all.
        host_pawn: Option<EntityId>,
        /// Live descriptor-world entities registered by the shared classifier.
        /// Ownership/component changes prune membership before each snapshot.
        descriptor_entities: std::collections::HashSet<EntityId>,
        /// PRL-loaded kinematic movers registered for outbound replication. Clients
        /// bind these by `mover_id` to their already-loaded local mover entities
        /// rather than spawning from the baseline.
        loaded_movers: std::collections::HashSet<EntityId>,
        /// Installed teleporter regions registered for authoritative arming.
        loaded_teleporters: std::collections::HashSet<EntityId>,
        /// Installed ghost links registered for always-on link-state replication.
        loaded_ghost_links: std::collections::HashSet<EntityId>,
        /// Task 6 Phase 2 net-demo fixture. When the demo path is active
        /// (`POSTRETRO_NET_DEMO_MOVER=1`), the host spawns one deterministic
        /// AI-less mover ([`DemoMover`]) and stores its `EntityId` here; each tick
        /// it is driven along its parametric loop and replicated like any other
        /// authoritative object. `None` when the demo path is off (production /
        /// ordinary host) or before the first tick spawns it. Not a gameplay
        /// archetype — it carries no script/FGD surface.
        demo_mover: DemoMoverState,
        /// M15 Phase 3.5 replicated-state production: the deterministic replicated-slot
        /// schema (built once from the live `SlotTable`) and the registry-blind
        /// `ServerStateReplication` tracker. The frame send path ingests this frame's
        /// projected values and produces per-client state records spliced into the
        /// entity snapshot envelope. Boxed to keep the variant compact.
        state_slots: Box<state_slots::HostStateReplication>,
        /// Last authoritative tuning sent for each participating slot.
        last_sent_tuning: SentTuning,
        /// Per-connection persisted values received during parity. The engine
        /// owns this buffer because applying a seed requires the slot registry.
        join_seeds: HostJoinSeeds,
        missing_identity_warned: bool,
        /// Fix B: delay-buffered presentation of connected-client pawns, keyed by
        /// `NetworkId` — the same buffer type and key the client uses for remotes.
        /// The host records each client pawn's authoritative `Transform` per fixed
        /// tick and, per render frame, samples a delayed fractional target to present
        /// the pawn smoothly (see `netcode::host_presentation`). Registry-blind of the
        /// wire: it holds engine `Transform`s, not wire mirrors.
        client_pawn_presentation: RemoteInterpolationBuffer,
        /// Each connected client's weapon and what it does, on the same delayed tick
        /// as its pawn's pose.
        client_pawn_weapons: HostPawnWeapons,
    },
    /// Client plus the Phase 2 client replication state (the `NetworkId -> EntityId`
    /// map, per-entity baseline table, pending-repair set, sequence tracking). The
    /// `NetClient` and replication tracker are boxed to keep this variant compact.
    Client {
        client: Box<NetClient>,
        replication: Box<ClientReplication>,
        /// Task 5 time-sync substrate: the 5 Hz probe sender, the clock/jitter
        /// estimator (consumed by Task 6 interpolation), and the production
        /// monotonic clock the estimator reads through.
        time_sync: Box<ClientTimeSync>,
        /// Remote-entity interpolation delay feedback. Time-sync jitter sets the
        /// baseline delay; recent buffer starvation temporarily raises it.
        interpolation_delay: InterpolationDelayState,
        /// M15 Phase 3 client-side movement prediction for the local pawn: the
        /// command + predicted-state ring, the armed `NetworkId -> EntityId`
        /// baseline, and the forward-prediction tick. Long-lived prediction state
        /// lives here (and in `prediction.rs`), never on `App` (source-layout gate).
        prediction: ClientPrediction,
        /// M15 Phase 3.5 replicated-state apply: the deterministic schema (identical to
        /// the server's, built once from the live `SlotTable`) and the per-slot held
        /// baseline. The snapshot receive path validates the whole state batch against
        /// the schema and applies it all-or-nothing through the store-write path before
        /// the UI read snapshot is built.
        state_slots: Box<state_slots::ClientStateApply>,
        /// Host-resolved values the client predicts with. The generation lets the
        /// movement materializer rebuild after a staged host retune without relying
        /// on Control/Snapshot ordering. Dropped at demotion and at level unload,
        /// since it carries the host's level environment.
        tuning: Option<Box<TuningPayload>>,
        life_state_tables: crate::life_state_tables::LifeStateTables,
        tuning_generation: u64,
        applied_movement_tuning_generation: u64,
        next_switch_declaration_id: u32,
        pending_switch_declarations: VecDeque<PendingSwitchDeclaration>,
        /// Latest roster received from the host. This survives level
        /// changes with the endpoint and feeds the client-local UI projection.
        session_status: ClientSessionStatus,
        /// The latest spawn-pose hint. Session state: the level-scoped reset
        /// and demotion leave it, and it goes with the endpoint.
        spawn_pose_hint: crate::ClientSpawnPoseHint,
    },
}

/// Client-owned view of the latest session roster.
///
/// The wire shape carries each seat's display name and status but never a
/// claim's player id. The client retains it as one value so `session_id`, own
/// seat, open-seat count and the seats' rows cannot drift across separate
/// presentation fields.
#[derive(Debug, Default)]
pub struct ClientSessionStatus {
    roster: Option<SessionRosterMessage>,
}

impl ClientSessionStatus {
    /// Replace the retained publication. Returns whether its observable status
    /// changed, allowing presentation diagnostics to avoid duplicate lines.
    pub(crate) fn retain(&mut self, roster: SessionRosterMessage) -> bool {
        let changed = self.roster.as_ref() != Some(&roster);
        self.roster = Some(roster);
        changed
    }

    #[must_use]
    pub fn open_seats(&self) -> Option<u32> {
        self.roster.as_ref().map(|roster| roster.open_seats)
    }

    /// The latest roster's seats, in seat order; empty before the first.
    #[must_use]
    pub fn entries(&self) -> &[postretro_net::wire::RosterEntry] {
        self.roster
            .as_ref()
            .map_or(&[], |roster| roster.entries.as_slice())
    }

    #[must_use]
    pub fn local_seat(&self) -> Option<Seat> {
        self.roster
            .as_ref()
            .and_then(|roster| roster.your_seat)
            .map(Seat)
    }
}

const SESSION_OPEN_SEATS_SLOT: &str = "session.openSeats";

pub fn apply_client_session_roster(
    session_status: &mut ClientSessionStatus,
    slot_table: &mut SlotTable,
    roster: SessionRosterMessage,
) -> (bool, u32) {
    let changed = session_status.retain(roster);
    let open_seats = session_status
        .open_seats()
        .expect("retaining a roster publishes its open-seat count");
    slot_table
        .get_mut(SESSION_OPEN_SEATS_SLOT)
        .expect("engine state catalog declares session.openSeats")
        .write_value(Some(postretro_entities::SlotValue::Number(
            open_seats as f32,
        )));
    (changed, open_seats)
}

#[derive(Debug, Default)]
pub struct ClientApplyFrameOutcome {
    /// One latest accepted generation-change sample per remote pawn this frame.
    pub observed_teleports: Vec<crate::netcode::interpolation::ObservedTeleport>,
    /// Ordered adopted cuts from this frame's accepted own-pawn records.
    pub local_teleport_adoptions: Vec<crate::netcode::prediction::LocalTeleportAdoption>,
    /// The local pawn, when a reconcile this frame wrote it before its first record
    /// had merged: a camera hold at its eye, with no cue, view turn or carry change.
    pub local_first_record_hold: Option<EntityId>,
    pub materialized_remote_entity_presentation: bool,
    pub armed_local_pawn: Option<ClientArmedLocalPawn>,
    /// At least one replicated state-slot value was committed this frame.
    pub replicated_state_changed: bool,
    /// Owner-private weapon values committed this frame, each with the host
    /// wieldable slot it describes; a value no snapshot carried is `None`.
    pub owner_private_weapon: crate::weapon::ReplicatedWeaponProjection,
    /// Final authoritative mover correction per mover received this frame.
    /// App consumes these after snapshot apply to refresh the live carry table.
    pub mover_corrections: Vec<client::MoverCorrection>,
    /// One (acknowledged input tick, committed `player.assistProgress`) pair
    /// per accepted snapshot that yields a sample, in receive order.
    pub assist_progress_samples: Vec<client::AssistProgressSample>,
    /// Every own-pawn reconcile this frame, in apply order, for the relay
    /// harness: production reads only the offset it seeds.
    #[cfg(test)]
    pub(crate) local_corrections: Vec<LocalCorrectionSample>,
    /// Every snapshot this frame applied, in apply order, with the mover
    /// corrections it made, for the relay harness: [`Self::mover_corrections`]
    /// keeps only the last per mover.
    #[cfg(test)]
    pub(crate) applied_snapshots: Vec<AppliedSnapshotSample>,
}

/// One applied snapshot as the receive path ran it.
#[cfg(test)]
#[derive(Debug, Clone)]
pub(crate) struct AppliedSnapshotSample {
    pub(crate) server_tick: u32,
    /// Whether it was the newest snapshot yet accepted (not overtaken).
    pub(crate) accepted_newest: bool,
    /// The input tick its own-pawn record acked, if it carried one.
    pub(crate) acked_tick: Option<u32>,
    /// The newest command the client had stamped when it applied: the clock
    /// floors its unacked count at zero against this when the ack passes it.
    pub(crate) newest_sent: u32,
    pub(crate) mover_corrections: Vec<client::MoverCorrection>,
    /// The predicted tick its mover records stepped to: the clock after this
    /// snapshot's rebase.
    pub(crate) predicted_tick: Option<u32>,
    /// Whether it applied in a participation entry's first frame (the silent set).
    pub(crate) entry_set: bool,
    /// The input-playout record it carried: the depth and target lead control
    /// reads.
    pub(crate) input_playout: Option<postretro_net::wire::WireInputPlayout>,
}

/// One own-pawn reconcile as the receive path ran it: the distance from the
/// predicted pose to the reconciled one, and how reconcile classified it.
#[cfg(test)]
#[derive(Debug, Clone, Copy)]
pub(crate) struct LocalCorrectionSample {
    pub(crate) server_tick: u32,
    pub(crate) acked_tick: Option<u32>,
    pub(crate) magnitude: f32,
    pub(crate) class: crate::netcode::prediction::CorrectionClass,
    /// The first record's silent adoption, which is a camera hold rather than a
    /// smoothed correction.
    pub(crate) first_record_adoption: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientArmedLocalPawn {
    pub entity_id: EntityId,
    /// Canonical descriptor name, decoded from the replicated presentation classifier.
    pub entity_class: Option<String>,
}

/// The production monotonic clock: the engine's `Instant` frame clock exposed as
/// a [`MonotonicClock`] so the estimator reads elapsed microseconds since this
/// origin, never wall-clock. A standalone field on [`ClientTimeSync`] so reading
/// it never aliases the `sender`/`estimator` borrows.
pub(crate) struct EngineClock {
    origin: std::time::Instant,
    /// A test-driven clock in place of `origin`, so a relay harness runs the
    /// production probe/echo path on its virtual time.
    #[cfg(any(test, feature = "test-support"))]
    virtual_now_us: Option<std::sync::Arc<std::sync::atomic::AtomicU64>>,
}

impl MonotonicClock for EngineClock {
    fn now_micros(&self) -> u64 {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(now) = &self.virtual_now_us {
            return now.load(std::sync::atomic::Ordering::Relaxed);
        }
        // Saturate at u64::MAX rather than panic on the (practically unreachable)
        // overflow of microseconds since process start.
        self.origin.elapsed().as_micros().min(u128::from(u64::MAX)) as u64
    }
}

/// Client-side time-sync state: the 5 Hz probe sender, the clock/jitter
/// estimator (consumed by Task 6 interpolation), and the production monotonic
/// clock both read through.
pub struct ClientTimeSync {
    activation_outcomes: std::collections::VecDeque<postretro_net::wire::ActivationOutcome>,
    weapon_cues: VecDeque<wire::WeaponCue>,
    /// Menus the host opened on this client, for the frame's command drain.
    open_menus: Vec<wire::ServerOpenMenu>,
    /// Switch outcomes from this frame's Input drain, resolved against the
    /// pending declaration chain in arrival order before activation outcomes.
    switch_outcomes: VecDeque<SwitchOutcome>,
    /// The owner's unacknowledged selection presses and the host's answers.
    pub attack_mode_selections: crate::ClientAttackModeSelections,
    /// The host's newest accepts, kept past the outcome drains.
    pub accepts: crate::ClientAccepts,
    pub(crate) clock: EngineClock,
    sender: TimeSyncSender,
    pub(crate) estimator: ClockEstimator,
}

impl Default for ClientTimeSync {
    fn default() -> Self {
        Self::new()
    }
}

impl ClientTimeSync {
    /// Client time sync reading `now_us` as its monotonic clock.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_virtual_clock(now_us: std::sync::Arc<std::sync::atomic::AtomicU64>) -> Self {
        let mut time_sync = Self::new();
        time_sync.clock.virtual_now_us = Some(now_us);
        time_sync
    }

    pub fn new() -> Self {
        Self {
            clock: EngineClock {
                origin: std::time::Instant::now(),
                #[cfg(any(test, feature = "test-support"))]
                virtual_now_us: None,
            },
            activation_outcomes: std::collections::VecDeque::new(),
            weapon_cues: VecDeque::new(),
            open_menus: Vec::new(),
            switch_outcomes: VecDeque::new(),
            attack_mode_selections: Default::default(),
            accepts: Default::default(),
            sender: TimeSyncSender::new(),
            // The engine sim runs at 60 Hz; the estimator converts microseconds to
            // ticks at the same rate so its offset is in sim ticks.
            estimator: ClockEstimator::new(timesync::DEFAULT_MICROS_PER_TICK),
        }
    }

    pub(crate) fn retain_activation_outcomes(
        &mut self,
        outcomes: Vec<postretro_net::wire::ActivationOutcome>,
    ) {
        for outcome in outcomes {
            if !crate::wire_convert::valid_activation_outcome(&outcome) {
                continue;
            }
            self.accepts.note_activation(&outcome);
            if self.activation_outcomes.len() == 64 {
                self.activation_outcomes.pop_front();
            }
            self.activation_outcomes.push_back(outcome);
        }
    }
    pub fn drain_activation_outcomes(
        &mut self,
    ) -> impl Iterator<Item = postretro_net::wire::ActivationOutcome> + '_ {
        self.activation_outcomes.drain(..)
    }

    pub(crate) fn retain_weapon_cues(&mut self, cues: Vec<wire::WeaponCue>) {
        for cue in cues {
            if !cue.is_valid() {
                continue;
            }
            // No intake cap: mid-session no cue is dropped unfired. The client
            // drains this queue every frame into the held-cue store, which is
            // the bound and presents its earliest cue rather than drop one.
            self.weapon_cues.push_back(cue);
        }
    }

    pub fn drain_weapon_cues(&mut self) -> impl Iterator<Item = wire::WeaponCue> + '_ {
        self.weapon_cues.drain(..)
    }

    pub(crate) fn retain_open_menu(&mut self, menu: wire::ServerOpenMenu) {
        self.open_menus.push(menu);
    }

    pub fn drain_open_menus(&mut self) -> Vec<wire::ServerOpenMenu> {
        std::mem::take(&mut self.open_menus)
    }

    /// Facts retained by the real Input drain before owner settlement.
    #[cfg(any(test, feature = "test-support"))]
    pub fn switch_outcomes_for_test(&self) -> impl Iterator<Item = SwitchOutcome> + '_ {
        self.switch_outcomes.iter().copied()
    }

    pub(crate) fn retain_switch_outcome(&mut self, outcome: SwitchOutcome) {
        if let SwitchOutcome::Accepted(accepted) = outcome {
            self.accepts.note_switch(accepted);
        }
        self.switch_outcomes.push_back(outcome);
    }

    pub(crate) fn drain_switch_outcomes(&mut self) -> impl Iterator<Item = SwitchOutcome> + '_ {
        self.switch_outcomes.drain(..)
    }

    /// Drop Input facts that belong to a world or participation now gone.
    fn clear_retired_input_facts(&mut self) {
        self.weapon_cues.clear();
        self.open_menus.clear();
        self.switch_outcomes.clear();
        self.attack_mode_selections.clear();
        self.accepts.clear();
    }

    /// Emit a 5 Hz probe if the cadence is due, recording the issued `sample_id`
    /// with the estimator in the same step. Sending and recording are fused here so
    /// a caller cannot queue a probe whose echo the estimator's provenance guard
    /// would then reject as never-issued — which would silently freeze the clock
    /// estimate. Returns the request to encode and send, or `None` when not due.
    pub(crate) fn maybe_send_probe(&mut self, client_tick: u32) -> Option<TimeSyncRequest> {
        let req = self.sender.maybe_send(&self.clock, client_tick)?;
        self.estimator.record_sent(req.sample_id);
        Some(req)
    }

    /// The smoothed server-tick estimate for the current local time, for the
    /// interpolation sampling path. `None` until the first echo has been folded in.
    pub fn estimated_server_tick(&self) -> Option<f64> {
        self.estimator
            .is_initialized()
            .then(|| self.estimator.estimated_server_tick(&self.clock))
    }

    /// Smoothed round-trip time, unavailable until a real echo initializes sync.
    pub fn rtt_micros(&self) -> Option<f64> {
        self.estimator
            .is_initialized()
            .then(|| self.estimator.rtt_micros())
    }

    /// The smoothed jitter estimate in microseconds, for interpolation delay
    /// sizing. `None` until the first echo has been folded in.
    pub(crate) fn jitter_micros(&self) -> Option<f64> {
        self.estimator
            .is_initialized()
            .then(|| self.estimator.jitter_micros())
    }
}

/// Old-world reliable facts must not wait for a replacement world. A switch
/// outcome dropped here may reach a pending chain not yet cleared: a suspend
/// retracts parity without an unload, and the Holding it provokes clears the
/// chain at least a round trip later. Nothing stays stuck, because that Holding
/// clears the declaration the dropped outcome answered. Separately, the host's
/// epoch filter drops any declaration still on the old epoch, so none is
/// answered into the new participation.
pub(crate) fn discard_world_less_input(client: &mut NetClient, time_sync: &mut ClientTimeSync) {
    let _ = client.drain_input();
    time_sync.clear_retired_input_facts();
}

/// The world-independent result of advancing a live network endpoint.
///
/// World-less frames intentionally retain host lifecycle events for the engine:
/// a level transition can demote a slot while no world exists. Snapshot apply,
/// prediction, state-crossing detection, and command draining are deliberately
/// absent here; those operations have no meaningful target without a world.
#[must_use = "world-less host lifecycle events must be handled by the engine"]
pub enum WorldLessPoll {
    /// Host-side gate verdicts and lifecycle transitions produced by this poll.
    Host(ServerPoll),
    /// A client transport advance plus every typed server Control message that
    /// arrived during it. The App routes these after the endpoint borrow ends.
    Client(Vec<ServerControlMessage>),
    /// The transport failed after logging its diagnostic. Keep the frame alive,
    /// matching the Running-path error handling.
    Failed,
}

impl NetEndpoint {
    /// Connected-client state needed by main-thread-only private persistence.
    /// The roster's seat is session-scoped and selects a live value only; the
    /// persistence key remains the local durable player claim.
    #[must_use]
    pub fn client_per_owner_save_context(&self) -> Option<(bool, bool, Option<Seat>)> {
        let Self::Client {
            client,
            session_status,
            ..
        } = self
        else {
            return None;
        };
        Some((
            client.is_connected(),
            client.is_participating(),
            session_status.local_seat(),
        ))
    }

    /// Construct the endpoint for `role`, or `Ok(None)` for single-player.
    ///
    /// The netcode clock origin is `SystemTime::now()` since the unix epoch
    /// (`NetServer::new`/`NetClient::new` contract); a client's clock then skips
    /// its first poll's `dt`, so it trails wall time by the boot stall. Client user data is carried
    /// unchanged into the immutable netcode authentication token. Returns the
    /// transport error for the caller to log and fall back to single-player.
    pub fn from_role(
        role: &NetRole,
        user_data: Option<[u8; NETCODE_USER_DATA_BYTES]>,
    ) -> Result<Option<NetEndpoint>, String> {
        match role {
            NetRole::SinglePlayer => Ok(None),
            NetRole::Host { port } => {
                let bind_addr = SocketAddr::from((Ipv4Addr::UNSPECIFIED, *port));
                let socket = UdpSocket::bind(bind_addr)
                    .map_err(|e| format!("host bind {bind_addr} failed: {e}"))?;
                let public_addr = socket
                    .local_addr()
                    .map_err(|e| format!("host local_addr failed: {e}"))?;
                // Dev builds relay every session through the lag proxy, which
                // takes over the public socket; it forwards unimpaired until a
                // profile is set.
                #[cfg(feature = "dev-tools")]
                let server =
                    NetServer::new_behind_lag_proxy(socket, public_addr, MAX_CLIENTS, now(), None);
                #[cfg(not(feature = "dev-tools"))]
                let server = NetServer::new(socket, public_addr, MAX_CLIENTS, now(), None);
                let server = server.map_err(|e| format!("host transport init failed: {e}"))?;
                Ok(Some(NetEndpoint::Host {
                    server: Box::new(server),
                    allocator: Box::new(NetworkIdAllocator::new()),
                    tick: 0,
                    last_emitted_snapshot_tick: None,
                    replication: Box::new(ServerReplication::new()),
                    replicable: ReplicableSet::new(),
                    slot_pawns: SlotPawns::new(),
                    command_queues: HostCommandQueues::new(),
                    owners: MovementOwners::new(),
                    weapon_owners: WeaponOwners::new(),
                    open_shots: OpenAuthorizedShots::new(),
                    projectile_presentations:
                        projectile_presentation::HostProjectilePresentations::default(),
                    pending_hit_declarations: PendingHitDeclarations::new(),
                    weaponless_fire_logged: std::collections::HashSet::new(),
                    host_pawn: None,
                    descriptor_entities: std::collections::HashSet::new(),
                    loaded_movers: std::collections::HashSet::new(),
                    loaded_teleporters: std::collections::HashSet::new(),
                    loaded_ghost_links: std::collections::HashSet::new(),
                    demo_mover: DemoMoverState::from_env(),
                    state_slots: Box::new(state_slots::HostStateReplication::new()),
                    last_sent_tuning: SentTuning::default(),
                    join_seeds: HostJoinSeeds::default(),
                    missing_identity_warned: false,
                    client_pawn_presentation: RemoteInterpolationBuffer::default(),
                    client_pawn_weapons: HostPawnWeapons::default(),
                }))
            }
            NetRole::Connect { addr } => {
                // Bind an ephemeral local socket on the same address family.
                let bind_addr = SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0));
                let socket =
                    UdpSocket::bind(bind_addr).map_err(|e| format!("client bind failed: {e}"))?;
                // Client id is arbitrary under unsecure auth; use the wall clock
                // so two clients on one host do not collide.
                let client_id = now().as_nanos() as u64;
                #[cfg(feature = "dev-tools")]
                let client = NetClient::new_behind_lag_proxy(
                    socket,
                    *addr,
                    client_id,
                    now(),
                    None,
                    user_data,
                );
                #[cfg(not(feature = "dev-tools"))]
                let client = NetClient::new(socket, *addr, client_id, now(), None, user_data);
                let client = client.map_err(|e| format!("client transport init failed: {e}"))?;
                Ok(Some(NetEndpoint::Client {
                    client: Box::new(client),
                    replication: Box::new(ClientReplication::new()),
                    time_sync: Box::new(ClientTimeSync::new()),
                    interpolation_delay: InterpolationDelayState::new(),
                    prediction: ClientPrediction::new(),
                    state_slots: Box::new(state_slots::ClientStateApply::new()),
                    tuning: None,
                    life_state_tables: Default::default(),
                    tuning_generation: 0,
                    applied_movement_tuning_generation: 0,
                    next_switch_declaration_id: 0,
                    pending_switch_declarations: VecDeque::new(),
                    session_status: ClientSessionStatus::default(),
                    spawn_pose_hint: Default::default(),
                }))
            }
        }
    }

    #[cfg(feature = "dev-tools")]
    fn lag_proxy(&self) -> Option<&postretro_net::lag_proxy::LagProxy> {
        match self {
            Self::Host { server, .. } => server.lag_proxy(),
            Self::Client { client, .. } => client.lag_proxy(),
        }
    }

    /// The lag proxy's live impairment, applied to each direction of every
    /// link this endpoint carries. `None` only for an endpoint built without
    /// the proxy.
    #[cfg(feature = "dev-tools")]
    #[must_use]
    pub fn lag_profile(&self) -> Option<LagProfile> {
        self.lag_proxy()
            .map(postretro_net::lag_proxy::LagProxy::profile)
    }

    /// Change the lag proxy's impairment; a no-op for an endpoint built
    /// without the proxy. Datagrams already in flight keep their arrival
    /// times; the new profile applies to later ones.
    #[cfg(feature = "dev-tools")]
    pub fn set_lag_profile(&mut self, profile: LagProfile) {
        if let Some(proxy) = self.lag_proxy() {
            proxy.set_profile(profile);
        }
    }

    /// A client's smoothed time-sync round trip, through any lag proxy. `None`
    /// for a host, or before the first echo.
    #[cfg(feature = "dev-tools")]
    #[must_use]
    pub fn measured_rtt(&self) -> Option<Duration> {
        let Self::Client { time_sync, .. } = self else {
            return None;
        };
        time_sync
            .rtt_micros()
            .and_then(|micros| Duration::try_from_secs_f64(micros / 1_000_000.0).ok())
    }

    pub fn set_mod_identity(&mut self, id: String, version: String) {
        match self {
            Self::Host { server, .. } => server.set_mod_identity(id, version),
            Self::Client { client, .. } => client.set_mod_identity(id, version),
        }
    }

    /// The session password: a host challenges every joiner for it unless it
    /// is empty, and a client answers a challenge with it. Only its derived
    /// key is kept.
    pub fn set_session_password(&mut self, password: &str) {
        match self {
            Self::Host { server, .. } => server.set_session_password(password),
            Self::Client { client, .. } => client.set_session_password(password),
        }
    }

    /// A debug no-start-script session otherwise looks exactly like a stalled
    /// pending handshake. Emit the operator-facing warning once when a peer has
    /// actually arrived, rather than noisily at boot before anyone connects.
    pub fn warn_once_if_mod_identity_missing(&mut self) {
        let Self::Host {
            server,
            missing_identity_warned,
            ..
        } = self
        else {
            return;
        };
        if !*missing_identity_warned && server.has_connected_clients() && !server.has_mod_identity()
        {
            log::warn!("[Net] no mod identity installed");
            *missing_identity_warned = true;
        }
    }

    pub fn set_mod_digest(&mut self, digest: [u8; 32]) {
        match self {
            Self::Host { server, .. } => server.set_mod_digest(Some(digest)),
            Self::Client { client, .. } => client.set_mod_digest(Some(digest)),
        }
    }

    pub fn set_level_parity(&mut self, level: Option<(String, [u8; 32])>) {
        match self {
            Self::Host { server, .. } => server.set_level_parity(level),
            Self::Client { client, .. } => client.set_level_parity(level),
        }
    }

    /// Publish the level install this peer has revealed, or `None` to retract
    /// it at unload and suspend. A host records its own reveal; a client
    /// declares its reveal to the host. A slot participates only once both
    /// peers have revealed the host's installed level. A host's own reveal is
    /// always of its current install, so it keeps only the identity.
    pub fn set_revealed_level(&mut self, level: Option<postretro_net::wire::RevealedLevel>) {
        match self {
            Self::Host { server, .. } => {
                server.set_revealed_level(level.map(|revealed| revealed.identity));
            }
            Self::Client { client, .. } => client.set_revealed_level(level),
        }
    }

    /// Install the client-owned per-owner persistence seed, and the joining
    /// character's loadout, to send with the next parity declaration. This is
    /// intentionally a no-op for hosts.
    pub fn set_join_seed(
        &mut self,
        slots: BTreeMap<String, JoinSeedValue>,
        loadout: Option<postretro_net::wire::CarriedLoadoutWire>,
    ) {
        if let Self::Client { client, .. } = self {
            client.set_join_seed(slots, loadout);
        }
    }

    /// At a client's own leave, ask its host for this seat's final character.
    /// Returns whether the request went out: never on a host, nor on a
    /// connection that is not live.
    pub fn request_final_character(&mut self) -> bool {
        match self {
            Self::Client { client, .. } => client.request_final_character(),
            Self::Host { .. } => false,
        }
    }

    pub fn set_relevel_catalog_id(&mut self, catalog_id: Option<String>) {
        if let Self::Host { server, .. } = self {
            server.set_relevel_catalog_id(catalog_id);
        }
    }

    /// As [`Self::set_relevel_catalog_id`], for the level past the seam the
    /// host left the last one by.
    pub fn set_relevel_through_seam(&mut self, catalog_id: String) {
        if let Self::Host { server, .. } = self {
            server.set_relevel_through_seam(catalog_id);
        }
    }

    /// Advance transport work that remains valid when no level world is
    /// installed: socket I/O, keepalive, and handshake/gate processing.
    ///
    /// The registry argument intentionally reserves the game-logic-owned
    /// control-drain seam. The currently available transport advance never
    /// mutates it: world-less polling must not apply snapshots, simulate,
    /// predict, detect state crossings, or drain commands. Task 4's typed
    /// Control router and Task 7's demotion handling use this same borrow.
    pub fn poll_world_less(
        &mut self,
        dt: Duration,
        registry: &mut EntityRegistry,
    ) -> WorldLessPoll {
        let _ = registry;
        match self {
            NetEndpoint::Host { server, .. } => match server.update(dt) {
                Ok(poll) => WorldLessPoll::Host(poll),
                Err(err) => {
                    log::error!("[Net] host update failed: {err}");
                    WorldLessPoll::Failed
                }
            },
            NetEndpoint::Client {
                client, time_sync, ..
            } => {
                // `NetClient::update` reports the failure once, naming the host.
                let failed = client.update(dt).is_err();
                // A world-less frame can never apply snapshots. Drain current-
                // epoch bytes too: otherwise a snapshot queued between unload
                // and replacement install can mutate the new world later.
                discard_world_less_snapshots(client);
                discard_world_less_input(client, time_sync);
                // Control drains even on a failed update: a host's closing
                // cause and final character arrive with its disconnect.
                let controls = client.drain_control();
                if failed && controls.is_empty() {
                    WorldLessPoll::Failed
                } else {
                    WorldLessPoll::Client(controls)
                }
            }
        }
    }

    /// Reset connected-client state derived from the old level, preserving the
    /// transport connection. Previously-known `NetworkId`s immediately request fresh
    /// full baselines so unchanged acked remotes are not lost after the local registry
    /// is cleared. Replicated state-slot schema and baselines rebuild from the next
    /// installed level.
    ///
    /// The installed tuning goes too: its environment is the old level's gravity
    /// and fluid table. The host's level change demotes this slot first, which
    /// already drops it, and the next level's payload is sent only after this
    /// client re-enters participation, which needs its reveal of a level loaded
    /// after this reset. Clearing here keeps the unload self-contained. The
    /// host's status names go with it, so presence that lands before the next
    /// payload shows nothing rather than mapping through the old table.
    pub fn reset_level_scoped_client_state(&mut self, registry: &mut EntityRegistry) {
        let NetEndpoint::Client {
            client,
            time_sync,
            replication,
            interpolation_delay,
            prediction,
            state_slots,
            tuning,
            life_state_tables,
            applied_movement_tuning_generation,
            pending_switch_declarations,
            ..
        } = self
        else {
            return;
        };

        let refresh_requests = replication.reset_for_level_unload();
        for req in refresh_requests {
            client.send_input(wire::encode(&wire::ClientMessage::BaselineRefresh(req)));
        }
        prediction.reset_for_level_unload();
        interpolation_delay.reset_for_level_unload();
        state_slots.reset_schema();
        state_slots.clear_life_state_elapsed_witness();
        *tuning = None;
        registry.set_presence_status_names(&[]);
        life_state_tables.clear();
        *applied_movement_tuning_generation = 0;
        pending_switch_declarations.clear();
        time_sync.clear_retired_input_facts();
    }

    /// Clear state whose entity ids belong to the old host level. This is separate
    /// from per-slot demotion cleanup: a level unload invalidates even host-owned
    /// and unowned replicated objects.
    pub fn reset_level_scoped_host_state(&mut self) {
        let Self::Host {
            allocator,
            replication,
            replicable,
            slot_pawns,
            command_queues,
            owners,
            weapon_owners,
            open_shots,
            projectile_presentations,
            pending_hit_declarations,
            weaponless_fire_logged,
            host_pawn,
            descriptor_entities,
            loaded_movers,
            loaded_teleporters,
            loaded_ghost_links,
            demo_mover,
            state_slots,
            last_sent_tuning,
            client_pawn_presentation,
            client_pawn_weapons,
            ..
        } = self
        else {
            return;
        };
        allocator.reset_for_level_unload();
        replication.reset_for_level_unload();
        *replicable = ReplicableSet::new();
        *slot_pawns = SlotPawns::new();
        *command_queues = HostCommandQueues::new();
        *owners = MovementOwners::new();
        *weapon_owners = WeaponOwners::new();
        *open_shots = OpenAuthorizedShots::new();
        *projectile_presentations = projectile_presentation::HostProjectilePresentations::default();
        *pending_hit_declarations = PendingHitDeclarations::new();
        weaponless_fire_logged.clear();
        *host_pawn = None;
        descriptor_entities.clear();
        loaded_movers.clear();
        loaded_teleporters.clear();
        loaded_ghost_links.clear();
        *demo_mover = DemoMoverState::from_env();
        state_slots.reset_schema();
        last_sent_tuning.clear();
        // The old level's client-pawn EntityIds/NetworkIds are retired; drop their
        // buffered presentation history so a reloaded pawn starts from a fresh buffer.
        *client_pawn_presentation = RemoteInterpolationBuffer::default();
        *client_pawn_weapons = HostPawnWeapons::default();
    }

    pub fn reset_state_slot_schema(&mut self) {
        match self {
            Self::Host {
                server,
                state_slots,
                ..
            } => state_slots.reset_schema_for_clients(server.participating_clients()),
            Self::Client { state_slots, .. } => state_slots.reset_schema(),
        }
    }

    /// Client demotion is not a normal unload reset: no repair requests are useful
    /// while the host intentionally holds the slot. Despawn mapped entities first so
    /// this is also correct for a following relevel unload.
    pub fn demote_client_state(&mut self, registry: &mut EntityRegistry) {
        let Self::Client {
            replication,
            time_sync,
            state_slots,
            interpolation_delay,
            prediction,
            tuning,
            life_state_tables,
            applied_movement_tuning_generation,
            pending_switch_declarations,
            ..
        } = self
        else {
            return;
        };
        replication.despawn_all_mapped(registry);
        replication.reset_for_demotion();
        prediction.reset_for_level_unload();
        interpolation_delay.reset_for_level_unload();
        *tuning = None;
        registry.set_presence_status_names(&[]);
        life_state_tables.clear();
        *applied_movement_tuning_generation = 0;
        pending_switch_declarations.clear();
        time_sync.clear_retired_input_facts();
        state_slots.reset_timed_slot_targets();
        state_slots.clear_life_state_elapsed_witness();
    }

    /// The host's level state (level gravity and fluid table) from this
    /// client's installed tuning payload. `None` on a host, or on a client
    /// before a payload installs; a client never substitutes its own level
    /// gravity or fluid registry.
    pub fn client_host_environment(&self) -> Option<&EnvironmentTuning> {
        match self {
            Self::Client { tuning, .. } => tuning.as_deref().map(|payload| &payload.environment),
            Self::Host { .. } => None,
        }
    }

    /// The movement tuning this client predicts its own pawn with, from the
    /// installed tuning payload. `None` on a host, before a payload installs,
    /// or when the host's pawn class has no movement descriptor.
    pub fn client_movement_tuning(&self) -> Option<&PlayerMovementDescriptor> {
        match self {
            Self::Client { tuning, .. } => tuning.as_deref()?.movement.as_ref(),
            Self::Host { .. } => None,
        }
    }

    /// The speed this client's own pawn switches weapons at, from the installed
    /// tuning payload. Neutral before one installs. A client reads it at each
    /// press and keeps no copy, so the speed drops with the payload at demotion
    /// and level unload. It never reads a local speed: only the host evaluates.
    pub fn client_weapon_switch_speed(&self) -> f32 {
        match self {
            Self::Client { tuning, .. } => tuning.as_deref(),
            Self::Host { .. } => None,
        }
        .map_or(
            postretro_entities::components::weapon_speed::NEUTRAL_WEAPON_SPEED,
            |payload| payload.weapon_switch_speed,
        )
    }

    /// The speed this client's own strikes start at, read and dropped as
    /// [`Self::client_weapon_switch_speed`] is.
    pub fn client_weapon_attack_speed(&self) -> f32 {
        match self {
            Self::Client { tuning, .. } => tuning.as_deref(),
            Self::Host { .. } => None,
        }
        .map_or(
            postretro_entities::components::weapon_speed::NEUTRAL_WEAPON_SPEED,
            |payload| payload.weapon_attack_speed,
        )
    }

    /// Install a host tuning payload. A pawn tuning change rematerializes the
    /// armed local pawn: the first payload composes its inventory (a pawn armed
    /// before it holds none), and a later one merges into the live inventory
    /// without moving the selection (`networking.md` §What gates, and what replicates instead).
    pub fn install_tuning_payload(
        &mut self,
        bytes: &[u8],
        registry: &mut EntityRegistry,
        descriptors: &[EntityTypeDescriptor],
    ) {
        let Self::Client {
            replication,
            tuning,
            life_state_tables,
            tuning_generation,
            applied_movement_tuning_generation,
            ..
        } = self
        else {
            return;
        };
        let generation_before = *tuning_generation;
        let instances_before = tuning.as_deref().map(host_instances);
        let pinned_revision = replication.armed_local_pawn().and_then(|armed| {
            registry
                .get_component::<postretro_foundation::PlayerMovementComponent>(armed.entity_id)
                .ok()
                .map(|pawn| pawn.life_state_table_revision)
        });
        let result = replace_client_tuning(
            tuning,
            tuning_generation,
            bytes,
            life_state_tables,
            pinned_revision,
        );
        // An environment-only change keeps the generation: nothing pawn-side to
        // rematerialize, and prediction reads the new level gravity next tick.
        let pawn_tuning_changed = *tuning_generation != generation_before;
        // A resend that moves only a host instance (a pickup) keeps the
        // generation, so nothing is rebuilt, yet the armed pawn still takes it
        // on arrival: the new instance adopts the host's mode.
        let host_instances_moved = tuning.as_deref().map(host_instances) != instances_before;
        if pawn_tuning_changed || host_instances_moved {
            if let Some(armed) = replication.armed_local_pawn() {
                apply_installed_movement_tuning_to_armed_pawn(
                    &armed,
                    tuning.as_deref(),
                    *tuning_generation,
                    applied_movement_tuning_generation,
                    descriptors,
                    registry,
                    life_state_tables,
                );
            } else if pawn_tuning_changed
                && tuning
                    .as_deref()
                    .and_then(|payload| payload.movement.as_ref())
                    .is_none()
            {
                *applied_movement_tuning_generation = *tuning_generation;
            }
        }
        // A payload that fails to decode drops the installed tuning, and its
        // status names with it.
        registry.set_presence_status_names(tuning.as_deref().map_or(&[][..], |payload| {
            payload.environment.status_names.as_slice()
        }));
        if let Err(error) = result {
            log::error!("[Net] tuning payload epoch/decode failure: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weapon_cues_receive_queue_keeps_every_cue_and_clears_on_level_and_demotion() {
        let mut endpoint = NetEndpoint::from_role(
            &NetRole::Connect {
                addr: SocketAddr::from((Ipv4Addr::LOCALHOST, 1)),
            },
            None,
        )
        .unwrap()
        .unwrap();
        let cue = wire::WeaponCue {
            shot_id: wire::WireShotId {
                pawn: 7,
                start_tick: 20,
                lane: 1,
                ordinal: 0,
            },
            kind: wire::WeaponCueKind::Activate,
            sound: Some("fire".into()),
            additional_sound: None,
            alias: None,
            anchor: wire::WeaponCueAnchor::Entity {
                entity: NetworkId(7),
                origin: [0.0; 3],
            },
            tick: 0,
            projectile: None,
            damaged_pawns: Vec::new(),
            weapon: None,
            damage_type: None,
            origin: None,
        };
        let NetEndpoint::Client { time_sync, .. } = &mut endpoint else {
            unreachable!();
        };
        time_sync.retain_weapon_cues(vec![cue.clone(); wire::MAX_WEAPON_CUES]);
        time_sync.retain_weapon_cues(vec![cue.clone()]);
        // No intake cap: the held-cue store is the bound, so none drops here.
        assert_eq!(
            time_sync.drain_weapon_cues().count(),
            wire::MAX_WEAPON_CUES + 1
        );
        time_sync.retain_weapon_cues(vec![cue.clone()]);
        endpoint.reset_level_scoped_client_state(&mut EntityRegistry::new());
        let NetEndpoint::Client { time_sync, .. } = &mut endpoint else {
            unreachable!();
        };
        assert_eq!(time_sync.drain_weapon_cues().count(), 0);
        time_sync.retain_weapon_cues(vec![cue]);
        endpoint.demote_client_state(&mut EntityRegistry::new());
        let NetEndpoint::Client { time_sync, .. } = &mut endpoint else {
            unreachable!();
        };
        assert_eq!(time_sync.drain_weapon_cues().count(), 0);
    }

    // The client stores the host's level gravity and fluid table with its
    // installed tuning and never substitutes its own; an environment-only resend
    // keeps both generations, so no pawn rebuild is queued for it.
    #[test]
    fn client_installs_host_environment_without_queueing_a_pawn_rebuild() {
        use postretro_combat_model::{FluidMovementTable, FluidMovementTuning};

        let mut endpoint = NetEndpoint::from_role(
            &NetRole::Connect {
                addr: SocketAddr::from((Ipv4Addr::LOCALHOST, 1)),
            },
            None,
        )
        .unwrap()
        .unwrap();
        let mut registry = EntityRegistry::new();
        assert!(endpoint.client_host_environment().is_none());

        let payload = |level_gravity: f32, fluids: &[&str]| {
            crate::tuning_payload::encode_tuning_payload(&TuningPayload::new(
                None,
                TuningPayload::empty_wieldables(),
                EnvironmentTuning {
                    level_gravity,
                    status_names: Vec::new(),
                    fluids: FluidMovementTable::new(
                        fluids
                            .iter()
                            .map(|name| FluidMovementTuning {
                                name: name.to_string(),
                                viscosity: 2.0,
                            })
                            .collect(),
                    )
                    .unwrap(),
                },
            ))
        };
        let generations = |endpoint: &NetEndpoint| match endpoint {
            NetEndpoint::Client {
                tuning_generation,
                applied_movement_tuning_generation,
                ..
            } => (*tuning_generation, *applied_movement_tuning_generation),
            NetEndpoint::Host { .. } => unreachable!(),
        };
        let installed = |endpoint: &NetEndpoint| {
            endpoint.client_host_environment().map(|environment| {
                (
                    environment.level_gravity,
                    environment.fluids.names().to_vec(),
                )
            })
        };

        endpoint.install_tuning_payload(&payload(-12.0, &["water"]), &mut registry, &[]);
        assert_eq!(
            installed(&endpoint),
            Some((-12.0, vec!["water".to_string()]))
        );
        let first = generations(&endpoint);

        endpoint.install_tuning_payload(&payload(-4.5, &["water"]), &mut registry, &[]);
        assert_eq!(
            installed(&endpoint),
            Some((-4.5, vec!["water".to_string()]))
        );
        endpoint.install_tuning_payload(&payload(-4.5, &["water", "lava"]), &mut registry, &[]);
        assert_eq!(
            installed(&endpoint),
            Some((-4.5, vec!["water".to_string(), "lava".to_string()]))
        );
        assert_eq!(generations(&endpoint), first);

        // Demotion drops the installed table with the rest of the tuning.
        endpoint.demote_client_state(&mut registry);
        assert!(endpoint.client_host_environment().is_none());

        // So does a level unload: the old level's gravity and fluids must
        // not reach the next one, and the next payload installs as new pawn
        // tuning even when it matches the dropped one.
        endpoint.install_tuning_payload(&payload(-4.5, &["water"]), &mut registry, &[]);
        let before_unload = generations(&endpoint);
        endpoint.reset_level_scoped_client_state(&mut registry);
        assert!(endpoint.client_host_environment().is_none());
        assert!(endpoint.client_movement_tuning().is_none());
        assert_eq!(generations(&endpoint), (before_unload.0, 0));
        endpoint.install_tuning_payload(&payload(-4.5, &["water"]), &mut registry, &[]);
        assert_eq!(generations(&endpoint).0, before_unload.0.wrapping_add(1));

        let host = NetEndpoint::from_role(&NetRole::Host { port: 0 }, None)
            .unwrap()
            .unwrap();
        assert!(
            host.client_host_environment().is_none(),
            "the host reads its own level state, never a payload"
        );
    }

    #[test]
    fn session_roster_retains_and_projects_open_seats_to_ui_state() {
        let mut session_status = ClientSessionStatus::default();
        let mut slot_table = SlotTable::new();
        let roster = SessionRosterMessage {
            session_id: postretro_net::wire::SessionId([0x52; 16]),
            your_seat: Some(3),
            open_seats: 9,
            entries: vec![postretro_net::wire::RosterEntry {
                seat: 3,
                connected: true,
                name: String::new(),
                status: 0,
            }],
        };

        let (changed, open_seats) =
            apply_client_session_roster(&mut session_status, &mut slot_table, roster.clone());

        assert!(changed);
        assert_eq!(open_seats, 9);
        assert_eq!(session_status.open_seats(), Some(9));
        assert_eq!(
            slot_table
                .get(SESSION_OPEN_SEATS_SLOT)
                .and_then(|record| record.value.as_ref()),
            Some(&postretro_entities::SlotValue::Number(9.0)),
            "the UI snapshot source retains the admitted host's open-seat count"
        );
        assert!(
            !apply_client_session_roster(&mut session_status, &mut slot_table, roster).0,
            "an identical reliable roster does not create a second presentation change"
        );
    }

    /// Every dev-tools endpoint is built behind the lag proxy, unimpaired, and
    /// takes a live profile change.
    #[cfg(feature = "dev-tools")]
    #[test]
    fn dev_endpoints_start_unimpaired_behind_the_lag_proxy_and_take_a_live_profile() {
        use std::net::{Ipv4Addr, SocketAddr};

        let profile = LagProfile {
            delay_ms: 75,
            jitter_ms: 30,
            loss_probability: 0.05,
        };
        let host = NetEndpoint::from_role(&NetRole::Host { port: 0 }, None)
            .expect("host endpoint constructs")
            .expect("host role yields an endpoint");
        let client = NetEndpoint::from_role(
            &NetRole::Connect {
                addr: SocketAddr::from((Ipv4Addr::LOCALHOST, 1)),
            },
            None,
        )
        .expect("client endpoint constructs")
        .expect("connect role yields an endpoint");
        for mut endpoint in [host, client] {
            assert_eq!(endpoint.lag_profile(), Some(LagProfile::OFF));
            endpoint.set_lag_profile(profile);
            assert_eq!(endpoint.lag_profile(), Some(profile));
            assert_eq!(endpoint.measured_rtt(), None, "no echo has been measured");
        }
    }

    #[test]
    fn world_less_poll_advances_both_roles_without_touching_registry_state() {
        use std::net::{Ipv4Addr, SocketAddr};

        let mut registry = EntityRegistry::new();
        let entity = registry.spawn(Transform {
            position: Vec3::new(3.0, 2.0, 1.0),
            ..Transform::default()
        });

        let mut host = NetEndpoint::from_role(&NetRole::Host { port: 0 }, None)
            .expect("host endpoint constructs")
            .expect("host role yields an endpoint");
        assert!(matches!(
            host.poll_world_less(Duration::from_millis(16), &mut registry),
            WorldLessPoll::Host(_)
        ));

        let mut client = NetEndpoint::from_role(
            &NetRole::Connect {
                addr: SocketAddr::from((Ipv4Addr::LOCALHOST, 1)),
            },
            None,
        )
        .expect("client endpoint constructs")
        .expect("connect role yields an endpoint");
        assert!(matches!(
            client.poll_world_less(Duration::from_millis(16), &mut registry),
            WorldLessPoll::Client(_)
        ));

        assert_eq!(
            registry
                .get_component::<Transform>(entity)
                .expect("world-less transport must not mutate the registry")
                .position,
            Vec3::new(3.0, 2.0, 1.0),
            "world-less transport does not apply snapshots or simulate"
        );
    }

    #[test]
    fn client_level_unload_resets_state_slot_apply_state() {
        let mut endpoint = NetEndpoint::from_role(
            &NetRole::Connect {
                addr: SocketAddr::from((Ipv4Addr::LOCALHOST, 1)),
            },
            None,
        )
        .expect("client endpoint constructs")
        .expect("connect role yields an endpoint");
        let mut slot_table = SlotTable::new();
        let replication_identity = state_slots::ReplicatedSlotIdentity::default();
        let schema = state_slots::ReplicatedSlotSchema::build(&slot_table, &replication_identity);
        let slot_id = schema
            .id_for("player.health")
            .expect("built-in health slot is replicated");
        let fingerprint = *schema.fingerprint();
        let record = postretro_net::state_slots::RawStateSlotRecord {
            slot_id: slot_id.0,
            kind: postretro_net::state_slots::STATE_RECORD_KIND_FULL_BASELINE,
            has_baseline_ref: false,
            baseline_ref: 0,
            baseline_id: 7,
            value: postretro_net::state_slots::WireSlotValue::Number(75.0),
        };

        let NetEndpoint::Client { state_slots, .. } = &mut endpoint else {
            panic!("connect role must construct a client endpoint");
        };
        let applied = state_slots.apply_snapshot_state(
            &mut slot_table,
            &replication_identity,
            1,
            &fingerprint,
            &[record],
        );
        assert_eq!(applied.slot_baselines, vec![(slot_id.0, 7)]);
        assert!(!state_slots.is_reset());

        endpoint.reset_level_scoped_client_state(&mut EntityRegistry::new());

        let NetEndpoint::Client { state_slots, .. } = &endpoint else {
            panic!("endpoint role cannot change during reset");
        };
        assert!(
            state_slots.is_reset(),
            "old client schema and held baselines cannot survive level unload"
        );
    }

    #[test]
    fn timed_slot_history_clears_at_level_manifest_and_demotion_boundaries() {
        for boundary in 0..4 {
            let mut endpoint = NetEndpoint::from_role(
                &NetRole::Connect {
                    addr: SocketAddr::from((Ipv4Addr::LOCALHOST, 1)),
                },
                None,
            )
            .unwrap()
            .unwrap();
            let mut table = SlotTable::new();
            let identity = state_slots::ReplicatedSlotIdentity::default();
            let schema = state_slots::ReplicatedSlotSchema::build(&table, &identity);
            let slot_id = schema.id_for("player.reloadProgress").unwrap();
            let fingerprint = *schema.fingerprint();
            let NetEndpoint::Client { state_slots, .. } = &mut endpoint else {
                unreachable!()
            };
            let mut detector = postretro_scripting_core::state_crossings::CrossingDetector::new();
            let mut data = postretro_entities::DataRegistry::new();
            data.populate_level(
                Vec::new(),
                vec![postretro_entities::CrossingDescriptor {
                    slot: Some("player.reloadProgress".to_string()),
                    condition: postretro_entities::CrossingCondition::Above { threshold: 0.1 },
                    max: 1.0,
                    edge: None,
                    fire: vec!["stale".to_string()],
                }],
                &[],
            );
            detector.initialize(&data, &table, &postretro_entities::ScriptCtx::new());
            state_slots.advance_timed_slot_targets(Some(100.0), 0.0);
            for tick in [100, 102, 104] {
                let record = postretro_net::state_slots::RawStateSlotRecord {
                    slot_id: slot_id.0,
                    kind: postretro_net::state_slots::STATE_RECORD_KIND_FULL_BASELINE,
                    has_baseline_ref: false,
                    baseline_ref: 0,
                    baseline_id: tick,
                    value: postretro_net::state_slots::WireSlotValue::Array(vec![
                        0.0,
                        (tick - 100) as f32 / 16.0,
                    ]),
                };
                let outcome = state_slots.apply_snapshot_state(
                    &mut table,
                    &identity,
                    tick,
                    &fingerprint,
                    &[record],
                );
                state_slots.accept_timed_slot_sample(tick, &table, &outcome, 0);
                state_slots.advance_timed_slot_targets(
                    Some(f64::from(tick)),
                    if tick == 100 { 0.0 } else { 2.0 / 60.0 },
                );
            }
            assert!(
                state_slots.timed_slot_debug().slots[0]
                    .agreed_slope
                    .is_some()
            );
            match boundary {
                0 => endpoint.reset_level_scoped_client_state(&mut EntityRegistry::new()),
                1 => endpoint.reset_state_slot_schema(),
                2 => endpoint.demote_client_state(&mut EntityRegistry::new()),
                _ => {
                    endpoint = NetEndpoint::from_role(
                        &NetRole::Connect {
                            addr: SocketAddr::from((Ipv4Addr::LOCALHOST, 1)),
                        },
                        None,
                    )
                    .unwrap()
                    .unwrap()
                }
            }
            let NetEndpoint::Client { state_slots, .. } = &mut endpoint else {
                unreachable!()
            };
            assert!(
                state_slots
                    .detect_state_crossings(&mut detector, &table)
                    .is_empty(),
                "pending raw crossings cannot survive lifecycle boundary {boundary}"
            );
            let cleared = state_slots.timed_slot_debug();
            assert!(cleared.playback_tick.is_none(), "boundary {boundary}");
            assert!(
                cleared
                    .slots
                    .iter()
                    .all(|r| r.newest_tick.is_none() && r.target.is_none())
            );
            state_slots.advance_timed_slot_targets(Some(2.0), 1.0 / 60.0);
            assert_eq!(state_slots.timed_slot_debug().playback_tick, Some(2.0));
        }
    }

    #[test]
    fn host_level_reset_preserves_session_monotonic_network_ids() {
        let mut registry = EntityRegistry::new();
        let old_entity = registry.spawn(Transform::default());
        let new_entity = registry.spawn(Transform::default());
        let mut endpoint = NetEndpoint::from_role(&NetRole::Host { port: 0 }, None)
            .expect("host endpoint constructs")
            .expect("host role yields an endpoint");

        let old_network_id = match &mut endpoint {
            NetEndpoint::Host { allocator, .. } => allocator.stamp(old_entity),
            NetEndpoint::Client { .. } => unreachable!("constructed host"),
        };
        endpoint.reset_level_scoped_host_state();
        let new_network_id = match &mut endpoint {
            NetEndpoint::Host { allocator, .. } => {
                assert!(!allocator.maps_entity(old_entity));
                allocator.stamp(new_entity)
            }
            NetEndpoint::Client { .. } => unreachable!("constructed host"),
        };

        assert!(
            new_network_id.0 > old_network_id.0,
            "NetworkIds remain session-monotonic across level lifetime"
        );
    }
}
