// Manual measurement: what a melee swing's hit declaration costs the owning
// client's uplink, in real wire bytes and in renet's real packets. It asserts
// only that the message round-trips, and prints.
// See: context/lib/networking.md · context/lib/testing_guide.md §3 (Resource bounds)
//
// Sizes, not times, so any profile and any machine gives the same figures:
//   cargo test --release -p postretro-net --lib hit_declaration_bytes_row -- --ignored --nocapture --test-threads=1

use renet::RenetClient;

use super::*;
use crate::transport::{Channel, connection_config};

/// The most bodies one swing may strike: `MAX_STRIKE_VICTIMS` in
/// `postretro-entities`, which this crate cannot see.
const MOST_VICTIMS: u32 = 32;
/// renet 2.0.1's `packet::SLICE_SIZE`, private to it: a longer message goes out
/// in slices, one packet each.
const RENET_SLICE_BYTES: usize = 1_200;
/// renetcode 2.0.0's `NETCODE_MAX_PAYLOAD_BYTES`: the most of renet's bytes one
/// UDP datagram takes.
const DATAGRAM_PAYLOAD_BYTES: usize = 1_300;

/// The zones the dev models tag, in turn.
const DEV_ZONES: [&str; 4] = ["head", "torso", "arm", "leg"];

/// `victims` bodies struck ten minutes into a level. Full-precision floats and
/// spread ids: the codec packs repeated and round values far smaller.
fn declaration(victims: u32, zoned: bool) -> ClientMessage {
    let records = (0..victims)
        .map(|index| {
            let turn = index as f32 * 0.37 + 0.11;
            let (sin, cos) = turn.sin_cos();
            HitRecord {
                target: 117 + index * 13,
                point: [
                    41.37 + cos * 2.13,
                    1.21 + 0.017 * index as f32,
                    -28.91 + sin * 2.13,
                ],
                zone: zoned.then(|| DEV_ZONES[index as usize % DEV_ZONES.len()].to_string()),
                normal: [-cos * 0.98, 0.199, -sin * 0.98],
            }
        })
        .collect();
    ClientMessage::HitDeclaration(HitDeclaration {
        shot_id: WireShotId {
            pawn: 23,
            start_tick: 36_011,
            lane: 0,
            ordinal: 0,
        },
        client_tick: 36_019,
        records,
    })
}

/// The packets one flush sends for `message` on `channel`, in bytes each.
fn packets(channel: Channel, message: &[u8]) -> Vec<usize> {
    let mut client = RenetClient::new(connection_config());
    client.set_connected();
    client.send_message(channel, message.to_vec());
    client
        .get_packets_to_send()
        .iter()
        .map(|packet| packet.len())
        .collect()
}

#[test]
#[ignore = "manual measurement; prints a declaration's bytes and packets"]
fn hit_declaration_bytes_row() {
    println!(
        "[Melee] hit declaration, ClientMessage::HitDeclaration on Channel::Input (reliable, \
         ordered, resent each 10 ms until acked)"
    );
    println!(
        "[Melee] limits: {RENET_SLICE_BYTES} B unsliced message, {DATAGRAM_PAYLOAD_BYTES} B \
         datagram payload, {} B per tick over every channel",
        connection_config().available_bytes_per_tick
    );
    for (label, zoned) in [("no zone", false), ("dev zones", true)] {
        for victims in [0, 1, 8, MOST_VICTIMS] {
            let message = declaration(victims, zoned);
            let encoded = encode(&message);
            assert_eq!(
                decode::<ClientMessage>(&encoded).expect("the declaration decodes"),
                message
            );
            let packets = packets(Channel::Input, &encoded);
            let sent: usize = packets.iter().sum();
            assert!(packets.iter().all(|&bytes| bytes <= DATAGRAM_PAYLOAD_BYTES));
            println!(
                "[Melee] {label:<9} | {victims:>2} records | {:>5} B encoded ({:>5.1}% of a slice) \
                 | {} packet(s), {sent} B {packets:?}",
                encoded.len(),
                encoded.len() as f64 * 100.0 / RENET_SLICE_BYTES as f64,
                packets.len(),
            );
        }
    }
}
