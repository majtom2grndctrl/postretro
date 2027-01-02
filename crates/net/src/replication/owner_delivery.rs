// Delivery of a value only its owner reads, confirmed by snapshot ack.
// See: context/lib/networking.md §Wire/codec invariants

use std::collections::VecDeque;

use crate::wire::ComponentPayload;

use super::EntityState;

/// Sent values kept awaiting an ack. A client acks continuously, so this
/// bounds only a silent one; dropping the oldest never confirms a value early.
const MAX_UNACKED_SENDS: usize = 64;

/// One recipient's delivery state for a value that rides its own pawn's record
/// and mints no baseline. The value can stay still for a long time, and an
/// encoded record may be lost, so it counts as delivered only once a snapshot
/// ack reaches the snapshot that carried it. `None` is the record saying
/// nothing, which a recipient that has been sent nothing already holds.
#[derive(Debug)]
pub(super) struct OwnerDelivery<T> {
    /// Each value sent, with the sequence of the snapshot that carried it,
    /// oldest first.
    sent: VecDeque<(u32, Option<T>)>,
    /// The value in the newest acknowledged snapshot that carried one.
    confirmed: Option<T>,
}

impl<T> Default for OwnerDelivery<T> {
    fn default() -> Self {
        Self {
            sent: VecDeque::new(),
            confirmed: None,
        }
    }
}

impl<T: Clone + PartialEq> OwnerDelivery<T> {
    /// Confirm every value sent at or before `acked_sequence`; the newest of
    /// them becomes the confirmed value. Until a value is confirmed every
    /// snapshot carries the pawn, so the acked snapshot itself carried the
    /// newest of them: the client has received it.
    pub(super) fn confirm(&mut self, acked_sequence: u32) {
        while self
            .sent
            .front()
            .is_some_and(|(sequence, _)| *sequence <= acked_sequence)
        {
            self.confirmed = self.sent.pop_front().and_then(|(_, value)| value);
        }
    }

    /// Remember `value` as sent in snapshot `sequence`. A value equal to the
    /// newest queued one adds nothing: that entry is confirmed by any ack at or
    /// after its own sequence, which covers this later one, and the confirmed
    /// value is the same either way. So a still value costs no clone per
    /// snapshot.
    pub(super) fn record_sent(&mut self, sequence: u32, value: Option<&T>) {
        if self
            .sent
            .back()
            .is_some_and(|(_, newest)| newest.as_ref() == value)
        {
            return;
        }
        if self.sent.len() == MAX_UNACKED_SENDS {
            self.sent.pop_front();
        }
        self.sent.push_back((sequence, value.cloned()));
    }

    /// Whether the recipient is known to stand at `value`: it confirmed it, and
    /// nothing else is on the way that it may have applied since.
    pub(super) fn holds(&self, value: Option<&T>) -> bool {
        self.confirmed.as_ref() == value && self.sent.iter().all(|(_, sent)| sent.as_ref() == value)
    }
}

/// Whether `entity` is the movement pawn `client_id` owns.
pub(super) fn is_own_pawn(entity: &EntityState, client_id: u64) -> bool {
    entity.owner_client_id == Some(client_id)
        && entity
            .components
            .iter()
            .any(|c| matches!(c, ComponentPayload::PlayerMovementState(_)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A value re-sent unchanged queues once; that entry is confirmed by an ack
    /// of any snapshot at or after its first send, and a changed value queues
    /// beside it.
    #[test]
    fn a_still_value_queues_once() {
        let mut delivery = OwnerDelivery::default();
        for sequence in 1..=5 {
            delivery.record_sent(sequence, Some(&6));
        }
        assert_eq!(delivery.sent.len(), 1);
        delivery.record_sent(6, Some(&7));
        delivery.record_sent(7, Some(&6));
        assert_eq!(delivery.sent.len(), 3);
        for (acked, confirmed) in [(4, 6), (6, 7), (7, 6)] {
            delivery.confirm(acked);
            assert_eq!(delivery.confirmed, Some(confirmed));
        }
        assert!(delivery.sent.is_empty());
    }

    #[test]
    fn a_value_is_held_only_once_nothing_else_is_on_the_way() {
        let mut delivery = OwnerDelivery::default();
        assert!(delivery.holds(None), "nothing sent, nothing held");
        delivery.record_sent(1, Some(&6));
        assert!(!delivery.holds(None), "the client may have read it");
        delivery.confirm(1);
        assert!(delivery.holds(Some(&6)));
        delivery.record_sent(2, None);
        assert!(!delivery.holds(Some(&6)), "nor is it once cleared");
        delivery.confirm(2);
        assert!(delivery.holds(None));
    }
}
