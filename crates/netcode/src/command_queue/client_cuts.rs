// The client ticks on which a client cut its own work, whatever the host had run by
// then: the one record every host half of that work ends by.
// See: context/lib/networking.md §Combat authority

use std::collections::VecDeque;

use postretro_foundation::ActivatedWeapon;

use super::press_edges::serial_oldest;
use super::{ClientCommandState, HostCommandQueues};
use crate::prediction::client_tick_le;

/// Cuts remembered for each weapon, the oldest lost first. Each takes a press or
/// something live to cancel, so no honest client makes this many while the host
/// still asks about the first.
const MAX_NOTED_CUTS: usize = 64;

/// The cuts one client made, for each of its pawn's weapons. A cut on tick T ends
/// whatever that weapon began before T: its last tick was T − 1.
///
/// The host machine runs on host ticks, so in a stall it may have finished a strike
/// or a burst that its client went on to cut. Cancelling what runs says nothing of
/// that one: its open window, its span in the cadence, its combo and the swing it
/// shows end by this record instead.
///
/// Noted here: a switch, whether or not the host makes it, a cancel edge, and a
/// reload press. A re-sync is no cut, and a malformed switch is refused unread. The
/// fourth cut a client makes itself, a closed fire gate, is read from the gates the
/// edge lane keeps ([`HostCommandQueues::first_cut_after`]).
#[derive(Debug, Default)]
pub(super) struct ClientCuts([VecDeque<u32>; ActivatedWeapon::COUNT]);

impl ClientCuts {
    pub(super) fn note(&mut self, weapon: ActivatedWeapon, tick: u32) {
        let noted = &mut self.0[weapon.index()];
        if noted.contains(&tick) {
            return;
        }
        if noted.len() == MAX_NOTED_CUTS {
            noted.pop_front();
        }
        noted.push_back(tick);
    }

    /// A lane may note a cut ahead of an older one another lane still holds, so the
    /// record is in no order.
    pub(super) fn first_after(&self, weapon: ActivatedWeapon, tick: u32) -> Option<u32> {
        serial_oldest(
            self.0[weapon.index()]
                .iter()
                .copied()
                .filter(|&cut| !client_tick_le(cut, tick)),
        )
    }
}

impl ClientCommandState {
    pub(super) fn first_cut_after(&self, weapon: ActivatedWeapon, tick: u32) -> Option<u32> {
        let closed = self.activation_edges.first_closed_after(tick);
        serial_oldest(
            self.cuts
                .first_after(weapon, tick)
                .into_iter()
                .chain(closed),
        )
    }
}

impl HostCommandQueues {
    /// The first of `client_id`'s ticks after `tick` on which it cut what `weapon`
    /// ran, a closed fire gate included.
    pub fn first_cut_after(
        &self,
        client_id: u64,
        weapon: ActivatedWeapon,
        tick: u32,
    ) -> Option<u32> {
        self.clients.get(&client_id)?.first_cut_after(weapon, tick)
    }

    /// [`Self::first_cut_after`] for work a vault spares: a closed gate cuts none.
    pub fn first_ungated_cut_after(
        &self,
        client_id: u64,
        weapon: ActivatedWeapon,
        tick: u32,
    ) -> Option<u32> {
        self.clients.get(&client_id)?.cuts.first_after(weapon, tick)
    }

    /// The reload press the last resolution delivered cut whatever the weapon in
    /// hand was running. The host machine judges that, by the rule the client ran.
    pub fn reload_press_cut(&mut self, client_id: u64) {
        if let Some(state) = self.clients.get_mut(&client_id)
            && let Some(tick) = state.delivered_reload_tick
        {
            state.cuts.note(ActivatedWeapon::InHand, tick);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ActivatedWeapon::{InHand, Quick};

    fn noted(ticks: impl IntoIterator<Item = u32>) -> ClientCuts {
        let mut cuts = ClientCuts::default();
        for tick in ticks {
            cuts.note(InHand, tick);
        }
        cuts
    }

    #[test]
    fn first_cut_after_a_tick_is_the_serially_oldest_whatever_order_they_were_noted_in() {
        let wrap = u32::MAX;
        for (ticks, after, first) in [
            (vec![], 5, None),
            (vec![5], 5, None),
            (vec![6], 5, Some(6)),
            (vec![9, 7, 8], 5, Some(7)),
            (vec![9, 7, 8], 7, Some(8)),
            (vec![2, wrap], wrap - 1, Some(wrap)),
            (vec![2, wrap], wrap, Some(2)),
        ] {
            let cuts = noted(ticks.clone());
            assert_eq!(cuts.first_after(InHand, after), first, "{ticks:?}, {after}");
            assert_eq!(cuts.first_after(Quick, after), None, "{ticks:?}");
        }
    }

    #[test]
    fn a_full_record_loses_its_oldest_cut_and_a_cut_noted_again_takes_no_room() {
        let full = MAX_NOTED_CUTS as u32;
        let mut cuts = noted((1..=full).chain(1..=full));
        assert_eq!(cuts.first_after(InHand, 0), Some(1));
        cuts.note(InHand, full + 1);
        assert_eq!(cuts.first_after(InHand, 0), Some(2));
    }
}
