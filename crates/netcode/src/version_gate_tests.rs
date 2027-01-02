// A build that speaks an earlier version is refused at each of the three gates.
// See: context/lib/networking.md §Version gates

use postretro_combat_model::TUNING_PAYLOAD_EPOCH;
use postretro_net::handshake::transport_protocol_id;
use postretro_net::wire::{self, RawSnapshotMessage, SNAPSHOT_VERSION, ValidationError};

use crate::tuning_payload::{TuningPayloadError, decode_tuning_payload};

#[test]
fn previous_wire_55_snapshot_36_and_tuning_epoch_25_are_refused() {
    // The transport compares this whole number before anything is exchanged.
    let previous_build = (0x_5052_4C48_u64 << 32) | 55;
    assert_ne!(transport_protocol_id(), previous_build);
    assert_ne!(transport_protocol_id() as u32, 55);

    let mut server = postretro_net::replication::ServerReplication::new();
    server.register_client(1);
    let mut snapshot: RawSnapshotMessage = server.encode_for_client(1, 10).unwrap();
    assert!(crate::decode_snapshot(&wire::encode(&snapshot)).is_ok());
    snapshot.version = 36;
    assert_eq!(
        snapshot.validate(),
        Err(ValidationError::VersionMismatch {
            expected: SNAPSHOT_VERSION,
            received: 36,
        })
    );
    assert!(crate::decode_snapshot(&wire::encode(&snapshot)).is_err());

    let epoch = |epoch: u32| {
        let payload = serde_json::to_vec(&serde_json::json!({ "epoch": epoch })).unwrap();
        decode_tuning_payload(&payload).unwrap_err()
    };
    assert!(matches!(
        epoch(25),
        TuningPayloadError::EpochMismatch {
            expected: TUNING_PAYLOAD_EPOCH,
            received: 25,
        }
    ));
    assert!(
        !matches!(
            epoch(TUNING_PAYLOAD_EPOCH),
            TuningPayloadError::EpochMismatch { .. }
        ),
        "this build's own is read past its epoch"
    );
}
