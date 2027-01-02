// Polled, registry-blind renet transport and E15 two-stage control gate.
// See: context/lib/networking.md

use std::collections::{BTreeMap, HashMap};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::time::Duration;

use renet::{
    ChannelConfig, ClientId, ConnectionConfig, DisconnectReason, RenetClient, RenetServer,
    SendType, ServerEvent,
};
use renet_netcode::{
    ClientAuthentication, NetcodeClientTransport, NetcodeDisconnectReason, NetcodeServerTransport,
    NetcodeTransportError, ServerAuthentication, ServerConfig,
};

use crate::slots::{CloseCause, SlotEvent, SlotState, SlotTable};
use crate::wire::{
    self, CarriedLoadoutWire, ClientControlMessage, ConnectClaim, JoinSeedValue,
    NETCODE_USER_DATA_BYTES, ParityDeclaration, ParticipationFrame, RevealedLevel,
    ServerControlFrame, ServerControlMessage, ServerPresentationMessage,
};

pub use crate::handshake::*;

#[cfg(test)]
mod password_tests;
#[cfg(test)]
mod protocol_gate_tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    Control = 0,
    Snapshot = 1,
    Input = 2,
    Presentation = 3,
}

impl From<Channel> for u8 {
    fn from(channel: Channel) -> Self {
        channel as u8
    }
}

const CHANNEL_MEMORY_BYTES: usize = 5 * 1024 * 1024;
/// Input's resend, kept below one 60 Hz fixed tick with margin. renet resends
/// an unacked message on the first poll at least this long after its last
/// send, and the transport polls once per frame, so a lost command rides the
/// next frame's datagram even when that frame runs a few ms short. At a full
/// tick or more a short frame would push the resend to the second datagram,
/// after the host has given up the lost tick.
const GAMEPLAY_RESEND: Duration = Duration::from_millis(10);
/// Control's resend. Nothing on Control needs a faster one, and a joiner's
/// inventory waits on the tuning payload, so a lost slice costs about this
/// plus one transit rather than a longer stall.
const CONTROL_RESEND: Duration = Duration::from_millis(100);

#[must_use]
pub fn connection_config() -> ConnectionConfig {
    let channels = vec![
        ChannelConfig {
            channel_id: Channel::Control.into(),
            max_memory_usage_bytes: CHANNEL_MEMORY_BYTES,
            send_type: SendType::ReliableOrdered {
                resend_time: CONTROL_RESEND,
            },
        },
        ChannelConfig {
            channel_id: Channel::Snapshot.into(),
            max_memory_usage_bytes: CHANNEL_MEMORY_BYTES,
            send_type: SendType::Unreliable,
        },
        ChannelConfig {
            channel_id: Channel::Input.into(),
            max_memory_usage_bytes: CHANNEL_MEMORY_BYTES,
            send_type: SendType::ReliableOrdered {
                resend_time: GAMEPLAY_RESEND,
            },
        },
        ChannelConfig {
            channel_id: Channel::Presentation.into(),
            max_memory_usage_bytes: CHANNEL_MEMORY_BYTES,
            send_type: SendType::Unreliable,
        },
    ];
    ConnectionConfig {
        available_bytes_per_tick: 60_000,
        server_channels_config: channels.clone(),
        client_channels_config: channels,
    }
}

/// netcode's keepalive timeout. renetcode hardcodes it into every connect
/// token an `Unsecure` client generates.
const NETCODE_TIMEOUT: Duration = Duration::from_secs(15);

/// How a slot's connection ended, from renet's reason and the time since the
/// host last heard from that client before this poll's transport advance.
///
/// renet_netcode reports a netcode disconnect packet and a keepalive timeout
/// alike as `Transport`: it removes the connection without recording why. A
/// timeout needs the last packet to be older than the timeout window, so a
/// `Transport` end from a client heard within it can only be the client's own
/// disconnect. Every other ending carries its own reason.
fn close_cause_from(
    reason: DisconnectReason,
    heard_before_advance: Option<Duration>,
    dt: Duration,
) -> CloseCause {
    match reason {
        DisconnectReason::DisconnectedByClient => CloseCause::Disconnect,
        DisconnectReason::Transport
            if heard_before_advance.is_some_and(|silence| silence + dt <= NETCODE_TIMEOUT) =>
        {
            CloseCause::Disconnect
        }
        _ => CloseCause::Timeout,
    }
}

/// How long an ended host keeps its transport to deliver the session-ended
/// cause: until every slot acknowledges it, or this much host time.
pub const SESSION_END_CLOSE_WINDOW: Duration = Duration::from_secs(2);

/// A verdict about a Control message. Lifecycle effects are reported separately.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HandshakeOutcome {
    Admitted {
        client_id: ClientId,
    },
    Rejected {
        client_id: ClientId,
        cause: ClosingCause,
    },
    /// A slot is held below participating: any holding cause, content parity
    /// or revealed.
    ParityHeld {
        client_id: ClientId,
        cause: HoldingCause,
    },
}

#[derive(Debug, Default)]
#[must_use = "a poll carries gate verdicts and slot lifecycle transitions"]
pub struct ServerPoll {
    /// Client slots closed since the preceding poll. This edge includes admitted
    /// and pending connections, unlike lifecycle events which only report a
    /// former participating slot.
    pub disconnects: Vec<ClientId>,
    pub handshakes: Vec<HandshakeOutcome>,
    pub lifecycle: Vec<SlotEvent>,
    /// Registry-blind join seeds. The engine owns buffering, validation, and
    /// per-seat application because the transport has no slot declarations.
    pub join_seeds: Vec<(ClientId, ReceivedJoinSeed)>,
    /// Connections that asked for their final character at their own leave,
    /// in arrival order. The engine answers each with
    /// [`ServerControlMessage::FinalCharacter`].
    pub final_character_requests: Vec<ClientId>,
}

/// One join seed as a client declared it: its per-owner values and its
/// character's carried loadout, both opaque to the transport.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReceivedJoinSeed {
    pub slots: BTreeMap<String, JoinSeedValue>,
    pub loadout: Option<CarriedLoadoutWire>,
}

/// What one poll's Control drain hands the engine besides lifecycle edges.
#[derive(Default)]
struct ControlMessages {
    handshakes: Vec<HandshakeOutcome>,
    join_seeds: Vec<(ClientId, ReceivedJoinSeed)>,
    final_character_requests: Vec<ClientId>,
}

/// How long a password host waits for a challenged connection's proof
/// before refusing it with [`ClosingCause::Password`]. One round trip is well
/// under a second even on a conditioned link; this sits well inside a seat
/// hold. A proof drained in the poll this bound elapses still admits.
pub const PASSWORD_PROOF_BOUND: Duration = Duration::from_secs(5);

/// A pending connection's password challenge, and the declarations it sent
/// while unproven. Nothing a client declares applies before it is admitted.
struct OutstandingChallenge {
    nonce: [u8; 32],
    issued_at: Duration,
    held: Vec<ClientControlMessage>,
}

/// Synchronous server transport. It knows only opaque declarations and slot ids.
pub struct NetServer {
    server: RenetServer,
    transport: NetcodeServerTransport,
    slots: SlotTable,
    parity_declarations: HashMap<ClientId, ParityDeclaration>,
    /// The level install (identity and host level life) each slot last
    /// declared revealed. Absent means not revealed. Only the client's own
    /// declaration or `close_slot` changes it: parity changes and host level
    /// changes leave it in place, so a demoted slot re-promotes without a
    /// fresh reveal once the other terms hold, unless a catalog reinstall
    /// moved the host's life past it.
    revealed_declarations: HashMap<ClientId, RevealedLevel>,
    connect_claims: HashMap<ClientId, ConnectClaim>,
    pending_lifecycle: Vec<SlotEvent>,
    /// Live slots that closed since the previous poll. Reported to the engine
    /// so it can retire slot-bound game state.
    pending_slot_disconnects: Vec<ClientId>,
    /// Slots awaiting transport teardown after a reliable closing cause was
    /// sent. They are not reported as new disconnects a second time.
    pending_disconnects: Vec<ClientId>,
    holding_diagnostics: HashMap<ClientId, HoldingCause>,
    /// Per connected client, the time since the host last heard from it,
    /// sampled before each transport advance. Classifies a `Transport` end
    /// (`close_cause_from`).
    heard_before_advance: HashMap<ClientId, Duration>,
    /// Host time since [`NetServer::end_session`], or `None` while the session
    /// runs. A closing transport admits no one and sends nothing new.
    closing_elapsed: Option<Duration>,
    next_participation_epoch: u64,
    participation_epochs: HashMap<ClientId, u64>,
    mod_identity: Option<(String, String)>,
    /// The session password's key, fixed for the hosted run. `None` (no
    /// password, or an empty one) admits without a challenge.
    password_key: Option<[u8; 32]>,
    /// Each pending connection's outstanding password challenge.
    challenges: HashMap<ClientId, OutstandingChallenge>,
    /// Host time, which [`PASSWORD_PROOF_BOUND`] is measured on.
    password_clock: Duration,
    mod_digest: Option<[u8; 32]>,
    level_parity: Option<(String, [u8; 32])>,
    /// The level identity the host itself has revealed (finished settling).
    /// Cleared by the engine at unload and suspend, so a reinstall of the same
    /// level holds every slot until the host's new reveal.
    revealed_level: Option<String>,
    /// The named catalog level clients should follow, with the level life its
    /// naming allocated. `None` off a catalog level.
    relevel: Option<(String, u64)>,
    /// Monotonic per host endpoint: every catalog level named takes the next
    /// one, so a same-map restart names a life its clients have not followed.
    next_level_life: u64,
    // Retained only for the Phase-2 compatibility setter below.
    legacy_kinematic_static_fingerprint: Option<[u8; 32]>,
    /// Relay between the public socket and the transport's internal one, set
    /// by [`NetServer::new_behind_lag_proxy`]. It runs on its own threads;
    /// dropping the server joins them.
    #[cfg(feature = "dev-tools")]
    lag_proxy: Option<crate::lag_proxy::LagProxy>,
}

impl NetServer {
    pub fn new(
        socket: UdpSocket,
        public_addr: SocketAddr,
        max_clients: usize,
        current_time: Duration,
        kinematic_static_fingerprint: Option<[u8; 32]>,
    ) -> Result<Self, NetcodeTransportError> {
        let server = RenetServer::new(connection_config());
        let transport = NetcodeServerTransport::new(
            ServerConfig {
                current_time,
                max_clients,
                protocol_id: transport_protocol_id(),
                public_addresses: vec![public_addr],
                authentication: ServerAuthentication::Unsecure,
            },
            socket,
        )?;
        Ok(Self {
            server,
            transport,
            slots: SlotTable::new(),
            parity_declarations: HashMap::new(),
            revealed_declarations: HashMap::new(),
            connect_claims: HashMap::new(),
            pending_lifecycle: Vec::new(),
            pending_slot_disconnects: Vec::new(),
            pending_disconnects: Vec::new(),
            holding_diagnostics: HashMap::new(),
            heard_before_advance: HashMap::new(),
            closing_elapsed: None,
            next_participation_epoch: 1,
            participation_epochs: HashMap::new(),
            mod_identity: None,
            password_key: None,
            challenges: HashMap::new(),
            password_clock: Duration::ZERO,
            mod_digest: None,
            level_parity: None,
            revealed_level: None,
            relevel: None,
            next_level_life: 1,
            legacy_kinematic_static_fingerprint: kinematic_static_fingerprint,
            #[cfg(feature = "dev-tools")]
            lag_proxy: None,
        })
    }

    /// Set the hosted run's password. An empty password admits anyone
    /// without a challenge. The server keeps only the derived key.
    pub fn set_session_password(&mut self, password: &str) {
        self.password_key = (!password.is_empty()).then(|| wire::session_password_key(password));
    }

    pub fn set_mod_identity(&mut self, id: String, version: String) {
        self.mod_identity = Some((id, version));
    }

    /// Whether admission can be evaluated. Kept as a transport query so the
    /// engine can surface a missing-manifest diagnostic without learning slot
    /// internals.
    pub fn has_mod_identity(&self) -> bool {
        self.mod_identity.is_some()
    }

    pub fn has_connected_clients(&self) -> bool {
        !self.server.clients_id().is_empty()
    }

    pub fn set_mod_digest(&mut self, digest: Option<[u8; 32]>) {
        self.mod_digest = digest;
        let _ = self.reevaluate_parity(None);
    }

    pub fn set_level_parity(&mut self, level: Option<(String, [u8; 32])>) {
        self.level_parity = level;
        let _ = self.reevaluate_parity(None);
    }

    /// Record the level identity the host has revealed, or `None` at unload
    /// and suspend. A slot participates only once the host has revealed its
    /// installed level, so a promotion never lands while the host is settling.
    pub fn set_revealed_level(&mut self, level: Option<String>) {
        self.revealed_level = level;
        let _ = self.reevaluate_parity(None);
    }

    /// The level identity the host has revealed, if any.
    pub fn revealed_level(&self) -> Option<&str> {
        self.revealed_level.as_deref()
    }

    /// The level life of the catalog level last named to clients, installed or
    /// still settling: the life a client's `Revealed` must name. `None` on an
    /// uncatalogued level and with none named.
    #[must_use]
    pub fn installed_level_life(&self) -> Option<u64> {
        self.relevel.as_ref().map(|(_, level_life)| *level_life)
    }

    /// Name the catalog id clients should follow, or `None` at unload, at
    /// suspend and when the named load is cancelled. This is intentionally
    /// separate from level parity: the net crate cannot distinguish a catalog
    /// id from a raw-path fallback inside that opaque identity string. Each
    /// naming allocates a new level life, one of the same id included, so a
    /// client reinstalls on a host restart rather than mistaking it for a
    /// duplicate. The life is a participation input, so either edge
    /// re-evaluates every slot.
    pub fn set_relevel_catalog_id(&mut self, catalog_id: Option<String>) {
        match catalog_id {
            None => self.relevel = None,
            Some(catalog_id) => self.name_relevel(catalog_id, false),
        }
        let _ = self.reevaluate_parity(None);
    }

    /// As [`Self::set_relevel_catalog_id`], for the level past a seam the host
    /// left the last one by. Only the clients told now learn that: one admitted
    /// later crossed nothing.
    pub fn set_relevel_through_seam(&mut self, catalog_id: String) {
        self.name_relevel(catalog_id, true);
        let _ = self.reevaluate_parity(None);
    }

    fn name_relevel(&mut self, catalog_id: String, through_seam: bool) {
        let level_life = self.next_level_life;
        self.next_level_life += 1;
        for client_id in self.relevel_recipients() {
            self.send_relevel(client_id, &catalog_id, level_life, through_seam);
        }
        self.relevel = Some((catalog_id, level_life));
    }

    /// Phase-2 compatibility shim. Its old close-on-change behavior is preserved;
    /// new lifecycle code must use mod/level parity setters instead.
    #[deprecated(note = "use set_mod_digest and set_level_parity")]
    pub fn set_kinematic_static_fingerprint(&mut self, fingerprint: [u8; 32]) {
        if self.legacy_kinematic_static_fingerprint == Some(fingerprint) {
            return;
        }
        if self.legacy_kinematic_static_fingerprint.is_some() {
            for client_id in self.server.clients_id() {
                if let Some(event) = self.close_slot(client_id, CloseCause::Timeout) {
                    self.pending_lifecycle.push(event);
                }
                self.server.disconnect(client_id);
            }
        }
        self.legacy_kinematic_static_fingerprint = Some(fingerprint);
    }

    #[must_use]
    pub fn local_addr(&self) -> Vec<SocketAddr> {
        self.transport.addresses()
    }

    pub fn update(&mut self, dt: Duration) -> Result<ServerPoll, NetcodeTransportError> {
        self.password_clock = self.password_clock.saturating_add(dt);
        self.server.update(dt);
        self.sample_heard_before_advance();
        self.transport.update(dt, &mut self.server)?;
        self.collect_server_events(dt);
        self.advance_closing(dt);
        self.apply_pending_disconnects();
        self.discard_ineligible_input();
        let control = self.process_control_messages();
        self.discard_ineligible_input();
        let lifecycle = std::mem::take(&mut self.pending_lifecycle);
        let disconnects = std::mem::take(&mut self.pending_slot_disconnects);
        self.transport.send_packets(&mut self.server);
        Ok(ServerPoll {
            disconnects,
            handshakes: control.handshakes,
            lifecycle,
            join_seeds: control.join_seeds,
            final_character_requests: control.final_character_requests,
        })
    }

    fn apply_pending_disconnects(&mut self) {
        let mut waiting = Vec::new();
        for client_id in std::mem::take(&mut self.pending_disconnects) {
            if !self.server.is_connected(client_id) {
                continue;
            }
            if self
                .server
                .channel_available_memory(client_id, Channel::Control)
                == CHANNEL_MEMORY_BYTES
            {
                self.server.disconnect(client_id);
            } else {
                waiting.push(client_id);
            }
        }
        self.pending_disconnects = waiting;
    }

    fn discard_ineligible_input(&mut self) {
        for client_id in self.server.clients_id() {
            if self.is_participating(client_id) {
                continue;
            }
            while self
                .server
                .receive_message(client_id, Channel::Input)
                .is_some()
            {}
        }
    }

    /// End the session: send every live slot the session-ended cause, close
    /// it, and from now on admit no one and send nothing new. Each connection
    /// drops once its cause is acknowledged; [`NetServer::closing_done`]
    /// reports when none remain or [`SESSION_END_CLOSE_WINDOW`] has passed.
    ///
    /// The engine sends any `FinalCharacter` before calling this, and tears
    /// down every slot's game state itself, so the closes report no lifecycle
    /// edges or disconnects. Idempotent.
    pub fn end_session(&mut self) {
        if self.closing_elapsed.is_some() {
            return;
        }
        self.closing_elapsed = Some(Duration::ZERO);
        self.transport.set_max_clients(0);
        for client_id in self.server.clients_id() {
            if !self.slots.is_closed(client_id) {
                self.send_control(
                    client_id,
                    wire::encode(&ServerControlMessage::Divergence(
                        DivergenceReason::Closing(ClosingCause::SessionEnded),
                    )),
                );
                let _ = self.close_slot(client_id, CloseCause::SessionEnded);
            }
            if !self.pending_disconnects.contains(&client_id) {
                self.pending_disconnects.push(client_id);
            }
        }
        self.pending_lifecycle.clear();
        self.pending_slot_disconnects.clear();
        self.relevel = None;
    }

    /// Disconnect every remaining connection at once, sending netcode's
    /// disconnect packet, before a closing transport is dropped: dropping
    /// sends nothing, and a peer would otherwise wait out its keepalive.
    pub fn disconnect_remaining(&mut self) {
        self.transport.disconnect_all(&mut self.server);
        while self.server.get_event().is_some() {}
        self.pending_disconnects.clear();
    }

    /// Whether [`NetServer::end_session`] has run.
    #[must_use]
    pub fn is_closing(&self) -> bool {
        self.closing_elapsed.is_some()
    }

    /// Whether a closing transport has finished: every connection has
    /// acknowledged its cause or been disconnected, or the close window has
    /// passed. Call [`NetServer::disconnect_remaining`] before dropping it:
    /// netcode's disconnect for the last acknowledged peer is still unsent.
    #[must_use]
    pub fn closing_done(&self) -> bool {
        self.closing_elapsed.is_some() && self.server.clients_id().is_empty()
    }

    fn advance_closing(&mut self, dt: Duration) {
        let Some(elapsed) = self.closing_elapsed.as_mut() else {
            return;
        };
        *elapsed += dt;
        if *elapsed >= SESSION_END_CLOSE_WINDOW {
            // A peer that never acknowledged its cause.
            self.disconnect_remaining();
        }
    }

    fn sample_heard_before_advance(&mut self) {
        self.heard_before_advance.clear();
        for client_id in self.server.clients_id() {
            if let Some(silence) = self.transport.time_since_last_received_packet(client_id) {
                self.heard_before_advance.insert(client_id, silence);
            }
        }
    }

    fn collect_server_events(&mut self, dt: Duration) {
        while let Some(event) = self.server.get_event() {
            match event {
                ServerEvent::ClientConnected { client_id } if self.closing_elapsed.is_some() => {
                    // A connect already past netcode's request stage when
                    // the session ended: closed at once, and sent nothing.
                    self.slots.on_connect(client_id);
                    let _ = self.close_slot(client_id, CloseCause::SessionEnded);
                    self.pending_slot_disconnects.retain(|id| *id != client_id);
                    self.server.disconnect(client_id);
                }
                ServerEvent::ClientConnected { client_id } => {
                    self.slots.on_connect(client_id);
                    if let Some(user_data) = self.transport.user_data(client_id)
                        && let Some(claim) = wire::decode_connect_claim(&user_data)
                    {
                        self.connect_claims.insert(client_id, claim);
                    }
                }
                ServerEvent::ClientDisconnected { client_id, reason } => {
                    let heard = self.heard_before_advance.get(&client_id).copied();
                    if let Some(event) =
                        self.close_slot(client_id, close_cause_from(reason, heard, dt))
                    {
                        self.pending_lifecycle.push(event);
                    }
                }
            }
        }
    }

    fn process_control_messages(&mut self) -> ControlMessages {
        let mut control = ControlMessages::default();
        let Some((expected_id, expected_version)) = self.mod_identity.clone() else {
            return control;
        };
        let mut outcomes = Vec::new();
        let expected_protocol = protocol_version();

        for client_id in self.server.clients_id() {
            // Set by any declaration the participation predicate reads.
            let mut declaration_moved = false;
            if self.slots.is_closed(client_id) {
                while self
                    .server
                    .receive_message(client_id, Channel::Control)
                    .is_some()
                {}
                continue;
            }
            // Every predicate verdict needs the installed mod digest, so an
            // admitted slot's Control stays reliably queued until it exists.
            if !matches!(self.slots.state(client_id), Some(SlotState::Pending))
                && self.mod_digest.is_none()
            {
                continue;
            }
            while let Some(bytes) = self.server.receive_message(client_id, Channel::Control) {
                let message: ClientControlMessage = match wire::decode(&bytes) {
                    Ok(message) => message,
                    Err(err) => {
                        let cause = ClosingCause::Protocol {
                            expected: expected_protocol,
                            received: malformed_version(&err),
                        };
                        self.reject(client_id, cause.clone());
                        outcomes.push(HandshakeOutcome::Rejected { client_id, cause });
                        break;
                    }
                };
                match message {
                    ClientControlMessage::Admission {
                        protocol,
                        mod_id,
                        mod_version,
                    } => {
                        if !matches!(self.slots.state(client_id), Some(SlotState::Pending))
                            || self.challenges.contains_key(&client_id)
                        {
                            continue;
                        }
                        let cause = match validate_handshake(expected_protocol, protocol) {
                            Ok(()) if mod_id == expected_id => None,
                            Ok(()) => Some(ClosingCause::ModId {
                                expected: expected_id.clone(),
                                received: mod_id,
                                expected_version: expected_version.clone(),
                                received_version: mod_version.clone(),
                            }),
                            Err(cause) => Some(cause),
                        };
                        if let Some(cause) = cause {
                            log::warn!(
                                "[Net] rejecting client {client_id}: {}",
                                DivergenceReason::Closing(cause.clone())
                            );
                            self.reject(client_id, cause.clone());
                            outcomes.push(HandshakeOutcome::Rejected { client_id, cause });
                            break;
                        }
                        // Version is intentionally diagnostic-only: it must never gate.
                        if mod_version != expected_version {
                            log::info!(
                                "[Net] mod version differs for client {client_id}: host={} client={mod_version}",
                                expected_version
                            );
                        }
                        if self.password_key.is_some() {
                            if !self.challenge(client_id) {
                                let cause = ClosingCause::Password;
                                self.reject(client_id, cause.clone());
                                outcomes.push(HandshakeOutcome::Rejected { client_id, cause });
                                break;
                            }
                            continue;
                        }
                        self.admit_slot(client_id, &mut outcomes, &mut declaration_moved);
                        if self.mod_digest.is_none() {
                            break;
                        }
                    }
                    ClientControlMessage::PasswordProof { proof } => {
                        // A proof with no challenge outstanding (a passwordless
                        // host, an admitted slot, a second proof) changes nothing.
                        let Some(challenge) = self.challenges.remove(&client_id) else {
                            continue;
                        };
                        // A challenge is issued only under a password; a key
                        // cleared since refuses rather than admitting.
                        let Some(key) = self.password_key else {
                            let cause = ClosingCause::Password;
                            self.reject(client_id, cause.clone());
                            outcomes.push(HandshakeOutcome::Rejected { client_id, cause });
                            break;
                        };
                        let expected =
                            blake3::Hash::from(wire::password_proof(&key, &challenge.nonce));
                        // `blake3::Hash` compares in constant time.
                        if expected != blake3::Hash::from(proof) {
                            log::warn!(
                                "[Net] rejecting client {client_id}: {}",
                                DivergenceReason::Closing(ClosingCause::Password)
                            );
                            let cause = ClosingCause::Password;
                            self.reject(client_id, cause.clone());
                            outcomes.push(HandshakeOutcome::Rejected { client_id, cause });
                            break;
                        }
                        self.admit_slot(client_id, &mut outcomes, &mut declaration_moved);
                        for held in challenge.held {
                            self.apply_declaration(
                                client_id,
                                held,
                                &mut control.join_seeds,
                                &mut control.final_character_requests,
                                &mut declaration_moved,
                            );
                        }
                        if self.mod_digest.is_none() {
                            break;
                        }
                    }
                    declaration => {
                        if let Some(challenge) = self.challenges.get_mut(&client_id) {
                            // Only the latest of each kind reaches admission,
                            // so an unproven peer holds at most three.
                            let kind = std::mem::discriminant(&declaration);
                            challenge
                                .held
                                .retain(|held| std::mem::discriminant(held) != kind);
                            challenge.held.push(declaration);
                            continue;
                        }
                        self.apply_declaration(
                            client_id,
                            declaration,
                            &mut control.join_seeds,
                            &mut control.final_character_requests,
                            &mut declaration_moved,
                        );
                    }
                }
                if self.mod_digest.is_none() {
                    break;
                }
            }
            // Control is reliable-ordered. Evaluate the final retained declarations
            // once after draining this batch so an earlier stale declaration cannot
            // emit a transient diagnostic before a later same-batch replacement,
            // and parity plus a reveal in one batch promote once.
            if declaration_moved
                && self.mod_digest.is_some()
                && matches!(
                    self.slots.state(client_id),
                    Some(SlotState::Admitted | SlotState::Participating)
                )
            {
                let previous = self.holding_diagnostics.get(&client_id).cloned();
                if let Some(cause) = self.reevaluate_parity(Some(client_id))
                    && previous.as_ref() != Some(&cause)
                {
                    outcomes.push(HandshakeOutcome::ParityHeld { client_id, cause });
                }
            }
        }
        self.expire_challenges(&mut outcomes);
        control.handshakes = outcomes;
        control
    }

    /// Issue `client_id` a password challenge with a fresh nonce. Returns
    /// `false` when the OS RNG fails; the caller refuses the connection.
    fn challenge(&mut self, client_id: ClientId) -> bool {
        let mut nonce = [0; 32];
        if let Err(err) = getrandom::fill(&mut nonce) {
            log::error!("[Net] no password challenge nonce for client {client_id}: {err}");
            return false;
        }
        self.challenges.insert(
            client_id,
            OutstandingChallenge {
                nonce,
                issued_at: self.password_clock,
                held: Vec::new(),
            },
        );
        self.send_control(
            client_id,
            wire::encode(&ServerControlMessage::PasswordChallenge { nonce }),
        );
        true
    }

    /// Refuse every challenged connection whose proof has not arrived within
    /// [`PASSWORD_PROOF_BOUND`]. Runs after the poll's Control drain, so a
    /// proof drained in the poll the bound elapses admits.
    fn expire_challenges(&mut self, outcomes: &mut Vec<HandshakeOutcome>) {
        let expired: Vec<ClientId> = self
            .challenges
            .iter()
            .filter(|(_, challenge)| {
                self.password_clock.saturating_sub(challenge.issued_at) >= PASSWORD_PROOF_BOUND
            })
            .map(|(client_id, _)| *client_id)
            .collect();
        for client_id in expired {
            log::warn!("[Net] rejecting client {client_id}: no password proof arrived in time");
            let cause = ClosingCause::Password;
            self.reject(client_id, cause.clone());
            outcomes.push(HandshakeOutcome::Rejected { client_id, cause });
        }
    }

    /// Admit a pending slot whose immutable values (and any password) matched.
    fn admit_slot(
        &mut self,
        client_id: ClientId,
        outcomes: &mut Vec<HandshakeOutcome>,
        declaration_moved: &mut bool,
    ) {
        let _ = self.slots.admit(client_id);
        outcomes.push(HandshakeOutcome::Admitted { client_id });
        *declaration_moved |= self.parity_declarations.contains_key(&client_id);
        if let Some((catalog_id, level_life)) = self.relevel.clone() {
            self.send_relevel(client_id, &catalog_id, level_life, false);
        }
    }

    /// Apply one declaration a slot sent: parity, join seed, reveal or a
    /// final-character request.
    fn apply_declaration(
        &mut self,
        client_id: ClientId,
        declaration: ClientControlMessage,
        join_seeds: &mut Vec<(ClientId, ReceivedJoinSeed)>,
        final_character_requests: &mut Vec<ClientId>,
        declaration_moved: &mut bool,
    ) {
        match declaration {
            ClientControlMessage::Parity(declaration) => {
                self.parity_declarations.insert(client_id, declaration);
                *declaration_moved = true;
            }
            ClientControlMessage::JoinSeed { slots, loadout } => {
                // The engine validates the durable keys against its
                // committed declarations and applies only eligible
                // per-owner values, and checks the loadout against its own
                // mod. This transport is intentionally registry-blind, so
                // pass both through.
                join_seeds.push((client_id, ReceivedJoinSeed { slots, loadout }));
            }
            ClientControlMessage::RequestFinalCharacter => {
                final_character_requests.push(client_id);
            }
            ClientControlMessage::Revealed(level) => {
                // Retained like parity: only the batch's last
                // declaration reaches the predicate below.
                match level {
                    Some(level) => {
                        self.revealed_declarations.insert(client_id, level);
                    }
                    None => {
                        self.revealed_declarations.remove(&client_id);
                    }
                }
                *declaration_moved = true;
            }
            // The caller routes these two itself; a peer's bytes never reach
            // here with one, and if a caller did, ignoring it is safe.
            ClientControlMessage::Admission { .. } | ClientControlMessage::PasswordProof { .. } => {
                log::debug!("[Net] client {client_id}: not a declaration; ignored");
            }
        }
    }

    fn reject(&mut self, client_id: ClientId, cause: ClosingCause) {
        self.send_control(
            client_id,
            wire::encode(&ServerControlMessage::Divergence(
                DivergenceReason::Closing(cause),
            )),
        );
        if let Some(event) = self.close_slot(client_id, CloseCause::Timeout) {
            self.pending_lifecycle.push(event);
        }
        if !self.pending_disconnects.contains(&client_id) {
            self.pending_disconnects.push(client_id);
        }
    }

    fn send_divergence(&mut self, client_id: ClientId, cause: HoldingCause) -> bool {
        if self.holding_diagnostics.get(&client_id) == Some(&cause) {
            return false;
        }
        self.holding_diagnostics.insert(client_id, cause.clone());
        self.send_control(
            client_id,
            wire::encode(&ServerControlMessage::Divergence(
                DivergenceReason::Holding(cause),
            )),
        );
        true
    }

    fn relevel_recipients(&self) -> Vec<ClientId> {
        self.server
            .clients_id()
            .into_iter()
            .filter(|client_id| {
                matches!(
                    self.slots.state(*client_id),
                    Some(SlotState::Admitted | SlotState::Participating)
                )
            })
            .collect()
    }

    fn send_relevel(
        &mut self,
        client_id: ClientId,
        catalog_id: &str,
        level_life: u64,
        through_seam: bool,
    ) {
        self.send_control(
            client_id,
            wire::encode(&ServerControlMessage::Relevel {
                catalog_id: catalog_id.to_owned(),
                level_life,
                through_seam,
            }),
        );
    }

    /// Enforce the single participation predicate after any source install,
    /// host reveal, or declaration arrival. Install-driven transitions land in
    /// `pending_lifecycle`.
    fn reevaluate_parity(&mut self, only: Option<ClientId>) -> Option<HoldingCause> {
        let ids = only.map_or_else(|| self.server.clients_id(), |id| vec![id]);
        let mut selected_cause = None;
        for client_id in ids {
            let state = self.slots.state(client_id);
            if !matches!(state, Some(SlotState::Admitted | SlotState::Participating)) {
                continue;
            }
            let cause = participation_cause(
                self.mod_digest,
                self.level_parity.as_ref(),
                self.parity_declarations.get(&client_id),
                self.revealed_level.as_deref(),
                self.relevel.as_ref().map(|(_, level_life)| *level_life),
                self.revealed_declarations.get(&client_id),
            );
            match cause {
                None => {
                    if let Some(event) = self.slots.participate(client_id) {
                        self.holding_diagnostics.remove(&client_id);
                        self.begin_participation(client_id);
                        self.pending_lifecycle.push(event);
                    }
                }
                Some(cause) => {
                    if matches!(state, Some(SlotState::Participating))
                        && let Some(event) = self.slots.demote(client_id, cause.clone())
                    {
                        self.pending_lifecycle.push(event);
                    }
                    if self.parity_declarations.contains_key(&client_id) {
                        let _ = self.send_divergence(client_id, cause.clone());
                    }
                    if only == Some(client_id) {
                        selected_cause = Some(cause);
                    }
                }
            }
        }
        selected_cause
    }

    fn close_slot(&mut self, client_id: ClientId, cause: CloseCause) -> Option<SlotEvent> {
        // `close` records a tombstone for unknown/already-closed ids, so read
        // the prior state first to report only a live transport disconnect.
        let was_live = matches!(self.slots.state(client_id), Some(state) if !matches!(state, SlotState::Closed { .. }));
        self.parity_declarations.remove(&client_id);
        self.revealed_declarations.remove(&client_id);
        self.challenges.remove(&client_id);
        self.connect_claims.remove(&client_id);
        self.holding_diagnostics.remove(&client_id);
        self.participation_epochs.remove(&client_id);
        if was_live {
            self.pending_slot_disconnects.push(client_id);
        }
        self.slots.close(client_id, cause)
    }

    fn begin_participation(&mut self, client_id: ClientId) {
        let epoch = self.next_participation_epoch;
        self.next_participation_epoch = self.next_participation_epoch.wrapping_add(1);
        self.participation_epochs.insert(client_id, epoch);
        self.server.send_message(
            client_id,
            Channel::Control,
            wire::encode(&ServerControlFrame {
                participation_epoch: Some(epoch),
                payload: None,
            }),
        );
    }

    #[must_use]
    pub fn is_participating(&self, client_id: ClientId) -> bool {
        self.slots.is_participating(client_id)
    }

    /// Whether a reported entry edge still agrees with the slot's final state
    /// after the poll's complete ordered lifecycle batch.
    #[must_use]
    pub fn is_current_participation_entry(&self, event: &SlotEvent) -> bool {
        matches!(
            event,
            SlotEvent::Participating { client_id } if self.is_participating(*client_id)
        )
    }

    #[deprecated(note = "use is_participating")]
    #[must_use]
    pub fn is_accepted(&self, client_id: ClientId) -> bool {
        self.is_participating(client_id)
    }

    #[must_use]
    pub fn is_closed(&self, client_id: ClientId) -> bool {
        self.slots.is_closed(client_id)
    }

    #[must_use]
    pub fn slot_state(&self, client_id: ClientId) -> Option<SlotState> {
        self.slots.state(client_id)
    }

    #[must_use]
    pub fn participating_clients(&self) -> Vec<ClientId> {
        self.slots.participating_clients()
    }

    #[deprecated(note = "use participating_clients")]
    #[must_use]
    pub fn accepted_clients(&self) -> Vec<ClientId> {
        self.participating_clients()
    }

    #[must_use]
    pub fn connected_clients(&self) -> Vec<ClientId> {
        self.server.clients_id()
    }

    /// The immutable connection claim received during this client's transport
    /// handshake. It disappears with the connection slot.
    #[must_use]
    pub fn connect_claim(&self, client_id: ClientId) -> Option<&ConnectClaim> {
        self.connect_claims.get(&client_id)
    }

    /// Number of transport-scoped claims retained by live slots.
    #[cfg(test)]
    fn connect_claim_count(&self) -> usize {
        self.connect_claims.len()
    }

    /// Snapshots and Input are both participation-gated; held peers are drained
    /// so their reliable channel cannot overflow and disconnect them indirectly.
    pub fn send_snapshot(&mut self, client_id: ClientId, snapshot: Vec<u8>) -> bool {
        if !self.is_participating(client_id) {
            return false;
        }
        let Some(participation_epoch) = self.participation_epochs.get(&client_id).copied() else {
            return false;
        };
        self.server.send_message(
            client_id,
            Channel::Snapshot,
            wire::encode(&ParticipationFrame {
                participation_epoch,
                payload: snapshot,
            }),
        );
        true
    }

    pub fn drain_input(&mut self, client_id: ClientId) -> Vec<Vec<u8>> {
        let participating = self.is_participating(client_id);
        let expected_epoch = self.participation_epochs.get(&client_id).copied();
        let mut messages = Vec::new();
        while let Some(bytes) = self.server.receive_message(client_id, Channel::Input) {
            if !participating {
                continue;
            }
            let frame: ParticipationFrame = match wire::decode(&bytes) {
                Ok(frame) => frame,
                Err(err) => {
                    log::warn!("[Net] dropping unframed client Input from {client_id}: {err}");
                    continue;
                }
            };
            if Some(frame.participation_epoch) != expected_epoch {
                continue;
            }
            // Exhaustively classify recognized input envelopes. Net still leaves
            // their interpretation to the engine and forwards malformed bytes.
            match wire::decode::<crate::wire::ClientMessage>(&frame.payload) {
                Ok(crate::wire::ClientMessage::Input(_))
                | Ok(crate::wire::ClientMessage::Ack(_))
                | Ok(crate::wire::ClientMessage::BaselineRefresh(_))
                | Ok(crate::wire::ClientMessage::TimeSync(_))
                | Ok(crate::wire::ClientMessage::StateBaselineRefresh(_))
                | Ok(crate::wire::ClientMessage::HitDeclaration(_))
                | Ok(crate::wire::ClientMessage::SwitchDeclaration(_))
                | Ok(crate::wire::ClientMessage::Ask(_))
                | Err(_) => messages.push(frame.payload),
            }
        }
        messages
    }

    #[cfg(test)]
    fn input_is_empty(&mut self, client_id: ClientId) -> bool {
        self.server
            .receive_message(client_id, Channel::Input)
            .is_none()
    }

    /// Control may be sent to an admitted/closed slot to deliver a hold/reject
    /// diagnostic before socket teardown, except on a closing transport, which
    /// sends nothing after a slot's cause. Payload semantics remain engine-owned.
    pub fn send_control(&mut self, client_id: ClientId, payload: Vec<u8>) {
        if self.closing_elapsed.is_some() && self.slots.is_closed(client_id) {
            return;
        }
        self.server.send_message(
            client_id,
            Channel::Control,
            wire::encode(&ServerControlFrame {
                participation_epoch: self.participation_epochs.get(&client_id).copied(),
                payload: Some(payload),
            }),
        );
    }

    pub fn send_input(&mut self, client_id: ClientId, payload: Vec<u8>) {
        if self.closing_elapsed.is_some() {
            return;
        }
        self.server.send_message(client_id, Channel::Input, payload);
    }

    /// Reliable observer facts belong to exactly this participation generation.
    pub fn send_weapon_cues(&mut self, client_id: ClientId, cues: Vec<wire::WeaponCue>) -> bool {
        if !self.is_participating(client_id) {
            return false;
        }
        let Some(participation_epoch) = self.participation_epochs.get(&client_id).copied() else {
            return false;
        };
        let message = wire::WeaponCuesMessage {
            participation_epoch,
            cues,
        };
        if !message.is_valid() {
            return false;
        }
        self.send_input(
            client_id,
            wire::encode(&wire::ServerMessage::WeaponCues(message)),
        );
        true
    }

    /// Open a UI tree on one client's screen. Reliable, and dropped on arrival
    /// if the client's participation has moved on. Returns whether it was sent:
    /// not to a client out of participation, nor with a name over the bound.
    pub fn send_open_menu(
        &mut self,
        client_id: ClientId,
        tree: String,
        on_commit: Option<wire::WireCommit>,
    ) -> bool {
        if !self.is_participating(client_id) {
            return false;
        }
        let Some(participation_epoch) = self.participation_epochs.get(&client_id).copied() else {
            return false;
        };
        let message = wire::ServerOpenMenu {
            participation_epoch,
            tree,
            on_commit,
        };
        if !message.is_valid() {
            log::warn!(
                "[Net] menu `{}` not opened on client {client_id}: a name is blank or too long",
                message.tree
            );
            return false;
        }
        self.send_input(
            client_id,
            wire::encode(&wire::ServerMessage::OpenMenu(message)),
        );
        true
    }

    /// Send one transient server presentation event to its exact recipient.
    ///
    /// The current participation frame fences delayed cosmetics without adding
    /// acknowledgement, resend, or reconciliation to the unreliable lane.
    pub fn send_presentation(
        &mut self,
        client_id: ClientId,
        message: ServerPresentationMessage,
    ) -> bool {
        if !self.is_participating(client_id) {
            return false;
        }
        let Some(participation_epoch) = self.participation_epochs.get(&client_id).copied() else {
            return false;
        };
        self.server.send_message(
            client_id,
            Channel::Presentation,
            wire::encode(&ParticipationFrame {
                participation_epoch,
                payload: wire::encode(&message),
            }),
        );
        true
    }

    /// Send shared presentation to the current participants, encoding its inner
    /// payload once. Each recipient still receives its own participation frame.
    /// Returns the number of eligible recipients attempted; delivery is unreliable.
    pub fn broadcast_presentation(&mut self, message: ServerPresentationMessage) -> usize {
        let recipients = self.participating_clients();
        if recipients.is_empty() {
            return 0;
        }
        let payload = wire::encode(&message);
        let mut sent = 0;
        for client_id in recipients {
            let Some(participation_epoch) = self.participation_epochs.get(&client_id).copied()
            else {
                continue;
            };
            self.server.send_message(
                client_id,
                Channel::Presentation,
                wire::encode(&ParticipationFrame {
                    participation_epoch,
                    payload: payload.clone(),
                }),
            );
            sent += 1;
        }
        sent
    }

    pub fn packets_to_send(&mut self, client_id: ClientId) -> Vec<Vec<u8>> {
        self.server
            .get_packets_to_send(client_id)
            .unwrap_or_default()
    }

    pub fn process_packet_from(&mut self, packet: &[u8], client_id: ClientId) {
        let _ = self.server.process_packet_from(packet, client_id);
    }

    /// Add an in-memory relay connection for deterministic transport tests.
    ///
    /// Relay connections bypass renetcode, so their optional user data is
    /// decoded here just as it is on the production `ClientConnected` edge.
    pub fn add_relay_connection(
        &mut self,
        client_id: ClientId,
        user_data: Option<[u8; NETCODE_USER_DATA_BYTES]>,
    ) {
        self.server.add_connection(client_id);
        self.slots.on_connect(client_id);
        if let Some(user_data) = user_data
            && let Some(claim) = wire::decode_connect_claim(&user_data)
        {
            self.connect_claims.insert(client_id, claim);
        }
    }

    #[must_use]
    pub fn close_relay_connection(
        &mut self,
        client_id: ClientId,
        cause: CloseCause,
    ) -> Option<SlotEvent> {
        self.server.remove_connection(client_id);
        self.close_slot(client_id, cause)
    }

    pub fn update_connections(&mut self, dt: Duration) {
        self.password_clock = self.password_clock.saturating_add(dt);
        self.server.update(dt);
    }

    pub fn poll_handshakes(&mut self) -> ServerPoll {
        // A relay connection has no netcode transport, so no silence sample:
        // its `Transport` ends stay timeouts.
        self.collect_server_events(Duration::ZERO);
        self.apply_pending_disconnects();
        self.discard_ineligible_input();
        let control = self.process_control_messages();
        self.discard_ineligible_input();
        let lifecycle = std::mem::take(&mut self.pending_lifecycle);
        let disconnects = std::mem::take(&mut self.pending_slot_disconnects);
        ServerPoll {
            disconnects,
            handshakes: control.handshakes,
            lifecycle,
            join_seeds: control.join_seeds,
            final_character_requests: control.final_character_requests,
        }
    }
}

/// The single participation predicate: `None` means the slot participates.
/// Content parity is checked first, then the revealed term, so both revealed
/// causes rank below every content cause. Check order is the published
/// holding-diagnostic precedence.
///
/// The revealed term names an install, not only a map: on a catalog level
/// (`installed_life` is `Some`) the client must have revealed that life. A
/// same-map restart keeps identity and digest, so without the life a client's
/// reveal of the previous install would promote it into the new one.
fn participation_cause(
    installed_mod_digest: Option<[u8; 32]>,
    installed_level: Option<&(String, [u8; 32])>,
    declaration: Option<&ParityDeclaration>,
    host_revealed: Option<&str>,
    installed_life: Option<u64>,
    client_revealed: Option<&RevealedLevel>,
) -> Option<HoldingCause> {
    if let Some(cause) = parity_cause(installed_mod_digest, installed_level, declaration) {
        return Some(cause);
    }
    // Parity matching implies an installed level; stay total regardless.
    let Some((identity, _)) = installed_level else {
        return Some(HoldingCause::HostLevelAbsent);
    };
    if host_revealed != Some(identity.as_str()) {
        return Some(HoldingCause::HostNotRevealed {
            identity: identity.clone(),
        });
    }
    let client_revealed_install = client_revealed.is_some_and(|revealed| {
        revealed.identity == *identity
            && installed_life.is_none_or(|life| revealed.level_life == Some(life))
    });
    if !client_revealed_install {
        return Some(HoldingCause::ClientNotRevealed {
            identity: identity.clone(),
        });
    }
    None
}

/// `None` means the declaration and installed triple match. The order here is
/// the content half of the published holding-diagnostic precedence.
fn parity_cause(
    installed_mod_digest: Option<[u8; 32]>,
    installed_level: Option<&(String, [u8; 32])>,
    declaration: Option<&ParityDeclaration>,
) -> Option<HoldingCause> {
    let Some(installed_mod_digest) = installed_mod_digest else {
        return Some(HoldingCause::HostLevelAbsent);
    };
    let Some(declaration) = declaration else {
        return Some(HoldingCause::HostLevelAbsent);
    };
    if declaration.mod_digest != installed_mod_digest {
        return Some(HoldingCause::ModDigest {
            expected: installed_mod_digest,
            received: declaration.mod_digest,
        });
    }
    let Some((expected_identity, expected_digest)) = installed_level else {
        return Some(HoldingCause::HostLevelAbsent);
    };
    let Some((received_identity, received_digest)) = &declaration.level else {
        return Some(HoldingCause::LevelAbsent {
            expected_identity: expected_identity.clone(),
        });
    };
    if received_identity != expected_identity {
        return Some(HoldingCause::LevelIdentity {
            expected: expected_identity.clone(),
            received: received_identity.clone(),
        });
    }
    if received_digest != expected_digest {
        return Some(HoldingCause::LevelDigest {
            identity: expected_identity.clone(),
            expected: *expected_digest,
            received: *received_digest,
        });
    }
    None
}

/// Connect attempts before a client that has never reached its host gives up.
/// netcode times each attempt out after 15 s without a reply, so this covers a
/// host started up to about a minute after the client. A main-thread stall past
/// 15 s while still connecting spends an attempt too. Only unanswered attempts
/// retry: a denial (full host) or an expired token ends the connect.
pub const CONNECT_ATTEMPTS: u32 = 4;

/// One server Control frame as the client drained it: an engine message, or
/// the payload-less marker that arms a participation epoch.
#[derive(Debug, Clone, PartialEq)]
pub enum ControlArrival {
    ParticipationMarker { epoch: u64 },
    Message(ServerControlMessage),
}

/// Why a client's connection is over, once it is. A client still retrying an
/// unanswered first connect has not ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionEnd {
    /// This client left: [`NetClient::disconnect`].
    Left,
    /// An established connection ended without this client leaving: the host
    /// closed it, went silent, or the transport failed.
    Lost,
    /// No connect attempt was answered within the attempt budget, or the host
    /// refused the connect.
    NeverConnected,
}

/// Synchronous client transport. It declares values but never compares them.
pub struct NetClient {
    client: RenetClient,
    transport: NetcodeClientTransport,
    /// The real host, as logs name it. The transport may dial a lag proxy in
    /// its place: see [`NetClient::dial_addr`].
    server_addr: SocketAddr,
    /// Attempt N connects as `base_client_id + (N - 1)`.
    base_client_id: u64,
    user_data: Option<[u8; NETCODE_USER_DATA_BYTES]>,
    /// netcode clock: construction time plus every counted `update` step.
    clock: Duration,
    /// The first `update` carries everything since construction — on a
    /// `--connect` boot, renderer init and mod init on the main thread — so it
    /// does not count against the connect timeout.
    polled: bool,
    connect_attempt: u32,
    ever_connected: bool,
    /// Set by [`NetClient::disconnect`]: the ending is this client's own.
    left: bool,
    /// Control drained when the connection ended, ahead of the next drain.
    /// Messages that arrived with the host's disconnect stay readable only
    /// until the next update, and a closing cause among them is why the
    /// connection ended.
    held_control: Vec<ControlArrival>,
    /// The key of the password this client answers a host's challenge with,
    /// if it has one. Without one it answers with an empty proof, which no
    /// password host accepts.
    password_key: Option<[u8; 32]>,
    failure_reported: bool,
    transient_error_logged: bool,
    admission_sent: bool,
    parity_sent: bool,
    join_seed_sent: bool,
    join_seed: BTreeMap<String, JoinSeedValue>,
    /// The joining character's loadout, sent with `join_seed`.
    join_loadout: Option<CarriedLoadoutWire>,
    /// Whether the host holds the current `revealed_level`. A fresh
    /// connection starts sent: the host reads an absent record as not revealed.
    revealed_sent: bool,
    mod_identity: Option<(String, String)>,
    mod_digest: Option<[u8; 32]>,
    level_parity: Option<(String, [u8; 32])>,
    revealed_level: Option<RevealedLevel>,
    active_participation_epoch: Option<u64>,
    /// Menus that overtook the marker of their participation, undecoded.
    early_menus: Vec<Vec<u8>>,
    retired_participation_epoch: Option<u64>,
    legacy_kinematic_static_fingerprint: Option<[u8; 32]>,
    /// Relay the transport dials in place of `server_addr`, set by
    /// [`NetClient::new_behind_lag_proxy`]. It runs on its own threads;
    /// dropping the client joins them.
    #[cfg(feature = "dev-tools")]
    lag_proxy: Option<crate::lag_proxy::LagProxy>,
}

fn client_transport(
    socket: UdpSocket,
    server_addr: SocketAddr,
    client_id: u64,
    current_time: Duration,
    user_data: Option<[u8; NETCODE_USER_DATA_BYTES]>,
) -> Result<NetcodeClientTransport, NetcodeTransportError> {
    NetcodeClientTransport::new(
        current_time,
        ClientAuthentication::Unsecure {
            client_id,
            protocol_id: transport_protocol_id(),
            server_addr,
            user_data,
        },
        socket,
    )
    .map_err(Into::into)
}

impl NetClient {
    pub fn new(
        socket: UdpSocket,
        server_addr: SocketAddr,
        client_id: u64,
        current_time: Duration,
        kinematic_static_fingerprint: Option<[u8; 32]>,
        user_data: Option<[u8; NETCODE_USER_DATA_BYTES]>,
    ) -> Result<Self, NetcodeTransportError> {
        let client = RenetClient::new(connection_config());
        let transport = client_transport(socket, server_addr, client_id, current_time, user_data)?;
        Ok(Self {
            client,
            transport,
            server_addr,
            base_client_id: client_id,
            user_data,
            clock: current_time,
            polled: false,
            connect_attempt: 1,
            ever_connected: false,
            left: false,
            held_control: Vec::new(),
            failure_reported: false,
            transient_error_logged: false,
            admission_sent: false,
            parity_sent: false,
            join_seed_sent: false,
            join_seed: BTreeMap::new(),
            join_loadout: None,
            revealed_sent: true,
            mod_identity: None,
            password_key: None,
            mod_digest: None,
            level_parity: None,
            revealed_level: None,
            active_participation_epoch: None,
            early_menus: Vec::new(),
            retired_participation_epoch: None,
            legacy_kinematic_static_fingerprint: kinematic_static_fingerprint,
            #[cfg(feature = "dev-tools")]
            lag_proxy: None,
        })
    }

    pub fn set_mod_identity(&mut self, id: String, version: String) {
        self.mod_identity = Some((id, version));
    }

    /// Set the password this client answers a host's challenge with; empty
    /// clears it. The client keeps only the derived key.
    pub fn set_session_password(&mut self, password: &str) {
        self.password_key = (!password.is_empty()).then(|| wire::session_password_key(password));
    }

    pub fn set_mod_digest(&mut self, digest: Option<[u8; 32]>) {
        if self.mod_digest != digest {
            self.mod_digest = digest;
            self.parity_sent = false;
        }
    }

    pub fn set_level_parity(&mut self, level: Option<(String, [u8; 32])>) {
        if self.level_parity != level {
            self.level_parity = level;
            self.parity_sent = false;
            self.join_seed_sent = false;
        }
    }

    /// Declare the level install this client has revealed (finished settling),
    /// or `None` at unload and suspend. Independent of parity: a mod-digest or
    /// level change re-declares parity but leaves this declaration as set.
    pub fn set_revealed_level(&mut self, level: Option<RevealedLevel>) {
        if self.revealed_level != level {
            self.revealed_level = level;
            self.revealed_sent = false;
        }
    }

    /// The level install this client currently declares revealed, if any.
    pub fn revealed_level(&self) -> Option<&RevealedLevel> {
        self.revealed_level.as_ref()
    }

    /// Replace the values and the character loadout to carry with the next
    /// content-parity declaration. An empty map is a meaningful seed: it
    /// explicitly starts a player at the host's declared defaults when no
    /// local persistence exists. A `None` loadout is a character with none.
    pub fn set_join_seed(
        &mut self,
        slots: BTreeMap<String, JoinSeedValue>,
        loadout: Option<CarriedLoadoutWire>,
    ) {
        self.join_seed = slots;
        self.join_loadout = loadout;
        self.join_seed_sent = false;
    }

    /// Ask the host for this seat's final character at this client's own
    /// leave. Sent at once on a live connection; returns whether it was. The
    /// answer arrives as [`ServerControlMessage::FinalCharacter`], and only
    /// on a connection that has participated.
    pub fn request_final_character(&mut self) -> bool {
        if !self.client.is_connected() || !self.admission_sent {
            return false;
        }
        self.client.send_message(
            Channel::Control,
            wire::encode(&ClientControlMessage::RequestFinalCharacter),
        );
        true
    }

    #[deprecated(note = "use set_mod_digest and set_level_parity")]
    pub fn set_kinematic_static_fingerprint(&mut self, fingerprint: [u8; 32]) {
        if self.legacy_kinematic_static_fingerprint == Some(fingerprint) {
            return;
        }
        if self.admission_sent {
            self.client.disconnect();
        }
        self.legacy_kinematic_static_fingerprint = Some(fingerprint);
    }

    fn queue_control_messages(&mut self) {
        if !self.client.is_connected() {
            return;
        }
        if !self.admission_sent
            && let Some((mod_id, mod_version)) = self.mod_identity.clone()
        {
            self.client.send_message(
                Channel::Control,
                wire::encode(&ClientControlMessage::Admission {
                    protocol: protocol_version(),
                    mod_id,
                    mod_version,
                }),
            );
            self.admission_sent = true;
        }
        if !self.parity_sent
            && let Some(mod_digest) = self.mod_digest
        {
            self.client.send_message(
                Channel::Control,
                wire::encode(&ClientControlMessage::Parity(ParityDeclaration {
                    mod_digest,
                    level: self.level_parity.clone(),
                })),
            );
            self.parity_sent = true;
            if !self.join_seed_sent {
                self.client.send_message(
                    Channel::Control,
                    wire::encode(&ClientControlMessage::JoinSeed {
                        slots: self.join_seed.clone(),
                        loadout: self.join_loadout.clone(),
                    }),
                );
                self.join_seed_sent = true;
            }
        }
        if !self.revealed_sent {
            self.client.send_message(
                Channel::Control,
                wire::encode(&ClientControlMessage::Revealed(self.revealed_level.clone())),
            );
            self.revealed_sent = true;
        }
    }

    /// Advance the connection. The connect clock starts at the first poll, not
    /// at construction. A connect attempt the host never answered is retried
    /// with a fresh socket and token, up to [`CONNECT_ATTEMPTS`]. Once the
    /// connection has ended, every call returns the ending error; this
    /// transport logs that ending once, naming the host (renetcode separately
    /// logs each attempt's timeout). A frame error that leaves the connection
    /// open is returned and warned about once per streak of failing frames.
    pub fn update(&mut self, dt: Duration) -> Result<(), NetcodeTransportError> {
        let dt = if self.polled { dt } else { Duration::ZERO };
        self.polled = true;
        self.clock += dt;
        self.client.update(dt);
        let result = self.update_transport(dt).and_then(|()| {
            self.queue_control_messages();
            self.transport.send_packets(&mut self.client)
        });
        if self.client.is_connected() {
            self.ever_connected = true;
        }
        let Err(err) = result else {
            self.transient_error_logged = false;
            return Ok(());
        };
        if self.retry_unanswered_connect() {
            return Ok(());
        }
        if self.transport.disconnect_reason().is_none() {
            if !self.transient_error_logged {
                self.transient_error_logged = true;
                log::warn!(
                    "[Net] transport error talking to host {}: {err}",
                    self.server_addr
                );
            }
        } else if !self.failure_reported {
            self.failure_reported = true;
            if self.ever_connected {
                // A host that closed this slot sent its cause first; read it
                // before it is lost, and leave the ending to the engine.
                self.held_control = self.drain_control_arrivals();
                let host_closed = self.held_control.iter().any(|arrival| {
                    matches!(
                        arrival,
                        ControlArrival::Message(ServerControlMessage::Divergence(
                            DivergenceReason::Closing(_)
                        ))
                    )
                });
                if host_closed {
                    log::debug!("[Net] host {} closed this connection", self.server_addr);
                } else {
                    log::error!("[Net] lost connection to host {}: {err}", self.server_addr);
                }
            } else {
                log::error!(
                    "[Net] could not connect to host {} after {} attempt(s): {err}",
                    self.server_addr,
                    self.connect_attempt
                );
            }
        }
        Err(err)
    }

    /// Receive and advance netcode, skipping ICMP port-unreachable reports.
    /// Windows surfaces one as a `ConnectionReset` from `recv_from` after a send
    /// to a port nothing listens on — a host not up yet, or a mistyped port —
    /// and renet_netcode's client returns it before advancing its clock, so the
    /// connect timeout would stall and the reset would read as a failure.
    /// renet_netcode's server transport already skips these; netcode's timeout
    /// governs here.
    fn update_transport(&mut self, dt: Duration) -> Result<(), NetcodeTransportError> {
        const MAX_SKIPPED_RESETS: usize = 16;
        let mut skipped = 0;
        loop {
            match self.transport.update(dt, &mut self.client) {
                Err(NetcodeTransportError::IO(err))
                    if err.kind() == std::io::ErrorKind::ConnectionReset
                        && skipped < MAX_SKIPPED_RESETS =>
                {
                    skipped += 1;
                }
                result => return result,
            }
        }
    }

    /// Replace a transport whose connect request or response went unanswered,
    /// returning whether a new attempt started. Never applies once connected:
    /// a dropped session is not silently rejoined.
    fn retry_unanswered_connect(&mut self) -> bool {
        let unanswered = matches!(
            self.transport.disconnect_reason(),
            Some(
                NetcodeDisconnectReason::ConnectionRequestTimedOut
                    | NetcodeDisconnectReason::ConnectionResponseTimedOut
            )
        );
        if !unanswered || self.ever_connected || self.connect_attempt >= CONNECT_ATTEMPTS {
            return false;
        }
        let dial_addr = self.dial_addr();
        let bind_addr: SocketAddr = match dial_addr {
            SocketAddr::V4(_) => (Ipv4Addr::UNSPECIFIED, 0).into(),
            SocketAddr::V6(_) => (Ipv6Addr::UNSPECIFIED, 0).into(),
        };
        // A fresh id: a host that saw the timed-out response may still hold the
        // old one as connected and would deny it.
        let client_id = self
            .base_client_id
            .wrapping_add(u64::from(self.connect_attempt));
        let transport = UdpSocket::bind(bind_addr)
            .map_err(NetcodeTransportError::IO)
            .and_then(|socket| {
                client_transport(socket, dial_addr, client_id, self.clock, self.user_data)
            });
        match transport {
            Ok(transport) => {
                self.connect_attempt += 1;
                log::warn!(
                    "[Net] no answer from host {}; retrying (attempt {} of {CONNECT_ATTEMPTS})",
                    self.server_addr,
                    self.connect_attempt
                );
                self.transport = transport;
                self.client = RenetClient::new(connection_config());
                true
            }
            Err(err) => {
                log::error!("[Net] could not rebuild the client transport: {err}");
                false
            }
        }
    }

    /// The address the transport sends to: the lag proxy when one relays for
    /// this client, else the host itself. A retry keeps the same proxy and its
    /// profile; its fresh socket is a new peer to the proxy, which opens a
    /// fresh upstream socket, so the host sees a new address as it would
    /// without the proxy.
    fn dial_addr(&self) -> SocketAddr {
        #[cfg(feature = "dev-tools")]
        if let Some(proxy) = &self.lag_proxy {
            return proxy.local_addr();
        }
        self.server_addr
    }

    #[must_use]
    pub fn is_connected(&self) -> bool {
        self.client.is_connected()
    }

    /// Leave the session: send netcode's disconnect packet to the host now,
    /// so it closes this slot as a disconnect rather than waiting out the
    /// keepalive timeout. The packet is a single unacknowledged datagram; if
    /// it is lost the host times the slot out instead. Idempotent, and quiet:
    /// a left connection logs no lost-host error.
    pub fn disconnect(&mut self) {
        if self.left {
            return;
        }
        self.left = true;
        self.failure_reported = true;
        self.client.disconnect();
        self.transport.disconnect();
    }

    /// Why this connection is over, or `None` while it is live or still
    /// connecting, a retry of an unanswered first connect included. Read it
    /// after [`NetClient::update`], which starts any retry.
    #[must_use]
    pub fn connection_end(&self) -> Option<ConnectionEnd> {
        if self.left {
            return Some(ConnectionEnd::Left);
        }
        if self.transport.disconnect_reason().is_none() && !self.client.is_disconnected() {
            return None;
        }
        Some(if self.ever_connected {
            ConnectionEnd::Lost
        } else {
            ConnectionEnd::NeverConnected
        })
    }

    /// Whether the host has activated the current participation generation.
    /// Gameplay-local work such as private persistence must pause while a
    /// parity or reveal demotion leaves the transport connection open.
    #[must_use]
    pub fn is_participating(&self) -> bool {
        self.active_participation_epoch.is_some()
    }

    /// The participation generation whose snapshots are accepted now, or
    /// `None` while held. A new value marks a participation entry, including a
    /// demotion and re-promotion drained in one frame, which
    /// [`Self::is_participating`] alone cannot tell apart from no change.
    #[must_use]
    pub fn participation_epoch(&self) -> Option<u64> {
        self.active_participation_epoch
    }

    #[must_use]
    pub fn admission_sent(&self) -> bool {
        self.admission_sent
    }

    #[deprecated(note = "use admission_sent")]
    #[must_use]
    pub fn handshake_sent(&self) -> bool {
        self.admission_sent
    }

    pub fn send_input(&mut self, input: Vec<u8>) {
        let Some(participation_epoch) = self.active_participation_epoch else {
            return;
        };
        self.client.send_message(
            Channel::Input,
            wire::encode(&ParticipationFrame {
                participation_epoch,
                payload: input,
            }),
        );
    }

    pub fn drain_input(&mut self) -> Vec<Vec<u8>> {
        let mut messages = std::mem::take(&mut self.early_menus);
        messages.extend(drain_client_channel(&mut self.client, Channel::Input));
        messages
            .into_iter()
            .filter(|bytes| match wire::decode::<wire::ServerMessage>(bytes) {
                Ok(wire::ServerMessage::WeaponCues(message)) => {
                    self.client.is_connected()
                        && self.active_participation_epoch == Some(message.participation_epoch)
                        && message.is_valid()
                }
                Ok(wire::ServerMessage::OpenMenu(message)) => {
                    let opens = self.client.is_connected() && message.is_valid();
                    if opens && self.awaits_its_marker(message.participation_epoch) {
                        self.early_menus.push(bytes.clone());
                        return false;
                    }
                    opens && self.active_participation_epoch == Some(message.participation_epoch)
                }
                _ => true,
            })
            .collect()
    }

    /// `epoch` is ahead of every one this client has been in: its marker, on
    /// another channel, has yet to arrive.
    fn awaits_its_marker(&self, epoch: u64) -> bool {
        [
            self.active_participation_epoch,
            self.retired_participation_epoch,
        ]
        .into_iter()
        .flatten()
        .all(|known| epoch_is_newer(epoch, known))
    }

    pub fn drain_snapshots(&mut self) -> Vec<Vec<u8>> {
        let mut accepted = Vec::new();
        for bytes in drain_client_channel(&mut self.client, Channel::Snapshot) {
            let frame: ParticipationFrame = match wire::decode(&bytes) {
                Ok(frame) => frame,
                Err(err) => {
                    log::warn!("[Net] dropping unframed server Snapshot: {err}");
                    continue;
                }
            };
            if self.accept_snapshot_epoch(frame.participation_epoch) {
                accepted.push(frame.payload);
            }
        }
        accepted
    }

    /// Drain decoded passive presentation events and player-addressed
    /// presentation commands from the dedicated unreliable channel. Only the
    /// current participation epoch is accepted; held/disconnected clients
    /// exhaust and discard the lane.
    pub fn drain_presentation(&mut self) -> Vec<ServerPresentationMessage> {
        let bytes = drain_client_channel(&mut self.client, Channel::Presentation);
        if !self.client.is_connected() || self.active_participation_epoch.is_none() {
            return Vec::new();
        }
        bytes
            .into_iter()
            .filter_map(|bytes| {
                let frame: ParticipationFrame = match wire::decode(&bytes) {
                    Ok(frame) => frame,
                    Err(err) => {
                        log::warn!("[Net] dropping unframed server Presentation message: {err}");
                        return None;
                    }
                };
                if self.active_participation_epoch != Some(frame.participation_epoch) {
                    return None;
                }
                match wire::decode(&frame.payload) {
                    Ok(message) => Some(message),
                    Err(err) => {
                        log::warn!("[Net] dropping malformed server Presentation message: {err}");
                        None
                    }
                }
            })
            .collect()
    }

    /// Decode every server Control envelope currently queued by renet. Malformed
    /// payloads are isolated to this message: later reliable controls remain
    /// deliverable and the engine never needs to guess an untagged payload type.
    /// Route returned lifecycle controls before draining snapshots: epoch filtering
    /// keeps a later same-batch promotion's snapshots available.
    pub fn drain_control(&mut self) -> Vec<ServerControlMessage> {
        self.drain_control_arrivals()
            .into_iter()
            .filter_map(|arrival| match arrival {
                ControlArrival::Message(message) => Some(message),
                ControlArrival::ParticipationMarker { .. } => None,
            })
            .collect()
    }

    /// [`Self::drain_control`] with each participation marker kept in its
    /// place, for tests asserting Control order around promotion. Applies the
    /// same epoch effects.
    #[cfg(any(test, feature = "dev-tools"))]
    pub fn drain_control_with_markers(&mut self) -> Vec<ControlArrival> {
        self.drain_control_arrivals()
    }

    fn drain_control_arrivals(&mut self) -> Vec<ControlArrival> {
        let mut arrivals = std::mem::take(&mut self.held_control);
        let received: Vec<ControlArrival> =
            drain_client_channel(&mut self.client, Channel::Control)
                .into_iter()
                .filter_map(|bytes| {
                    let frame: ServerControlFrame = match wire::decode(&bytes) {
                        Ok(frame) => frame,
                        Err(err) => {
                            log::warn!("[Net] dropping unframed server Control message: {err}");
                            return None;
                        }
                    };
                    let Some(payload) = frame.payload else {
                        let Some(epoch) = frame.participation_epoch else {
                            log::warn!("[Net] dropping participation marker without an epoch");
                            return None;
                        };
                        self.activate_participation(epoch);
                        return Some(ControlArrival::ParticipationMarker { epoch });
                    };
                    let message: ServerControlMessage = match wire::decode(&payload) {
                        Ok(message) => message,
                        Err(err) => {
                            log::warn!("[Net] dropping malformed server Control message: {err}");
                            return None;
                        }
                    };
                    if matches!(
                        message,
                        ServerControlMessage::Divergence(DivergenceReason::Holding(_))
                    ) && let Some(epoch) = frame.participation_epoch
                    {
                        self.retire_participation(epoch);
                    }
                    // The transport answers a password challenge itself.
                    if let ServerControlMessage::PasswordChallenge { nonce } = message {
                        // Without a password there is nothing to prove: the
                        // empty proof is refused at once, not at the bound.
                        let proof = self
                            .password_key
                            .map_or([0; 32], |key| wire::password_proof(&key, &nonce));
                        self.client.send_message(
                            Channel::Control,
                            wire::encode(&ClientControlMessage::PasswordProof { proof }),
                        );
                        return None;
                    }
                    Some(ControlArrival::Message(message))
                })
                .collect();
        arrivals.extend(received);
        arrivals
    }

    fn accept_snapshot_epoch(&self, epoch: u64) -> bool {
        self.active_participation_epoch == Some(epoch)
    }

    fn retire_participation(&mut self, epoch: u64) {
        if self
            .retired_participation_epoch
            .is_none_or(|retired| epoch_is_newer(epoch, retired))
        {
            self.retired_participation_epoch = Some(epoch);
        }
        if self
            .active_participation_epoch
            .is_some_and(|active| !epoch_is_newer(active, epoch))
        {
            self.active_participation_epoch = None;
        }
    }

    fn activate_participation(&mut self, epoch: u64) {
        if self.active_participation_epoch == Some(epoch) {
            return;
        }
        if self.active_participation_epoch.is_some() {
            return;
        }
        if self
            .retired_participation_epoch
            .is_some_and(|retired| !epoch_is_newer(epoch, retired))
        {
            return;
        }
        self.active_participation_epoch = Some(epoch);
    }

    pub fn packets_to_send(&mut self) -> Vec<Vec<u8>> {
        self.client.get_packets_to_send()
    }

    pub fn process_packet(&mut self, packet: &[u8]) {
        self.client.process_packet(packet);
    }

    pub fn set_connected(&mut self) {
        self.client.set_connected();
    }

    pub fn update_connections(&mut self, dt: Duration) {
        self.client.update(dt);
        self.queue_control_messages();
    }
}

#[cfg(feature = "dev-tools")]
impl NetServer {
    /// [`NetServer::new`] behind a host-mode lag proxy that owns
    /// `public_socket`. The transport binds an internal loopback port but still
    /// advertises `public_addr`, the address clients dial, so the relay is
    /// invisible to them.
    pub fn new_behind_lag_proxy(
        public_socket: UdpSocket,
        public_addr: SocketAddr,
        max_clients: usize,
        current_time: Duration,
        kinematic_static_fingerprint: Option<[u8; 32]>,
    ) -> Result<Self, NetcodeTransportError> {
        let internal = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
        let internal_addr = internal.local_addr()?;
        let proxy = crate::lag_proxy::LagProxy::host(public_socket, internal_addr)?;
        let mut server = Self::new(
            internal,
            public_addr,
            max_clients,
            current_time,
            kinematic_static_fingerprint,
        )?;
        server.lag_proxy = Some(proxy);
        Ok(server)
    }

    /// The lag proxy relaying for this server, if any.
    #[must_use]
    pub fn lag_proxy(&self) -> Option<&crate::lag_proxy::LagProxy> {
        self.lag_proxy.as_ref()
    }
}

#[cfg(feature = "dev-tools")]
impl NetClient {
    /// [`NetClient::new`] behind a client-mode lag proxy: the transport dials a
    /// loopback relay that forwards to `server_addr`. Logs still name the host.
    pub fn new_behind_lag_proxy(
        socket: UdpSocket,
        server_addr: SocketAddr,
        client_id: u64,
        current_time: Duration,
        kinematic_static_fingerprint: Option<[u8; 32]>,
        user_data: Option<[u8; NETCODE_USER_DATA_BYTES]>,
    ) -> Result<Self, NetcodeTransportError> {
        let proxy = crate::lag_proxy::LagProxy::client(server_addr)?;
        let mut client = Self::new(
            socket,
            proxy.local_addr(),
            client_id,
            current_time,
            kinematic_static_fingerprint,
            user_data,
        )?;
        client.server_addr = server_addr;
        client.lag_proxy = Some(proxy);
        Ok(client)
    }

    /// The lag proxy relaying for this client, if any.
    #[must_use]
    pub fn lag_proxy(&self) -> Option<&crate::lag_proxy::LagProxy> {
        self.lag_proxy.as_ref()
    }
}

fn epoch_is_newer(candidate: u64, reference: u64) -> bool {
    candidate != reference && candidate.wrapping_sub(reference) < (1_u64 << 63)
}

fn drain_client_channel(client: &mut RenetClient, channel: Channel) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    while let Some(bytes) = client.receive_message(channel) {
        out.push(bytes.to_vec());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::reveal_both;
    use proptest::prelude::*;

    const RELAY_CLIENT_ID: ClientId = 41;

    fn loopback_server() -> (NetServer, SocketAddr) {
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind server socket");
        let addr = socket.local_addr().expect("server local address");
        let server = NetServer::new(socket, addr, 8, Duration::from_secs(1), None)
            .expect("construct server");
        (server, addr)
    }

    fn loopback_client(server_addr: SocketAddr) -> NetClient {
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind client socket");
        NetClient::new(socket, server_addr, 7, Duration::from_secs(1), None, None)
            .expect("construct client")
    }

    fn pump_until_connected(client: &mut NetClient, server: &mut NetServer) -> bool {
        let step = Duration::from_millis(16);
        for _ in 0..200 {
            client.update(step).expect("client update while connecting");
            let _ = server.update(step).expect("server update");
            if client.is_connected() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        false
    }

    /// Regression: a `--connect` boot blocks the main thread between endpoint
    /// construction and the first poll (renderer and mod init), and that whole
    /// gap arrived as the first `dt`, timing the connect out before a single
    /// request was sent. The first poll now starts the connect clock.
    #[test]
    fn a_stall_before_the_first_poll_does_not_time_out_the_connect() {
        let (mut server, server_addr) = loopback_server();
        let mut client = loopback_client(server_addr);

        client
            .update(Duration::from_secs(21))
            .expect("the first poll's stall is not counted");
        assert!(pump_until_connected(&mut client, &mut server));
        assert_eq!(client.connect_attempt, 1, "connected without a retry");
    }

    /// A host that starts after the client: the unanswered attempt is retried
    /// without surfacing an error, and the retry connects.
    #[test]
    fn a_host_that_starts_after_the_first_attempt_times_out_is_reached_by_a_retry() {
        let capture = postretro_test_log_capture::LogCapture::start();
        let reserved = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("reserve a port");
        let server_addr = reserved.local_addr().expect("reserved address");
        drop(reserved);
        let mut client = loopback_client(server_addr);

        client
            .update(Duration::ZERO)
            .expect("first poll sends a request");
        client
            .update(Duration::from_secs(16))
            .expect("the timed-out attempt is retried, not reported");
        assert_eq!(client.connect_attempt, 2);
        assert_eq!(
            client.connection_end(),
            None,
            "a retrying connect has not ended"
        );

        let socket = UdpSocket::bind(server_addr).expect("host binds the reserved port");
        let mut server = NetServer::new(socket, server_addr, 8, Duration::from_secs(1), None)
            .expect("construct server");
        assert!(pump_until_connected(&mut client, &mut server));
        capture.assert_not_logged(log::Level::Error, "could not connect");
    }

    #[test]
    fn an_unanswered_client_reports_one_failure_after_the_attempt_budget() {
        let capture = postretro_test_log_capture::LogCapture::start();
        // Bound but never read: requests land and nothing answers.
        let silent_socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind silent socket");
        let silent = silent_socket.local_addr().expect("silent address");
        let mut client = loopback_client(silent);

        let results: Vec<bool> = (0..(CONNECT_ATTEMPTS * 4))
            .map(|_| client.update(Duration::from_secs(16)).is_err())
            .collect();
        let first_err = results
            .iter()
            .position(|&err| err)
            .expect("eventually fails");
        assert!(
            results[first_err..].iter().all(|&err| err),
            "failure is terminal"
        );
        assert_eq!(client.connect_attempt, CONNECT_ATTEMPTS);
        assert!(!client.is_connected());
        assert_eq!(client.connection_end(), Some(ConnectionEnd::NeverConnected));
        capture.assert_logged_once(
            log::Level::Error,
            &format!("could not connect to host {silent} after {CONNECT_ATTEMPTS} attempt(s)"),
        );
        drop(silent_socket);
    }

    fn connected_slot(server: &NetServer) -> ClientId {
        let ids = server.connected_clients();
        assert_eq!(ids.len(), 1, "exactly one connected client");
        ids[0]
    }

    /// Advance the host alone, in frame steps, until `client_id`'s slot closes
    /// or `budget` of host time passes. Returns the host time spent.
    fn pump_host_until_closed(
        server: &mut NetServer,
        client_id: ClientId,
        budget: Duration,
    ) -> Duration {
        let step = Duration::from_millis(16);
        let mut elapsed = Duration::ZERO;
        while elapsed < budget && !server.is_closed(client_id) {
            let _ = server.update(step).expect("server update");
            elapsed += step;
            std::thread::sleep(Duration::from_millis(1));
        }
        elapsed
    }

    // The riskiest premise of `coop--client-leave-session`: renet_netcode
    // reports a client's disconnect packet as a `Transport` end, exactly like
    // a keepalive timeout, so the host must classify it itself.
    #[test]
    fn a_leaving_client_closes_its_host_slot_as_a_disconnect_within_one_second() {
        let (mut server, server_addr) = loopback_server();
        let mut client = loopback_client(server_addr);
        assert!(pump_until_connected(&mut client, &mut server));
        let client_id = connected_slot(&server);

        client.disconnect();
        assert_eq!(client.connection_end(), Some(ConnectionEnd::Left));
        let elapsed = pump_host_until_closed(&mut server, client_id, Duration::from_secs(1));

        assert!(elapsed < Duration::from_secs(1), "closed after {elapsed:?}");
        assert_eq!(
            server.slot_state(client_id),
            Some(SlotState::Closed {
                cause: CloseCause::Disconnect
            })
        );
    }

    #[test]
    fn a_silent_client_still_closes_its_host_slot_as_a_timeout() {
        let (mut server, server_addr) = loopback_server();
        let mut client = loopback_client(server_addr);
        assert!(pump_until_connected(&mut client, &mut server));
        let client_id = connected_slot(&server);

        // The client never polls again: no keepalive reaches the host.
        let elapsed = pump_host_until_closed(&mut server, client_id, Duration::from_secs(20));

        // The silence began a poll or two before this loop.
        assert!(
            elapsed + Duration::from_millis(100) >= NETCODE_TIMEOUT,
            "closed early, after {elapsed:?}"
        );
        assert_eq!(
            server.slot_state(client_id),
            Some(SlotState::Closed {
                cause: CloseCause::Timeout
            })
        );
        drop(client);
    }

    #[test]
    fn a_transport_end_is_a_disconnect_only_inside_the_timeout_window() {
        let frame = Duration::from_millis(16);
        let cases = [
            (
                DisconnectReason::Transport,
                Some(Duration::ZERO),
                CloseCause::Disconnect,
            ),
            (
                DisconnectReason::Transport,
                Some(NETCODE_TIMEOUT - frame),
                CloseCause::Disconnect,
            ),
            (
                DisconnectReason::Transport,
                Some(NETCODE_TIMEOUT - frame + Duration::from_millis(1)),
                CloseCause::Timeout,
            ),
            (DisconnectReason::Transport, None, CloseCause::Timeout),
            (
                DisconnectReason::DisconnectedByClient,
                None,
                CloseCause::Disconnect,
            ),
            (
                DisconnectReason::DisconnectedByServer,
                Some(Duration::ZERO),
                CloseCause::Timeout,
            ),
        ];
        for (reason, heard, expected) in cases {
            assert_eq!(
                close_cause_from(reason, heard, frame),
                expected,
                "{reason:?} {heard:?}"
            );
        }
    }

    #[test]
    fn a_client_reports_its_connection_lost_once_the_host_closes_it() {
        let capture = postretro_test_log_capture::LogCapture::start();
        let (mut server, server_addr) = loopback_server();
        let mut client = loopback_client(server_addr);
        assert!(pump_until_connected(&mut client, &mut server));
        assert_eq!(client.connection_end(), None);
        let client_id = connected_slot(&server);

        server.server.disconnect(client_id);
        let step = Duration::from_millis(16);
        for _ in 0..60 {
            let _ = server.update(step).expect("server update");
            let _ = client.update(step);
            if client.connection_end().is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }

        assert_eq!(client.connection_end(), Some(ConnectionEnd::Lost));
        capture.assert_logged_once(log::Level::Error, "lost connection to host");
    }

    #[test]
    fn a_left_client_logs_no_lost_connection() {
        let capture = postretro_test_log_capture::LogCapture::start();
        let (mut server, server_addr) = loopback_server();
        let mut client = loopback_client(server_addr);
        assert!(pump_until_connected(&mut client, &mut server));

        client.disconnect();
        client.disconnect();
        for _ in 0..4 {
            assert!(client.update(Duration::from_millis(16)).is_err());
        }

        assert_eq!(client.connection_end(), Some(ConnectionEnd::Left));
        capture.assert_not_logged(log::Level::Error, "lost connection");
    }

    fn session_ended() -> ServerControlMessage {
        ServerControlMessage::Divergence(DivergenceReason::Closing(ClosingCause::SessionEnded))
    }

    fn loopback_client_with_id(server_addr: SocketAddr, client_id: u64) -> NetClient {
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind client socket");
        NetClient::new(
            socket,
            server_addr,
            client_id,
            Duration::from_secs(1),
            None,
            None,
        )
        .expect("construct client")
    }

    /// Pump the host and `live` clients one frame. Returns each live client's
    /// drained Control.
    fn pump_frame(
        server: &mut NetServer,
        live: &mut [&mut NetClient],
    ) -> Vec<Vec<ServerControlMessage>> {
        let step = Duration::from_millis(16);
        let mut drained = Vec::new();
        for client in live.iter_mut() {
            let _ = client.update(step);
            drained.push(client.drain_control());
        }
        let _ = server.update(step).expect("server update");
        std::thread::sleep(Duration::from_millis(1));
        drained
    }

    // AC 14's transport half (pin P12): an acknowledging client gets the
    // cause and drops at once; one that never acknowledges is dropped when
    // the close window passes.
    #[test]
    fn an_ended_host_drops_its_transport_within_the_close_window() {
        let (mut server, server_addr) = loopback_server();
        let mut acking = loopback_client_with_id(server_addr, 7);
        let mut silent = loopback_client_with_id(server_addr, 8);
        assert!(pump_until_connected(&mut acking, &mut server));
        assert!(pump_until_connected(&mut silent, &mut server));
        assert_eq!(server.connected_clients().len(), 2);

        server.end_session();
        assert!(server.is_closing());
        let mut received = Vec::new();
        let mut host_time = Duration::ZERO;
        while !server.closing_done() && host_time < Duration::from_secs(3) {
            for messages in pump_frame(&mut server, &mut [&mut acking]) {
                received.extend(messages);
            }
            host_time += Duration::from_millis(16);
        }

        assert!(
            server.closing_done(),
            "transport still open after {host_time:?}"
        );
        assert!(host_time <= SESSION_END_CLOSE_WINDOW + Duration::from_millis(16));
        assert_eq!(received, vec![session_ended()]);
        assert_eq!(acking.connection_end(), Some(ConnectionEnd::Lost));
        assert_eq!(
            server.slot_state(8),
            Some(SlotState::Closed {
                cause: CloseCause::SessionEnded
            })
        );
    }

    // Review: a client that misses the close window receives the cause and
    // the host's disconnect in one update. The cause still drains, and the
    // client logs no lost host.
    #[test]
    fn a_cause_arriving_with_the_disconnect_drains_without_a_lost_host_error() {
        let capture = postretro_test_log_capture::LogCapture::start();
        let (mut server, server_addr) = loopback_server();
        let mut client = loopback_client(server_addr);
        assert!(pump_until_connected(&mut client, &mut server));

        server.end_session();
        let mut host_time = Duration::ZERO;
        while !server.closing_done() && host_time < Duration::from_secs(3) {
            let _ = server
                .update(Duration::from_millis(16))
                .expect("server update");
            host_time += Duration::from_millis(16);
        }
        assert!(server.closing_done());
        std::thread::sleep(Duration::from_millis(5));
        assert!(client.update(Duration::from_millis(16)).is_err());

        assert_eq!(client.connection_end(), Some(ConnectionEnd::Lost));
        assert!(client.drain_control().contains(&session_ended()));
        capture.assert_not_logged(log::Level::Error, "lost connection");
    }

    #[test]
    fn an_acknowledged_end_drops_the_transport_before_the_window() {
        let (mut server, server_addr) = loopback_server();
        let mut client = loopback_client(server_addr);
        assert!(pump_until_connected(&mut client, &mut server));

        server.end_session();
        let mut frames = 0;
        while !server.closing_done() && frames < 200 {
            let _ = pump_frame(&mut server, &mut [&mut client]);
            frames += 1;
        }
        assert!(server.closing_done());
        assert!(
            Duration::from_millis(16) * frames < SESSION_END_CLOSE_WINDOW,
            "dropped only at the window, after {frames} frames"
        );
    }

    // AC 15's transport half (pin P14): the closing transport admits no one,
    // sends nothing after a slot's cause, and reports no slot edges.
    #[test]
    fn a_closing_transport_admits_no_one_and_sends_nothing_after_the_cause() {
        let (mut server, server_addr) = loopback_server();
        let mut client = loopback_client(server_addr);
        assert!(pump_until_connected(&mut client, &mut server));
        let first = connected_slot(&server);

        // Sent before the end, so it precedes the cause.
        server.send_control(
            first,
            wire::encode(&ServerControlMessage::FinalCharacter {
                slots: BTreeMap::from([("hp".to_owned(), JoinSeedValue::Number(40.0))]),
                loadout: None,
            }),
        );
        server.end_session();
        server.send_control(first, wire::encode(&ServerControlMessage::Tuning(vec![1])));
        server.set_relevel_catalog_id(Some("e1m1".to_owned()));
        let mut late = loopback_client_with_id(server_addr, 99);

        let mut received = Vec::new();
        for _ in 0..60 {
            for messages in pump_frame(&mut server, &mut [&mut client, &mut late]) {
                received.extend(messages);
            }
            let poll = server.update(Duration::ZERO).expect("server update");
            assert!(poll.lifecycle.is_empty() && poll.disconnects.is_empty());
            assert!(poll.handshakes.is_empty());
        }

        assert_eq!(
            received,
            vec![
                ServerControlMessage::FinalCharacter {
                    slots: BTreeMap::from([("hp".to_owned(), JoinSeedValue::Number(40.0))]),
                    loadout: None,
                },
                session_ended(),
            ]
        );
        assert!(!late.is_connected(), "a closing host admits no one");
        assert!(server.connected_clients().is_empty());
    }

    fn relay_pair() -> (NetServer, NetClient) {
        let server_socket =
            UdpSocket::bind((std::net::Ipv4Addr::LOCALHOST, 0)).expect("bind server socket");
        let server_addr = server_socket.local_addr().expect("server local address");
        let mut server =
            NetServer::new(server_socket, server_addr, 8, Duration::from_secs(1), None)
                .expect("construct relay server");
        let client_socket =
            UdpSocket::bind((std::net::Ipv4Addr::LOCALHOST, 0)).expect("bind client socket");
        let mut client = NetClient::new(
            client_socket,
            server_addr,
            RELAY_CLIENT_ID,
            Duration::from_secs(1),
            None,
            None,
        )
        .expect("construct relay client");
        server.add_relay_connection(RELAY_CLIENT_ID, None);
        client.set_connected();
        (server, client)
    }

    fn relay_client_to_server(client: &mut NetClient, server: &mut NetServer) {
        client.update_connections(Duration::from_millis(16));
        for packet in client.packets_to_send() {
            server.process_packet_from(&packet, RELAY_CLIENT_ID);
        }
    }

    fn relay_server_to_client(server: &mut NetServer, client: &mut NetClient) {
        for packet in server.packets_to_send(RELAY_CLIENT_ID) {
            client.process_packet(&packet);
        }
    }

    fn matching_relay_pair() -> (NetServer, NetClient) {
        let (mut server, mut client) = settling_relay_pair();
        reveal_both(&mut server, &mut client, "test-level");
        (server, client)
    }

    /// Matching content on both peers with no reveal on either side: both
    /// peers have installed and published parity but are still settling.
    fn settling_relay_pair() -> (NetServer, NetClient) {
        let (mut server, mut client) = relay_pair();
        server.set_mod_identity("postretro.test".to_string(), "1".to_string());
        server.set_mod_digest(Some([7; 32]));
        server.set_level_parity(Some(("test-level".to_string(), [9; 32])));
        client.set_mod_identity("postretro.test".to_string(), "1".to_string());
        client.set_mod_digest(Some([7; 32]));
        client.set_level_parity(Some(("test-level".to_string(), [9; 32])));
        (server, client)
    }

    fn participating_entries(lifecycle: &[SlotEvent]) -> usize {
        lifecycle
            .iter()
            .filter(|event| matches!(event, SlotEvent::Participating { .. }))
            .count()
    }

    fn holding_causes(controls: &[ServerControlMessage]) -> Vec<HoldingCause> {
        controls
            .iter()
            .filter_map(|message| match message {
                ServerControlMessage::Divergence(DivergenceReason::Holding(cause)) => {
                    Some(cause.clone())
                }
                _ => None,
            })
            .collect()
    }

    fn host_not_revealed() -> HoldingCause {
        HoldingCause::HostNotRevealed {
            identity: "test-level".to_string(),
        }
    }

    fn client_not_revealed() -> HoldingCause {
        HoldingCause::ClientNotRevealed {
            identity: "test-level".to_string(),
        }
    }

    fn participate_relay_pair() -> (NetServer, NetClient) {
        let (mut server, mut client) = matching_relay_pair();
        relay_client_to_server(&mut client, &mut server);
        let poll = server.poll_handshakes();
        assert_eq!(
            poll.handshakes,
            vec![HandshakeOutcome::Admitted {
                client_id: RELAY_CLIENT_ID
            }]
        );
        assert_eq!(
            poll.lifecycle,
            vec![SlotEvent::Participating {
                client_id: RELAY_CLIENT_ID
            }]
        );
        assert_eq!(
            poll.join_seeds,
            vec![(RELAY_CLIENT_ID, ReceivedJoinSeed::default())],
            "a client with no retained values still sends an explicit empty join seed"
        );
        assert!(server.is_participating(RELAY_CLIENT_ID));
        (server, client)
    }

    fn add_participating_relay_client(
        server: &mut NetServer,
        server_addr: SocketAddr,
        client_id: ClientId,
    ) -> NetClient {
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind relay client socket");
        let mut client = NetClient::new(
            socket,
            server_addr,
            client_id,
            Duration::from_secs(1),
            None,
            None,
        )
        .expect("construct relay client");
        server.add_relay_connection(client_id, None);
        client.set_connected();
        client.set_mod_identity("postretro.test".to_string(), "1".to_string());
        client.set_mod_digest(Some([7; 32]));
        client.set_level_parity(Some(("test-level".to_string(), [9; 32])));
        client.set_revealed_level(Some(RevealedLevel::new("test-level", None)));
        client.update_connections(Duration::from_millis(16));
        for packet in client.packets_to_send() {
            server.process_packet_from(&packet, client_id);
        }
        assert_eq!(
            server.poll_handshakes().lifecycle,
            vec![SlotEvent::Participating { client_id }],
        );
        for packet in server.packets_to_send(client_id) {
            client.process_packet(&packet);
        }
        assert!(client.drain_control().is_empty());
        assert!(client.is_participating());
        client
    }

    /// The delivery a channel is configured with, comparable in a test.
    fn delivery(send_type: &SendType) -> (&'static str, Option<Duration>) {
        match send_type {
            SendType::Unreliable => ("unreliable", None),
            SendType::ReliableOrdered { resend_time } => ("reliable-ordered", Some(*resend_time)),
            SendType::ReliableUnordered { resend_time } => {
                ("reliable-unordered", Some(*resend_time))
            }
        }
    }

    // The channel layout is folded into the protocol gate, so both peers must
    // build the same four channels, in order, with the same resends.
    #[test]
    fn connection_config_pins_four_channels_with_gameplay_resend_under_one_tick() {
        let expected = vec![
            (
                u8::from(Channel::Control),
                ("reliable-ordered", Some(CONTROL_RESEND)),
            ),
            (u8::from(Channel::Snapshot), ("unreliable", None)),
            (
                u8::from(Channel::Input),
                ("reliable-ordered", Some(GAMEPLAY_RESEND)),
            ),
            (u8::from(Channel::Presentation), ("unreliable", None)),
        ];
        let config = connection_config();
        for (side, channels) in [
            ("server", &config.server_channels_config),
            ("client", &config.client_channels_config),
        ] {
            let layout: Vec<_> = channels
                .iter()
                .map(|channel| (channel.channel_id, delivery(&channel.send_type)))
                .collect();
            assert_eq!(layout, expected, "{side} channel layout");
        }
        assert_eq!(CONTROL_RESEND, Duration::from_millis(100));
        assert_eq!(GAMEPLAY_RESEND, Duration::from_millis(10));

        // renet resends on the first poll at least one resend after the last
        // send. Below one fixed tick, with margin for a short frame, a lost
        // command rides the next frame's datagram rather than every second one.
        const FIXED_TICK: Duration = Duration::from_micros(16_667);
        const SHORT_FRAME_MARGIN: Duration = Duration::from_millis(5);
        const {
            assert!(
                GAMEPLAY_RESEND.as_micros() + SHORT_FRAME_MARGIN.as_micros()
                    <= FIXED_TICK.as_micros(),
                "the gameplay resend plus a short-frame margin fits inside one fixed tick"
            );
        }
    }

    // `harness::renet_packet_channel` and the resend arithmetic above read
    // renet 2.0.1's behaviour; an upgrade must re-check both.
    #[test]
    fn renet_stays_pinned_at_2_0_1() {
        let manifest = include_str!("../Cargo.toml");
        for dependency in ["renet", "renet_netcode"] {
            let pin = format!("{dependency} = {{ version = \"=2.0.1\"");
            assert!(
                manifest
                    .lines()
                    .any(|line| line.trim_start().starts_with(&pin)),
                "crates/net/Cargo.toml pins {dependency} at =2.0.1"
            );
        }
    }

    #[test]
    fn presentation_channel_delivers_a_typed_message_only_to_its_recipient() {
        let (mut server, mut client) = participate_relay_pair();
        let mut other =
            add_participating_relay_client(&mut server, client.server_addr, RELAY_CLIENT_ID + 1);
        let message = ServerPresentationMessage {
            payload: crate::wire::ServerPresentationPayload::Spawn {
                template_id: "damage-number".to_string(),
                anchor: [1.0, 2.0, 3.0],
                value: 25.0,
                facts: BTreeMap::from([(
                    "value".to_string(),
                    crate::wire::PresentationFact::Number(25.0),
                )]),
            },
        };

        assert!(server.send_presentation(RELAY_CLIENT_ID, message.clone()));
        relay_server_to_client(&mut server, &mut client);
        for packet in server.packets_to_send(RELAY_CLIENT_ID + 1) {
            other.process_packet(&packet);
        }
        assert!(client.drain_control().is_empty());
        assert_eq!(client.drain_presentation(), vec![message]);
        assert!(other.drain_presentation().is_empty());
    }

    #[test]
    fn broadcast_presentation_frames_each_current_participant_and_excludes_held_slots() {
        const OTHER_ID: ClientId = RELAY_CLIENT_ID + 1;
        let (mut server, mut client) = participate_relay_pair();
        relay_server_to_client(&mut server, &mut client);
        assert!(client.drain_control().is_empty());
        let mut other = add_participating_relay_client(&mut server, client.server_addr, OTHER_ID);
        assert_ne!(
            client.active_participation_epoch,
            other.active_participation_epoch
        );
        let message = ServerPresentationMessage {
            payload: wire::ServerPresentationPayload::Command(wire::PresentationCommand::Rumble {
                strong: 0.5,
                weak: None,
                duration_ms: 100.0,
            }),
        };
        assert_eq!(server.broadcast_presentation(message.clone()), 2);
        relay_server_to_client(&mut server, &mut client);
        for packet in server.packets_to_send(OTHER_ID) {
            other.process_packet(&packet);
        }
        assert_eq!(client.drain_presentation(), vec![message.clone()]);
        assert_eq!(other.drain_presentation(), vec![message.clone()]);

        other.set_mod_digest(Some([8; 32]));
        other.update_connections(Duration::from_millis(16));
        for packet in other.packets_to_send() {
            server.process_packet_from(&packet, OTHER_ID);
        }
        assert!(matches!(
            server.poll_handshakes().lifecycle.as_slice(),
            [SlotEvent::Demoted { client_id, .. }] if *client_id == OTHER_ID
        ));
        assert_eq!(server.broadcast_presentation(message.clone()), 1);
        relay_server_to_client(&mut server, &mut client);
        for packet in server.packets_to_send(OTHER_ID) {
            other.process_packet(&packet);
        }
        let _ = other.drain_control();
        assert!(!other.is_participating());
        assert_eq!(client.drain_presentation(), vec![message.clone()]);
        assert!(other.drain_presentation().is_empty());

        assert!(
            server
                .close_relay_connection(RELAY_CLIENT_ID, CloseCause::Disconnect)
                .is_some()
        );
        assert_eq!(server.broadcast_presentation(message), 0);
    }

    // Regression: blanket hold-time flushing also discarded fresh presentation
    // queued beside a coalesced re-promotion marker.
    #[test]
    fn coalesced_hold_and_repromotion_keep_only_current_epoch_presentation() {
        let (mut server, mut client) = participate_relay_pair();
        let stale_spawn = ServerPresentationMessage {
            payload: crate::wire::ServerPresentationPayload::Spawn {
                template_id: "old-number".to_string(),
                anchor: [1.0, 2.0, 3.0],
                value: 25.0,
                facts: BTreeMap::new(),
            },
        };
        let stale_command = ServerPresentationMessage {
            payload: crate::wire::ServerPresentationPayload::Command(
                crate::wire::PresentationCommand::PlaySound {
                    sound: "old-sound".to_string(),
                    bus: None,
                    at: None,
                },
            ),
        };
        assert!(server.send_presentation(RELAY_CLIENT_ID, stale_spawn));
        assert!(server.send_presentation(RELAY_CLIENT_ID, stale_command));

        server.set_level_parity(None);
        assert!(matches!(
            server.poll_handshakes().lifecycle.as_slice(),
            [SlotEvent::Demoted { .. }]
        ));
        server.set_level_parity(Some(("test-level".to_string(), [9; 32])));
        assert!(matches!(
            server.poll_handshakes().lifecycle.as_slice(),
            [SlotEvent::Participating { .. }]
        ));
        let current_spawn = ServerPresentationMessage {
            payload: crate::wire::ServerPresentationPayload::Spawn {
                template_id: "current-number".to_string(),
                anchor: [4.0, 5.0, 6.0],
                value: 10.0,
                facts: BTreeMap::new(),
            },
        };
        let current_command = ServerPresentationMessage {
            payload: crate::wire::ServerPresentationPayload::Command(
                crate::wire::PresentationCommand::PlaySound {
                    sound: "current-sound".to_string(),
                    bus: None,
                    at: Some([4.0, 5.0, 6.0]),
                },
            ),
        };
        assert!(server.send_presentation(RELAY_CLIENT_ID, current_spawn.clone()));
        assert!(server.send_presentation(RELAY_CLIENT_ID, current_command.clone()));
        relay_server_to_client(&mut server, &mut client);
        assert!(matches!(
            client.drain_control().as_slice(),
            [ServerControlMessage::Divergence(DivergenceReason::Holding(
                HoldingCause::HostLevelAbsent
            ))]
        ));
        assert!(client.is_participating());
        assert_eq!(
            client.drain_presentation(),
            vec![current_spawn, current_command],
            "only fresh presentation survives the coalesced hold and promotion",
        );
    }

    // Regression: a pre-demotion unreliable packet arrived after the hold's
    // queue flush and after re-promotion, restoring a retired cosmetic.
    #[test]
    fn presentation_epoch_rejects_late_spawn_and_command_after_repromotion() {
        let (mut server, mut client) = participate_relay_pair();
        relay_server_to_client(&mut server, &mut client);
        assert!(client.drain_control().is_empty());
        let old_epoch = client.active_participation_epoch;
        let spawn = ServerPresentationMessage {
            payload: wire::ServerPresentationPayload::Spawn {
                template_id: "damage-number".to_string(),
                anchor: [1.0, 2.0, 3.0],
                value: 25.0,
                facts: BTreeMap::from([(
                    "critical".to_string(),
                    wire::PresentationFact::Bool(true),
                )]),
            },
        };
        let command = ServerPresentationMessage {
            payload: wire::ServerPresentationPayload::Command(
                wire::PresentationCommand::PlaySound {
                    sound: "impact".to_string(),
                    bus: Some("effects".to_string()),
                    at: Some([1.0, 2.0, 3.0]),
                },
            ),
        };
        assert!(server.send_presentation(RELAY_CLIENT_ID, spawn.clone()));
        assert!(server.send_presentation(RELAY_CLIENT_ID, command.clone()));
        let delayed = server.packets_to_send(RELAY_CLIENT_ID);
        assert!(
            !delayed.is_empty(),
            "old presentation must enter real packets"
        );

        server.set_level_parity(None);
        assert!(matches!(
            server.poll_handshakes().lifecycle.as_slice(),
            [SlotEvent::Demoted { .. }]
        ));
        relay_server_to_client(&mut server, &mut client);
        assert!(matches!(
            client.drain_control().as_slice(),
            [ServerControlMessage::Divergence(DivergenceReason::Holding(
                HoldingCause::HostLevelAbsent
            ))]
        ));
        assert!(!client.is_participating());
        assert!(!server.send_presentation(RELAY_CLIENT_ID, spawn.clone()));
        assert!(client.drain_presentation().is_empty());

        server.set_level_parity(Some(("test-level".to_string(), [9; 32])));
        assert!(matches!(
            server.poll_handshakes().lifecycle.as_slice(),
            [SlotEvent::Participating { .. }]
        ));
        relay_server_to_client(&mut server, &mut client);
        assert!(client.drain_control().is_empty());
        assert!(client.is_participating());
        assert_ne!(client.active_participation_epoch, old_epoch);

        for packet in delayed {
            client.process_packet(&packet);
        }
        assert!(
            client.drain_presentation().is_empty(),
            "old spawn and command must be rejected even after re-promotion",
        );

        assert!(server.send_presentation(RELAY_CLIENT_ID, spawn.clone()));
        assert!(server.send_presentation(RELAY_CLIENT_ID, command.clone()));
        relay_server_to_client(&mut server, &mut client);
        assert_eq!(client.drain_presentation(), vec![spawn, command]);
        assert!(client.drain_presentation().is_empty(), "no event replay");
    }

    #[test]
    fn presentation_drain_discards_malformed_and_other_epoch_messages() {
        let capture = postretro_test_log_capture::LogCapture::start();
        let (mut server, mut client) = participate_relay_pair();
        relay_server_to_client(&mut server, &mut client);
        assert!(client.drain_control().is_empty());
        let epoch = client
            .active_participation_epoch
            .expect("active participant");
        let current = ServerPresentationMessage {
            payload: wire::ServerPresentationPayload::Command(wire::PresentationCommand::Rumble {
                strong: 0.5,
                weak: None,
                duration_ms: 100.0,
            }),
        };
        server
            .server
            .send_message(RELAY_CLIENT_ID, Channel::Presentation, Vec::<u8>::new());
        server.server.send_message(
            RELAY_CLIENT_ID,
            Channel::Presentation,
            wire::encode(&ParticipationFrame {
                participation_epoch: epoch,
                payload: Vec::new(),
            }),
        );
        server.server.send_message(
            RELAY_CLIENT_ID,
            Channel::Presentation,
            wire::encode(&ParticipationFrame {
                participation_epoch: epoch.wrapping_add(1),
                payload: wire::encode(&current),
            }),
        );
        assert!(server.send_presentation(RELAY_CLIENT_ID, current.clone()));
        relay_server_to_client(&mut server, &mut client);
        assert_eq!(client.drain_presentation(), vec![current]);
        assert!(client.drain_presentation().is_empty());
        capture.assert_logged_once(log::Level::Warn, "dropping unframed server Presentation");
        capture.assert_logged_once(log::Level::Warn, "dropping malformed server Presentation");
    }

    #[test]
    fn presentation_drain_exhausts_held_and_disconnected_clients() {
        let (mut server, mut client) = participate_relay_pair();
        relay_server_to_client(&mut server, &mut client);
        assert!(client.drain_control().is_empty());
        let message = ServerPresentationMessage {
            payload: wire::ServerPresentationPayload::Command(wire::PresentationCommand::Rumble {
                strong: 0.5,
                weak: None,
                duration_ms: 100.0,
            }),
        };
        assert!(!server.send_presentation(RELAY_CLIENT_ID + 1, message.clone()));
        assert!(server.send_presentation(RELAY_CLIENT_ID, message.clone()));
        let delayed = server.packets_to_send(RELAY_CLIENT_ID);
        assert!(!delayed.is_empty());
        server.set_level_parity(None);
        let _ = server.poll_handshakes();
        relay_server_to_client(&mut server, &mut client);
        let _ = client.drain_control();
        assert!(!client.is_participating());
        assert!(!server.send_presentation(RELAY_CLIENT_ID, message.clone()));
        for packet in delayed {
            client.process_packet(&packet);
        }
        assert!(client.drain_presentation().is_empty());
        assert!(
            client
                .client
                .receive_message(Channel::Presentation)
                .is_none()
        );

        server.set_level_parity(Some(("test-level".to_string(), [9; 32])));
        let _ = server.poll_handshakes();
        relay_server_to_client(&mut server, &mut client);
        let _ = client.drain_control();
        assert!(client.is_participating());
        assert!(server.send_presentation(RELAY_CLIENT_ID, message));
        relay_server_to_client(&mut server, &mut client);
        client.client.disconnect();
        assert!(!client.is_connected());
        assert!(client.drain_presentation().is_empty());
        assert!(
            client
                .client
                .receive_message(Channel::Presentation)
                .is_none()
        );
    }

    fn observer_cue(ordinal: u8) -> wire::WeaponCue {
        wire::WeaponCue {
            shot_id: wire::WireShotId {
                pawn: 7,
                start_tick: 20,
                lane: 1,
                ordinal,
            },
            kind: wire::WeaponCueKind::Activate,
            sound: Some("alt_fire".into()),
            additional_sound: None,
            alias: Some("alt_activate".into()),
            anchor: wire::WeaponCueAnchor::Entity {
                entity: wire::NetworkId(7),
                origin: [1.0, 2.0, 3.0],
            },
            tick: 20,
            projectile: None,
            damaged_pawns: Vec::new(),
            weapon: None,
            damage_type: None,
            origin: None,
        }
    }

    #[test]
    fn weapon_cues_reliable_delivery_survives_loss_duplicate_and_reordered_packets_once() {
        let (mut server, mut client) = participate_relay_pair();
        relay_server_to_client(&mut server, &mut client);
        let _ = client.drain_control();
        assert!(server.send_weapon_cues(RELAY_CLIENT_ID, vec![observer_cue(0)]));
        let lost = server.packets_to_send(RELAY_CLIENT_ID);
        assert!(!lost.is_empty());
        assert!(server.send_weapon_cues(RELAY_CLIENT_ID, vec![observer_cue(1)]));
        server.update_connections(Duration::from_millis(400));
        let mut packets = server.packets_to_send(RELAY_CLIENT_ID);
        packets.reverse();
        for packet in &packets {
            client.process_packet(packet);
            client.process_packet(packet);
        }
        // Any earlier lost packet that arrives late must also be inert.
        for packet in lost {
            client.process_packet(&packet);
        }
        let messages: Vec<_> = client
            .drain_input()
            .into_iter()
            .filter_map(
                |bytes| match wire::decode::<wire::ServerMessage>(&bytes).unwrap() {
                    wire::ServerMessage::WeaponCues(message) => Some(message),
                    _ => None,
                },
            )
            .collect();
        let ordinals: Vec<_> = messages
            .into_iter()
            .flat_map(|message| message.cues)
            .map(|cue| cue.shot_id.ordinal)
            .collect();
        assert_eq!(ordinals, [0, 1]);
        assert!(client.drain_input().is_empty());
    }

    fn opened_menus(client: &mut NetClient) -> Vec<String> {
        client
            .drain_input()
            .into_iter()
            .filter_map(
                |bytes| match wire::decode::<wire::ServerMessage>(&bytes).unwrap() {
                    wire::ServerMessage::OpenMenu(menu) => Some(menu.tree),
                    _ => None,
                },
            )
            .collect()
    }

    fn open_menu(server: &mut NetServer, tree: &str) -> bool {
        server.send_open_menu(RELAY_CLIENT_ID, tree.to_owned(), None)
    }

    #[test]
    fn an_open_menu_survives_a_lost_packet_and_arrives_once() {
        let (mut server, mut client) = participate_relay_pair();
        relay_server_to_client(&mut server, &mut client);
        let _ = client.drain_control();
        assert!(open_menu(&mut server, "shop"));
        let lost = server.packets_to_send(RELAY_CLIENT_ID);
        assert!(!lost.is_empty());
        server.update_connections(Duration::from_millis(400));
        for packet in server.packets_to_send(RELAY_CLIENT_ID).iter().chain(&lost) {
            client.process_packet(packet);
            client.process_packet(packet);
        }
        assert_eq!(opened_menus(&mut client), ["shop"]);
        assert!(opened_menus(&mut client).is_empty());
    }

    // The marker rides Control and the menu Input, so a lost marker lets the
    // menu past it.
    #[test]
    fn an_open_menu_ahead_of_its_participation_marker_waits_for_it() {
        let (mut server, mut client) = participate_relay_pair();
        relay_server_to_client(&mut server, &mut client);
        let _ = client.drain_control();
        assert!(open_menu(&mut server, "old"));
        let late = server.packets_to_send(RELAY_CLIENT_ID);
        server.set_level_parity(None);
        let _ = server.poll_handshakes();
        assert!(!open_menu(&mut server, "held"), "out of participation");
        server.set_level_parity(Some(("test-level".into(), [9; 32])));
        let _ = server.poll_handshakes();
        let markers = server.packets_to_send(RELAY_CLIENT_ID);

        assert!(open_menu(&mut server, "new"));
        for packet in server.packets_to_send(RELAY_CLIENT_ID).iter().chain(&late) {
            client.process_packet(packet);
        }
        let _ = client.drain_control();
        // `old` arrives while its epoch still stands here: the level has not
        // changed yet as far as this client knows.
        assert_eq!(opened_menus(&mut client), ["old"]);
        assert!(opened_menus(&mut client).is_empty(), "`new` waits");

        for packet in markers {
            client.process_packet(&packet);
        }
        let _ = client.drain_control();
        assert_eq!(opened_menus(&mut client), ["new"]);
        assert!(opened_menus(&mut client).is_empty());
    }

    #[test]
    fn an_open_menu_of_an_ended_participation_opens_nothing() {
        let (mut server, mut client) = participate_relay_pair();
        relay_server_to_client(&mut server, &mut client);
        let _ = client.drain_control();
        assert!(open_menu(&mut server, "shop"));
        let late = server.packets_to_send(RELAY_CLIENT_ID);
        server.set_level_parity(None);
        let _ = server.poll_handshakes();
        relay_server_to_client(&mut server, &mut client);
        let _ = client.drain_control();
        for packet in late {
            client.process_packet(&packet);
        }
        assert!(opened_menus(&mut client).is_empty(), "it is held");

        server.set_level_parity(Some(("test-level".into(), [9; 32])));
        let _ = server.poll_handshakes();
        relay_server_to_client(&mut server, &mut client);
        let _ = client.drain_control();
        assert!(client.is_participating());
        assert!(opened_menus(&mut client).is_empty(), "nor once it plays on");
    }

    #[test]
    fn weapon_cues_ignore_retired_participation_and_malformed_payloads() {
        let (mut server, mut client) = participate_relay_pair();
        relay_server_to_client(&mut server, &mut client);
        let _ = client.drain_control();
        let old_epoch = client.active_participation_epoch.unwrap();
        assert!(server.send_weapon_cues(RELAY_CLIENT_ID, vec![observer_cue(0)]));
        let delayed = server.packets_to_send(RELAY_CLIENT_ID);
        server.set_level_parity(None);
        let _ = server.poll_handshakes();
        relay_server_to_client(&mut server, &mut client);
        let _ = client.drain_control();
        assert!(!server.send_weapon_cues(RELAY_CLIENT_ID, vec![observer_cue(1)]));
        server.set_level_parity(Some(("test-level".into(), [9; 32])));
        let _ = server.poll_handshakes();
        relay_server_to_client(&mut server, &mut client);
        let _ = client.drain_control();
        assert_ne!(client.active_participation_epoch, Some(old_epoch));
        for packet in delayed {
            client.process_packet(&packet);
        }
        assert!(client.drain_input().is_empty());
        let mut invalid = observer_cue(0);
        invalid.shot_id.lane = 7;
        let epoch = client.active_participation_epoch.unwrap();
        server.send_input(
            RELAY_CLIENT_ID,
            wire::encode(&wire::ServerMessage::WeaponCues(wire::WeaponCuesMessage {
                participation_epoch: epoch,
                cues: vec![invalid],
            })),
        );
        assert!(server.send_weapon_cues(RELAY_CLIENT_ID, vec![observer_cue(1)]));
        server.update_connections(Duration::from_millis(400));
        relay_server_to_client(&mut server, &mut client);
        let accepted = client.drain_input();
        assert_eq!(accepted.len(), 1);
        let wire::ServerMessage::WeaponCues(message) = wire::decode(&accepted[0]).unwrap() else {
            panic!("current cue");
        };
        assert_eq!(message.cues[0].shot_id.ordinal, 1);
    }

    #[test]
    fn parity_precedence_reports_mod_before_level() {
        let declaration = ParityDeclaration {
            mod_digest: [2; 32],
            level: None,
        };
        assert!(matches!(
            parity_cause(Some([1; 32]), None, Some(&declaration)),
            Some(HoldingCause::ModDigest { .. })
        ));
    }

    // Regression: evaluating admission before the next ordered parity message
    // emitted a transient HostLevelAbsent diagnostic on a normal join.
    #[test]
    fn ordered_admission_then_matching_parity_has_no_transient_hold() {
        let (mut server, mut client) = participate_relay_pair();

        relay_server_to_client(&mut server, &mut client);
        assert!(
            client.drain_control().is_empty(),
            "matching admission and parity must not emit a holding diagnostic"
        );
    }

    #[test]
    fn participating_switch_declaration_reaches_the_server_input_drain() {
        let (mut server, mut client) = participate_relay_pair();
        // The participation marker arms the client's epoch before gameplay
        // traffic is framed on Input.
        relay_server_to_client(&mut server, &mut client);
        assert!(client.drain_control().is_empty());
        let declaration = wire::ClientMessage::SwitchDeclaration(wire::ClientSwitchDeclaration {
            declaration_id: 9,
            slot: 2,
            client_tick: 4_000,
            kind: crate::wire::SwitchDeclarationKind::Switch,
            lower_ms: 0,
            raise_ms: 0,
        });
        client.send_input(wire::encode(&declaration));

        relay_client_to_server(&mut client, &mut server);
        let poll = server.poll_handshakes();

        assert!(poll.handshakes.is_empty());
        assert!(poll.lifecycle.is_empty());
        assert_eq!(
            server.drain_input(RELAY_CLIENT_ID),
            vec![wire::encode(&declaration)],
            "a switch declaration rides framed Input to the host's Input drain"
        );
    }

    #[test]
    fn join_seed_and_final_character_request_reach_the_server_poll_uninterpreted() {
        let (mut server, mut client) = participate_relay_pair();
        let slots =
            BTreeMap::from([("kplayer0000000001".to_string(), JoinSeedValue::Number(42.0))]);
        let loadout = CarriedLoadoutWire {
            health_centi: Some(9_999_999),
            wieldables: vec![Some("not-a-weapon-here".to_string())],
            ..CarriedLoadoutWire::default()
        };
        client.client.send_message(
            Channel::Control,
            wire::encode(&ClientControlMessage::JoinSeed {
                slots: slots.clone(),
                loadout: Some(loadout.clone()),
            }),
        );
        assert!(client.request_final_character());

        relay_client_to_server(&mut client, &mut server);
        let poll = server.poll_handshakes();

        assert_eq!(
            poll.join_seeds,
            vec![(
                RELAY_CLIENT_ID,
                ReceivedJoinSeed {
                    slots,
                    loadout: Some(loadout),
                }
            )],
            "the transport passes the loadout through unchecked; the engine checks it"
        );
        assert_eq!(poll.final_character_requests, vec![RELAY_CLIENT_ID]);
    }

    // Regression: parity retained while Pending was never reconsidered when the
    // following ordered admission moved the slot to Admitted.
    #[test]
    fn pending_parity_is_reconsidered_after_admission_without_stale_batch_diagnostic() {
        let (mut server, mut client) = relay_pair();
        server.set_mod_identity("postretro.test".to_string(), "1".to_string());
        server.set_mod_digest(Some([7; 32]));
        server.set_level_parity(Some(("test-level".to_string(), [9; 32])));
        reveal_both(&mut server, &mut client, "test-level");

        let stale = ParityDeclaration {
            mod_digest: [3; 32],
            level: None,
        };
        let matching = ParityDeclaration {
            mod_digest: [7; 32],
            level: Some(("test-level".to_string(), [9; 32])),
        };
        client.client.send_message(
            Channel::Control,
            wire::encode(&ClientControlMessage::Parity(stale)),
        );
        client.client.send_message(
            Channel::Control,
            wire::encode(&ClientControlMessage::Admission {
                protocol: protocol_version(),
                mod_id: "postretro.test".to_string(),
                mod_version: "1".to_string(),
            }),
        );
        client.client.send_message(
            Channel::Control,
            wire::encode(&ClientControlMessage::Parity(matching)),
        );

        relay_client_to_server(&mut client, &mut server);
        let poll = server.poll_handshakes();
        assert_eq!(
            poll.handshakes,
            vec![HandshakeOutcome::Admitted {
                client_id: RELAY_CLIENT_ID
            }]
        );
        assert_eq!(
            poll.lifecycle,
            vec![SlotEvent::Participating {
                client_id: RELAY_CLIENT_ID
            }]
        );
        assert!(server.is_participating(RELAY_CLIENT_ID));

        relay_server_to_client(&mut server, &mut client);
        assert!(
            client.drain_control().is_empty(),
            "only the final ordered declaration may determine the batch verdict"
        );
    }

    // Regression: admitted Input was left queued until promotion, risking reliable
    // channel overflow and replaying stale traffic into the simulation.
    #[test]
    fn held_input_is_discarded_on_every_server_poll() {
        let (mut server, mut client) = relay_pair();
        server.set_mod_identity("postretro.test".to_string(), "1".to_string());
        server.set_mod_digest(Some([7; 32]));
        client.set_mod_identity("postretro.test".to_string(), "1".to_string());
        client.set_mod_digest(Some([7; 32]));

        relay_client_to_server(&mut client, &mut server);
        let poll = server.poll_handshakes();
        assert_eq!(
            server.slot_state(RELAY_CLIENT_ID),
            Some(SlotState::Admitted)
        );
        assert!(matches!(
            poll.handshakes.as_slice(),
            [
                HandshakeOutcome::Admitted { .. },
                HandshakeOutcome::ParityHeld {
                    cause: HoldingCause::HostLevelAbsent,
                    ..
                }
            ]
        ));

        for sample_id in 0..64 {
            client.send_input(wire::encode(&crate::wire::ClientMessage::TimeSync(
                crate::timesync::TimeSyncRequest {
                    sample_id,
                    client_send_tick: sample_id,
                    client_send_time_us: u64::from(sample_id),
                },
            )));
            relay_client_to_server(&mut client, &mut server);
            let _ = server.poll_handshakes();
            assert!(
                server.input_is_empty(RELAY_CLIENT_ID),
                "held traffic from poll {sample_id} must not reach simulation"
            );
        }
    }

    // Regression: clearing the host digest skipped predicate re-evaluation and
    // left a slot participating against an incomplete installed triple.
    #[test]
    fn clearing_mod_digest_demotes_participating_slot() {
        let (mut server, _client) = participate_relay_pair();

        server.set_mod_digest(None);
        let poll = server.poll_handshakes();
        assert_eq!(
            server.slot_state(RELAY_CLIENT_ID),
            Some(SlotState::Admitted)
        );
        assert_eq!(
            poll.lifecycle,
            vec![SlotEvent::Demoted {
                client_id: RELAY_CLIENT_ID,
                cause: HoldingCause::HostLevelAbsent,
            }]
        );
    }

    // Regression: reject closed a participating slot but discarded the close edge,
    // leaking every host table cleaned through SlotEvent.
    #[test]
    fn malformed_control_from_participant_surfaces_one_cleanup_event() {
        let (mut server, mut client) = participate_relay_pair();
        client.client.send_message(Channel::Control, Vec::new());

        relay_client_to_server(&mut client, &mut server);
        let poll = server.poll_handshakes();
        assert!(matches!(
            poll.handshakes.as_slice(),
            [HandshakeOutcome::Rejected { .. }]
        ));
        assert_eq!(
            poll.lifecycle,
            vec![SlotEvent::Closed {
                client_id: RELAY_CLIENT_ID,
                cause: CloseCause::Timeout,
            }]
        );
        assert!(server.poll_handshakes().lifecycle.is_empty());
    }

    // A PRLB / wire-32 peer predates the gameplay channel layout, and a wire-33
    // peer predates the ghost-link record. A wire-34 peer lacks the switch
    // declaration kind, a wire-35 peer the snapshot's host level tick, and a
    // wire-36 peer the host level life on `Relevel` and `Revealed`, a wire-37
    // peer the player life-state record, a wire-38 peer the assist fields, and a
    // wire-39 peer the roster entry's name and status.
    // A PRLC peer predates the spawn-pose hint, a PRLD peer the session-ended
    // cause, a PRLE peer the session-password challenge, a PRLF or
    // wire-40 peer the carried loadout, a wire-41 peer the status-presence
    // component payload, a wire-42 peer the emissive presentation record,
    // a wire-43 peer the observer weapon cue's host tick, a wire-44 peer the
    // entity record's rays-pass bit, a wire-45 peer the snapshot's
    // input-playout record, a wire-46 peer the attack-mode selection press, a
    // wire-47 peer the NPC equipment record, a wire-48 peer the friendly-fire
    // overlay record, a wire-49 peer the space an entity takes up, a
    // wire-50 peer the switch declaration's durations, a wire-51 peer the weapon
    // action, a wire-52 peer the sky-control record, a wire-53 peer a cue's shot
    // facts and the particle throw command, a wire-54 peer the declared
    // strike, and a wire-55 peer whether a `Relevel` is through a seam.
    // The admission gate refuses each declaration with a typed cause, logging
    // the protocol mismatch, and admits a PRLI / 56 one; a PRLG peer predates
    // the selection acknowledgement, and a PRLH peer the menu a host opens.
    #[test]
    fn admission_refuses_prlb_to_prlh_or_wire_32_to_55_and_admits_prli_56() {
        let current = wire::ProtocolVersion {
            app_protocol_id: 0x_5052_4C49,
            wire_version: 56,
        };
        assert_eq!(protocol_version(), current);
        let cases = [
            (
                wire::ProtocolVersion {
                    wire_version: 41,
                    ..current
                },
                false,
            ),
            (
                wire::ProtocolVersion {
                    app_protocol_id: 0x_5052_4C47,
                    ..current
                },
                false,
            ),
            (
                wire::ProtocolVersion {
                    app_protocol_id: 0x_5052_4C46,
                    ..current
                },
                false,
            ),
            (
                wire::ProtocolVersion {
                    wire_version: 40,
                    ..current
                },
                false,
            ),
            (
                wire::ProtocolVersion {
                    app_protocol_id: 0x_5052_4C45,
                    ..current
                },
                false,
            ),
            (
                wire::ProtocolVersion {
                    app_protocol_id: 0x_5052_4C44,
                    ..current
                },
                false,
            ),
            (
                wire::ProtocolVersion {
                    app_protocol_id: 0x_5052_4C43,
                    ..current
                },
                false,
            ),
            (
                wire::ProtocolVersion {
                    app_protocol_id: 0x_5052_4C42,
                    ..current
                },
                false,
            ),
            (
                wire::ProtocolVersion {
                    wire_version: 32,
                    ..current
                },
                false,
            ),
            (
                wire::ProtocolVersion {
                    wire_version: 33,
                    ..current
                },
                false,
            ),
            (
                wire::ProtocolVersion {
                    wire_version: 34,
                    ..current
                },
                false,
            ),
            (
                wire::ProtocolVersion {
                    wire_version: 35,
                    ..current
                },
                false,
            ),
            (
                wire::ProtocolVersion {
                    wire_version: 36,
                    ..current
                },
                false,
            ),
            (
                wire::ProtocolVersion {
                    wire_version: 37,
                    ..current
                },
                false,
            ),
            (
                wire::ProtocolVersion {
                    wire_version: 38,
                    ..current
                },
                false,
            ),
            (
                wire::ProtocolVersion {
                    wire_version: 39,
                    ..current
                },
                false,
            ),
            (
                wire::ProtocolVersion {
                    wire_version: 42,
                    ..current
                },
                false,
            ),
            (
                wire::ProtocolVersion {
                    wire_version: 43,
                    ..current
                },
                false,
            ),
            (
                wire::ProtocolVersion {
                    wire_version: 44,
                    ..current
                },
                false,
            ),
            (
                wire::ProtocolVersion {
                    wire_version: 45,
                    ..current
                },
                false,
            ),
            (
                wire::ProtocolVersion {
                    wire_version: 46,
                    ..current
                },
                false,
            ),
            (
                wire::ProtocolVersion {
                    wire_version: 47,
                    ..current
                },
                false,
            ),
            (
                wire::ProtocolVersion {
                    wire_version: 48,
                    ..current
                },
                false,
            ),
            (
                wire::ProtocolVersion {
                    wire_version: 49,
                    ..current
                },
                false,
            ),
            (
                wire::ProtocolVersion {
                    wire_version: 50,
                    ..current
                },
                false,
            ),
            (
                wire::ProtocolVersion {
                    wire_version: 51,
                    ..current
                },
                false,
            ),
            (
                wire::ProtocolVersion {
                    wire_version: 52,
                    ..current
                },
                false,
            ),
            (
                wire::ProtocolVersion {
                    wire_version: 53,
                    ..current
                },
                false,
            ),
            (
                wire::ProtocolVersion {
                    wire_version: 54,
                    ..current
                },
                false,
            ),
            (
                wire::ProtocolVersion {
                    wire_version: 55,
                    ..current
                },
                false,
            ),
            (
                wire::ProtocolVersion {
                    app_protocol_id: 0x_5052_4C48,
                    ..current
                },
                false,
            ),
            (current, true),
        ];
        let capture = postretro_test_log_capture::LogCapture::start();
        for (declared, admitted) in cases {
            let (mut server, mut client) = relay_pair();
            server.set_mod_identity("postretro.test".to_string(), "1".to_string());
            client.client.send_message(
                Channel::Control,
                wire::encode(&ClientControlMessage::Admission {
                    protocol: declared,
                    mod_id: "postretro.test".to_string(),
                    mod_version: "1".to_string(),
                }),
            );
            relay_client_to_server(&mut client, &mut server);
            let poll = server.poll_handshakes();
            match poll.handshakes.first() {
                Some(HandshakeOutcome::Admitted { .. }) => {
                    assert!(admitted, "{declared:?} must be refused");
                }
                Some(HandshakeOutcome::Rejected {
                    cause: ClosingCause::Protocol { expected, received },
                    ..
                }) => {
                    assert!(!admitted, "{declared:?} must be admitted");
                    assert_eq!((*expected, *received), (current, declared));
                    capture.assert_logged(log::Level::Warn, "protocol mismatch");
                }
                other => panic!("{declared:?}: expected an admission verdict, got {other:?}"),
            }
        }
    }

    // Regression: admission rejection disconnected after one send attempt, so one
    // lost datagram erased the typed cause.
    #[test]
    fn admission_rejection_waits_for_control_ack_before_disconnect() {
        let (mut server, mut client) = relay_pair();
        server.set_mod_identity("postretro.host".to_string(), "1".to_string());
        client.set_mod_identity("postretro.client".to_string(), "1".to_string());

        relay_client_to_server(&mut client, &mut server);
        let poll = server.poll_handshakes();
        let cause = match poll.handshakes.as_slice() {
            [HandshakeOutcome::Rejected { cause, .. }] => cause.clone(),
            other => panic!("expected rejection, got {other:?}"),
        };
        assert!(
            !server.connected_clients().is_empty(),
            "closed slot retains its transport until the reliable cause is acked"
        );

        relay_server_to_client(&mut server, &mut client);
        assert_eq!(
            client.drain_control(),
            vec![ServerControlMessage::Divergence(DivergenceReason::Closing(
                cause
            ))]
        );
        relay_client_to_server(&mut client, &mut server);
        let _ = server.poll_handshakes();
        assert!(
            server.connected_clients().is_empty(),
            "transport closes only after the rejection message is acknowledged"
        );
    }

    // Regression: each duplicate held declaration enqueued another reliable
    // diagnostic, allowing a parity flood to exhaust Control memory.
    #[test]
    fn duplicate_held_parity_flood_emits_one_diagnostic_for_one_cause() {
        let (mut server, mut client) = relay_pair();
        server.set_mod_identity("postretro.test".to_string(), "1".to_string());
        server.set_mod_digest(Some([7; 32]));
        client.set_mod_identity("postretro.test".to_string(), "1".to_string());
        client.set_mod_digest(Some([7; 32]));

        relay_client_to_server(&mut client, &mut server);
        let _ = server.poll_handshakes();
        let duplicate = ParityDeclaration {
            mod_digest: [7; 32],
            level: None,
        };
        for _ in 0..64 {
            client.client.send_message(
                Channel::Control,
                wire::encode(&ClientControlMessage::Parity(duplicate.clone())),
            );
            relay_client_to_server(&mut client, &mut server);
            let _ = server.poll_handshakes();
        }

        relay_server_to_client(&mut server, &mut client);
        let controls = client.drain_control();
        assert_eq!(
            controls
                .iter()
                .filter(|message| matches!(
                    message,
                    ServerControlMessage::Divergence(DivergenceReason::Holding(_))
                ))
                .count(),
            1
        );
    }

    // Regression: the first holding diagnostic suppressed every later mismatch,
    // leaving both the client and gate-outcome consumer with a stale cause.
    #[test]
    fn changed_holding_causes_reach_control_and_message_outcomes() {
        let (mut server, mut client) = relay_pair();
        server.set_mod_identity("postretro.test".to_string(), "1".to_string());
        server.set_mod_digest(Some([7; 32]));
        client.set_mod_identity("postretro.test".to_string(), "1".to_string());
        client.set_mod_digest(Some([7; 32]));

        relay_client_to_server(&mut client, &mut server);
        let initial = server.poll_handshakes();
        assert!(matches!(
            initial.handshakes.as_slice(),
            [
                HandshakeOutcome::Admitted { .. },
                HandshakeOutcome::ParityHeld {
                    cause: HoldingCause::HostLevelAbsent,
                    ..
                }
            ]
        ));
        relay_server_to_client(&mut server, &mut client);
        assert!(matches!(
            client.drain_control().as_slice(),
            [ServerControlMessage::Divergence(DivergenceReason::Holding(
                HoldingCause::HostLevelAbsent
            ))]
        ));

        server.set_level_parity(Some(("host-map".to_string(), [9; 32])));
        relay_server_to_client(&mut server, &mut client);
        assert!(matches!(
            client.drain_control().as_slice(),
            [ServerControlMessage::Divergence(DivergenceReason::Holding(
                HoldingCause::LevelAbsent { .. }
            ))]
        ));

        client.set_level_parity(Some(("client-map".to_string(), [9; 32])));
        relay_client_to_server(&mut client, &mut server);
        let changed = server.poll_handshakes();
        assert!(matches!(
            changed.handshakes.as_slice(),
            [HandshakeOutcome::ParityHeld {
                cause: HoldingCause::LevelIdentity { .. },
                ..
            }]
        ));
        relay_server_to_client(&mut server, &mut client);
        assert!(matches!(
            client.drain_control().as_slice(),
            [ServerControlMessage::Divergence(DivergenceReason::Holding(
                HoldingCause::LevelIdentity { .. }
            ))]
        ));
    }

    // Regression: delayed Snapshot and Input packets from a retired participation
    // generation could mutate the fresh client world and newly-spawned host pawn.
    #[test]
    fn participation_epoch_rejects_stale_cross_boundary_traffic_and_accepts_current() {
        let (mut server, mut client) = participate_relay_pair();
        relay_server_to_client(&mut server, &mut client);
        assert!(client.drain_control().is_empty());

        assert!(server.send_snapshot(RELAY_CLIENT_ID, vec![1]));
        relay_server_to_client(&mut server, &mut client);
        assert_eq!(client.drain_snapshots(), vec![vec![1]]);

        client.send_input(vec![10]);
        let stale_input_packets = client.packets_to_send();
        assert!(server.send_snapshot(RELAY_CLIENT_ID, vec![2]));
        let stale_snapshot_packets = server.packets_to_send(RELAY_CLIENT_ID);

        server.set_level_parity(None);
        assert!(matches!(
            server.poll_handshakes().lifecycle.as_slice(),
            [SlotEvent::Demoted { .. }]
        ));
        relay_server_to_client(&mut server, &mut client);
        assert!(matches!(
            client.drain_control().as_slice(),
            [ServerControlMessage::Divergence(DivergenceReason::Holding(
                HoldingCause::HostLevelAbsent
            ))]
        ));

        server.set_level_parity(Some(("test-level".to_string(), [9; 32])));
        assert!(matches!(
            server.poll_handshakes().lifecycle.as_slice(),
            [SlotEvent::Participating { .. }]
        ));
        relay_server_to_client(&mut server, &mut client);
        assert!(client.drain_control().is_empty());

        for packet in stale_snapshot_packets {
            client.process_packet(&packet);
        }
        assert!(
            client.drain_snapshots().is_empty(),
            "retired-generation snapshots must not reach engine apply"
        );
        for packet in stale_input_packets {
            server.process_packet_from(&packet, RELAY_CLIENT_ID);
        }
        assert!(
            server.drain_input(RELAY_CLIENT_ID).is_empty(),
            "retired-generation Input must not reach the re-promoted pawn"
        );

        assert!(server.send_snapshot(RELAY_CLIENT_ID, vec![3]));
        relay_server_to_client(&mut server, &mut client);
        assert_eq!(client.drain_snapshots(), vec![vec![3]]);
        client.send_input(vec![11]);
        relay_client_to_server(&mut client, &mut server);
        assert_eq!(server.drain_input(RELAY_CLIENT_ID), vec![vec![11]]);
    }

    // Regression: a host-side promote followed by demotion before one poll was
    // returned left the engine to apply historical participation side effects.
    #[test]
    fn rapid_promotion_then_demotion_reports_both_edges_but_finishes_holding() {
        let (mut server, _client) = participate_relay_pair();
        server.set_level_parity(None);
        assert!(matches!(
            server.poll_handshakes().lifecycle.as_slice(),
            [SlotEvent::Demoted { .. }]
        ));

        server.set_level_parity(Some(("test-level".to_string(), [9; 32])));
        server.set_level_parity(None);
        let poll = server.poll_handshakes();

        assert!(matches!(
            poll.lifecycle.as_slice(),
            [SlotEvent::Participating { .. }, SlotEvent::Demoted { .. }]
        ));
        assert!(
            !server.is_current_participation_entry(&poll.lifecycle[0]),
            "historical entry must not trigger spawn or tuning side effects"
        );
        assert!(
            !server.is_participating(RELAY_CLIENT_ID),
            "engine participation side effects must follow the final predicate"
        );
    }

    // Regression: an unreliable Snapshot that overtook both its participation
    // marker and a later hold armed a retired epoch and restored demoted state.
    #[test]
    fn snapshot_overtaking_marker_and_hold_cannot_arm_participation_epoch() {
        let (mut server, mut client) = participate_relay_pair();
        let marker_packets = server.packets_to_send(RELAY_CLIENT_ID);
        assert!(
            !marker_packets.is_empty(),
            "promotion must queue a reliable participation marker"
        );

        assert!(server.send_snapshot(RELAY_CLIENT_ID, vec![1]));
        let snapshot_packets = server.packets_to_send(RELAY_CLIENT_ID);
        assert!(
            !snapshot_packets.is_empty(),
            "participating host must queue the snapshot"
        );

        server.set_level_parity(None);
        assert!(matches!(
            server.poll_handshakes().lifecycle.as_slice(),
            [SlotEvent::Demoted { .. }]
        ));
        let holding_packets = server.packets_to_send(RELAY_CLIENT_ID);
        assert!(
            !holding_packets.is_empty(),
            "demotion must queue a reliable holding diagnostic"
        );

        for packet in snapshot_packets {
            client.process_packet(&packet);
        }
        assert!(
            client.drain_snapshots().is_empty(),
            "Snapshot cannot establish participation before reliable Control"
        );

        for packet in marker_packets {
            client.process_packet(&packet);
        }
        for packet in holding_packets {
            client.process_packet(&packet);
        }
        assert!(matches!(
            client.drain_control().as_slice(),
            [ServerControlMessage::Divergence(DivergenceReason::Holding(
                HoldingCause::HostLevelAbsent
            ))]
        ));
        assert!(
            client.drain_snapshots().is_empty(),
            "the overtaking snapshot must remain dropped after epoch retirement"
        );

        server.set_level_parity(Some(("test-level".to_string(), [9; 32])));
        assert!(matches!(
            server.poll_handshakes().lifecycle.as_slice(),
            [SlotEvent::Participating { .. }]
        ));
        relay_server_to_client(&mut server, &mut client);
        assert!(client.drain_control().is_empty());

        assert!(server.send_snapshot(RELAY_CLIENT_ID, vec![2]));
        relay_server_to_client(&mut server, &mut client);
        assert_eq!(
            client.drain_snapshots(),
            vec![vec![2]],
            "re-promotion marker must arm its new epoch"
        );
    }

    // Regression: a Snapshot queued before a hold could be applied after Control
    // announced demotion, restoring entities and prediction while held.
    #[test]
    fn holding_control_discards_snapshots_already_queued_on_client() {
        let (mut server, mut client) = participate_relay_pair();
        assert!(server.send_snapshot(RELAY_CLIENT_ID, vec![1, 2, 3]));
        server.send_divergence(RELAY_CLIENT_ID, HoldingCause::HostLevelAbsent);
        relay_server_to_client(&mut server, &mut client);

        assert!(matches!(
            client.drain_control().as_slice(),
            [ServerControlMessage::Divergence(DivergenceReason::Holding(
                HoldingCause::HostLevelAbsent
            ))]
        ));
        assert!(
            client.drain_snapshots().is_empty(),
            "the pre-hold snapshot must not survive for engine apply"
        );
    }

    // Regression: Holding N and a later marker N+1 in one reliable Control drain
    // caused the client to discard N+1 snapshots along with retired N traffic.
    #[test]
    fn coalesced_hold_and_repromotion_keep_only_current_epoch_snapshot() {
        let (mut server, mut client) = participate_relay_pair();
        assert!(server.send_snapshot(RELAY_CLIENT_ID, vec![1]));

        server.set_level_parity(None);
        assert!(matches!(
            server.poll_handshakes().lifecycle.as_slice(),
            [SlotEvent::Demoted { .. }]
        ));
        server.set_level_parity(Some(("test-level".to_string(), [9; 32])));
        assert!(matches!(
            server.poll_handshakes().lifecycle.as_slice(),
            [SlotEvent::Participating { .. }]
        ));
        assert!(server.send_snapshot(RELAY_CLIENT_ID, vec![2]));

        relay_server_to_client(&mut server, &mut client);
        assert!(matches!(
            client.drain_control().as_slice(),
            [ServerControlMessage::Divergence(DivergenceReason::Holding(
                HoldingCause::HostLevelAbsent
            ))]
        ));
        assert_eq!(
            client.drain_snapshots(),
            vec![vec![2]],
            "retired N is fenced while current N+1 remains available to engine apply"
        );
    }

    #[test]
    fn late_admission_receives_the_installed_relevel_catalog_id() {
        let (mut server, mut client) = relay_pair();
        server.set_mod_identity("postretro.test".to_string(), "1".to_string());
        server.set_relevel_catalog_id(Some("e1m1".to_string()));
        client.set_mod_identity("postretro.test".to_string(), "1".to_string());

        relay_client_to_server(&mut client, &mut server);
        let poll = server.poll_handshakes();
        assert!(matches!(
            poll.handshakes.as_slice(),
            [HandshakeOutcome::Admitted {
                client_id: RELAY_CLIENT_ID
            }]
        ));

        relay_server_to_client(&mut server, &mut client);
        assert_eq!(
            client.drain_control(),
            vec![ServerControlMessage::Relevel {
                catalog_id: "e1m1".to_string(),
                level_life: 1,
                through_seam: false,
            }],
            "a client admitted after the host installed a catalog level must be told the current map"
        );
    }

    #[test]
    fn installing_a_catalog_level_notifies_an_already_admitted_client() {
        let (mut server, mut client) = relay_pair();
        server.set_mod_identity("postretro.test".to_string(), "1".to_string());
        client.set_mod_identity("postretro.test".to_string(), "1".to_string());

        relay_client_to_server(&mut client, &mut server);
        assert!(matches!(
            server.poll_handshakes().handshakes.as_slice(),
            [HandshakeOutcome::Admitted {
                client_id: RELAY_CLIENT_ID
            }]
        ));
        assert!(client.drain_control().is_empty());

        server.set_relevel_catalog_id(Some("e1m2".to_string()));
        relay_server_to_client(&mut server, &mut client);
        assert_eq!(
            client.drain_control(),
            vec![ServerControlMessage::Relevel {
                catalog_id: "e1m2".to_string(),
                level_life: 1,
                through_seam: false,
            }],
            "a catalog install must announce the next map to admitted clients"
        );
    }

    // A host restart reinstalls the same catalog id. It must reach the client
    // as a new level life, or the client cannot tell it from a duplicate and
    // keeps the previous life's level state. Unload names no life, and a late
    // joiner is told the life currently installed.
    #[test]
    fn same_map_reinstall_announces_a_new_level_life() {
        let (mut server, mut client) = relay_pair();
        server.set_mod_identity("postretro.test".to_string(), "1".to_string());
        client.set_mod_identity("postretro.test".to_string(), "1".to_string());
        relay_client_to_server(&mut client, &mut server);
        assert!(matches!(
            server.poll_handshakes().handshakes.as_slice(),
            [HandshakeOutcome::Admitted {
                client_id: RELAY_CLIENT_ID
            }]
        ));

        server.set_relevel_catalog_id(Some("e1m1".to_string()));
        server.set_relevel_catalog_id(None);
        server.set_relevel_catalog_id(Some("e1m1".to_string()));
        relay_server_to_client(&mut server, &mut client);
        assert_eq!(
            client.drain_control(),
            vec![
                ServerControlMessage::Relevel {
                    catalog_id: "e1m1".to_string(),
                    level_life: 1,
                    through_seam: false,
                },
                ServerControlMessage::Relevel {
                    catalog_id: "e1m1".to_string(),
                    level_life: 2,
                    through_seam: false,
                },
            ],
            "the restart names the same map under a new life; unload sends nothing"
        );

        const LATE_CLIENT_ID: ClientId = RELAY_CLIENT_ID + 1;
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind late client socket");
        let server_addr = socket.local_addr().expect("late client address");
        let mut late = NetClient::new(
            socket,
            server_addr,
            LATE_CLIENT_ID,
            Duration::from_secs(1),
            None,
            None,
        )
        .expect("construct late client");
        server.add_relay_connection(LATE_CLIENT_ID, None);
        late.set_connected();
        late.set_mod_identity("postretro.test".to_string(), "1".to_string());
        late.update_connections(Duration::from_millis(16));
        for packet in late.packets_to_send() {
            server.process_packet_from(&packet, LATE_CLIENT_ID);
        }
        let _ = server.poll_handshakes();
        for packet in server.packets_to_send(LATE_CLIENT_ID) {
            late.process_packet(&packet);
        }
        assert_eq!(
            late.drain_control(),
            vec![ServerControlMessage::Relevel {
                catalog_id: "e1m1".to_string(),
                level_life: 2,
                through_seam: false,
            }],
            "a joiner admitted after the restart is told its life"
        );
    }

    #[test]
    fn close_slot_reports_each_live_connection_once_and_clears_its_claim() {
        let (mut server, _client) = relay_pair();
        let claim = ConnectClaim {
            player_id: crate::wire::PlayerClaimId([0x6c; 16]),
            display_name: "Neon Runner".to_string(),
        };
        server.connect_claims.insert(RELAY_CLIENT_ID, claim);

        assert_eq!(
            server.close_relay_connection(RELAY_CLIENT_ID, CloseCause::Disconnect),
            None,
            "a pending connection has no lifecycle event"
        );
        assert_eq!(server.connect_claim(RELAY_CLIENT_ID), None);
        assert_eq!(server.poll_handshakes().disconnects, vec![RELAY_CLIENT_ID]);

        assert_eq!(
            server.close_slot(RELAY_CLIENT_ID, CloseCause::Disconnect),
            None
        );
        assert!(
            server.poll_handshakes().disconnects.is_empty(),
            "a closed slot cannot emit a second unbind"
        );
    }

    #[test]
    fn close_slot_does_not_report_never_connected_tombstones() {
        let (mut server, _client) = relay_pair();

        assert_eq!(server.close_slot(99, CloseCause::Timeout), None);
        assert!(
            server.poll_handshakes().disconnects.is_empty(),
            "an unknown close records a stale-packet tombstone, not a disconnect"
        );
    }

    #[test]
    fn reject_reports_disconnect_in_its_same_poll() {
        let (mut server, _client) = relay_pair();
        server.reject(
            RELAY_CLIENT_ID,
            ClosingCause::Protocol {
                expected: protocol_version(),
                received: crate::wire::ProtocolVersion {
                    app_protocol_id: 0,
                    wire_version: 0,
                },
            },
        );

        assert_eq!(server.poll_handshakes().disconnects, vec![RELAY_CLIENT_ID]);
    }

    #[test]
    fn netcode_connection_stashes_decoded_connect_claim() {
        let server_socket =
            UdpSocket::bind((std::net::Ipv4Addr::LOCALHOST, 0)).expect("bind server socket");
        let server_addr = server_socket.local_addr().expect("server local address");
        let mut server =
            NetServer::new(server_socket, server_addr, 8, Duration::from_secs(1), None)
                .expect("construct server");
        let claim = ConnectClaim {
            player_id: crate::wire::PlayerClaimId([0x1b; 16]),
            display_name: "Neon Runner".to_string(),
        };
        let client_socket =
            UdpSocket::bind((std::net::Ipv4Addr::LOCALHOST, 0)).expect("bind client socket");
        let mut client = NetClient::new(
            client_socket,
            server_addr,
            RELAY_CLIENT_ID,
            Duration::from_secs(1),
            None,
            Some(crate::wire::encode_connect_claim(&claim)),
        )
        .expect("construct client");

        for _ in 0..32 {
            client
                .update(Duration::from_millis(16))
                .expect("advance client transport");
            let _ = server
                .update(Duration::from_millis(16))
                .expect("advance server transport");
            if server.connect_claim(RELAY_CLIENT_ID).is_some() {
                break;
            }
        }

        assert_eq!(server.connect_claim(RELAY_CLIENT_ID), Some(&claim));
    }

    #[test]
    fn relay_connection_stashes_decoded_connect_claim() {
        let server_socket =
            UdpSocket::bind((std::net::Ipv4Addr::LOCALHOST, 0)).expect("bind server socket");
        let server_addr = server_socket.local_addr().expect("server local address");
        let mut server =
            NetServer::new(server_socket, server_addr, 8, Duration::from_secs(1), None)
                .expect("construct relay server");
        let claim = ConnectClaim {
            player_id: crate::wire::PlayerClaimId([0x3e; 16]),
            display_name: "Relay Runner".to_string(),
        };

        server.add_relay_connection(
            RELAY_CLIENT_ID,
            Some(crate::wire::encode_connect_claim(&claim)),
        );

        assert_eq!(server.connect_claim(RELAY_CLIENT_ID), Some(&claim));
    }

    #[test]
    fn repeated_pending_and_participating_closes_bound_connect_claim_stash() {
        const CYCLES: u64 = 32;
        let (mut server, _client) = relay_pair();
        let _ = server.close_relay_connection(RELAY_CLIENT_ID, CloseCause::Disconnect);
        let _ = server.poll_handshakes();

        for cycle in 0..CYCLES {
            let pending_id = 100 + cycle * 2;
            let participating_id = pending_id + 1;
            let pending_claim = ConnectClaim {
                player_id: crate::wire::PlayerClaimId([cycle as u8; 16]),
                display_name: "Pending Runner".to_owned(),
            };
            server.add_relay_connection(
                pending_id,
                Some(crate::wire::encode_connect_claim(&pending_claim)),
            );
            assert_eq!(server.connect_claim_count(), 1);
            let _ = server.close_relay_connection(pending_id, CloseCause::Disconnect);
            assert_eq!(
                server.connect_claim_count(),
                0,
                "closing a pending transport slot removes its asserted claim"
            );
            let _ = server.poll_handshakes();

            let participating_claim = ConnectClaim {
                player_id: crate::wire::PlayerClaimId([0x80 | cycle as u8; 16]),
                display_name: "Participating Runner".to_owned(),
            };
            server.add_relay_connection(
                participating_id,
                Some(crate::wire::encode_connect_claim(&participating_claim)),
            );
            let _ = server.slots.admit(participating_id);
            let _ = server.slots.participate(participating_id);
            assert_eq!(server.connect_claim_count(), 1);
            let _ = server.close_relay_connection(participating_id, CloseCause::Disconnect);
            assert_eq!(
                server.connect_claim_count(),
                0,
                "closing a participating transport slot removes its asserted claim"
            );
            let _ = server.poll_handshakes();
        }
    }

    #[test]
    fn participation_cause_ranks_revealed_below_every_content_cause() {
        let installed = ("test-level".to_string(), [9; 32]);
        let matching = ParityDeclaration {
            mod_digest: [7; 32],
            level: Some(installed.clone()),
        };
        let divergent = ParityDeclaration {
            mod_digest: [7; 32],
            level: Some(("test-level".to_string(), [8; 32])),
        };

        assert!(matches!(
            participation_cause(
                Some([7; 32]),
                Some(&installed),
                Some(&divergent),
                None,
                None,
                None
            ),
            Some(HoldingCause::LevelDigest { .. })
        ));
        assert_eq!(
            participation_cause(
                Some([7; 32]),
                Some(&installed),
                Some(&matching),
                None,
                None,
                None
            ),
            Some(host_not_revealed()),
            "the host term is checked before the client term"
        );
        assert_eq!(
            participation_cause(
                Some([7; 32]),
                Some(&installed),
                Some(&matching),
                Some("test-level"),
                None,
                Some(&RevealedLevel::new("other-level", None)),
            ),
            Some(client_not_revealed())
        );
        assert_eq!(
            participation_cause(
                Some([7; 32]),
                Some(&installed),
                Some(&matching),
                Some("test-level"),
                None,
                Some(&RevealedLevel::new("test-level", None)),
            ),
            None
        );
    }

    // The revealed term names an install. On a catalog level only a reveal of
    // the installed life counts; an uncatalogued level has no life to compare.
    #[test]
    fn participation_cause_requires_the_installed_life_on_a_catalog_level() {
        let installed = ("test-level".to_string(), [9; 32]);
        let matching = ParityDeclaration {
            mod_digest: [7; 32],
            level: Some(installed.clone()),
        };
        let cause = |installed_life, revealed: Option<u64>| {
            participation_cause(
                Some([7; 32]),
                Some(&installed),
                Some(&matching),
                Some("test-level"),
                installed_life,
                Some(&RevealedLevel::new("test-level", revealed)),
            )
        };
        assert_eq!(cause(Some(2), Some(2)), None);
        assert_eq!(
            cause(Some(2), Some(1)),
            Some(client_not_revealed()),
            "a reveal of the previous life never promotes into a restart"
        );
        assert_eq!(
            cause(Some(2), None),
            Some(client_not_revealed()),
            "a reveal that names no life waits for the client to adopt one"
        );
        assert_eq!(cause(None, Some(1)), None, "uncatalogued: identity only");
        assert_eq!(cause(None, None), None);
    }

    // parity publishes at install, so a content-divergent client learns
    // its cause while both peers are still settling, ahead of any revealed cause.
    #[test]
    fn parity_published_at_install_reaches_settling_client() {
        let (mut server, mut client) = settling_relay_pair();
        client.set_level_parity(Some(("client-map".to_string(), [9; 32])));

        relay_client_to_server(&mut client, &mut server);
        let poll = server.poll_handshakes();
        assert!(matches!(
            poll.handshakes.as_slice(),
            [
                HandshakeOutcome::Admitted { .. },
                HandshakeOutcome::ParityHeld {
                    cause: HoldingCause::LevelIdentity { .. },
                    ..
                }
            ]
        ));
        relay_server_to_client(&mut server, &mut client);
        assert!(matches!(
            holding_causes(&client.drain_control()).as_slice(),
            [HoldingCause::LevelIdentity { .. }]
        ));

        // Once the content matches, the hold names the remaining revealed term.
        client.set_level_parity(Some(("test-level".to_string(), [9; 32])));
        relay_client_to_server(&mut client, &mut server);
        let _ = server.poll_handshakes();
        relay_server_to_client(&mut server, &mut client);
        assert_eq!(
            holding_causes(&client.drain_control()),
            vec![host_not_revealed()]
        );
        assert!(!server.is_participating(RELAY_CLIENT_ID));
    }

    // a parity-matched settling client is held with no participation
    // marker; its reveal promotes it on the poll that drains it. Parity and the
    // reveal in one batch promote once.
    #[test]
    fn revealed_declaration_promotes_once_even_batched_with_parity() {
        let (mut server, mut client) = settling_relay_pair();
        server.set_revealed_level(Some("test-level".to_string()));

        relay_client_to_server(&mut client, &mut server);
        let held = server.poll_handshakes();
        assert_eq!(participating_entries(&held.lifecycle), 0);
        assert_eq!(
            server.slot_state(RELAY_CLIENT_ID),
            Some(SlotState::Admitted)
        );
        assert!(!server.send_snapshot(RELAY_CLIENT_ID, vec![1]));
        relay_server_to_client(&mut server, &mut client);
        assert_eq!(
            holding_causes(&client.drain_control()),
            vec![client_not_revealed()]
        );
        assert!(!client.is_participating(), "no epoch marker while held");

        client.set_revealed_level(Some(RevealedLevel::new("test-level", None)));
        relay_client_to_server(&mut client, &mut server);
        let promoted = server.poll_handshakes();
        assert_eq!(
            promoted.lifecycle,
            vec![SlotEvent::Participating {
                client_id: RELAY_CLIENT_ID
            }]
        );
        relay_server_to_client(&mut server, &mut client);
        assert!(client.drain_control().is_empty());
        assert!(client.is_participating());

        // Batched: admission, parity, join seed and reveal in one host drain.
        let (mut server, mut client) = settling_relay_pair();
        reveal_both(&mut server, &mut client, "test-level");
        relay_client_to_server(&mut client, &mut server);
        let poll = server.poll_handshakes();
        assert_eq!(
            poll.lifecycle,
            vec![SlotEvent::Participating {
                client_id: RELAY_CLIENT_ID
            }],
            "one promotion, one pawn"
        );
        assert!(
            !poll
                .handshakes
                .iter()
                .any(|outcome| matches!(outcome, HandshakeOutcome::ParityHeld { .. })),
            "no transient revealed hold inside the batch"
        );
        relay_server_to_client(&mut server, &mut client);
        assert!(client.drain_control().is_empty());
        assert!(client.is_participating());
    }

    // the host's reveal, timed out or settled alike, promotes
    // a revealed, parity-matched client.
    #[test]
    fn host_reveal_promotes_revealed_matched_client() {
        let (mut server, mut client) = settling_relay_pair();
        client.set_revealed_level(Some(RevealedLevel::new("test-level", None)));
        relay_client_to_server(&mut client, &mut server);
        let held = server.poll_handshakes();
        assert!(matches!(
            held.handshakes.as_slice(),
            [
                HandshakeOutcome::Admitted { .. },
                HandshakeOutcome::ParityHeld { cause, .. }
            ] if *cause == host_not_revealed()
        ));

        server.set_revealed_level(Some("test-level".to_string()));
        assert_eq!(
            server.poll_handshakes().lifecycle,
            vec![SlotEvent::Participating {
                client_id: RELAY_CLIENT_ID
            }]
        );
    }

    // Regression: a same-map restart keeps identity and digest, so the
    // client's reveal of the previous install promoted it into the new one
    // before the client had reinstalled.
    #[test]
    fn same_map_restart_holds_a_client_until_it_reveals_the_new_life() {
        let (mut server, mut client) = settling_relay_pair();
        server.set_relevel_catalog_id(Some("test-level".to_string()));
        server.set_revealed_level(Some("test-level".to_string()));
        client.set_revealed_level(Some(RevealedLevel::new("test-level", Some(1))));
        relay_client_to_server(&mut client, &mut server);
        assert_eq!(
            participating_entries(&server.poll_handshakes().lifecycle),
            1
        );

        // Host restart: unload, reinstall the same map, settle and reveal,
        // all before the client's retraction arrives.
        server.set_level_parity(None);
        server.set_relevel_catalog_id(None);
        server.set_revealed_level(None);
        server.set_level_parity(Some(("test-level".to_string(), [9; 32])));
        server.set_relevel_catalog_id(Some("test-level".to_string()));
        server.set_revealed_level(Some("test-level".to_string()));
        let restart = server.poll_handshakes();
        assert_eq!(
            participating_entries(&restart.lifecycle),
            0,
            "the previous life's reveal never promotes: {:?}",
            restart.lifecycle
        );
        assert!(!server.is_participating(RELAY_CLIENT_ID));
        assert_eq!(
            server.holding_diagnostics.get(&RELAY_CLIENT_ID),
            Some(&client_not_revealed())
        );

        // The client retracts at unload, reinstalls, and reveals life 2.
        client.set_revealed_level(None);
        relay_client_to_server(&mut client, &mut server);
        assert_eq!(
            participating_entries(&server.poll_handshakes().lifecycle),
            0
        );
        client.set_revealed_level(Some(RevealedLevel::new("test-level", Some(2))));
        relay_client_to_server(&mut client, &mut server);
        assert_eq!(
            server.poll_handshakes().lifecycle,
            vec![SlotEvent::Participating {
                client_id: RELAY_CLIENT_ID
            }]
        );
    }

    // A new level life is a participation input on its own: a participating
    // slot whose reveal names the previous life leaves participation even if
    // no other term moved (no unload between the two installs).
    #[test]
    fn a_new_level_life_demotes_a_slot_revealed_on_the_previous_one() {
        let (mut server, mut client) = settling_relay_pair();
        server.set_relevel_catalog_id(Some("test-level".to_string()));
        server.set_revealed_level(Some("test-level".to_string()));
        client.set_revealed_level(Some(RevealedLevel::new("test-level", Some(1))));
        relay_client_to_server(&mut client, &mut server);
        assert_eq!(
            participating_entries(&server.poll_handshakes().lifecycle),
            1
        );

        server.set_relevel_catalog_id(Some("test-level".to_string()));
        assert!(!server.is_participating(RELAY_CLIENT_ID));
        assert_eq!(
            server.holding_diagnostics.get(&RELAY_CLIENT_ID),
            Some(&client_not_revealed())
        );
    }

    // a reveal declared while parity mismatched is retained and promotes
    // the moment parity matches, with no second declaration.
    #[test]
    fn revealed_before_parity_match_promotes_on_match() {
        let (mut server, mut client) = settling_relay_pair();
        server.set_revealed_level(Some("test-level".to_string()));
        client.set_level_parity(Some(("test-level".to_string(), [8; 32])));
        client.set_revealed_level(Some(RevealedLevel::new("test-level", None)));
        relay_client_to_server(&mut client, &mut server);
        assert!(matches!(
            server.poll_handshakes().handshakes.as_slice(),
            [
                HandshakeOutcome::Admitted { .. },
                HandshakeOutcome::ParityHeld {
                    cause: HoldingCause::LevelDigest { .. },
                    ..
                }
            ]
        ));

        client.set_level_parity(Some(("test-level".to_string(), [9; 32])));
        assert!(client.revealed_sent, "the reveal is not declared again");
        relay_client_to_server(&mut client, &mut server);
        assert_eq!(
            server.poll_handshakes().lifecycle,
            vec![SlotEvent::Participating {
                client_id: RELAY_CLIENT_ID
            }]
        );
    }

    // a client that never reveals stays admitted and connected, held
    // under the revealed cause, and is sent no entity state.
    #[test]
    fn unrevealed_client_stays_admitted_and_receives_no_entity_state() {
        let (mut server, mut client) = settling_relay_pair();
        server.set_revealed_level(Some("test-level".to_string()));
        relay_client_to_server(&mut client, &mut server);
        let _ = server.poll_handshakes();

        // About 11.5 s of polls, well past any bounded settle.
        for _ in 0..(12 * 60) {
            relay_client_to_server(&mut client, &mut server);
            assert!(server.poll_handshakes().lifecycle.is_empty());
            assert!(!server.send_snapshot(RELAY_CLIENT_ID, vec![1]));
            server.update_connections(Duration::from_millis(16));
            relay_server_to_client(&mut server, &mut client);
        }

        assert_eq!(server.connected_clients(), vec![RELAY_CLIENT_ID]);
        assert_eq!(
            server.slot_state(RELAY_CLIENT_ID),
            Some(SlotState::Admitted)
        );
        assert_eq!(
            holding_causes(&client.drain_control()),
            vec![client_not_revealed()]
        );
        assert!(client.drain_snapshots().is_empty());
        assert!(!client.is_participating());
    }

    // a duplicate reveal is a no-op, and a reveal naming another level
    // never promotes.
    #[test]
    fn duplicate_or_foreign_reveal_does_not_repromote() {
        let (mut server, mut client) = participate_relay_pair();
        relay_server_to_client(&mut server, &mut client);
        assert!(client.drain_control().is_empty());
        let epoch = client.active_participation_epoch;
        assert!(epoch.is_some());

        for _ in 0..4 {
            client.client.send_message(
                Channel::Control,
                wire::encode(&ClientControlMessage::Revealed(Some(RevealedLevel::new(
                    "test-level",
                    None,
                )))),
            );
        }
        relay_client_to_server(&mut client, &mut server);
        let poll = server.poll_handshakes();
        assert!(poll.lifecycle.is_empty());
        assert!(poll.handshakes.is_empty());
        relay_server_to_client(&mut server, &mut client);
        assert!(client.drain_control().is_empty());
        assert_eq!(client.active_participation_epoch, epoch, "no new epoch");

        let (mut server, mut client) = settling_relay_pair();
        server.set_revealed_level(Some("test-level".to_string()));
        client.set_revealed_level(Some(RevealedLevel::new("other-level", None)));
        relay_client_to_server(&mut client, &mut server);
        let poll = server.poll_handshakes();
        assert_eq!(participating_entries(&poll.lifecycle), 0);
        assert!(matches!(
            poll.handshakes.as_slice(),
            [
                HandshakeOutcome::Admitted { .. },
                HandshakeOutcome::ParityHeld { cause, .. }
            ] if *cause == client_not_revealed()
        ));
    }

    // unload and suspend retract the reveal. A same-level reinstall
    // whose unload and install collapse into one host batch leaves parity
    // unchanged, so only the retained retraction holds it until its own reveal.
    #[test]
    fn retracted_reveal_holds_reinstall_until_new_reveal() {
        let (mut server, mut client) = participate_relay_pair();

        // Unload, flushed but not yet drained by the host.
        client.set_level_parity(None);
        client.set_revealed_level(None);
        relay_client_to_server(&mut client, &mut server);
        // Reinstall the same level, flushed into the same host batch.
        client.set_level_parity(Some(("test-level".to_string(), [9; 32])));
        relay_client_to_server(&mut client, &mut server);

        let poll = server.poll_handshakes();
        assert_eq!(
            poll.lifecycle,
            vec![SlotEvent::Demoted {
                client_id: RELAY_CLIENT_ID,
                cause: client_not_revealed(),
            }]
        );
        assert!(!server.is_participating(RELAY_CLIENT_ID));

        client.set_revealed_level(Some(RevealedLevel::new("test-level", None)));
        relay_client_to_server(&mut client, &mut server);
        assert_eq!(
            server.poll_handshakes().lifecycle,
            vec![SlotEvent::Participating {
                client_id: RELAY_CLIENT_ID
            }]
        );
    }

    // while the host settles, a revealed, parity-matched
    // client is held and stays connected; the host's reveal promotes it once.
    // A host restart of the same level identity holds again until its new reveal.
    #[test]
    fn host_unrevealed_holds_revealed_client() {
        let (mut server, mut client) = settling_relay_pair();
        client.set_revealed_level(Some(RevealedLevel::new("test-level", None)));
        for _ in 0..(12 * 60) {
            relay_client_to_server(&mut client, &mut server);
            assert_eq!(
                participating_entries(&server.poll_handshakes().lifecycle),
                0
            );
            server.update_connections(Duration::from_millis(16));
            relay_server_to_client(&mut server, &mut client);
        }
        assert_eq!(server.connected_clients(), vec![RELAY_CLIENT_ID]);
        assert_eq!(
            holding_causes(&client.drain_control()),
            vec![host_not_revealed()]
        );

        server.set_revealed_level(Some("test-level".to_string()));
        let promoted = server.poll_handshakes();
        assert_eq!(participating_entries(&promoted.lifecycle), 1);
        relay_client_to_server(&mut client, &mut server);
        assert!(server.poll_handshakes().lifecycle.is_empty());

        // Same-identity restart: unload retracts parity then the reveal, as
        // `clear_net_level_parity` does, before the reinstall publishes parity.
        server.set_level_parity(None);
        server.set_revealed_level(None);
        server.set_level_parity(Some(("test-level".to_string(), [9; 32])));
        let restarted = server.poll_handshakes();
        assert_eq!(participating_entries(&restarted.lifecycle), 0);
        assert!(!server.is_participating(RELAY_CLIENT_ID));
        server.set_revealed_level(Some("test-level".to_string()));
        assert_eq!(
            server.poll_handshakes().lifecycle,
            vec![SlotEvent::Participating {
                client_id: RELAY_CLIENT_ID
            }]
        );
    }

    // suspend clears the host's own reveal through the same
    // retraction as unload; a resumed install of the same level holds every
    // revealed client until the host's new reveal.
    #[test]
    fn host_suspend_clears_own_reveal() {
        let (mut server, _client) = participate_relay_pair();

        // Suspend: parity and reveal both retracted, as `clear_net_level_parity` does.
        server.set_level_parity(None);
        server.set_revealed_level(None);
        assert!(matches!(
            server.poll_handshakes().lifecycle.as_slice(),
            [SlotEvent::Demoted { .. }]
        ));

        // Resume reinstalls the same identity with no unload in between.
        server.set_level_parity(Some(("test-level".to_string(), [9; 32])));
        assert!(server.poll_handshakes().lifecycle.is_empty());
        assert_eq!(
            server.slot_state(RELAY_CLIENT_ID),
            Some(SlotState::Admitted)
        );

        server.set_revealed_level(Some("test-level".to_string()));
        assert_eq!(
            server.poll_handshakes().lifecycle,
            vec![SlotEvent::Participating {
                client_id: RELAY_CLIENT_ID
            }]
        );
    }

    // a host restart re-promotes a running client at the host's reveal
    // without a new declaration; a client still settling is promoted exactly
    // once, after both reveals, in either order.
    #[test]
    fn host_restart_repromotes_revealed_client_once_in_either_order() {
        // Running client: no client traffic after the restart.
        let (mut server, _client) = participate_relay_pair();
        server.set_level_parity(None);
        server.set_revealed_level(None);
        server.set_level_parity(Some(("test-level".to_string(), [9; 32])));
        let mut lifecycle = server.poll_handshakes().lifecycle;
        server.set_revealed_level(Some("test-level".to_string()));
        lifecycle.extend(server.poll_handshakes().lifecycle);
        assert_eq!(participating_entries(&lifecycle), 1);
        assert!(server.is_participating(RELAY_CLIENT_ID));

        for host_reveals_first in [true, false] {
            let (mut server, mut client) = settling_relay_pair();
            relay_client_to_server(&mut client, &mut server);
            let mut lifecycle = server.poll_handshakes().lifecycle;
            if host_reveals_first {
                server.set_revealed_level(Some("test-level".to_string()));
                lifecycle.extend(server.poll_handshakes().lifecycle);
                assert_eq!(participating_entries(&lifecycle), 0);
                client.set_revealed_level(Some(RevealedLevel::new("test-level", None)));
                relay_client_to_server(&mut client, &mut server);
                lifecycle.extend(server.poll_handshakes().lifecycle);
            } else {
                client.set_revealed_level(Some(RevealedLevel::new("test-level", None)));
                relay_client_to_server(&mut client, &mut server);
                lifecycle.extend(server.poll_handshakes().lifecycle);
                assert_eq!(participating_entries(&lifecycle), 0);
                server.set_revealed_level(Some("test-level".to_string()));
                lifecycle.extend(server.poll_handshakes().lifecycle);
            }
            assert_eq!(
                participating_entries(&lifecycle),
                1,
                "host reveals first: {host_reveals_first}"
            );
            assert!(server.is_participating(RELAY_CLIENT_ID));
        }
    }

    // the revealed record survives a mod-digest demotion, so recovery
    // re-promotes without a new declaration.
    #[test]
    fn mod_digest_recovery_repromotes_without_new_reveal() {
        let (mut server, _client) = participate_relay_pair();
        server.set_mod_digest(Some([8; 32]));
        assert!(matches!(
            server.poll_handshakes().lifecycle.as_slice(),
            [SlotEvent::Demoted {
                cause: HoldingCause::ModDigest { .. },
                ..
            }]
        ));
        server.set_mod_digest(Some([7; 32]));
        assert_eq!(
            server.poll_handshakes().lifecycle,
            vec![SlotEvent::Participating {
                client_id: RELAY_CLIENT_ID
            }]
        );
    }

    // a held client that disconnects never spawns and leaves no
    // revealed record; its rejoin, on a fresh id, is held until it reveals.
    #[test]
    fn disconnect_clears_revealed_record() {
        let (mut server, mut client) = settling_relay_pair();
        client.set_revealed_level(Some(RevealedLevel::new("test-level", None)));
        relay_client_to_server(&mut client, &mut server);
        let _ = server.poll_handshakes();
        assert!(server.revealed_declarations.contains_key(&RELAY_CLIENT_ID));

        assert_eq!(
            server.close_relay_connection(RELAY_CLIENT_ID, CloseCause::Disconnect),
            None,
            "a held slot has no participating pawn to clean up"
        );
        assert!(!server.revealed_declarations.contains_key(&RELAY_CLIENT_ID));
        server.set_revealed_level(Some("test-level".to_string()));
        assert_eq!(
            participating_entries(&server.poll_handshakes().lifecycle),
            0
        );

        const REJOIN_ID: ClientId = RELAY_CLIENT_ID + 1;
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind rejoin socket");
        let server_addr = server.local_addr()[0];
        let mut rejoin = NetClient::new(
            socket,
            server_addr,
            REJOIN_ID,
            Duration::from_secs(1),
            None,
            None,
        )
        .expect("construct rejoin client");
        server.add_relay_connection(REJOIN_ID, None);
        rejoin.set_connected();
        rejoin.set_mod_identity("postretro.test".to_string(), "1".to_string());
        rejoin.set_mod_digest(Some([7; 32]));
        rejoin.set_level_parity(Some(("test-level".to_string(), [9; 32])));

        let flush = |rejoin: &mut NetClient, server: &mut NetServer| {
            rejoin.update_connections(Duration::from_millis(16));
            for packet in rejoin.packets_to_send() {
                server.process_packet_from(&packet, REJOIN_ID);
            }
        };
        flush(&mut rejoin, &mut server);
        let held = server.poll_handshakes();
        assert_eq!(participating_entries(&held.lifecycle), 0);
        assert_eq!(server.slot_state(REJOIN_ID), Some(SlotState::Admitted));

        rejoin.set_revealed_level(Some(RevealedLevel::new("test-level", None)));
        flush(&mut rejoin, &mut server);
        assert_eq!(
            server.poll_handshakes().lifecycle,
            vec![SlotEvent::Participating {
                client_id: REJOIN_ID
            }]
        );
    }

    // a demotion caused by the revealed term alone still sends the
    // Holding diagnostic, which retires the client's participation epoch.
    #[test]
    fn revealed_only_demotion_sends_holding_and_retires_epoch() {
        let (mut server, mut client) = participate_relay_pair();
        relay_server_to_client(&mut server, &mut client);
        assert!(client.drain_control().is_empty());
        assert!(client.is_participating());

        client.set_revealed_level(None);
        relay_client_to_server(&mut client, &mut server);
        let poll = server.poll_handshakes();
        assert_eq!(
            poll.lifecycle,
            vec![SlotEvent::Demoted {
                client_id: RELAY_CLIENT_ID,
                cause: client_not_revealed(),
            }]
        );
        assert_eq!(
            poll.handshakes,
            vec![HandshakeOutcome::ParityHeld {
                client_id: RELAY_CLIENT_ID,
                cause: client_not_revealed(),
            }]
        );
        relay_server_to_client(&mut server, &mut client);
        assert_eq!(
            holding_causes(&client.drain_control()),
            vec![client_not_revealed()]
        );
        assert!(!client.is_participating(), "the hold retires the epoch");

        // The host half demotes the same way.
        client.set_revealed_level(Some(RevealedLevel::new("test-level", None)));
        relay_client_to_server(&mut client, &mut server);
        assert_eq!(
            participating_entries(&server.poll_handshakes().lifecycle),
            1
        );
        relay_server_to_client(&mut server, &mut client);
        let _ = client.drain_control();
        assert!(client.is_participating());

        server.set_revealed_level(None);
        assert_eq!(
            server.poll_handshakes().lifecycle,
            vec![SlotEvent::Demoted {
                client_id: RELAY_CLIENT_ID,
                cause: host_not_revealed(),
            }]
        );
        relay_server_to_client(&mut server, &mut client);
        assert_eq!(
            holding_causes(&client.drain_control()),
            vec![host_not_revealed()]
        );
        assert!(!client.is_participating());
    }

    #[derive(Debug, Clone)]
    enum ParityOperation {
        InstallMod(Option<u8>),
        InstallLevel(Option<(u8, u8)>),
        Declare {
            mod_digest: u8,
            level: Option<(u8, u8)>,
        },
        /// The host records (or clears) its own reveal of `map-{identity}`.
        HostReveal(Option<u8>),
        /// The client declares (or retracts) its reveal of `map-{identity}`.
        ClientReveal(Option<u8>),
    }

    /// A small value domain, so generated declarations and reveals often match
    /// the installed values and both predicate directions are exercised.
    fn small() -> impl Strategy<Value = u8> {
        0_u8..3
    }

    fn parity_operation() -> impl Strategy<Value = ParityOperation> {
        prop_oneof![
            proptest::option::of(small()).prop_map(ParityOperation::InstallMod),
            proptest::option::of((small(), small())).prop_map(ParityOperation::InstallLevel),
            (small(), proptest::option::of((small(), small())))
                .prop_map(|(mod_digest, level)| ParityOperation::Declare { mod_digest, level }),
            proptest::option::of(small()).prop_map(ParityOperation::HostReveal),
            proptest::option::of(small()).prop_map(ParityOperation::ClientReveal),
        ]
    }

    fn level_identity(identity: u8) -> String {
        format!("map-{identity}")
    }

    fn level_pair((identity, digest): (u8, u8)) -> (String, [u8; 32]) {
        (level_identity(identity), [digest; 32])
    }

    #[derive(Default)]
    struct ParityModel {
        installed_mod: Option<u8>,
        installed_level: Option<(u8, u8)>,
        declaration: Option<(u8, Option<(u8, u8)>)>,
        host_revealed: Option<u8>,
        client_revealed: Option<u8>,
    }

    fn apply_parity_operation(
        server: &mut NetServer,
        model: &mut ParityModel,
        operation: ParityOperation,
    ) -> (bool, bool) {
        match operation {
            ParityOperation::InstallMod(value) => {
                model.installed_mod = value;
                server.set_mod_digest(value.map(|byte| [byte; 32]));
            }
            ParityOperation::InstallLevel(value) => {
                model.installed_level = value;
                server.set_level_parity(value.map(level_pair));
            }
            ParityOperation::Declare { mod_digest, level } => {
                model.declaration = Some((mod_digest, level));
                server.parity_declarations.insert(
                    RELAY_CLIENT_ID,
                    ParityDeclaration {
                        mod_digest: [mod_digest; 32],
                        level: level.map(level_pair),
                    },
                );
                let _ = server.reevaluate_parity(Some(RELAY_CLIENT_ID));
            }
            ParityOperation::HostReveal(value) => {
                model.host_revealed = value;
                server.set_revealed_level(value.map(level_identity));
            }
            ParityOperation::ClientReveal(value) => {
                model.client_revealed = value;
                match value {
                    Some(identity) => {
                        server.revealed_declarations.insert(
                            RELAY_CLIENT_ID,
                            RevealedLevel::new(level_identity(identity), None),
                        );
                    }
                    None => {
                        server.revealed_declarations.remove(&RELAY_CLIENT_ID);
                    }
                }
                let _ = server.reevaluate_parity(Some(RELAY_CLIENT_ID));
            }
        }
        let expected = matches!(
            (
                model.installed_mod,
                model.installed_level,
                model.declaration
            ),
            (
                Some(installed_mod),
                Some((installed_identity, installed_digest)),
                Some((declared_mod, Some((declared_identity, declared_digest))))
            ) if installed_mod == declared_mod
                && installed_identity == declared_identity
                && installed_digest == declared_digest
                && model.host_revealed == Some(installed_identity)
                && model.client_revealed == Some(installed_identity)
        );
        (server.is_participating(RELAY_CLIENT_ID), expected)
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]
        #[test]
        fn participation_predicate_holds_after_generated_server_operations(
            operations in proptest::collection::vec(parity_operation(), 0..32),
        ) {
            let (mut server, _client) = relay_pair();
            let _ = server.slots.admit(RELAY_CLIENT_ID);
            let mut model = ParityModel::default();

            for operation in operations {
                let (actual, expected) =
                    apply_parity_operation(&mut server, &mut model, operation);
                prop_assert_eq!(actual, expected);
            }

            // Every generated sequence finishes with explicit demotions and
            // recoveries using the retained declarations, so both directions of
            // every term are exercised rather than left to random selection. The
            // mod-digest recovery re-promotes on the retained reveals alone.
            for operation in [
                ParityOperation::Declare {
                    mod_digest: 17,
                    level: Some((4, 23)),
                },
                ParityOperation::InstallLevel(Some((4, 23))),
                ParityOperation::InstallMod(Some(17)),
                ParityOperation::HostReveal(Some(4)),
                ParityOperation::ClientReveal(Some(4)),
                ParityOperation::InstallMod(Some(18)),
                ParityOperation::InstallMod(Some(17)),
                ParityOperation::ClientReveal(None),
                ParityOperation::ClientReveal(Some(4)),
                ParityOperation::HostReveal(None),
                ParityOperation::HostReveal(Some(4)),
            ] {
                let (actual, expected) =
                    apply_parity_operation(&mut server, &mut model, operation);
                prop_assert_eq!(actual, expected);
            }
            prop_assert!(server.is_participating(RELAY_CLIENT_ID));
        }
    }
}
