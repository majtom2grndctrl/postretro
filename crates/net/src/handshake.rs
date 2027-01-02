// Immutable-admission comparison and protocol constants.
// See: context/lib/networking.md

use crate::wire::{ProtocolVersion, WireError};

pub use crate::wire::{ClosingCause, DivergenceReason, HoldingCause};

/// The application vocabulary: a new message or channel layout bumps it.
/// Weapon activation outcomes advanced it to PRL8 and observer cues to PRL9;
/// the client's revealed-level declaration and the two revealed holding
/// causes advance it to protocol 10. The id is four ASCII bytes, so the
/// counter byte continues as a hex digit: protocol 10 is "PRLA". Player-addressed
/// presentation commands advance it to protocol 11, "PRLB". The gameplay
/// channel layout, with weapon switches moving from Control to Input, advances
/// it to protocol 12, "PRLC". The appended spawn-pose hint advances it to
/// protocol 13, "PRLD". The appended session-ended closing cause and final
/// character message advance it to protocol 14, "PRLE". The session-password
/// challenge, proof and closing cause advance it to protocol 15, "PRLF". The
/// appended client final-character request and the per-seat character loadout
/// message advance it to protocol 16, "PRLG". The host's attack-mode selection
/// acknowledgement advances it to protocol 17, "PRLH". A menu the host opens on
/// a client advances it to protocol 18, "PRLI".
/// Independent of the baked PRL file format.
pub const PROTOCOL_ID: u32 = 0x_5052_4C49; // "PRLI"
/// E15's admission/parity envelopes and participation-framed traffic layouts.
/// E17 adds `blocked` to `WireKinematicMoverState`; E16 consumed epoch 16 for
/// `drop_pressed` on the Input channel and `JoinSeed` advances this to 18. The
/// dedicated E16 presentation channel and payload family advance this to 19.
/// `WireMovementState::Sliding` changes the snapshot wire layout, advancing it
/// to 20 so transport rejects pre-slide peers before snapshot decode. The
/// faction-sentiment sparse snapshot record advances it to 21.
/// Protected knockback velocity in player movement advances it to 22.
/// Hit records carrying their contact normal advance it to 23.
/// Activation input and the four-part shot identity advance it to 24.
/// The tuning-payload epoch remains independent.
/// Frozen projectile facts and reliable observer cues advance this to 25.
/// The weapon-switch declaration's client tick advances it to 26.
/// Shared enemy overlay rosters and participation-framed Presentation advance it to 28.
/// The protected push-drift layer in player movement state advances it to 29;
/// `WireMovementState::Swim` and the swim re-entry latch share that bump.
/// Removal of the particle component renumbers later component kinds at 30.
/// `WireMovementState::Vault` advances it to 31.
/// Teleporters advance it to 32: the pawn teleport record in player movement
/// state, the replicated teleporter armed state, and the input command's
/// teleport yaw stamp share the bump.
/// Moving weapon switches from Control to Input advances it to 33: removing the
/// switch variants from the middle of the Control enums renumbers the later
/// positional tags (`ClientControlMessage` `JoinSeed` 3 to 2, `Revealed` 4 to 3;
/// `ServerControlMessage` `SessionRoster` 5 to 3). Input's sub-tick resend is a
/// sender-side setting and does not affect wire compatibility.
/// Ghost links advance it to 34: component payloads gained the link-state record
/// and the snapshot envelope the level-scoped ghost-audio record (`SNAPSHOT_VERSION` 22).
/// Projectile traps reserve component discriminant 25 but never replicate, so
/// they need no bump of their own; the ghost-link record takes discriminant 26.
/// A declaration kind separates a timed switch from an immediate active-slot resync at 35.
/// The snapshot envelope's host level tick advances it to 36 (`SNAPSHOT_VERSION` 23).
/// The host level life, on `Relevel` and on the client's `Revealed`, advances it to 37.
/// Player life-state id, elapsed ticks and table revision in player movement state
/// advance it to 38 (`SNAPSHOT_VERSION` 24).
/// Teammate assist advances it to 39 (`SNAPSHOT_VERSION` 25), one bump for the
/// player movement state's `assistable` bool, `assist_held` on
/// `WireMovementInput`, and the local-pawn record's assist pair table and
/// received required ticks.
/// The roster entry's display name and status advance it to 40.
/// The carried loadout on `JoinSeed` and `FinalCharacter` advances it to 41:
/// both shipped messages changed layout.
/// Status presence, a new entity component payload, advances it to 42 (`SNAPSHOT_VERSION` 26).
/// Emissive volumes advance it to 43 (`SNAPSHOT_VERSION` 27): component payloads
/// gained the emissive presentation record (kind 31) and presentation bindings
/// the emissive-volume kind 3.
/// The observer weapon cue's host tick, projectile id and damaged pawns advance
/// it to 44; `SNAPSHOT_VERSION` holds, since cues ride Input.
/// The rays-pass bit on entity records advances it to 45 (`SNAPSHOT_VERSION` 28).
/// The snapshot envelope's per-recipient input-playout record advances it to
/// 46 (`SNAPSHOT_VERSION` 29).
/// The attack-mode selection press on `WireActivationInput`, the host's
/// selection acknowledgement, the carried loadout's per-slot mode and the
/// mode-naming projectile class advance it to 47; `SNAPSHOT_VERSION` holds.
/// NPC carried identities advance it to 48 (`SNAPSHOT_VERSION` 30).
/// The snapshot envelope's friendly-fire overlay record and its ack advance
/// it to 49 (`SNAPSHOT_VERSION` 31).
/// The space an entity takes up, on entity records, advances it to 50
/// (`SNAPSHOT_VERSION` 32).
/// The switch declaration's lower and raise durations advance it to 51;
/// `SNAPSHOT_VERSION` holds, since declarations ride Input.
/// The weapon action on entity records, the mesh-animation payload's rate scale,
/// and the host tick on the activation and switch accepts advance it to 52
/// (`SNAPSHOT_VERSION` 33).
/// The snapshot envelope's sky-control record advances it to 53
/// (`SNAPSHOT_VERSION` 34).
/// The observer weapon cue's weapon, damage type and shot origin, the particle
/// throw command and the emitter state's rate scale advance it to 54
/// (`SNAPSHOT_VERSION` 35).
/// A start's declared strike, a hit declaration's client tick, the quick-melee
/// button on Input, the envelope's quick-melee record, and on entity records the
/// applied weapon mode and the `Strike` and `Charge` weapon actions advance it to 55
/// (`SNAPSHOT_VERSION` 36).
/// Whether the host crossed a seam, on `Relevel`, the trade press on Input, the
/// action prompt on the local-pawn record, and the quick-melee record without a
/// cell charge advance it to 56 (`SNAPSHOT_VERSION` 37).
pub const WIRE_VERSION: u32 = 56;

#[must_use]
pub const fn transport_protocol_id() -> u64 {
    ((PROTOCOL_ID as u64) << 32) | (WIRE_VERSION as u64)
}

#[must_use]
pub const fn protocol_version() -> ProtocolVersion {
    ProtocolVersion {
        app_protocol_id: PROTOCOL_ID,
        wire_version: WIRE_VERSION,
    }
}

/// Gate only immutable build constants. Mutable content belongs to parity and is
/// deliberately never compared here.
pub fn validate_handshake(
    expected: ProtocolVersion,
    received: ProtocolVersion,
) -> Result<(), ClosingCause> {
    if expected == received {
        Ok(())
    } else {
        Err(ClosingCause::Protocol { expected, received })
    }
}

/// Decode failures have no authentic peer value; use an impossible all-zero
/// protocol for the terminal diagnostic.
#[must_use]
pub fn malformed_version(_err: &WireError) -> ProtocolVersion {
    ProtocolVersion {
        app_protocol_id: 0,
        wire_version: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bitcode::{Decode, Encode};

    /// The server Control variants before [`ServerControlMessage::SessionRoster`],
    /// in the current layout (the switch outcomes left Control at wire 33).
    /// Keeping this local mirror lets the test measure bitcode's enum-tag layout
    /// rather than assuming that the appended variant leaves it unchanged.
    #[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
    enum PreRosterServerControlMessage {
        Divergence(DivergenceReason),
        Tuning(Vec<u8>),
        Relevel {
            catalog_id: String,
            level_life: u64,
            through_seam: bool,
        },
    }

    /// Server Control variants before `SpawnPoseHint`, in the current layout.
    #[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
    enum PreSpawnPoseHintServerControlMessage {
        Divergence(DivergenceReason),
        Tuning(Vec<u8>),
        Relevel {
            catalog_id: String,
            level_life: u64,
            through_seam: bool,
        },
        SessionRoster(crate::wire::SessionRosterMessage),
    }

    /// Closing causes before `SessionEnded`.
    #[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
    enum PreSessionEndClosingCause {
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
    }

    #[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
    enum PreSessionEndDivergenceReason {
        Closing(PreSessionEndClosingCause),
        Holding(HoldingCause),
    }

    /// Server Control variants before `FinalCharacter`, in the current layout.
    #[derive(Debug, Clone, PartialEq, Encode, Decode)]
    enum PreSessionEndServerControlMessage {
        Divergence(PreSessionEndDivergenceReason),
        Tuning(Vec<u8>),
        Relevel {
            catalog_id: String,
            level_life: u64,
            through_seam: bool,
        },
        SessionRoster(crate::wire::SessionRosterMessage),
        SpawnPoseHint(crate::wire::SpawnPoseHint),
    }

    /// Client Control variants before `JoinSeed`, in the current layout (the
    /// switch declaration left Control at wire 33). This measures positional
    /// bitcode tags directly, guarding the admission/parity discriminants
    /// against an accidental insertion.
    #[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
    enum PreJoinSeedClientControlMessage {
        Admission {
            protocol: ProtocolVersion,
            mod_id: String,
            mod_version: String,
        },
        Parity(crate::wire::ParityDeclaration),
    }

    /// Client Control variants before `Revealed`, in the current layout.
    #[derive(Debug, Clone, PartialEq, Encode, Decode)]
    enum PreRevealedClientControlMessage {
        Admission {
            protocol: ProtocolVersion,
            mod_id: String,
            mod_version: String,
        },
        Parity(crate::wire::ParityDeclaration),
        JoinSeed {
            slots: std::collections::BTreeMap<String, crate::wire::JoinSeedValue>,
            loadout: Option<crate::wire::CarriedLoadoutWire>,
        },
    }

    /// Client Control variants before `RequestFinalCharacter`, in the current
    /// layout.
    #[derive(Debug, Clone, PartialEq, Encode, Decode)]
    enum PreFinalRequestClientControlMessage {
        Admission {
            protocol: ProtocolVersion,
            mod_id: String,
            mod_version: String,
        },
        Parity(crate::wire::ParityDeclaration),
        JoinSeed {
            slots: std::collections::BTreeMap<String, crate::wire::JoinSeedValue>,
            loadout: Option<crate::wire::CarriedLoadoutWire>,
        },
        Revealed(Option<crate::wire::RevealedLevel>),
        PasswordProof {
            proof: [u8; 32],
        },
    }

    /// Server Control variants before `CharacterLoadout`, in the current
    /// layout.
    #[derive(Debug, Clone, PartialEq, Encode, Decode)]
    enum PreLoadoutServerControlMessage {
        Divergence(DivergenceReason),
        Tuning(Vec<u8>),
        Relevel {
            catalog_id: String,
            level_life: u64,
            through_seam: bool,
        },
        SessionRoster(crate::wire::SessionRosterMessage),
        SpawnPoseHint(crate::wire::SpawnPoseHint),
        FinalCharacter {
            slots: std::collections::BTreeMap<String, crate::wire::JoinSeedValue>,
            loadout: Option<crate::wire::CarriedLoadoutWire>,
        },
        PasswordChallenge {
            nonce: [u8; 32],
        },
    }

    /// The two messages as shipped at wire 40, before their loadout.
    #[derive(Debug, Clone, PartialEq, Encode, Decode)]
    enum PreLoadoutFieldClientControlMessage {
        Admission {
            protocol: ProtocolVersion,
            mod_id: String,
            mod_version: String,
        },
        Parity(crate::wire::ParityDeclaration),
        JoinSeed {
            slots: std::collections::BTreeMap<String, crate::wire::JoinSeedValue>,
        },
    }

    /// Historical holding causes before the two revealed causes were appended.
    #[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
    enum PreRevealedHoldingCause {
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
    }

    #[test]
    fn validate_handshake_accepts_only_matching_protocol_constants() {
        let version = protocol_version();
        assert_eq!(validate_handshake(version, version), Ok(()));
    }

    // A hit declaration's contacts carry their normals; a peer that sends the
    // prior record layout is refused before any bitcode decode.
    #[test]
    fn hit_record_normals_refuse_the_previous_wire_version() {
        const PRE_CONTACT_NORMAL_WIRE_VERSION: u32 = 22;
        const {
            assert!(
                WIRE_VERSION > PRE_CONTACT_NORMAL_WIRE_VERSION,
                "hit records gained `normal`"
            );
        };
        assert_ne!(
            transport_protocol_id(),
            ((PROTOCOL_ID as u64) << 32) | u64::from(PRE_CONTACT_NORMAL_WIRE_VERSION),
        );
    }

    #[test]
    fn knockback_snapshot_layout_refuses_previous_wire_version() {
        const PRE_KNOCKBACK_WIRE_VERSION: u32 = 21;
        const {
            assert!(
                PROTOCOL_ID >= 0x_5052_4C42,
                "player-addressed presentation commands require application protocol PRLB (protocol 11) or later"
            );
        };
        const {
            assert!(
                WIRE_VERSION > PRE_KNOCKBACK_WIRE_VERSION,
                "protected knockback velocity changes the snapshot layout"
            );
        };
        assert_ne!(
            transport_protocol_id(),
            ((PROTOCOL_ID as u64) << 32) | u64::from(PRE_KNOCKBACK_WIRE_VERSION),
            "gate 1 rejects the prior snapshot layout before app decode"
        );
        let previous = ProtocolVersion {
            app_protocol_id: PROTOCOL_ID,
            wire_version: PRE_KNOCKBACK_WIRE_VERSION,
        };
        assert!(matches!(
            validate_handshake(protocol_version(), previous),
            Err(ClosingCause::Protocol { .. })
        ));
    }

    #[test]
    fn session_roster_append_preserves_shipped_control_encodings() {
        use crate::wire::ServerControlMessage;

        let divergence = DivergenceReason::Closing(ClosingCause::Protocol {
            expected: ProtocolVersion {
                app_protocol_id: 0x5052_4c35,
                wire_version: 15,
            },
            received: ProtocolVersion {
                app_protocol_id: 0x5052_4c34,
                wire_version: 14,
            },
        });
        let cases = [
            (
                PreRosterServerControlMessage::Divergence(divergence.clone()),
                ServerControlMessage::Divergence(divergence),
            ),
            (
                PreRosterServerControlMessage::Tuning(vec![0, 1, 2, 3]),
                ServerControlMessage::Tuning(vec![0, 1, 2, 3]),
            ),
            (
                PreRosterServerControlMessage::Relevel {
                    catalog_id: "campaign-test".to_owned(),
                    level_life: 3,
                    through_seam: false,
                },
                ServerControlMessage::Relevel {
                    catalog_id: "campaign-test".to_owned(),
                    level_life: 3,
                    through_seam: false,
                },
            ),
        ];

        for (before, after) in cases {
            assert_eq!(
                bitcode::encode(&before),
                crate::wire::encode(&after),
                "appending SessionRoster changed a shipped control encoding; bump WIRE_VERSION"
            );
        }
    }

    #[test]
    fn spawn_pose_hint_append_preserves_shipped_control_encodings() {
        use crate::wire::{RosterEntry, ServerControlMessage, SessionId, SessionRosterMessage};

        let holding = DivergenceReason::Holding(HoldingCause::ClientNotRevealed {
            identity: "campaign-test".to_owned(),
        });
        let roster = SessionRosterMessage {
            session_id: SessionId([0x31; 16]),
            your_seat: Some(2),
            open_seats: 5,
            entries: vec![RosterEntry {
                seat: 2,
                connected: true,
                name: String::new(),
                status: 0,
            }],
        };
        let cases = [
            (
                PreSpawnPoseHintServerControlMessage::Divergence(holding.clone()),
                ServerControlMessage::Divergence(holding),
            ),
            (
                PreSpawnPoseHintServerControlMessage::Tuning(vec![4, 5, 6]),
                ServerControlMessage::Tuning(vec![4, 5, 6]),
            ),
            (
                PreSpawnPoseHintServerControlMessage::Relevel {
                    catalog_id: "campaign-test".to_owned(),
                    level_life: 9,
                    through_seam: false,
                },
                ServerControlMessage::Relevel {
                    catalog_id: "campaign-test".to_owned(),
                    level_life: 9,
                    through_seam: false,
                },
            ),
            (
                PreSpawnPoseHintServerControlMessage::SessionRoster(roster.clone()),
                ServerControlMessage::SessionRoster(roster),
            ),
        ];

        for (before, after) in cases {
            assert_eq!(
                bitcode::encode(&before),
                crate::wire::encode(&after),
                "appending SpawnPoseHint changed a shipped control encoding; bump WIRE_VERSION"
            );
        }
    }

    // A previous-build peer cannot decode the spawn-pose hint, so gate 1 must
    // refuse it before any decode.
    #[test]
    fn spawn_pose_hint_refuses_the_previous_protocol_id() {
        const PRE_HINT_PROTOCOL_ID: u32 = 0x_5052_4C43; // "PRLC"
        const {
            assert!(
                PROTOCOL_ID > PRE_HINT_PROTOCOL_ID,
                "the spawn-pose hint advances the application protocol"
            );
        };
        let previous = ProtocolVersion {
            app_protocol_id: PRE_HINT_PROTOCOL_ID,
            wire_version: WIRE_VERSION,
        };
        assert!(matches!(
            validate_handshake(protocol_version(), previous),
            Err(ClosingCause::Protocol { .. })
        ));
        assert_ne!(
            transport_protocol_id(),
            ((PRE_HINT_PROTOCOL_ID as u64) << 32) | u64::from(WIRE_VERSION),
            "gate 1 refuses a peer that predates the spawn-pose hint"
        );
    }

    #[test]
    fn session_end_append_preserves_shipped_control_encodings() {
        use crate::wire::{ServerControlMessage, SpawnPoseHint};

        let protocol = |app_protocol_id| ProtocolVersion {
            app_protocol_id,
            wire_version: WIRE_VERSION,
        };
        let hint = SpawnPoseHint {
            level_identity: "campaign-test".to_owned(),
            level_life: Some(3),
            eye: [1.0, 2.0, 3.0],
            yaw: 0.5,
            pitch: -0.25,
        };
        let cases = [
            (
                PreSessionEndServerControlMessage::Divergence(
                    PreSessionEndDivergenceReason::Closing(PreSessionEndClosingCause::Protocol {
                        expected: protocol(PROTOCOL_ID),
                        received: protocol(0x_5052_4C44),
                    }),
                ),
                ServerControlMessage::Divergence(DivergenceReason::Closing(
                    ClosingCause::Protocol {
                        expected: protocol(PROTOCOL_ID),
                        received: protocol(0x_5052_4C44),
                    },
                )),
            ),
            (
                PreSessionEndServerControlMessage::Divergence(
                    PreSessionEndDivergenceReason::Closing(PreSessionEndClosingCause::ModId {
                        expected: "host".to_owned(),
                        received: "client".to_owned(),
                        expected_version: "1".to_owned(),
                        received_version: "2".to_owned(),
                    }),
                ),
                ServerControlMessage::Divergence(DivergenceReason::Closing(ClosingCause::ModId {
                    expected: "host".to_owned(),
                    received: "client".to_owned(),
                    expected_version: "1".to_owned(),
                    received_version: "2".to_owned(),
                })),
            ),
            (
                PreSessionEndServerControlMessage::Divergence(
                    PreSessionEndDivergenceReason::Holding(HoldingCause::HostLevelAbsent),
                ),
                ServerControlMessage::Divergence(DivergenceReason::Holding(
                    HoldingCause::HostLevelAbsent,
                )),
            ),
            (
                PreSessionEndServerControlMessage::Tuning(vec![1, 2]),
                ServerControlMessage::Tuning(vec![1, 2]),
            ),
            (
                PreSessionEndServerControlMessage::SpawnPoseHint(hint.clone()),
                ServerControlMessage::SpawnPoseHint(hint),
            ),
        ];
        for (before, after) in cases {
            assert_eq!(
                bitcode::encode(&before),
                crate::wire::encode(&after),
                "appending SessionEnded or FinalCharacter changed a shipped control encoding; bump WIRE_VERSION"
            );
        }
    }

    // A previous-build peer cannot decode `SessionEnded` or `FinalCharacter`,
    // so both gates must refuse it before any decode.
    #[test]
    fn session_end_refuses_the_previous_protocol_id() {
        const PRE_SESSION_END_PROTOCOL_ID: u32 = 0x_5052_4C44; // "PRLD"
        const {
            assert!(
                PROTOCOL_ID > PRE_SESSION_END_PROTOCOL_ID,
                "the session-ended cause advances the application protocol"
            );
        };
        let previous = ProtocolVersion {
            app_protocol_id: PRE_SESSION_END_PROTOCOL_ID,
            wire_version: WIRE_VERSION,
        };
        assert!(matches!(
            validate_handshake(protocol_version(), previous),
            Err(ClosingCause::Protocol { .. })
        ));
        assert_ne!(
            transport_protocol_id(),
            ((PRE_SESSION_END_PROTOCOL_ID as u64) << 32) | u64::from(WIRE_VERSION),
            "gate 1 refuses a peer that predates the session-ended cause"
        );
    }

    #[test]
    fn join_seed_append_preserves_shipped_client_control_encodings() {
        use crate::wire::{ClientControlMessage, ParityDeclaration};

        let protocol = ProtocolVersion {
            app_protocol_id: 0x5052_4c36,
            wire_version: 17,
        };
        let parity = ParityDeclaration {
            mod_digest: [0x17; 32],
            level: Some(("campaign-test".to_owned(), [0x18; 32])),
        };
        let cases = [
            (
                PreJoinSeedClientControlMessage::Admission {
                    protocol,
                    mod_id: "postretro.test".to_owned(),
                    mod_version: "1.0.0".to_owned(),
                },
                ClientControlMessage::Admission {
                    protocol,
                    mod_id: "postretro.test".to_owned(),
                    mod_version: "1.0.0".to_owned(),
                },
            ),
            (
                PreJoinSeedClientControlMessage::Parity(parity.clone()),
                ClientControlMessage::Parity(parity),
            ),
        ];

        for (before, after) in cases {
            assert_eq!(
                bitcode::encode(&before),
                crate::wire::encode(&after),
                "appending JoinSeed changed a shipped client control encoding; bump WIRE_VERSION"
            );
        }
    }

    #[test]
    fn revealed_append_preserves_shipped_client_control_encodings() {
        use crate::wire::{ClientControlMessage, JoinSeedValue, ParityDeclaration};
        use std::collections::BTreeMap;

        let protocol = ProtocolVersion {
            app_protocol_id: 0x5052_4c39,
            wire_version: 25,
        };
        let parity = ParityDeclaration {
            mod_digest: [0x25; 32],
            level: Some(("campaign-test".to_owned(), [0x26; 32])),
        };
        let slots = BTreeMap::from([("kplayer0000000001".to_owned(), JoinSeedValue::Number(3.0))]);
        let cases = [
            (
                PreRevealedClientControlMessage::Admission {
                    protocol,
                    mod_id: "postretro.test".to_owned(),
                    mod_version: "1.0.0".to_owned(),
                },
                ClientControlMessage::Admission {
                    protocol,
                    mod_id: "postretro.test".to_owned(),
                    mod_version: "1.0.0".to_owned(),
                },
            ),
            (
                PreRevealedClientControlMessage::Parity(parity.clone()),
                ClientControlMessage::Parity(parity),
            ),
            (
                PreRevealedClientControlMessage::JoinSeed {
                    slots: slots.clone(),
                    loadout: None,
                },
                ClientControlMessage::JoinSeed {
                    slots,
                    loadout: None,
                },
            ),
        ];

        for (before, after) in cases {
            assert_eq!(
                bitcode::encode(&before),
                crate::wire::encode(&after),
                "appending Revealed changed a shipped client control encoding; bump WIRE_VERSION"
            );
        }
    }

    #[test]
    fn revealed_causes_append_preserves_shipped_holding_cause_encodings() {
        let cases = [
            (
                PreRevealedHoldingCause::ModDigest {
                    expected: [1; 32],
                    received: [2; 32],
                },
                HoldingCause::ModDigest {
                    expected: [1; 32],
                    received: [2; 32],
                },
            ),
            (
                PreRevealedHoldingCause::HostLevelAbsent,
                HoldingCause::HostLevelAbsent,
            ),
            (
                PreRevealedHoldingCause::LevelAbsent {
                    expected_identity: "e1m1".to_owned(),
                },
                HoldingCause::LevelAbsent {
                    expected_identity: "e1m1".to_owned(),
                },
            ),
            (
                PreRevealedHoldingCause::LevelIdentity {
                    expected: "e1m1".to_owned(),
                    received: "e1m2".to_owned(),
                },
                HoldingCause::LevelIdentity {
                    expected: "e1m1".to_owned(),
                    received: "e1m2".to_owned(),
                },
            ),
            (
                PreRevealedHoldingCause::LevelDigest {
                    identity: "e1m1".to_owned(),
                    expected: [3; 32],
                    received: [4; 32],
                },
                HoldingCause::LevelDigest {
                    identity: "e1m1".to_owned(),
                    expected: [3; 32],
                    received: [4; 32],
                },
            ),
        ];

        for (before, after) in cases {
            assert_eq!(
                bitcode::encode(&before),
                crate::wire::encode(&after),
                "appending revealed holding causes changed a shipped encoding; bump WIRE_VERSION"
            );
        }
    }

    // A previous-build peer cannot represent the revealed declaration or the
    // revealed holding causes, so gate 1 must refuse it before any decode.
    #[test]
    fn revealed_vocabulary_refuses_previous_protocol_id() {
        const PRE_REVEALED_PROTOCOL_ID: u32 = 0x_5052_4C39; // "PRL9"
        const {
            assert!(
                PROTOCOL_ID != PRE_REVEALED_PROTOCOL_ID,
                "the revealed vocabulary bumps the application protocol"
            );
        };
        assert_ne!(
            transport_protocol_id(),
            ((PRE_REVEALED_PROTOCOL_ID as u64) << 32) | u64::from(WIRE_VERSION),
            "gate 1 refuses a peer that predates the revealed vocabulary"
        );
        let previous = ProtocolVersion {
            app_protocol_id: PRE_REVEALED_PROTOCOL_ID,
            wire_version: WIRE_VERSION,
        };
        assert!(matches!(
            validate_handshake(protocol_version(), previous),
            Err(ClosingCause::Protocol { .. })
        ));
    }

    // A previous-build peer cannot decode a presentation command, so gate 1
    // must refuse it before any decode.
    #[test]
    fn presentation_commands_refuse_the_previous_protocol_id() {
        const PRE_COMMAND_PROTOCOL_ID: u32 = 0x_5052_4C41; // "PRLA"
        const {
            assert!(
                PROTOCOL_ID > PRE_COMMAND_PROTOCOL_ID,
                "player-addressed presentation advances the application protocol"
            );
        };
        let previous = ProtocolVersion {
            app_protocol_id: PRE_COMMAND_PROTOCOL_ID,
            wire_version: WIRE_VERSION,
        };
        assert!(matches!(
            validate_handshake(protocol_version(), previous),
            Err(ClosingCause::Protocol { .. })
        ));
        assert_ne!(
            transport_protocol_id(),
            ((PRE_COMMAND_PROTOCOL_ID as u64) << 32) | u64::from(WIRE_VERSION),
            "gate 1 refuses a peer that predates presentation commands"
        );
    }

    #[test]
    fn roster_entry_fields_stay_claim_free() {
        let entry = crate::wire::RosterEntry {
            seat: 4,
            connected: true,
            name: String::new(),
            status: crate::wire::roster_status::IN_PLAY,
        };

        // Exhaustive destructuring is the privacy drift guard for AC-ROSTER-2.
        // Any future field must be explicitly classified before it can cross
        // the roster boundary. The display name is shown to every peer by
        // design; the claim's player id, the rejoin key, never crosses.
        let crate::wire::RosterEntry {
            seat,
            connected,
            name,
            status,
        } = entry;
        let _host_minted_or_observed = (seat, connected, status);
        let _displayed_to_every_peer = name;
    }

    #[test]
    fn final_character_request_append_preserves_shipped_client_control_encodings() {
        use crate::wire::{ClientControlMessage, ParityDeclaration, RevealedLevel};

        let protocol = protocol_version();
        let parity = ParityDeclaration {
            mod_digest: [0x40; 32],
            level: Some(("campaign-test".to_owned(), [0x41; 32])),
        };
        let cases = [
            (
                PreFinalRequestClientControlMessage::Admission {
                    protocol,
                    mod_id: "postretro.test".to_owned(),
                    mod_version: "1.0.0".to_owned(),
                },
                ClientControlMessage::Admission {
                    protocol,
                    mod_id: "postretro.test".to_owned(),
                    mod_version: "1.0.0".to_owned(),
                },
            ),
            (
                PreFinalRequestClientControlMessage::Parity(parity.clone()),
                ClientControlMessage::Parity(parity),
            ),
            (
                PreFinalRequestClientControlMessage::JoinSeed {
                    slots: Default::default(),
                    loadout: Some(crate::wire::CarriedLoadoutWire::default()),
                },
                ClientControlMessage::JoinSeed {
                    slots: Default::default(),
                    loadout: Some(crate::wire::CarriedLoadoutWire::default()),
                },
            ),
            (
                PreFinalRequestClientControlMessage::Revealed(Some(RevealedLevel::new(
                    "campaign-test",
                    Some(2),
                ))),
                ClientControlMessage::Revealed(Some(RevealedLevel::new("campaign-test", Some(2)))),
            ),
            (
                PreFinalRequestClientControlMessage::PasswordProof { proof: [5; 32] },
                ClientControlMessage::PasswordProof { proof: [5; 32] },
            ),
        ];
        for (before, after) in cases {
            assert_eq!(
                bitcode::encode(&before),
                crate::wire::encode(&after),
                "appending RequestFinalCharacter changed a shipped client control encoding; bump WIRE_VERSION"
            );
        }
    }

    #[test]
    fn character_loadout_append_preserves_shipped_server_control_encodings() {
        use crate::wire::{CarriedLoadoutWire, ServerControlMessage};

        let loadout = CarriedLoadoutWire {
            health_centi: Some(5_000),
            wieldables: vec![Some("shotgun".to_owned())],
            magazines: vec![Some(2)],
            ..CarriedLoadoutWire::default()
        };
        let cases = [
            (
                PreLoadoutServerControlMessage::Tuning(vec![4]),
                ServerControlMessage::Tuning(vec![4]),
            ),
            (
                PreLoadoutServerControlMessage::FinalCharacter {
                    slots: Default::default(),
                    loadout: Some(loadout.clone()),
                },
                ServerControlMessage::FinalCharacter {
                    slots: Default::default(),
                    loadout: Some(loadout),
                },
            ),
            (
                PreLoadoutServerControlMessage::PasswordChallenge { nonce: [6; 32] },
                ServerControlMessage::PasswordChallenge { nonce: [6; 32] },
            ),
        ];
        for (before, after) in cases {
            assert_eq!(
                bitcode::encode(&before),
                crate::wire::encode(&after),
                "appending CharacterLoadout changed a shipped server control encoding; bump WIRE_VERSION"
            );
        }
    }

    // A wire-40 / PRLF peer sends `JoinSeed` and expects `FinalCharacter`
    // without a loadout, and knows neither appended message: both gates
    // refuse it, and its shipped join seed no longer decodes as the current
    // one.
    #[test]
    fn carried_loadout_refuses_wire_40_and_prlf_peers() {
        const PRE_LOADOUT_WIRE_VERSION: u32 = 40;
        const PRE_LOADOUT_PROTOCOL_ID: u32 = 0x_5052_4C46; // "PRLF"
        const {
            assert!(WIRE_VERSION > PRE_LOADOUT_WIRE_VERSION);
            assert!(PROTOCOL_ID > PRE_LOADOUT_PROTOCOL_ID);
        };
        for (app_protocol_id, wire_version) in [
            (PROTOCOL_ID, PRE_LOADOUT_WIRE_VERSION),
            (PRE_LOADOUT_PROTOCOL_ID, WIRE_VERSION),
            (PRE_LOADOUT_PROTOCOL_ID, PRE_LOADOUT_WIRE_VERSION),
        ] {
            let old_peer = ProtocolVersion {
                app_protocol_id,
                wire_version,
            };
            assert!(matches!(
                validate_handshake(protocol_version(), old_peer),
                Err(ClosingCause::Protocol { .. })
            ));
            assert_ne!(
                transport_protocol_id(),
                (u64::from(app_protocol_id) << 32) | u64::from(wire_version),
                "gate 1 refuses the loadout-free layout before decode"
            );
        }
        let shipped = bitcode::encode(&PreLoadoutFieldClientControlMessage::JoinSeed {
            slots: std::collections::BTreeMap::from([(
                "kplayer0000000001".to_owned(),
                crate::wire::JoinSeedValue::Number(3.0),
            )]),
        });
        assert_ne!(
            crate::wire::decode::<crate::wire::ClientControlMessage>(&shipped).ok(),
            Some(crate::wire::ClientControlMessage::JoinSeed {
                slots: std::collections::BTreeMap::from([(
                    "kplayer0000000001".to_owned(),
                    crate::wire::JoinSeedValue::Number(3.0),
                )]),
                loadout: None,
            }),
            "a wire-40 join seed does not read as the current one"
        );
    }
}

#[cfg(test)]
mod activation_epoch_tests {
    use super::*;
    use bitcode::{Decode, Encode};

    #[derive(Clone, Encode, Decode)]
    enum PreCueServerMessage {
        TimeSync(crate::timesync::TimeSyncEcho),
        ShotVerdicts(crate::wire::ShotVerdictsMessage),
        ActivationOutcomes(Vec<crate::wire::ActivationOutcome>),
    }

    #[test]
    fn observer_cue_append_preserves_shipped_server_message_tags() {
        use crate::wire::{ServerMessage, ShotVerdictsMessage};
        let echo = crate::timesync::TimeSyncEcho {
            sample_id: 7,
            client_send_tick: 8,
            client_send_time_us: 9,
            server_tick: 10,
            server_echo_time_us: 11,
        };
        let verdicts = ShotVerdictsMessage {
            verdicts: Vec::new(),
        };
        let cases = [
            (
                PreCueServerMessage::TimeSync(echo),
                ServerMessage::TimeSync(echo),
            ),
            (
                PreCueServerMessage::ShotVerdicts(verdicts.clone()),
                ServerMessage::ShotVerdicts(verdicts),
            ),
            (
                PreCueServerMessage::ActivationOutcomes(Vec::new()),
                ServerMessage::ActivationOutcomes(Vec::new()),
            ),
        ];
        for (historical, current) in cases {
            assert_eq!(
                crate::wire::encode(&historical),
                crate::wire::encode(&current),
                "append must preserve existing field/tag order"
            );
        }
    }

    #[test]
    fn observer_cues_and_projectile_facts_refuse_previous_epochs() {
        for received in [
            ProtocolVersion {
                app_protocol_id: PROTOCOL_ID,
                wire_version: 24,
            },
            ProtocolVersion {
                app_protocol_id: 0x5052_4c38,
                wire_version: WIRE_VERSION,
            },
        ] {
            assert!(matches!(
                validate_handshake(protocol_version(), received),
                Err(ClosingCause::Protocol { .. })
            ));
        }
    }

    #[test]
    fn activation_records_and_outcomes_reject_previous_layout_and_vocabulary() {
        const {
            assert!(WIRE_VERSION >= 26);
            assert!(PROTOCOL_ID >= 0x5052_4c42);
        }
        for received in [
            ProtocolVersion {
                app_protocol_id: PROTOCOL_ID,
                wire_version: 23,
            },
            ProtocolVersion {
                app_protocol_id: 0x5052_4c37,
                wire_version: WIRE_VERSION,
            },
        ] {
            assert!(matches!(
                validate_handshake(protocol_version(), received),
                Err(ClosingCause::Protocol { .. })
            ));
        }
    }
}

#[cfg(test)]
mod switch_tick_epoch_tests {
    use super::*;
    use bitcode::{Decode, Encode};

    #[test]
    fn shared_overlay_roster_refuses_wire_27_without_changing_snapshot_layout() {
        const {
            assert!(WIRE_VERSION >= 28);
            assert!(PROTOCOL_ID >= 0x5052_4c42);
        }
        let previous = ProtocolVersion {
            app_protocol_id: PROTOCOL_ID,
            wire_version: 27,
        };
        assert!(matches!(
            validate_handshake(protocol_version(), previous),
            Err(ClosingCause::Protocol { .. })
        ));
        assert_ne!(transport_protocol_id(), ((PROTOCOL_ID as u64) << 32) | 27);
    }

    #[test]
    fn push_drift_layer_refuses_wire_28_peers() {
        const { assert!(WIRE_VERSION > 28) };
        let previous = ProtocolVersion {
            app_protocol_id: PROTOCOL_ID,
            wire_version: 28,
        };
        assert!(matches!(
            validate_handshake(protocol_version(), previous),
            Err(ClosingCause::Protocol { .. })
        ));
        assert_ne!(transport_protocol_id(), ((PROTOCOL_ID as u64) << 32) | 28);
    }

    #[test]
    fn particle_component_renumbering_refuses_wire_29_peers() {
        const { assert!(WIRE_VERSION > 29) };
        let previous = ProtocolVersion {
            app_protocol_id: PROTOCOL_ID,
            wire_version: 29,
        };
        assert!(matches!(
            validate_handshake(protocol_version(), previous),
            Err(ClosingCause::Protocol { .. })
        ));
        assert_ne!(transport_protocol_id(), ((PROTOCOL_ID as u64) << 32) | 29);
    }

    // A pre-vault peer cannot decode `WireMovementState::Vault`, so gate 1
    // refuses it before any snapshot decode.
    #[test]
    fn vault_movement_state_refuses_wire_30_peers() {
        const { assert!(WIRE_VERSION > 30) };
        let previous = ProtocolVersion {
            app_protocol_id: PROTOCOL_ID,
            wire_version: 30,
        };
        assert!(matches!(
            validate_handshake(protocol_version(), previous),
            Err(ClosingCause::Protocol { .. })
        ));
        assert_ne!(transport_protocol_id(), ((PROTOCOL_ID as u64) << 32) | 30);
    }

    // A pre-teleporter peer cannot decode the pawn teleport record, teleporter
    // arming, or the input yaw stamp, so gate 1 refuses it before any decode.
    #[test]
    fn teleport_record_refuses_wire_31_peers() {
        const {
            assert!(WIRE_VERSION >= 32);
            assert!(crate::wire::SNAPSHOT_VERSION >= 21);
        }
        let previous = ProtocolVersion {
            app_protocol_id: PROTOCOL_ID,
            wire_version: 31,
        };
        assert!(matches!(
            validate_handshake(protocol_version(), previous),
            Err(ClosingCause::Protocol { .. })
        ));
        assert_ne!(transport_protocol_id(), ((PROTOCOL_ID as u64) << 32) | 31);
    }

    // A wire-33 peer cannot decode the ghost-link record riding entity
    // records, so both gates refuse it across the bump; the vocabulary did not
    // change, so the application protocol stayed at that bump's PRLC.
    #[test]
    fn ghost_link_record_refuses_wire_33_peers_and_admits_current_wire() {
        const PRE_GHOST_WIRE_VERSION: u32 = 33;
        const {
            assert!(WIRE_VERSION >= 34);
            assert!(crate::wire::SNAPSHOT_VERSION >= 22);
        }
        const {
            assert!(
                PROTOCOL_ID >= 0x_5052_4C43,
                "no vocabulary change at this bump: PRLC or later"
            );
        };
        let peer = |wire_version| ProtocolVersion {
            app_protocol_id: PROTOCOL_ID,
            wire_version,
        };
        assert_eq!(
            validate_handshake(protocol_version(), peer(WIRE_VERSION)),
            Ok(())
        );
        assert!(matches!(
            validate_handshake(protocol_version(), peer(PRE_GHOST_WIRE_VERSION)),
            Err(ClosingCause::Protocol { .. })
        ));
        // A wire-33 host refuses this peer just the same.
        assert!(matches!(
            validate_handshake(peer(PRE_GHOST_WIRE_VERSION), protocol_version()),
            Err(ClosingCause::Protocol { .. })
        ));
        assert_ne!(
            transport_protocol_id(),
            ((PROTOCOL_ID as u64) << 32) | u64::from(PRE_GHOST_WIRE_VERSION),
            "gate 1 refuses the pre-ghost layout before any decode"
        );
    }

    // A wire-34 declaration lacks the kind that distinguishes immediate resyncs
    // from switches with authored lower/raise timing.
    #[test]
    fn switch_kind_refuses_wire_34_peers_and_admits_current_wire() {
        const PRE_KIND_WIRE_VERSION: u32 = 34;
        const {
            assert!(WIRE_VERSION >= 35);
        }
        const { assert!(PROTOCOL_ID >= 0x_5052_4C43) };
        let old_peer = ProtocolVersion {
            app_protocol_id: PROTOCOL_ID,
            wire_version: PRE_KIND_WIRE_VERSION,
        };
        assert_eq!(
            validate_handshake(protocol_version(), protocol_version()),
            Ok(())
        );
        assert!(matches!(
            validate_handshake(protocol_version(), old_peer),
            Err(ClosingCause::Protocol { .. })
        ));
        assert!(matches!(
            validate_handshake(old_peer, protocol_version()),
            Err(ClosingCause::Protocol { .. })
        ));
        assert_ne!(
            transport_protocol_id(),
            ((PROTOCOL_ID as u64) << 32) | u64::from(PRE_KIND_WIRE_VERSION),
            "gate 1 refuses the declaration layout before decode"
        );
    }

    // A wire-35 snapshot envelope lacks the host level tick, so a client
    // cannot land `levelLoad` tails on the host's fixed ticks: both gates
    // refuse it across the bump, and the application protocol stayed at that
    // bump's PRLC.
    #[test]
    fn level_tick_refuses_wire_35_peers_and_admits_current_wire() {
        const PRE_LEVEL_TICK_WIRE_VERSION: u32 = 35;
        const {
            assert!(
                WIRE_VERSION > PRE_LEVEL_TICK_WIRE_VERSION,
                "the snapshot envelope gained the host level tick"
            );
        };
        const { assert!(crate::wire::SNAPSHOT_VERSION >= 23) };
        const {
            assert!(
                PROTOCOL_ID >= 0x_5052_4C43,
                "no vocabulary change at this bump: PRLC or later"
            );
        };
        let old_peer = ProtocolVersion {
            app_protocol_id: PROTOCOL_ID,
            wire_version: PRE_LEVEL_TICK_WIRE_VERSION,
        };
        assert_eq!(
            validate_handshake(protocol_version(), protocol_version()),
            Ok(())
        );
        assert!(matches!(
            validate_handshake(protocol_version(), old_peer),
            Err(ClosingCause::Protocol { .. })
        ));
        assert!(matches!(
            validate_handshake(old_peer, protocol_version()),
            Err(ClosingCause::Protocol { .. })
        ));
        assert_ne!(
            transport_protocol_id(),
            ((PROTOCOL_ID as u64) << 32) | u64::from(PRE_LEVEL_TICK_WIRE_VERSION),
            "gate 1 refuses the pre-level-tick envelope before decode"
        );
    }

    // A wire-36 `Relevel` and `Revealed` carry no host level life, so a client
    // cannot tell a host restart of its active map from a duplicate, and a
    // reveal of the previous install would promote into the restart. Both
    // gates refuse it; the snapshot layout and the vocabulary are unchanged.
    #[test]
    fn relevel_level_life_refuses_wire_36_peers_and_admits_current_wire() {
        const PRE_LEVEL_LIFE_WIRE_VERSION: u32 = 36;
        const {
            assert!(WIRE_VERSION > PRE_LEVEL_LIFE_WIRE_VERSION);
            assert!(crate::wire::SNAPSHOT_VERSION >= 23);
        }
        const {
            assert!(
                PROTOCOL_ID >= 0x_5052_4C43,
                "no vocabulary change at this bump: PRLC or later"
            );
        };
        let old_peer = ProtocolVersion {
            app_protocol_id: PROTOCOL_ID,
            wire_version: PRE_LEVEL_LIFE_WIRE_VERSION,
        };
        assert_eq!(
            validate_handshake(protocol_version(), protocol_version()),
            Ok(())
        );
        assert!(matches!(
            validate_handshake(protocol_version(), old_peer),
            Err(ClosingCause::Protocol { .. })
        ));
        assert!(matches!(
            validate_handshake(old_peer, protocol_version()),
            Err(ClosingCause::Protocol { .. })
        ));
        assert_ne!(
            transport_protocol_id(),
            ((PROTOCOL_ID as u64) << 32) | u64::from(PRE_LEVEL_LIFE_WIRE_VERSION),
            "gate 1 refuses the pre-level-life Relevel before decode"
        );
    }

    // A wire-37 player movement record lacks the life-state id, elapsed ticks
    // and table revision, so a client could neither gate prediction nor present
    // a teammate's life state: both gates refuse it; the vocabulary is unchanged.
    #[test]
    fn life_state_refuses_wire_37_peers_and_admits_current_wire() {
        const PRE_LIFE_STATE_WIRE_VERSION: u32 = 37;
        const {
            assert!(WIRE_VERSION > PRE_LIFE_STATE_WIRE_VERSION);
            assert!(crate::wire::SNAPSHOT_VERSION >= 24);
        }
        const {
            assert!(
                PROTOCOL_ID >= 0x_5052_4C43,
                "no vocabulary change at this bump: PRLC or later"
            );
        };
        let old_peer = ProtocolVersion {
            app_protocol_id: PROTOCOL_ID,
            wire_version: PRE_LIFE_STATE_WIRE_VERSION,
        };
        assert_eq!(
            validate_handshake(protocol_version(), protocol_version()),
            Ok(())
        );
        assert!(matches!(
            validate_handshake(protocol_version(), old_peer),
            Err(ClosingCause::Protocol { .. })
        ));
        assert!(matches!(
            validate_handshake(old_peer, protocol_version()),
            Err(ClosingCause::Protocol { .. })
        ));
        assert_ne!(
            transport_protocol_id(),
            ((PROTOCOL_ID as u64) << 32) | u64::from(PRE_LIFE_STATE_WIRE_VERSION),
            "gate 1 refuses the pre-life-state movement record before decode"
        );
    }

    // A wire-38 peer lacks the movement state's `assistable` bool, the input's
    // `assist_held` and the local-pawn record's assist facts; both gates refuse
    // it under the one bump; the vocabulary is unchanged.
    #[test]
    fn assist_refuses_wire_38_peers_and_admits_wire_39() {
        const PRE_ASSIST_WIRE_VERSION: u32 = 38;
        const { assert!(WIRE_VERSION > PRE_ASSIST_WIRE_VERSION) };
        const { assert!(crate::wire::SNAPSHOT_VERSION >= 25) };
        const {
            assert!(
                PROTOCOL_ID >= 0x_5052_4C43,
                "no vocabulary change at this bump: PRLC or later"
            );
        };
        let old_peer = ProtocolVersion {
            app_protocol_id: PROTOCOL_ID,
            wire_version: PRE_ASSIST_WIRE_VERSION,
        };
        assert_eq!(
            validate_handshake(protocol_version(), protocol_version()),
            Ok(())
        );
        assert!(matches!(
            validate_handshake(protocol_version(), old_peer),
            Err(ClosingCause::Protocol { .. })
        ));
        assert!(matches!(
            validate_handshake(old_peer, protocol_version()),
            Err(ClosingCause::Protocol { .. })
        ));
        assert_ne!(
            transport_protocol_id(),
            ((PROTOCOL_ID as u64) << 32) | u64::from(PRE_ASSIST_WIRE_VERSION),
            "gate 1 refuses the pre-assist movement record before decode"
        );
    }

    // A wire-42 peer knows no emissive presentation record (component kind 31)
    // and no emissive binding kind 3, so it would refuse every snapshot naming
    // one: both gates refuse it under the one bump; the vocabulary is unchanged.
    #[test]
    fn emissive_volumes_refuse_wire_42_peers_and_admit_current_wire() {
        const PRE_EMISSIVE_WIRE_VERSION: u32 = 42;
        const {
            assert!(WIRE_VERSION > PRE_EMISSIVE_WIRE_VERSION);
            assert!(crate::wire::SNAPSHOT_VERSION >= 27);
            assert!(
                PROTOCOL_ID >= 0x_5052_4C47,
                "no vocabulary change at this bump: PRLG or later"
            );
        };
        let old_peer = ProtocolVersion {
            app_protocol_id: PROTOCOL_ID,
            wire_version: PRE_EMISSIVE_WIRE_VERSION,
        };
        assert_eq!(
            validate_handshake(protocol_version(), protocol_version()),
            Ok(())
        );
        assert!(matches!(
            validate_handshake(protocol_version(), old_peer),
            Err(ClosingCause::Protocol { .. })
        ));
        assert!(matches!(
            validate_handshake(old_peer, protocol_version()),
            Err(ClosingCause::Protocol { .. })
        ));
        assert_ne!(
            transport_protocol_id(),
            ((PROTOCOL_ID as u64) << 32) | u64::from(PRE_EMISSIVE_WIRE_VERSION),
            "gate 1 refuses the pre-emissive component payload before decode"
        );
    }

    /// The observer weapon cue as shipped at wire 43, before its host tick,
    /// projectile id and damaged pawns.
    #[derive(Debug, Clone, PartialEq, Encode, Decode)]
    struct PreTickWeaponCue {
        shot_id: crate::wire::WireShotId,
        kind: crate::wire::WeaponCueKind,
        sound: Option<String>,
        additional_sound: Option<String>,
        alias: Option<String>,
        anchor: crate::wire::WeaponCueAnchor,
    }

    #[test]
    fn rays_pass_refuses_wire_44_peers() {
        let old_peer = ProtocolVersion {
            app_protocol_id: PROTOCOL_ID,
            wire_version: 44,
        };
        for (local, peer) in [
            (protocol_version(), old_peer),
            (old_peer, protocol_version()),
        ] {
            assert!(matches!(
                validate_handshake(local, peer),
                Err(ClosingCause::Protocol { .. })
            ));
        }
        assert_ne!(transport_protocol_id(), ((PROTOCOL_ID as u64) << 32) | 44);
    }

    // A wire-48 peer's snapshot envelope and ack lack the friendly-fire
    // overlay record: both gates refuse it before decode.
    #[test]
    fn friendly_fire_record_refuses_wire_48_peers() {
        const PRE_FRIENDLY_FIRE_WIRE_VERSION: u32 = 48;
        const { assert!(WIRE_VERSION > PRE_FRIENDLY_FIRE_WIRE_VERSION) };
        let old_peer = ProtocolVersion {
            app_protocol_id: PROTOCOL_ID,
            wire_version: PRE_FRIENDLY_FIRE_WIRE_VERSION,
        };
        for (local, peer) in [
            (protocol_version(), old_peer),
            (old_peer, protocol_version()),
        ] {
            assert!(matches!(
                validate_handshake(local, peer),
                Err(ClosingCause::Protocol { .. })
            ));
        }
        assert_ne!(
            transport_protocol_id(),
            ((PROTOCOL_ID as u64) << 32) | u64::from(PRE_FRIENDLY_FIRE_WIRE_VERSION)
        );
    }

    // A wire-51 peer's entity records lack the weapon action, its mesh states the
    // rate scale, and its accepts the host tick: both gates refuse it before
    // decode.
    #[test]
    fn weapon_actions_refuse_wire_51_peers() {
        const PRE_WEAPON_ACTION_WIRE_VERSION: u32 = 51;
        const { assert!(WIRE_VERSION > PRE_WEAPON_ACTION_WIRE_VERSION) };
        let old_peer = ProtocolVersion {
            app_protocol_id: PROTOCOL_ID,
            wire_version: PRE_WEAPON_ACTION_WIRE_VERSION,
        };
        for (local, peer) in [
            (protocol_version(), old_peer),
            (old_peer, protocol_version()),
        ] {
            assert!(matches!(
                validate_handshake(local, peer),
                Err(ClosingCause::Protocol { .. })
            ));
        }
        assert_ne!(
            transport_protocol_id(),
            ((PROTOCOL_ID as u64) << 32) | u64::from(PRE_WEAPON_ACTION_WIRE_VERSION)
        );
    }

    // A wire-49 peer's entity records lack the space an entity takes up: both
    // gates refuse it before decode.
    #[test]
    fn taken_up_space_refuses_wire_49_peers() {
        const PRE_SPACE_WIRE_VERSION: u32 = 49;
        const { assert!(WIRE_VERSION > PRE_SPACE_WIRE_VERSION) };
        let old_peer = ProtocolVersion {
            app_protocol_id: PROTOCOL_ID,
            wire_version: PRE_SPACE_WIRE_VERSION,
        };
        for (local, peer) in [
            (protocol_version(), old_peer),
            (old_peer, protocol_version()),
        ] {
            assert!(matches!(
                validate_handshake(local, peer),
                Err(ClosingCause::Protocol { .. })
            ));
        }
        assert_ne!(
            transport_protocol_id(),
            ((PROTOCOL_ID as u64) << 32) | u64::from(PRE_SPACE_WIRE_VERSION)
        );
    }

    // A wire-52 peer's snapshot envelope has no sky-control record: both gates
    // refuse it before decode.
    #[test]
    fn sky_controls_refuse_wire_52_peers() {
        const PRE_SKY_CONTROLS_WIRE_VERSION: u32 = 52;
        const { assert!(WIRE_VERSION > PRE_SKY_CONTROLS_WIRE_VERSION) };
        let old_peer = ProtocolVersion {
            app_protocol_id: PROTOCOL_ID,
            wire_version: PRE_SKY_CONTROLS_WIRE_VERSION,
        };
        for (local, peer) in [
            (protocol_version(), old_peer),
            (old_peer, protocol_version()),
        ] {
            assert!(matches!(
                validate_handshake(local, peer),
                Err(ClosingCause::Protocol { .. })
            ));
        }
        assert_ne!(
            transport_protocol_id(),
            ((PROTOCOL_ID as u64) << 32) | u64::from(PRE_SKY_CONTROLS_WIRE_VERSION)
        );
    }

    // A wire-53 peer's observer cues name no weapon, damage type or shot
    // origin: both gates refuse it before decode.
    #[test]
    fn cue_shot_facts_refuse_wire_53_peers() {
        const PRE_SHOT_FACTS_WIRE_VERSION: u32 = 53;
        const { assert!(WIRE_VERSION > PRE_SHOT_FACTS_WIRE_VERSION) };
        let old_peer = ProtocolVersion {
            app_protocol_id: PROTOCOL_ID,
            wire_version: PRE_SHOT_FACTS_WIRE_VERSION,
        };
        for (local, peer) in [
            (protocol_version(), old_peer),
            (old_peer, protocol_version()),
        ] {
            assert!(matches!(
                validate_handshake(local, peer),
                Err(ClosingCause::Protocol { .. })
            ));
        }
        assert_ne!(
            transport_protocol_id(),
            ((PROTOCOL_ID as u64) << 32) | u64::from(PRE_SHOT_FACTS_WIRE_VERSION)
        );
    }

    // A PRLH / wire-55 peer knows no menu the host opens on it, and its
    // `Relevel` lacks whether the host crossed a seam: both gates refuse it
    // before decode. The snapshot layout did not change.
    #[test]
    fn opened_menus_and_seam_relevels_refuse_prlh_and_wire_55_peers() {
        const PRE_MENU_PROTOCOL_ID: u32 = 0x_5052_4C48; // "PRLH"
        const PRE_MENU_WIRE_VERSION: u32 = 55;
        const {
            assert!(PROTOCOL_ID > PRE_MENU_PROTOCOL_ID);
            assert!(WIRE_VERSION > PRE_MENU_WIRE_VERSION);
        };
        for (app_protocol_id, wire_version) in [
            (PRE_MENU_PROTOCOL_ID, WIRE_VERSION),
            (PROTOCOL_ID, PRE_MENU_WIRE_VERSION),
            (PRE_MENU_PROTOCOL_ID, PRE_MENU_WIRE_VERSION),
        ] {
            let old_peer = ProtocolVersion {
                app_protocol_id,
                wire_version,
            };
            for (local, peer) in [
                (protocol_version(), old_peer),
                (old_peer, protocol_version()),
            ] {
                assert!(matches!(
                    validate_handshake(local, peer),
                    Err(ClosingCause::Protocol { .. })
                ));
            }
            assert_ne!(
                transport_protocol_id(),
                (u64::from(app_protocol_id) << 32) | u64::from(wire_version)
            );
        }
    }

    // A wire-43 peer encodes observer weapon cues without the host tick their
    // presentation waits on: both gates refuse it, and the shipped prefix no
    // longer decodes as the current cue.
    #[test]
    fn cue_tick_refuses_wire_43_peers() {
        const PRE_CUE_TICK_WIRE_VERSION: u32 = 43;
        const { assert!(WIRE_VERSION > PRE_CUE_TICK_WIRE_VERSION) };
        let old_peer = ProtocolVersion {
            app_protocol_id: PROTOCOL_ID,
            wire_version: PRE_CUE_TICK_WIRE_VERSION,
        };
        assert!(matches!(
            validate_handshake(protocol_version(), old_peer),
            Err(ClosingCause::Protocol { .. })
        ));
        assert!(matches!(
            validate_handshake(old_peer, protocol_version()),
            Err(ClosingCause::Protocol { .. })
        ));
        assert_ne!(
            transport_protocol_id(),
            ((PROTOCOL_ID as u64) << 32) | u64::from(PRE_CUE_TICK_WIRE_VERSION)
        );
        let old_cue = PreTickWeaponCue {
            shot_id: crate::wire::WireShotId {
                pawn: 3,
                start_tick: 10,
                lane: 0,
                ordinal: 0,
            },
            kind: crate::wire::WeaponCueKind::Impact,
            sound: None,
            additional_sound: None,
            alias: None,
            anchor: crate::wire::WeaponCueAnchor::Contacts(vec![crate::wire::WeaponCueContact {
                point: [1.0, 2.0, 3.0],
                normal: [0.0, 0.0, 1.0],
                target: None,
            }]),
        };
        assert!(
            crate::wire::decode::<crate::wire::WeaponCue>(&crate::wire::encode(&old_cue)).is_err()
        );
    }

    // A wire-45 peer's snapshot envelope has no input-playout record, so its
    // layout differs: both gates refuse it under the one bump, and the snapshot
    // version moves with it since the change lands on the envelope.
    #[test]
    fn input_playout_refuses_wire_45_peers_and_bumps_snapshot_version() {
        const PRE_INPUT_PLAYOUT_WIRE_VERSION: u32 = 45;
        const {
            assert!(WIRE_VERSION > PRE_INPUT_PLAYOUT_WIRE_VERSION);
            assert!(crate::wire::SNAPSHOT_VERSION >= 29);
        };
        let old_peer = ProtocolVersion {
            app_protocol_id: PROTOCOL_ID,
            wire_version: PRE_INPUT_PLAYOUT_WIRE_VERSION,
        };
        assert!(matches!(
            validate_handshake(protocol_version(), old_peer),
            Err(ClosingCause::Protocol { .. })
        ));
        assert!(matches!(
            validate_handshake(old_peer, protocol_version()),
            Err(ClosingCause::Protocol { .. })
        ));
        assert_ne!(
            transport_protocol_id(),
            ((PROTOCOL_ID as u64) << 32) | u64::from(PRE_INPUT_PLAYOUT_WIRE_VERSION),
            "gate 1 refuses the pre-playout snapshot envelope before decode"
        );
    }

    // A wire-47 peer's entity record has no NPC equipment field, so its layout
    // differs: both gates refuse it under the one bump, and the snapshot
    // version moves with it since the change lands on the entity record.
    #[test]
    fn npc_equipment_refuses_wire_47_peers_and_bumps_snapshot_version() {
        const PRE_NPC_EQUIPMENT_WIRE_VERSION: u32 = 47;
        const {
            assert!(WIRE_VERSION > PRE_NPC_EQUIPMENT_WIRE_VERSION);
            assert!(crate::wire::SNAPSHOT_VERSION >= 30);
        };
        let old_peer = ProtocolVersion {
            app_protocol_id: PROTOCOL_ID,
            wire_version: PRE_NPC_EQUIPMENT_WIRE_VERSION,
        };
        assert!(matches!(
            validate_handshake(protocol_version(), old_peer),
            Err(ClosingCause::Protocol { .. })
        ));
        assert!(matches!(
            validate_handshake(old_peer, protocol_version()),
            Err(ClosingCause::Protocol { .. })
        ));
        assert_ne!(
            transport_protocol_id(),
            ((PROTOCOL_ID as u64) << 32) | u64::from(PRE_NPC_EQUIPMENT_WIRE_VERSION),
            "gate 1 refuses the equipment-free entity record before decode"
        );
    }

    /// The roster entry as shipped at wire 39, before its name and status.
    #[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
    struct PreNameRosterEntry {
        seat: u16,
        connected: bool,
    }

    // A wire-39 peer encodes a roster entry without its display name and
    // status: the bump refuses it at both gates, and the shipped prefix no
    // longer decodes as the current entry.
    #[test]
    fn roster_names_refuse_wire_39_peers_and_admit_current_wire() {
        const PRE_ROSTER_NAME_WIRE_VERSION: u32 = 39;
        const { assert!(WIRE_VERSION > PRE_ROSTER_NAME_WIRE_VERSION) };
        let old_peer = ProtocolVersion {
            app_protocol_id: PROTOCOL_ID,
            wire_version: PRE_ROSTER_NAME_WIRE_VERSION,
        };
        assert!(matches!(
            validate_handshake(protocol_version(), old_peer),
            Err(ClosingCause::Protocol { .. })
        ));
        assert_ne!(
            transport_protocol_id(),
            ((PROTOCOL_ID as u64) << 32) | u64::from(PRE_ROSTER_NAME_WIRE_VERSION),
            "gate 1 refuses the name-free roster before decode"
        );
        let shipped = bitcode::encode(&vec![PreNameRosterEntry {
            seat: 1,
            connected: true,
        }]);
        assert!(bitcode::decode::<Vec<crate::wire::RosterEntry>>(&shipped).is_err());
    }

    /// The switch declaration as shipped at wire 25, before its client tick.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
    struct PreTickSwitchDeclaration {
        declaration_id: u32,
        slot: u8,
    }

    // A PRLB / wire-32 peer carries weapon switches on Control, so it numbers
    // the later Control tags differently (`JoinSeed`, `Revealed`, `SessionRoster`)
    // and cannot share the gameplay channel layout. Both gates refuse it; the
    // snapshot layout did not change, so `SNAPSHOT_VERSION` stays.
    #[test]
    fn gameplay_channel_layout_refuses_prlb_and_wire_32_peers() {
        const PRE_LAYOUT_PROTOCOL_ID: u32 = 0x_5052_4C42; // "PRLB"
        const PRE_LAYOUT_WIRE_VERSION: u32 = 32;
        const {
            assert!(
                PROTOCOL_ID >= 0x_5052_4C43,
                "the layout is protocol 12, PRLC, or later"
            );
        };
        const { assert!(WIRE_VERSION > PRE_LAYOUT_WIRE_VERSION) };
        assert_eq!(
            validate_handshake(protocol_version(), protocol_version()),
            Ok(()),
            "a current peer at the current wire version is admitted"
        );
        for (app_protocol_id, wire_version) in [
            (PRE_LAYOUT_PROTOCOL_ID, WIRE_VERSION),
            (PROTOCOL_ID, PRE_LAYOUT_WIRE_VERSION),
            (PRE_LAYOUT_PROTOCOL_ID, PRE_LAYOUT_WIRE_VERSION),
        ] {
            assert!(matches!(
                validate_handshake(
                    protocol_version(),
                    ProtocolVersion {
                        app_protocol_id,
                        wire_version,
                    },
                ),
                Err(ClosingCause::Protocol { .. })
            ));
            assert_ne!(
                transport_protocol_id(),
                (u64::from(app_protocol_id) << 32) | u64::from(wire_version),
                "gate 1 refuses the pre-layout pair before any decode"
            );
        }
    }

    #[test]
    fn switch_tick_advances_only_the_wire_version_and_refuses_wire_25_peers() {
        const {
            assert!(WIRE_VERSION >= 26);
        }
        const {
            assert!(
                PROTOCOL_ID >= 0x5052_4c42,
                "the switch tick changed no vocabulary; later vocabulary advanced it to PRLB and past"
            );
        }
        const {
            assert!(
                crate::wire::SNAPSHOT_VERSION >= 18,
                "presentation state later extended snapshot records"
            );
        }
        assert!(matches!(
            validate_handshake(
                protocol_version(),
                ProtocolVersion {
                    app_protocol_id: PROTOCOL_ID,
                    wire_version: 25,
                },
            ),
            Err(ClosingCause::Protocol { .. })
        ));
    }

    // The declaration left Control at wire 33, so the wire-25 envelope it
    // shipped in no longer exists; the tick still pins the payload layout.
    #[test]
    fn switch_tick_changes_the_declaration_layout() {
        use crate::wire::ClientSwitchDeclaration;
        let before = bitcode::encode(&PreTickSwitchDeclaration {
            declaration_id: 9,
            slot: 2,
        });
        let after = crate::wire::encode(&ClientSwitchDeclaration {
            declaration_id: 9,
            slot: 2,
            client_tick: 0x0102_0304,
            kind: crate::wire::SwitchDeclarationKind::Switch,
            lower_ms: 0,
            raise_ms: 0,
        });
        assert_ne!(before, after, "the added tick changes the layout");
        assert!(
            crate::wire::decode::<ClientSwitchDeclaration>(&before).is_err(),
            "a wire-25 declaration never decodes as a tick-stamped one"
        );
    }

    /// The Input envelopes before the switch variants were appended at wire 33.
    #[derive(Debug, Clone, PartialEq, Encode, Decode)]
    enum PreSwitchClientMessage {
        Input(crate::wire::InputCommand),
        Ack(crate::wire::AckMessage),
        BaselineRefresh(crate::wire::BaselineRefreshRequest),
        TimeSync(crate::timesync::TimeSyncRequest),
        StateBaselineRefresh(crate::wire::StateBaselineRefreshRequest),
        HitDeclaration(crate::wire::HitDeclaration),
    }

    #[derive(Debug, Clone, PartialEq, Encode, Decode)]
    enum PreSwitchServerMessage {
        TimeSync(crate::timesync::TimeSyncEcho),
        ShotVerdicts(crate::wire::ShotVerdictsMessage),
        ActivationOutcomes(Vec<crate::wire::ActivationOutcome>),
        WeaponCues(crate::wire::WeaponCuesMessage),
        HitRefused(crate::wire::WireShotId),
    }

    #[test]
    fn switch_append_preserves_shipped_input_message_tags() {
        use crate::wire::{ClientMessage, HitDeclaration, ServerMessage, WireShotId};
        let probe = crate::timesync::TimeSyncRequest {
            sample_id: 3,
            client_send_tick: 4,
            client_send_time_us: 5,
        };
        let shot_id = WireShotId {
            pawn: 1,
            start_tick: 2,
            lane: 0,
            ordinal: 0,
        };
        let declaration = HitDeclaration {
            shot_id,
            records: Vec::new(),
            client_tick: 0,
        };
        let client_cases = [
            (
                PreSwitchClientMessage::TimeSync(probe),
                ClientMessage::TimeSync(probe),
            ),
            (
                PreSwitchClientMessage::HitDeclaration(declaration.clone()),
                ClientMessage::HitDeclaration(declaration),
            ),
        ];
        for (historical, current) in client_cases {
            assert_eq!(
                bitcode::encode(&historical),
                crate::wire::encode(&current),
                "appending SwitchDeclaration changed a shipped client Input tag"
            );
        }
        let echo = probe.echo(10, 11);
        let server_cases = [
            (
                PreSwitchServerMessage::TimeSync(echo),
                ServerMessage::TimeSync(echo),
            ),
            (
                PreSwitchServerMessage::HitRefused(shot_id),
                ServerMessage::HitRefused(shot_id),
            ),
        ];
        for (historical, current) in server_cases {
            assert_eq!(
                bitcode::encode(&historical),
                crate::wire::encode(&current),
                "appending the switch outcomes changed a shipped server Input tag"
            );
        }
    }
}

#[cfg(test)]
mod server_vocabulary_tests {
    use super::*;
    use crate::wire::{
        PresentationCommand, ServerControlMessage, ServerMessage, ServerPresentationPayload,
    };

    // The server's message vocabulary, variant by variant, beside the
    // constants that version it. A new server message changes the vocabulary,
    // so it advances `PROTOCOL_ID`: each exhaustive match below (no `_` arm)
    // stops compiling until whoever appends a variant lists it here and moves
    // these pins with the bump. Enemy stances add none: rolls and hold
    // release draws stay on the host, and clients follow poses through
    // replicated animation state.
    #[test]
    fn server_message_vocabulary_is_pinned_with_its_version_constants() {
        fn input(message: &ServerMessage) -> &'static str {
            match message {
                ServerMessage::TimeSync(_) => "TimeSync",
                ServerMessage::ShotVerdicts(_) => "ShotVerdicts",
                ServerMessage::ActivationOutcomes(_) => "ActivationOutcomes",
                ServerMessage::WeaponCues(_) => "WeaponCues",
                ServerMessage::HitRefused(_) => "HitRefused",
                ServerMessage::SwitchAccepted(_) => "SwitchAccepted",
                ServerMessage::SwitchRefused(_) => "SwitchRefused",
                ServerMessage::AttackModeAcknowledged(_) => "AttackModeAcknowledged",
                ServerMessage::OpenMenu(_) => "OpenMenu",
            }
        }
        fn control(message: &ServerControlMessage) -> &'static str {
            match message {
                ServerControlMessage::Divergence(_) => "Divergence",
                ServerControlMessage::Tuning(_) => "Tuning",
                ServerControlMessage::Relevel { .. } => "Relevel",
                ServerControlMessage::SessionRoster(_) => "SessionRoster",
                ServerControlMessage::SpawnPoseHint(_) => "SpawnPoseHint",
                ServerControlMessage::FinalCharacter { .. } => "FinalCharacter",
                ServerControlMessage::PasswordChallenge { .. } => "PasswordChallenge",
                ServerControlMessage::CharacterLoadout { .. } => "CharacterLoadout",
            }
        }
        fn presentation(payload: &ServerPresentationPayload) -> &'static str {
            match payload {
                ServerPresentationPayload::Spawn { .. } => "Spawn",
                ServerPresentationPayload::OverlayRoster(_) => "OverlayRoster",
                ServerPresentationPayload::Command(command) => match command {
                    PresentationCommand::PlaySound { .. } => "PlaySound",
                    PresentationCommand::Rumble { .. } => "Rumble",
                    PresentationCommand::FlashScreen { .. } => "FlashScreen",
                    PresentationCommand::Vignette { .. } => "Vignette",
                    PresentationCommand::ScreenShake { .. } => "ScreenShake",
                    PresentationCommand::SpawnParticles { .. } => "SpawnParticles",
                },
            }
        }
        assert_eq!(
            input(&ServerMessage::SwitchAccepted(
                crate::wire::ServerSwitchAccepted {
                    declaration_id: 0,
                    slot: 0,
                    host_tick: 0,
                }
            )),
            "SwitchAccepted"
        );
        assert_eq!(control(&ServerControlMessage::Tuning(Vec::new())), "Tuning");
        assert_eq!(
            presentation(&ServerPresentationPayload::Command(
                PresentationCommand::Rumble {
                    strong: 1.0,
                    weak: None,
                    duration_ms: 0.0,
                }
            )),
            "Rumble"
        );

        assert_eq!(PROTOCOL_ID, 0x_5052_4C49, "PROTOCOL_ID is \"PRLI\"");
        assert_eq!(WIRE_VERSION, 56);
        assert_eq!(crate::wire::SNAPSHOT_VERSION, 36);
    }
}
