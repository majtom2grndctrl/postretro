// An item one client was told to remove, and is then given back.
// See: context/lib/networking.md §Per-recipient removal

use std::collections::{HashMap, HashSet};

use super::*;

const ITEM: NetworkId = NetworkId(7);

fn ack_into(server: &mut ServerReplication, outcome: &ApplyOutcome) {
    let ack = outcome.ack.as_ref().expect("the apply acks");
    server.apply_ack(
        CLIENT,
        ack.latest_snapshot_sequence,
        &ack.entity_baselines,
        &ack.despawn_tombstones,
    );
}

fn hide(server: &mut ServerReplication, hidden: bool) {
    let from: HashMap<u64, HashSet<u32>> = hidden
        .then(|| (CLIENT, HashSet::from([ITEM.0])))
        .into_iter()
        .collect();
    server.ingest_hidden_entities(&from);
}

// The removal's ack never reaches the host, or the removal never reaches the
// client, and the ack of the copy taken away arrives only after the item is
// given back. Either way the item is there again, and stays.
#[test]
fn a_returned_item_is_there_under_an_unacked_removal_and_a_late_ack_of_the_old_copy() {
    for removal_arrives in [true, false] {
        let mut server = producer(vec![entity(7, 0.0)]);
        let mut registry = EntityRegistry::new();
        let mut client = ClientReplication::new();
        let mut take = |client: &mut ClientReplication, raw: &RawSnapshotMessage| {
            receive(client, &mut registry, raw, &mut NoPresentationBindings)
        };
        let first = server.encode_for_client(CLIENT, 100).unwrap();
        let late_ack = take(&mut client, &first);

        hide(&mut server, true);
        let removal = server.encode_for_client(CLIENT, 101).unwrap();
        assert_eq!(removal.records[0].record_kind, wire::RECORD_KIND_DESPAWN);
        if removal_arrives {
            take(&mut client, &removal);
            assert_eq!(client.entity_for_network_id(ITEM), None);
        }

        hide(&mut server, false);
        let returned = server.encode_for_client(CLIENT, 102).unwrap();
        assert_eq!(
            returned.records[0].record_kind,
            wire::RECORD_KIND_FULL_BASELINE
        );
        ack_into(&mut server, &late_ack);
        let outcome = take(&mut client, &returned);
        let back = client.entity_for_network_id(ITEM);
        assert!(back.is_some(), "removal arrived: {removal_arrives}");
        ack_into(&mut server, &outcome);

        // A removal overtaken by the return takes nothing away.
        if !removal_arrives {
            take(&mut client, &removal);
        }
        server.ingest_tick(vec![entity(7, 1.0)]);
        let next = server.encode_for_client(CLIENT, 103).unwrap();
        assert_eq!(next.records[0].record_kind, wire::RECORD_KIND_DELTA);
        take(&mut client, &next);
        assert_eq!(client.entity_for_network_id(ITEM), back);
    }
}
