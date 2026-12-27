// What a strike leaves on its weapon once it is over, and what ends that early.
// See: context/lib/entity_model.md §Components (Weapon activations)

use postretro_foundation::ActivationToken;

use super::WeaponComponent;
use crate::components::wieldable_state::WieldableState;

impl WeaponComponent {
    /// Whether the strike `token` started is live or ran to its end. `false`:
    /// something cut it.
    pub fn strike_stands(&self, token: ActivationToken) -> bool {
        self.finished_strike == Some(token)
            || self
                .state
                .activation_cursor()
                .is_some_and(|cursor| cursor.token == token)
    }

    /// Forget what a cut takes from a strike, finished or not, besides the state
    /// it runs in: a press kept to start next, the swing shown and its end.
    pub fn drop_strike_leftovers(&mut self) {
        self.kept_press = None;
        self.swing = None;
        self.finished_strike = None;
    }

    /// The fire gate closed under a strike this weapon has finished. Its chain
    /// takes no start from the closed tick on, and the swing it shows ends there.
    /// `closed_after(tick)`: the first client tick after `tick` that began with
    /// the gate closed.
    ///
    /// Both count from the strike's own client tick, which the host may run late:
    /// a start made before the gate closed still continues the chain. Call before
    /// each tick's advance.
    pub fn end_at_closed_gate(&mut self, closed_after: impl Fn(u32) -> Option<u32>) {
        if let WieldableState::Chained(chain) = &mut self.state
            && let Some(closed) = closed_after(chain.base_tick)
        {
            // At least 1: the gate closed after the strike began.
            let last = closed.wrapping_sub(chain.base_tick) - 1;
            chain.ticks.last = chain.ticks.last.min(last);
            if chain.ticks.last < chain.ticks.opens {
                self.state = WieldableState::Idle;
            }
        }
        if let Some((swing, age)) = self.swing_begun()
            && let Some(closed) = closed_after(swing.base_tick)
            // The coming tick is the swing's `age + 1`th.
            && age + 1 >= closed.wrapping_sub(swing.base_tick)
        {
            self.swing = None;
        }
    }
}
