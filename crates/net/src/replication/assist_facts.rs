// Assist facts as owner-private authority metadata on the local-pawn record.
// See: context/lib/networking.md §Version gates

use std::collections::HashMap;

use crate::wire::{RawEntityRecord, WireAssistFacts};

use super::encode::ClientReplicationState;
use super::owner_delivery::is_own_pawn;
use super::{EntityState, ServerReplication};

impl ServerReplication {
    /// Refresh each recipient's assist facts, keyed by owner client id. Like the
    /// resolved cursor, they are authority metadata: no baseline is minted, so
    /// a change sends nothing to any other recipient. A client absent from
    /// `facts` has none.
    pub fn ingest_assist_facts(&mut self, facts: HashMap<u64, WireAssistFacts>) {
        self.assist_facts = facts;
    }
}

/// Whether `client`'s own movement pawn must be resent at its held baseline
/// because its current assist facts differ from the newest acknowledged ones.
pub(super) fn own_assist_facts_changed(
    current: Option<&WireAssistFacts>,
    client: &ClientReplicationState,
    entity: &EntityState,
    client_id: u64,
) -> bool {
    current.is_some_and(|facts| is_own_pawn(entity, client_id) && !client.assist.holds(Some(facts)))
}

/// Set the current facts on every local-pawn record of this snapshot and
/// remember them against its sequence.
pub(super) fn stamp_assist_facts(
    current: Option<&WireAssistFacts>,
    client: &mut ClientReplicationState,
    records: &mut [RawEntityRecord],
    sequence: u32,
) {
    let Some(facts) = current else {
        return;
    };
    let mut stamped = false;
    for record in records.iter_mut().filter(|record| record.local_player) {
        facts.stamp(record);
        stamped = true;
    }
    if stamped {
        client.assist.record_sent(sequence, Some(facts));
    }
}

#[cfg(test)]
#[path = "assist_facts_tests.rs"]
mod tests;
