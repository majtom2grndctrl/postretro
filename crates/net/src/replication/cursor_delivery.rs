// Delivery of a client's own resolved cursor, confirmed by snapshot ack.
// See: context/lib/networking.md §Wire/codec invariants
//
// The client reads a snapshot that carries no record of its own pawn as "my
// cursor has not moved since the newest one I received". That holds only if
// the host keeps sending the pawn until a snapshot carrying its current
// cursor is acknowledged: an encoded cursor may be lost, and the host may then
// hold the cursor still for a while, so "sent once encoded" is not enough.

use super::EntityState;
use super::encode::ClientReplicationState;
use super::owner_delivery::is_own_pawn;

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
    is_own_pawn(entity, client_id)
        && entity.last_processed_client_tick.is_some_and(|tick| {
            client
                .cursors
                .get(&network_id)
                .is_none_or(|delivery| !delivery.holds(Some(&tick)))
        })
}
