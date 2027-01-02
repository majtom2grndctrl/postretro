// Entities one recipient may not see while everyone else does: removed on that
// recipient alone, and given back whole.
// See: context/lib/networking.md §Per-recipient removal

use std::collections::{HashMap, HashSet};

use super::ServerReplication;
use super::encode::ClientReplicationState;

/// The live entities one recipient may not see now, and those given back to it.
/// Each hidden one is removed there by its own `Despawn`, resent until the
/// recipient acknowledges its tombstone.
#[derive(Debug, Default)]
pub(super) struct RecipientHiding {
    /// `network_id -> tombstone_id` of each entity hidden now.
    hidden: HashMap<u32, u32>,
    /// `network_id -> sequence` of each entity given back since: the first
    /// snapshot that can carry it again. A baseline ack naming an earlier
    /// snapshot is of a copy the removal took away.
    given_back: HashMap<u32, u32>,
}

impl RecipientHiding {
    pub(super) fn hides(&self, network_id: u32) -> bool {
        self.hidden.contains_key(&network_id)
    }

    /// Whether a baseline ack naming snapshot `acked_sequence` counts for
    /// `network_id`.
    pub(super) fn admits_ack(&self, network_id: u32, acked_sequence: u32) -> bool {
        !self.hides(network_id)
            && self
                .given_back
                .get(&network_id)
                .is_none_or(|first| acked_sequence >= *first)
    }

    /// The removals not yet acknowledged, as `(network_id, tombstone_id)`.
    pub(super) fn owed<'a>(
        &'a self,
        acked_tombstones: &'a HashMap<u32, u32>,
    ) -> impl Iterator<Item = (u32, u32)> + 'a {
        self.hidden
            .iter()
            .map(|(&network_id, &tombstone_id)| (network_id, tombstone_id))
            .filter(|(network_id, tombstone_id)| {
                acked_tombstones.get(network_id).copied().unwrap_or(0) < *tombstone_id
            })
    }

    pub(super) fn forget(&mut self, network_id: u32) -> Option<u32> {
        self.given_back.remove(&network_id);
        self.hidden.remove(&network_id)
    }
}

impl ClientReplicationState {
    /// Settle a hidden entity that has now gone for everyone under
    /// `tombstone_id`. A recipient that confirmed its own removal holds no copy
    /// and needs no second one.
    pub(super) fn settle_hidden_despawn(&mut self, network_id: u32, tombstone_id: u32) {
        let acked = self.acked_tombstones.get(&network_id).copied().unwrap_or(0);
        if self
            .hiding
            .forget(network_id)
            .is_some_and(|own| acked >= own)
        {
            self.acked_tombstones.insert(network_id, tombstone_id);
        }
    }
}

impl ServerReplication {
    /// Set which live entities each recipient may not see, by client id. The
    /// whole set each tick: an entity newly in it is removed for that client,
    /// and one no longer in it is sent to the client again as a full baseline.
    ///
    /// The removal goes even to a client never sent the entity. A first baseline
    /// that was overtaken may still be on the way, and only the removal stops
    /// the client from drawing it.
    pub fn ingest_hidden_entities(&mut self, hidden: &HashMap<u64, HashSet<u32>>) {
        for (client_id, client) in &mut self.clients {
            let now = hidden.get(client_id);
            let back: Vec<u32> = client
                .hiding
                .hidden
                .keys()
                .copied()
                .filter(|id| now.is_none_or(|now| !now.contains(id)))
                .collect();
            for network_id in back {
                client.hiding.hidden.remove(&network_id);
                client
                    .hiding
                    .given_back
                    .insert(network_id, self.next_sequence);
            }
            let Some(now) = now else {
                continue;
            };
            let mut taken: Vec<u32> = now
                .iter()
                .copied()
                .filter(|id| self.entities.contains_key(id) && !client.hiding.hides(*id))
                .collect();
            taken.sort_unstable();
            for network_id in taken {
                client.hiding.given_back.remove(&network_id);
                client
                    .hiding
                    .hidden
                    .insert(network_id, self.next_tombstone_id);
                self.next_tombstone_id = self.next_tombstone_id.wrapping_add(1);
                client.acked_baselines.remove(&network_id);
                client.in_flight_baselines.remove(&network_id);
                client
                    .pending_refreshes
                    .retain(|(refresh, _)| *refresh != network_id);
            }
        }
    }
}

#[cfg(test)]
#[path = "recipient_hiding_tests.rs"]
mod tests;
