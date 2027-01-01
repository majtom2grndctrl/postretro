// The switch an inventory was in, as its holder goes on with it in the next level.
// See: context/lib/entity_model.md §7e (What a swap keeps)

use super::Inventory;
use crate::registry::EntityId;

impl Inventory {
    /// Go on with the switch `left` was in: the same slot in hand, going to the
    /// same one. `heir_of` says which weapon of this inventory stands in for one of
    /// `left`'s. Whether a switch is under way after it: with another weapon in a
    /// slot the switch needs, there is none.
    pub fn go_on_switching(
        &mut self,
        left: &Self,
        heir_of: impl Fn(EntityId) -> Option<EntityId>,
    ) -> bool {
        let Self {
            wieldables,
            // Which weapon quick melee swings follows from the weapons.
            own_quick_melee: _,
            hand_quick_melee: _,
            active_slot,
            switch_target,
            switch_origin,
            switch_raise_ms,
            // Of how this inventory was composed, and of the limit its own pawn
            // is held to.
            spawn_active_slot: _,
            max_slots: _,
            slots_clamp_warned: _,
        } = left;
        let arrived = self.wieldables;
        let goes_on = |slot: &usize| {
            let left = wieldables.get(*slot).copied().flatten();
            left.and_then(&heir_of)
                .is_some_and(|heir| arrived[*slot] == Some(heir))
        };
        if self.active_slot != *active_slot || !goes_on(active_slot) {
            return false;
        }
        self.switch_origin = switch_origin.filter(goes_on);
        self.switch_target = switch_target.filter(goes_on);
        self.switch_raise_ms = switch_raise_ms.filter(|_| self.switch_target.is_some());
        self.switch_target.is_some()
    }
}

#[cfg(test)]
#[path = "carry_tests.rs"]
mod tests;
