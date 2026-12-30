// A weapon as its holder takes it into the next level, mid-reload or mid-swing.
// See: context/lib/entity_model.md §7e (What a swap keeps)

use super::{StruckBodies, WeaponComponent};
use crate::components::wieldable_state::WieldableState;
use crate::registry::EntityId;

impl WeaponComponent {
    /// This weapon in the hands of `heir`, the pawn its holder is in the next
    /// level, in place of the `fresh` one that level gave it. Whatever runs on it
    /// runs on, but for a switch: the pawn's inventory drives that, and arrives
    /// with none under way. The bodies a live strike hit stayed behind.
    pub fn carried_by(&self, heir: EntityId, fresh: &Self) -> Self {
        let mut carried = self.clone();
        match &mut carried.state {
            WieldableState::Charging(cursor) | WieldableState::Executing(cursor) => {
                cursor.pawn = heir.to_raw();
            }
            WieldableState::Lowering | WieldableState::Raising => {
                carried.state = fresh.state;
                carried.state_remaining_ms = fresh.state_remaining_ms;
                carried.state_total_ms = fresh.state_total_ms;
                carried.state_elapsed_sub_ms = fresh.state_elapsed_sub_ms;
            }
            WieldableState::Idle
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
