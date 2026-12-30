// A weapon as its holder takes it into the next level, mid-reload or mid-swing.
// See: context/lib/entity_model.md §7e (What a swap keeps)

use super::{StruckBodies, WeaponComponent};
use crate::components::wieldable_state::WieldableState;
use crate::registry::EntityId;

impl WeaponComponent {
    /// This weapon in the hands of `heir`, the pawn its holder is in the next
    /// level, in place of the `fresh` one that level gave it. Whatever runs on it
    /// runs on. The bodies a live strike hit stayed behind.
    ///
    /// The holder's inventory ends a lower, by where it says the switch goes. With
    /// no switch `lowering_on` there, a lower would never end: the weapon is up.
    pub fn carried_by(&self, heir: EntityId, fresh: &Self, lowering_on: bool) -> Self {
        let mut carried = self.clone();
        match &mut carried.state {
            WieldableState::Charging(cursor) | WieldableState::Executing(cursor) => {
                cursor.pawn = heir.to_raw();
            }
            WieldableState::Lowering if !lowering_on => {
                carried.state = fresh.state;
                carried.state_remaining_ms = fresh.state_remaining_ms;
                carried.state_total_ms = fresh.state_total_ms;
                carried.state_elapsed_sub_ms = fresh.state_elapsed_sub_ms;
            }
            WieldableState::Idle
            | WieldableState::Lowering
            | WieldableState::Raising
            | WieldableState::Reloading
            | WieldableState::ShellLoading
            | WieldableState::Chained(_) => {}
        }
        carried.struck = StruckBodies::default();
        carried
    }
}

#[cfg(test)]
#[path = "carry_tests.rs"]
mod tests;
