//! One recipient's removal of a live entity, and giving it back.

use std::collections::{HashMap, HashSet};

use crate::replication::{EntitySnapshot, ServerReplication, typed_records};
use crate::wire::{ComponentPayload, EntityRecord, RawSnapshotMessage, WireTransform};

const TAKER: u64 = 1;
const OTHER: u64 = 2;
const ITEM: u32 = 7;

fn item_at(x: f32) -> EntitySnapshot {
    EntitySnapshot::unowned(
        ITEM,
        vec![ComponentPayload::Transform(WireTransform {
            position: [x, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0, 1.0, 1.0],
        })],
    )
}

fn hide(server: &mut ServerReplication, hidden: bool) {
    let from: HashMap<u64, HashSet<u32>> = hidden
        .then(|| (TAKER, HashSet::from([ITEM])))
        .into_iter()
        .collect();
    server.ingest_hidden_entities(&from);
}

fn only(snapshot: &RawSnapshotMessage) -> Option<EntityRecord> {
    let mut records = typed_records(snapshot);
    assert!(records.len() <= 1, "{records:?}");
    records.pop()
}

fn baseline(record: Option<EntityRecord>) -> u32 {
    match record {
        Some(EntityRecord::FullBaseline { baseline_id, .. }) => baseline_id,
        other => panic!("a full baseline, not {other:?}"),
    }
}

fn tombstone(record: Option<EntityRecord>) -> u32 {
    match record {
        Some(EntityRecord::Despawn { tombstone_id, .. }) => tombstone_id,
        other => panic!("a removal, not {other:?}"),
    }
}

fn encode(server: &mut ServerReplication, client: u64) -> (u32, Option<EntityRecord>) {
    let snapshot = server.encode_for_client(client, 1).unwrap();
    (snapshot.sequence, only(&snapshot))
}

/// Both clients hold the item.
fn settled() -> ServerReplication {
    let mut server = ServerReplication::new();
    for client in [TAKER, OTHER] {
        server.register_client(client);
    }
    server.ingest_tick(vec![item_at(0.0)]);
    for client in [TAKER, OTHER] {
        let (sequence, record) = encode(&mut server, client);
        server.apply_ack(client, sequence, &[(ITEM, baseline(record))], &[]);
    }
    server
}

#[test]
fn a_removal_reaches_only_its_recipient_and_repeats_until_acked() {
    let mut server = settled();
    hide(&mut server, true);
    let (_, lost) = encode(&mut server, TAKER);
    let id = tombstone(lost);
    assert_eq!(encode(&mut server, OTHER).1, None, "it stays for the rest");

    // It moves while hidden: the rest see it move, the taker sees the removal.
    server.ingest_tick(vec![item_at(1.0)]);
    hide(&mut server, true);
    let (sequence, record) = encode(&mut server, TAKER);
    assert_eq!(tombstone(record), id, "one removal, resent");
    assert!(matches!(
        encode(&mut server, OTHER).1,
        Some(EntityRecord::Delta { .. })
    ));
    server.apply_ack(TAKER, sequence, &[], &[(ITEM, id)]);
    assert_eq!(encode(&mut server, TAKER).1, None);
}

#[test]
fn an_item_given_back_under_an_unacked_removal_comes_whole_and_no_later_removal_follows() {
    let mut server = settled();
    hide(&mut server, true);
    let (removed_at, removal) = encode(&mut server, TAKER);
    let id = tombstone(removal);
    hide(&mut server, false);
    let (given_back_at, record) = encode(&mut server, TAKER);
    let held = baseline(record);

    // The removal's late ack neither closes the flight nor removes it again.
    server.apply_ack(TAKER, removed_at, &[], &[(ITEM, id)]);
    assert_eq!(encode(&mut server, TAKER).1, None, "still in flight");
    server.apply_ack(TAKER, given_back_at, &[(ITEM, held)], &[]);
    assert_eq!(encode(&mut server, TAKER).1, None);

    // And it can be taken again.
    hide(&mut server, true);
    assert!(tombstone(encode(&mut server, TAKER).1) > id);
}

// The item's state never changed, so the ack of the copy the removal took away
// names the very baseline the item comes back with.
#[test]
fn a_late_ack_of_the_copy_taken_away_does_not_count_for_the_one_given_back() {
    let mut server = ServerReplication::new();
    server.register_client(TAKER);
    server.ingest_tick(vec![item_at(0.0)]);
    let (first_at, first) = encode(&mut server, TAKER);
    let first = baseline(first);
    hide(&mut server, true);
    let _ = encode(&mut server, TAKER);
    server.apply_ack(TAKER, first_at, &[(ITEM, first)], &[]);
    hide(&mut server, false);
    server.apply_ack(TAKER, first_at, &[(ITEM, first)], &[]);
    let (_, back) = encode(&mut server, TAKER);
    assert_eq!(baseline(back), first);

    // The snapshot that gave it back was lost, so it is sent again.
    let (empty_at, nothing) = encode(&mut server, TAKER);
    assert_eq!(nothing, None);
    server.apply_ack(TAKER, empty_at, &[], &[]);
    assert_eq!(baseline(encode(&mut server, TAKER).1), first);
}

#[test]
fn an_item_gone_for_everyone_is_removed_once_for_a_client_that_had_it_hidden() {
    for acked in [true, false] {
        let mut server = settled();
        hide(&mut server, true);
        let (sequence, removal) = encode(&mut server, TAKER);
        let id = tombstone(removal);
        if acked {
            server.apply_ack(TAKER, sequence, &[], &[(ITEM, id)]);
        }
        server.ingest_tick(Vec::new());
        hide(&mut server, false);
        let (_, after) = encode(&mut server, TAKER);
        if acked {
            assert_eq!(after, None, "it holds no copy to remove");
        } else {
            assert!(tombstone(after) > id, "the world's removal stands in");
        }
        assert!(tombstone(encode(&mut server, OTHER).1) > id);
    }
}

#[test]
fn a_hidden_recipient_holds_up_no_delivery_gate() {
    let mut server = settled();
    server.ingest_tick(vec![item_at(1.0)]);
    hide(&mut server, true);
    let (sequence, record) = encode(&mut server, OTHER);
    let Some(EntityRecord::Delta {
        new_baseline_id, ..
    }) = record
    else {
        panic!("a delta, not {record:?}");
    };
    server.apply_ack(OTHER, sequence, &[(ITEM, new_baseline_id)], &[]);
    assert!(server.baseline_acked_by_all_recipients(ITEM, new_baseline_id));
}
