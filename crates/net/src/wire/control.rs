// Handshake, admission, and host-control wire declarations.
// See: context/lib/networking.md

use std::collections::BTreeMap;

use bitcode::{Decode, Encode};

/// The fixed size of renetcode's client-authentication user-data field.
pub use renet_netcode::NETCODE_USER_DATA_BYTES;
const CONNECT_CLAIM_MAGIC: &[u8; 4] = b"PRSC";
/// Bump when the claim envelope or its bitcode payload changes. This is separate
/// from `PROTOCOL_ID`/`WIRE_VERSION`: an unrecognized claim safely admits as
/// anonymous rather than changing the connection's wire compatibility contract.
const CONNECT_CLAIM_VERSION: u8 = 1;
const CONNECT_CLAIM_HEADER_BYTES: usize = 7;
/// The largest UTF-8 display name accepted in a connection claim.
pub const DISPLAY_NAME_MAX_BYTES: usize = 200;

/// A player-controlled durable identity carried in a connection claim.
///
/// The bytes are semantically opaque. Consumers may retain or compare the
/// whole value, but must not parse, slice, order, or derive meaning from it.
/// Persistence boundaries may encode or decode the complete 16-byte value as
/// canonical lowercase hex.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub struct PlayerClaimId(pub [u8; 16]);

/// A host-minted identity for one running session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub struct SessionId(pub [u8; 16]);

/// Immutable client assertion included in the netcode connection token.
///
/// New fields must be appended: bitcode encodes struct fields positionally.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct ConnectClaim {
    pub player_id: PlayerClaimId,
    pub display_name: String,
}

/// Encode a claim into renetcode's fixed-width authentication user-data field.
#[must_use]
pub fn encode_connect_claim(claim: &ConnectClaim) -> [u8; NETCODE_USER_DATA_BYTES] {
    let display_name = truncate_display_name(&claim.display_name);
    let payload = bitcode::encode(&ConnectClaim {
        player_id: claim.player_id,
        display_name,
    });
    encode_connect_claim_payload(&payload)
}

fn encode_connect_claim_payload(payload: &[u8]) -> [u8; NETCODE_USER_DATA_BYTES] {
    if payload.len() > NETCODE_USER_DATA_BYTES - CONNECT_CLAIM_HEADER_BYTES {
        return [0; NETCODE_USER_DATA_BYTES];
    }

    let mut user_data = [0; NETCODE_USER_DATA_BYTES];
    user_data[..CONNECT_CLAIM_MAGIC.len()].copy_from_slice(CONNECT_CLAIM_MAGIC);
    user_data[4] = CONNECT_CLAIM_VERSION;
    user_data[5..CONNECT_CLAIM_HEADER_BYTES].copy_from_slice(&(payload.len() as u16).to_le_bytes());
    user_data[CONNECT_CLAIM_HEADER_BYTES..CONNECT_CLAIM_HEADER_BYTES + payload.len()]
        .copy_from_slice(payload);
    user_data
}

/// Decode a claim from renetcode's user-data field.
///
/// Missing user data is random bytes in renetcode, so malformed, stale, or
/// absent envelopes all degrade to an anonymous connection without error.
#[must_use]
pub fn decode_connect_claim(user_data: &[u8; NETCODE_USER_DATA_BYTES]) -> Option<ConnectClaim> {
    if user_data[..CONNECT_CLAIM_MAGIC.len()] != *CONNECT_CLAIM_MAGIC
        || user_data[4] != CONNECT_CLAIM_VERSION
    {
        return None;
    }
    let payload_len = usize::from(u16::from_le_bytes([user_data[5], user_data[6]]));
    let payload_end = CONNECT_CLAIM_HEADER_BYTES.checked_add(payload_len)?;
    let payload = user_data.get(CONNECT_CLAIM_HEADER_BYTES..payload_end)?;
    let claim = bitcode::decode::<ConnectClaim>(payload).ok()?;
    (claim.display_name.len() <= DISPLAY_NAME_MAX_BYTES).then_some(claim)
}

/// `display_name` cut to at most [`DISPLAY_NAME_MAX_BYTES`] on a character
/// boundary: what a claim and a roster entry carry.
#[must_use]
pub fn truncate_display_name(display_name: &str) -> String {
    if display_name.len() <= DISPLAY_NAME_MAX_BYTES {
        return display_name.to_owned();
    }
    let mut end = DISPLAY_NAME_MAX_BYTES;
    while !display_name.is_char_boundary(end) {
        end -= 1;
    }
    display_name[..end].to_owned()
}

/// Build constants carried by the immutable admission declaration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub struct ProtocolVersion {
    pub app_protocol_id: u32,
    pub wire_version: u32,
}

/// Current content declaration retained for one client slot. `level: None`
/// explicitly means the client has no installed level.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct ParityDeclaration {
    pub mod_digest: [u8; 32],
    pub level: Option<(String, [u8; 32])>,
}

/// A persisted per-owner value carried from a joining client to the host.
///
/// This mirrors the engine persistence value vocabulary without its JSON-only
/// `Unsupported` case so the registry-blind transport stays independent of the
/// engine's on-disk representation.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
pub enum JoinSeedValue {
    Boolean(bool),
    Number(f64),
    String(String),
    Array(Vec<f64>),
}

/// A character's carried loadout as it crosses between a host and that seat's
/// own client: a names-only mirror of the engine's carried state, holding only
/// strings and integers. The engine converts both ways and validates on
/// arrival; this crate never interprets it.
///
/// Health and layer values are hundredths, rounded. Positional fields follow
/// the engine's wieldable slots; trailing empty slots may be omitted. Any field
/// change alters the bitcode layout and bumps `WIRE_VERSION`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Encode, Decode)]
pub struct CarriedLoadoutWire {
    /// Current health in hundredths; `None` keeps the spawn default.
    pub health_centi: Option<i32>,
    /// The authored life-state name; `None` is the initial state.
    pub life_state: Option<String>,
    /// Ammo reserve balances by ammo-type name.
    pub reserve: Vec<(String, u32)>,
    /// Weapon canonical descriptor names by wieldable slot.
    pub wieldables: Vec<Option<String>>,
    /// Magazine counts by wieldable slot, paired with `wieldables`.
    pub magazines: Vec<Option<u32>>,
    /// Applied attack-mode names by wieldable slot, paired with `wieldables`;
    /// `None` for a weapon that lists no modes. Names, never interned numbers.
    pub modes: Vec<Option<String>>,
    /// The selected wieldable slot.
    pub active_slot: u32,
    /// Defense layer values in hundredths, by layer name.
    pub layers: Vec<(String, i32)>,
}

/// Tagged client -> server Control envelope. New variants must be appended.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
pub enum ClientControlMessage {
    Admission {
        protocol: ProtocolVersion,
        mod_id: String,
        /// Diagnostic-only: a mod version intentionally never gates admission.
        mod_version: String,
    },
    Parity(ParityDeclaration),
    /// Persisted per-owner values keyed by the authored durable slot identity.
    ///
    /// New variants must be appended because bitcode encodes enum tags
    /// positionally. The host validates these entries against its own registry,
    /// and checks `loadout`, the joining character's, against its own mod.
    /// `None` is a character with no saved loadout.
    JoinSeed {
        slots: BTreeMap<String, JoinSeedValue>,
        loadout: Option<CarriedLoadoutWire>,
    },
    /// The level install this client has revealed. `None` retracts a reveal
    /// at unload or suspend. Re-sent on change; the host keeps the last one
    /// per slot.
    Revealed(Option<RevealedLevel>),
    /// The answer to a [`ServerControlMessage::PasswordChallenge`]: a keyed
    /// hash of the challenge's nonce under the session password's key
    /// ([`password_proof`]). The password itself never crosses the wire. Sent
    /// once per challenge.
    PasswordProof {
        proof: [u8; 32],
    },
    /// Sent at this client's own leave: the host answers with this seat's
    /// [`ServerControlMessage::FinalCharacter`], its loadout harvested from the
    /// live pawn at that moment. A connection that never participated is
    /// not answered.
    RequestFinalCharacter,
}

/// The key a session password derives. An empty password derives a key like
/// any other, so a client that holds none still answers a challenge.
#[must_use]
pub fn session_password_key(password: &str) -> [u8; 32] {
    blake3::derive_key("postretro session password v1", password.as_bytes())
}

/// The proof a client sends for `nonce` under `key`.
#[must_use]
pub fn password_proof(key: &[u8; 32], nonce: &[u8; 32]) -> [u8; 32] {
    *blake3::keyed_hash(key, nonce).as_bytes()
}

/// One revealed level install: which map, and which host install of it.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct RevealedLevel {
    /// The same opaque string as the parity declaration's level identity.
    pub identity: String,
    /// The host level life (`ServerControlMessage::Relevel`) this install
    /// followed, or `None` for a level the host never named: an uncatalogued
    /// one, a reveal before the first relevel, or a level the client loaded of
    /// its own accord (its frontend backdrop). On a catalog level the host
    /// promotes only a reveal of its current life, so a reveal from before a
    /// restart of the same map never counts.
    pub level_life: Option<u64>,
}

impl RevealedLevel {
    #[must_use]
    pub fn new(identity: impl Into<String>, level_life: Option<u64>) -> Self {
        Self {
            identity: identity.into(),
            level_life,
        }
    }
}

/// Why the host closed a slot: an immutable-admission mismatch, or the end of
/// its session.
///
/// Variant order is wire layout only, so new variants must be appended.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum ClosingCause {
    Protocol {
        expected: ProtocolVersion,
        received: ProtocolVersion,
    },
    ModId {
        expected: String,
        received: String,
        expected_version: String,
        received_version: String,
    },
    /// The host ended the session (`endSession`). Lets a client tell an ended
    /// session from a lost host.
    SessionEnded,
    /// The client's password proof was wrong, or none arrived within
    /// [`crate::transport::PASSWORD_PROOF_BOUND`].
    Password,
}

/// A recoverable reason a slot is held below participating: a content
/// mismatch, or a peer that has not yet revealed the host's installed level.
///
/// Variant order is wire layout only, so new variants must be appended. The
/// order in which `NetServer`'s participation predicate checks its terms sets
/// diagnostic precedence; both revealed causes rank below every content cause.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum HoldingCause {
    ModDigest {
        expected: [u8; 32],
        received: [u8; 32],
    },
    HostLevelAbsent,
    LevelAbsent {
        expected_identity: String,
    },
    LevelIdentity {
        expected: String,
        received: String,
    },
    LevelDigest {
        identity: String,
        expected: [u8; 32],
        received: [u8; 32],
    },
    /// Content parity holds, but the host has not yet revealed the level it
    /// named (it is still settling). Carries the host's level identity.
    HostNotRevealed {
        identity: String,
    },
    /// Content parity holds and the host has revealed, but this client has not
    /// declared that it revealed the host's installed level: that map, and on
    /// a catalog level that install's life. Carries the host's level identity.
    ClientNotRevealed {
        identity: String,
    },
}

impl HoldingCause {
    /// A revealed hold: content matches and the slot waits only for a peer
    /// to finish settling. Not a content problem, so not a warning.
    pub fn is_revealed_hold(&self) -> bool {
        matches!(
            self,
            Self::HostNotRevealed { .. } | Self::ClientNotRevealed { .. }
        )
    }
}

/// A divergence is statically either terminal or recoverable.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum DivergenceReason {
    Closing(ClosingCause),
    Holding(HoldingCause),
}

impl std::fmt::Display for DivergenceReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Closing(ClosingCause::Protocol { expected, received }) => write!(
                f,
                "protocol mismatch: expected app_protocol_id={:#010x} wire_version={}, received app_protocol_id={:#010x} wire_version={}",
                expected.app_protocol_id,
                expected.wire_version,
                received.app_protocol_id,
                received.wire_version,
            ),
            Self::Closing(ClosingCause::ModId {
                expected,
                received,
                expected_version,
                received_version,
            }) => write!(
                f,
                "mod id mismatch: expected {expected} ({expected_version}), received {received} ({received_version})"
            ),
            Self::Closing(ClosingCause::SessionEnded) => write!(f, "the host ended the session"),
            Self::Closing(ClosingCause::Password) => {
                write!(f, "the session password did not match")
            }
            Self::Holding(HoldingCause::ModDigest { expected, received }) => write!(
                f,
                "mod digest differs: expected {}, received {}",
                digest_hex(expected),
                digest_hex(received)
            ),
            Self::Holding(HoldingCause::HostLevelAbsent) => write!(
                f,
                "host has no level installed; this slot will re-participate on the host's next install"
            ),
            Self::Holding(HoldingCause::LevelAbsent { expected_identity }) => {
                write!(f, "no level installed; host is running {expected_identity}")
            }
            Self::Holding(HoldingCause::LevelIdentity { expected, received }) => write!(
                f,
                "level identity differs: expected {expected}, received {received}"
            ),
            Self::Holding(HoldingCause::LevelDigest {
                identity,
                expected,
                received,
            }) => write!(
                f,
                "level content differs for {identity}: expected {}, received {}",
                digest_hex(expected),
                digest_hex(received)
            ),
            Self::Holding(HoldingCause::HostNotRevealed { identity }) => write!(
                f,
                "content matches; waiting for the host to reveal {identity}"
            ),
            Self::Holding(HoldingCause::ClientNotRevealed { identity }) => write!(
                f,
                "content matches; waiting for this client to reveal {identity}"
            ),
        }
    }
}

impl std::error::Error for DivergenceReason {}

fn digest_hex(digest: &[u8; 32]) -> String {
    use std::fmt::Write as _;
    let mut hex = String::with_capacity(64);
    for byte in digest {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

/// Tagged server -> client Control envelope for divergence causes, opaque
/// engine-serialized tuning, host-selected catalog map ids, the session
/// roster, the spawn-pose hint, and a closing slot's final character.
/// `PartialEq` only: the hint carries `f32`.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
pub enum ServerControlMessage {
    Divergence(DivergenceReason),
    /// Opaque engine-serialized tuning. Net is a registry-blind courier and must
    /// never decode, compare, or validate this descriptor payload.
    Tuning(Vec<u8>),
    /// Host-selected map catalog id and the host level life it names. The
    /// engine resolves the id against the local catalog and follows through its
    /// normal queued level-load path. `level_life` advances each time the host
    /// names a catalog level, installed yet or not, a same-map restart
    /// included, so a client can tell a restart of its active map from a
    /// duplicate of the level it already follows.
    ///
    /// `through_seam` says the host left the level before by one of its seams,
    /// so the client keeps the menus a seam keeps. It is false in the naming a
    /// joiner is admitted with.
    Relevel {
        catalog_id: String,
        level_life: u64,
        through_seam: bool,
    },
    /// Session-lifetime player roster. This stays deliberately registry-blind:
    /// seats are bare wire integers and carried seat contents remain host-local.
    ///
    /// New variants must be appended. bitcode encodes enum tags positionally, so
    /// inserting this before an existing variant would renumber shipped messages.
    SessionRoster(SessionRosterMessage),
    /// The pose the host resolved for this client's seat on one install, sent
    /// to that client alone so it settles at its own spawn view. Advisory: the
    /// first baseline stays the only authority on the pawn's pose.
    SpawnPoseHint(SpawnPoseHint),
    /// The client's own persisted per-owner values that the host replicates
    /// to it, sent immediately before the host ends a session's slot that has
    /// participated on this connection: the mirror of
    /// `ClientControlMessage::JoinSeed`, with the same durable-key strings and
    /// values, and an empty map when the player has none. A per-owner slot
    /// that never replicates is the client's own, so it is left out. The
    /// client applies only keys its own declarations persist per owner.
    /// `loadout` is the seat's carried loadout, harvested from its live pawn
    /// just before this is encoded; `None` when the seat carries none. Also
    /// the answer to [`ClientControlMessage::RequestFinalCharacter`].
    FinalCharacter {
        slots: BTreeMap<String, JoinSeedValue>,
        loadout: Option<CarriedLoadoutWire>,
    },
    /// A password host's challenge to a pending connection whose mod id
    /// matched: a fresh nonce from the OS RNG, answered with
    /// [`ClientControlMessage::PasswordProof`]. The transport answers it; the
    /// engine never sees it.
    PasswordChallenge {
        nonce: [u8; 32],
    },
    /// The seat's carried loadout, sent to that seat's own client alone, to
    /// each seat that carries a loadout, so the player saves its gear.
    /// No other peer ever receives a seat's loadout.
    CharacterLoadout {
        loadout: CarriedLoadoutWire,
    },
}

/// Host-resolved spawn pose for one seat on one host install.
///
/// A pose, not a placement index: the level content digest does not hash
/// `player_spawn` placements, and the hint arrives before parity is proven, so
/// an index could name a different spawn on the client. Tagged with the pair
/// `ClientControlMessage::Revealed` declares, so a client applies it only to the
/// install it describes.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
pub struct SpawnPoseHint {
    /// The parity identity of the install this pose belongs to.
    pub level_identity: String,
    /// The host level life on a catalog level; `None` on an uncatalogued one.
    pub level_life: Option<u64>,
    /// The pawn's eye at spawn, in the capsule it spawns with: crouched where
    /// its life state crouches it.
    pub eye: [f32; 3],
    /// Radians, engine convention (YXZ; a `player_spawn`'s `angles.y`).
    pub yaw: f32,
    /// Radians, engine convention (YXZ; a `player_spawn`'s `angles.x`).
    pub pitch: f32,
}

impl SpawnPoseHint {
    /// Whether every pose component is finite. A client rejects a hint that
    /// fails this before applying it.
    #[must_use]
    pub fn is_finite(&self) -> bool {
        self.eye.iter().all(|value| value.is_finite())
            && self.yaw.is_finite()
            && self.pitch.is_finite()
    }
}

/// One seat's session-visible state: connection, display name and status.
///
/// A claim's player id stays in the host's seat table for rejoin handling and
/// never crosses this wire. Its display name does, for every peer's player
/// list. `connected` does not imply participation, since admitted peers receive
/// the roster too.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct RosterEntry {
    /// Host-minted seat, carried on the wire as its bare `u16` value.
    pub seat: u16,
    /// Whether the host currently has a live connection bound to this seat.
    /// The local host seat (`0`) is always reported as connected.
    pub connected: bool,
    /// The seat's display name, at most `DISPLAY_NAME_MAX_BYTES`; empty when
    /// unknown, which every peer shows as `Player N`.
    pub name: String,
    /// The seat's host-derived status: 0 loading, 1 inPlay, 2 down,
    /// 3 reconnecting.
    pub status: u8,
}

/// `RosterEntry::status` values, in wire order.
pub mod roster_status {
    pub const LOADING: u8 = 0;
    pub const IN_PLAY: u8 = 1;
    pub const DOWN: u8 = 2;
    pub const RECONNECTING: u8 = 3;
}

/// Per-recipient session roster publication.
///
/// The session id accompanies every publication so an arriving client can
/// distinguish a new hosted run from an update to the prior run. `your_seat` is
/// encoded separately for each recipient; reusing one encoded frame would leak a
/// different recipient's own-seat identity. `open_seats` is current join
/// capacity: connected and held seats both reserve a place.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct SessionRosterMessage {
    pub session_id: SessionId,
    /// `None` means this admitted recipient could not be assigned a seat.
    pub your_seat: Option<u16>,
    /// Number of remote peers that can currently join this hosted session.
    pub open_seats: u32,
    pub entries: Vec<RosterEntry>,
}

/// Transport-owned frame around one server Control payload. The optional epoch
/// names the slot participation generation in which the payload was produced.
/// A holding diagnostic retires that generation on the client even when no
/// snapshot from it arrived.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub(crate) struct ServerControlFrame {
    pub participation_epoch: Option<u64>,
    /// `None` is a transport-only participation-start marker and the only frame
    /// that may arm an epoch. Engine Control messages always carry `Some`.
    pub payload: Option<Vec<u8>>,
}

/// Transport-owned frame around Snapshot, client Input, and server Presentation
/// payloads. Engine payloads remain opaque so participation gating stays registry-blind.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub(crate) struct ParticipationFrame {
    pub participation_epoch: u64,
    pub payload: Vec<u8>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claim(display_name: &str) -> ConnectClaim {
        ConnectClaim {
            player_id: PlayerClaimId([0x5a; 16]),
            display_name: display_name.to_owned(),
        }
    }

    fn round_trips<T>(value: &T) -> bool
    where
        T: Encode + for<'de> Decode<'de> + PartialEq,
    {
        let bytes = bitcode::encode(value);
        let decoded: T = bitcode::decode(&bytes).expect("valid buffer must decode");
        &decoded == value
    }

    #[test]
    fn connect_claim_envelope_roundtrips_and_zero_fills() {
        let encoded = encode_connect_claim(&claim("Neon Runner"));

        assert_eq!(encoded.len(), NETCODE_USER_DATA_BYTES);
        assert_eq!(&encoded[..4], CONNECT_CLAIM_MAGIC);
        assert_eq!(encoded[4], CONNECT_CLAIM_VERSION);
        let payload_len = usize::from(u16::from_le_bytes([encoded[5], encoded[6]]));
        assert!(
            encoded[CONNECT_CLAIM_HEADER_BYTES + payload_len..]
                .iter()
                .all(|byte| *byte == 0)
        );
        assert_eq!(decode_connect_claim(&encoded), Some(claim("Neon Runner")));
    }

    #[test]
    fn oversized_claim_payload_degrades_to_anonymous_user_data() {
        let encoded = encode_connect_claim_payload(&vec![0xff; NETCODE_USER_DATA_BYTES]);

        assert_eq!(encoded, [0; NETCODE_USER_DATA_BYTES]);
        assert_eq!(decode_connect_claim(&encoded), None);
    }

    #[test]
    fn connect_claim_envelope_truncates_display_name_on_utf8_boundary() {
        let name = format!("{}é", "a".repeat(DISPLAY_NAME_MAX_BYTES - 1));
        let decoded = decode_connect_claim(&encode_connect_claim(&claim(&name)))
            .expect("encoded claim decodes");

        assert_eq!(decoded.display_name, "a".repeat(DISPLAY_NAME_MAX_BYTES - 1));
        assert!(
            decoded
                .display_name
                .is_char_boundary(decoded.display_name.len())
        );
    }

    #[test]
    fn connect_claim_envelope_rejects_magic_mismatch() {
        let mut wrong_magic = encode_connect_claim(&claim("Neon Runner"));
        wrong_magic[0] = b'X';
        assert_eq!(decode_connect_claim(&wrong_magic), None);
    }

    #[test]
    fn connect_claim_envelope_rejects_version_mismatch() {
        let mut wrong_version = encode_connect_claim(&claim("Neon Runner"));
        wrong_version[4] = CONNECT_CLAIM_VERSION + 1;
        assert_eq!(decode_connect_claim(&wrong_version), None);
    }

    #[test]
    fn connect_claim_envelope_rejects_overlong_payload_length() {
        let mut overlong_length = encode_connect_claim(&claim("Neon Runner"));
        let too_long = (NETCODE_USER_DATA_BYTES - CONNECT_CLAIM_HEADER_BYTES + 1) as u16;
        overlong_length[5..CONNECT_CLAIM_HEADER_BYTES].copy_from_slice(&too_long.to_le_bytes());
        assert_eq!(decode_connect_claim(&overlong_length), None);
    }

    #[test]
    fn connect_claim_envelope_rejects_bitcode_failure() {
        let mut malformed_payload = encode_connect_claim(&claim("Neon Runner"));
        malformed_payload[5..CONNECT_CLAIM_HEADER_BYTES].copy_from_slice(&1_u16.to_le_bytes());
        malformed_payload[CONNECT_CLAIM_HEADER_BYTES] = 0xff;
        assert_eq!(decode_connect_claim(&malformed_payload), None);
    }

    #[test]
    fn connect_claim_envelope_rejects_fixed_random_user_data() {
        let random_user_data = [0xa5; NETCODE_USER_DATA_BYTES];

        assert_eq!(decode_connect_claim(&random_user_data), None);
    }

    #[test]
    fn connect_claim_envelope_rejects_overlong_decoded_display_name() {
        let claim = claim(&"a".repeat(DISPLAY_NAME_MAX_BYTES + 1));
        let payload = bitcode::encode(&claim);
        assert!(payload.len() <= NETCODE_USER_DATA_BYTES - CONNECT_CLAIM_HEADER_BYTES);

        let mut user_data = [0; NETCODE_USER_DATA_BYTES];
        user_data[..CONNECT_CLAIM_MAGIC.len()].copy_from_slice(CONNECT_CLAIM_MAGIC);
        user_data[4] = CONNECT_CLAIM_VERSION;
        user_data[5..CONNECT_CLAIM_HEADER_BYTES]
            .copy_from_slice(&(payload.len() as u16).to_le_bytes());
        user_data[CONNECT_CLAIM_HEADER_BYTES..CONNECT_CLAIM_HEADER_BYTES + payload.len()]
            .copy_from_slice(&payload);

        assert_eq!(decode_connect_claim(&user_data), None);
    }

    #[test]
    fn control_envelopes_round_trip() {
        assert!(round_trips(&ProtocolVersion {
            app_protocol_id: 0xCAFE_BABE,
            wire_version: 1,
        }));
        let admission = ClientControlMessage::Admission {
            protocol: ProtocolVersion {
                app_protocol_id: 7,
                wire_version: 9,
            },
            mod_id: "postretro.test".to_string(),
            mod_version: "1.2.3".to_string(),
        };
        assert!(round_trips(&admission));
        assert!(round_trips(&ClientControlMessage::Parity(
            ParityDeclaration {
                mod_digest: [0x5a; 32],
                level: Some(("map-a".to_string(), [0xa5; 32])),
            }
        )));
        let loadout = CarriedLoadoutWire {
            health_centi: Some(3_725),
            life_state: Some("alive".to_string()),
            reserve: vec![("shells".to_string(), 19)],
            wieldables: vec![None, Some("shotgun".to_string())],
            magazines: vec![None, Some(6)],
            modes: vec![None, Some("choke".to_string())],
            active_slot: 1,
            layers: vec![("armor".to_string(), 2_550)],
        };
        assert!(round_trips(&ClientControlMessage::JoinSeed {
            slots: BTreeMap::from([(
                "kplayer0000000001".to_string(),
                JoinSeedValue::Array(vec![0.25, 0.75]),
            )]),
            loadout: Some(loadout.clone()),
        }));
        assert!(round_trips(&ClientControlMessage::JoinSeed {
            slots: BTreeMap::new(),
            loadout: None,
        }));
        assert!(round_trips(&ClientControlMessage::RequestFinalCharacter));
        assert!(round_trips(&ServerControlMessage::FinalCharacter {
            slots: BTreeMap::new(),
            loadout: Some(loadout.clone()),
        }));
        assert!(round_trips(&ServerControlMessage::CharacterLoadout {
            loadout
        }));
        assert!(round_trips(&ClientControlMessage::Revealed(Some(
            RevealedLevel::new("map-a", Some(4))
        ))));
        assert!(round_trips(&ClientControlMessage::Revealed(Some(
            RevealedLevel::new("map-a", None)
        ))));
        assert!(round_trips(&ClientControlMessage::Revealed(None)));
        assert!(round_trips(&ServerControlMessage::Divergence(
            DivergenceReason::Holding(HoldingCause::HostLevelAbsent),
        )));
        assert!(round_trips(&ServerControlMessage::Divergence(
            DivergenceReason::Holding(HoldingCause::HostNotRevealed {
                identity: "map-a".to_string(),
            }),
        )));
        assert!(round_trips(&ServerControlMessage::Divergence(
            DivergenceReason::Holding(HoldingCause::ClientNotRevealed {
                identity: "map-a".to_string(),
            }),
        )));
        assert!(round_trips(&ServerControlMessage::Tuning(vec![1, 2, 3])));
        for through_seam in [false, true] {
            assert!(round_trips(&ServerControlMessage::Relevel {
                catalog_id: "e1m1".to_string(),
                level_life: 7,
                through_seam,
            }));
        }
        assert!(round_trips(&ServerControlMessage::SessionRoster(
            SessionRosterMessage {
                session_id: SessionId([0x21; 16]),
                your_seat: Some(3),
                open_seats: 65_532,
                entries: vec![RosterEntry {
                    seat: 3,
                    connected: true,
                    name: String::new(),
                    status: 0,
                }],
            }
        )));
        let hint = SpawnPoseHint {
            level_identity: "campaign-test".to_string(),
            level_life: Some(4),
            eye: [1.5, 2.25, -3.0],
            yaw: 1.25,
            pitch: -0.5,
        };
        assert!(round_trips(&ServerControlMessage::SpawnPoseHint(hint)));
        assert!(round_trips(&ServerControlMessage::SpawnPoseHint(
            SpawnPoseHint {
                level_identity: "maps/path-level.prl".to_string(),
                level_life: None,
                eye: [0.0; 3],
                yaw: 0.0,
                pitch: 0.0,
            }
        )));
    }

    #[test]
    fn spawn_pose_hint_finite_check_rejects_every_non_finite_component() {
        let finite = SpawnPoseHint {
            level_identity: "map-a".to_string(),
            level_life: Some(1),
            eye: [1.0, 2.0, 3.0],
            yaw: 0.5,
            pitch: 0.25,
        };
        assert!(finite.is_finite());
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            for axis in 0..3 {
                let mut hint = finite.clone();
                hint.eye[axis] = bad;
                assert!(!hint.is_finite(), "eye[{axis}] = {bad}");
            }
            let mut hint = finite.clone();
            hint.yaw = bad;
            assert!(!hint.is_finite(), "yaw = {bad}");
            let mut hint = finite.clone();
            hint.pitch = bad;
            assert!(!hint.is_finite(), "pitch = {bad}");
        }
    }

    #[test]
    fn session_roster_fields_stay_claim_free() {
        let roster = SessionRosterMessage {
            session_id: SessionId([0x21; 16]),
            your_seat: Some(4),
            open_seats: 65_531,
            entries: vec![RosterEntry {
                seat: 4,
                connected: true,
                name: String::new(),
                status: 0,
            }],
        };

        // Exhaustive destructuring guards the whole host-to-client roster
        // boundary. Any future direct message or entry field must be explicitly
        // classified before it can cross the roster wire.
        let SessionRosterMessage {
            session_id,
            your_seat,
            open_seats,
            entries,
        } = roster;
        let RosterEntry {
            seat,
            connected,
            name,
            status,
        } = entries.into_iter().next().expect("one entry");
        let _host_minted_or_observed = (session_id, your_seat, open_seats, seat, connected, status);
        // Shown to every peer by design; the claim's player id never crosses.
        let _displayed_to_every_peer = name;
    }
}
