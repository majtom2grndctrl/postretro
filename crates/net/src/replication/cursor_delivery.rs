// Delivery of a client's own resolved cursor, confirmed by snapshot ack.
// See: context/lib/networking.md §Wire/codec invariants
//
// The client reads a snapshot that carries no record of its own pawn as "my
// cursor has not moved since the newest one I received". That holds only if
// the host keeps sending the pawn until a snapshot carrying its current
// cursor is acknowledged: an encoded cursor may be lost, and the host may then
// hold the cursor still for a while, so "sent once encoded" is not enough.

use std::collections::VecDeque;

use crate::wire::ComponentPayload;

use super::EntityState;
use super::encode::ClientReplicationState;

/// Sent cursors kept awaiting an ack. A client acks continuously, so this
/// bounds only a silent one; dropping the oldest never confirms a value early.
const MAX_UNACKED_SENDS: usize = 64;

/// One own pawn's cursor delivery to its owner.
#[derive(Debug, Default)]
pub(super) struct CursorDelivery {
    /// Each cursor sent, with the sequence of the snapshot that carried it,
    /// oldest first.
    sent: VecDeque<(u32, u32)>,
    /// The cursor in the newest acknowledged snapshot that carried one.
    confirmed: Option<u32>,
}

impl CursorDelivery {
    /// Confirm every cursor sent at or before `acked_sequence`; the newest of
    /// them becomes the confirmed cursor. While a cursor is unconfirmed every
    /// snapshot carries the pawn, so the acked snapshot itself carried the
    /// newest of them: the client has received it.
    pub(super) fn confirm(&mut self, acked_sequence: u32) {
        while let Some(&(sequence, cursor)) = self.sent.front() {
            if sequence > acked_sequence {
                break;
            }
            self.sent.pop_front();
            self.confirmed = Some(cursor);
        }
    }

    /// Remember `cursor` as sent in snapshot `sequence`. A cursor equal to the
    /// newest queued one adds nothing: any ack at or after that entry's
    /// sequence confirms the same value.
    pub(super) fn record_sent(&mut self, sequence: u32, cursor: u32) {
        if self
            .sent
            .back()
            .is_some_and(|&(_, newest)| newest == cursor)
        {
            return;
        }
        if self.sent.len() == MAX_UNACKED_SENDS {
            self.sent.pop_front();
        }
        self.sent.push_back((sequence, cursor));
    }
}

/// Whether `client`'s own movement pawn must be sent because its current
/// resolved cursor is not the one in the newest snapshot the client acked
/// that carried the pawn. The baseline id tracks wire state only, so a pawn
/// standing still holds it while its cursor advances. Without this the owner
/// would never learn a newly resolved tick, could not correct a misprediction
/// made at rest, and would read the omission as a held cursor.
pub(super) fn own_cursor_unconfirmed(
    client: &ClientReplicationState,
    network_id: u32,
    entity: &EntityState,
    client_id: u64,
) -> bool {
    entity.owner_client_id == Some(client_id)
        && entity
            .components
            .iter()
            .any(|c| matches!(c, ComponentPayload::PlayerMovementState(_)))
        && entity.last_processed_client_tick.is_some_and(|tick| {
            client
                .cursors
                .get(&network_id)
                .and_then(|delivery| delivery.confirmed)
                != Some(tick)
        })
}
